//! Measures the compute units a compiled SBF program spends on one instruction
//! flow, and proves the flow still works.
//!
//! The comparison harness compiles the same hello-world and counter semantics
//! with five frameworks. Size alone is a poor proxy for cost, so every program
//! is executed here in a Mollusk VM and charged for the compute units it
//! actually consumes.
//!
//! Usage:
//!
//! ```text
//! framework_verifier --so <PATH> --program-id <BASE58> --case <hello|counter>
//!                    [--hello-data <HEX>] [--expect-log <TEXT>]
//!                    [--initialize-data <HEX>] [--increment-data <HEX>]
//!                    [--initialize-takes-bump]
//!                    [--account-size <N>] [--account-discriminator <HEX>]
//!                    [--bump-offset <N>] [--count-offset <N>]
//!                    [--verify-prefund]
//! ```
//!
//! The counter's account layout is described on the command line rather than
//! assumed, because the frameworks disagree: Pina, Pinocchio and Quasar store a
//! one-byte discriminator then the bump then the count, while Anchor prefixes an
//! eight-byte discriminator — packed to seventeen bytes under v1's borsh and
//! padded to twenty-four under v2's alignment rules.
//!
//! Output is one JSON object on stdout. A non-zero exit means the program
//! failed functionally, which the harness treats as a measurement error rather
//! than a result: a fast number from a program that errors out is meaningless.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::rc::Rc;

use mollusk_svm::Mollusk;
use mollusk_svm::program::keyed_account_for_system_program;
use mollusk_svm::program::loader_keys::LOADER_V3;
use mollusk_svm::result::InstructionResult;
use solana_account::Account;
use solana_instruction::AccountMeta;
use solana_instruction::Instruction;
use solana_pubkey::Pubkey;
use solana_svm_log_collector::LogCollector;

/// Seed byte string the counter PDA is derived from. It must match the seed
/// declared in every counter fixture, because the verifier derives the PDA the
/// program will be handed.
const COUNTER_SEED: &[u8] = b"counter";

/// Fixed authority, so every framework is charged for the same PDA derivation
/// instead of a different bump search.
const AUTHORITY_SEED: [u8; 32] = [1; 32];

fn find_account(result: &InstructionResult, key: &Pubkey, label: &str) -> Account {
	result
		.resulting_accounts
		.iter()
		.find(|(candidate, _)| candidate == key)
		.map(|(_, account)| account.clone())
		.unwrap_or_else(|| fail(&format!("{key} missing after {label}")))
}

fn system_account(lamports: u64) -> Account {
	Account {
		lamports,
		data: vec![],
		owner: solana_sdk_ids::system_program::id(),
		executable: false,
		rent_epoch: 0,
	}
}

fn main() {
	let arguments = Arguments::parse();

	let elf = fs::read(&arguments.so)
		.unwrap_or_else(|error| fail(&format!("read {}: {error}", arguments.so)));
	let program_id: Pubkey = arguments
		.program_id
		.parse()
		.unwrap_or_else(|error| fail(&format!("bad program id: {error}")));

	let mollusk = load(&elf, &program_id);
	let mut steps = Vec::new();

	match arguments.case.as_str() {
		"hello" => {
			let result = process(
				&mollusk,
				&hello_instruction(&program_id, &arguments.hello_data),
				&[(
					Pubkey::new_from_array(AUTHORITY_SEED),
					system_account(1_000_000),
				)],
			);
			steps.push(step(
				"hello",
				&result,
				&logs(&mollusk),
				&arguments.expect_log,
			));
			require_ok(&result, "hello");
		}
		"counter" => {
			let (counter, bump) =
				Pubkey::find_program_address(&[COUNTER_SEED, AUTHORITY_SEED.as_ref()], &program_id);
			let authority = Pubkey::new_from_array(AUTHORITY_SEED);

			// `initialize` takes the bump as its only argument after the
			// discriminator, so a framework can pass it without re-deriving.
			// Frameworks that derive their own bump from the declared seeds
			// (Quasar, Anchor) read no bump from the instruction.
			let mut initialize_data = arguments.initialize_data.clone();
			if arguments.initialize_takes_bump {
				initialize_data.push(bump);
			}

			let initialize_result = process(
				&mollusk,
				&Instruction::new_with_bytes(
					program_id,
					&initialize_data,
					vec![
						AccountMeta::new(authority, true),
						// The counter is a PDA: the program signs for it through
						// `invoke_signed`, so it is not a transaction signer.
						AccountMeta::new(counter, false),
						AccountMeta::new_readonly(solana_sdk_ids::system_program::id(), false),
					],
				),
				&[
					(authority, system_account(1_000_000_000)),
					(counter, Account::default()),
					keyed_account_for_system_program(),
				],
			);
			// `initialize` is proven by the account it leaves behind; the
			// expected-log check belongs to the single-instruction case.
			steps.push(step("initialize", &initialize_result, &logs(&mollusk), ""));
			require_ok(&initialize_result, "initialize");

			let counter_account = find_account(&initialize_result, &counter, "initialize");
			let authority_account = find_account(&initialize_result, &authority, "initialize");
			verify_counter_state(&counter_account, &arguments, bump);

			// `increment` re-derives the PDA from the stored bump, so it runs
			// against a fresh VM holding the post-initialize accounts.
			let increment_mollusk = load(&elf, &program_id);
			let increment_result = process(
				&increment_mollusk,
				&Instruction::new_with_bytes(
					program_id,
					&arguments.increment_data,
					vec![
						AccountMeta::new_readonly(authority, true),
						AccountMeta::new(counter, false),
					],
				),
				&[
					(authority, authority_account),
					(counter, counter_account.clone()),
				],
			);
			steps.push(step(
				"increment",
				&increment_result,
				&logs(&increment_mollusk),
				"",
			));
			require_ok(&increment_result, "increment");
			verify_counter_value(&increment_result, &counter, &arguments);

			if arguments.verify_prefund {
				let rent = mollusk.sysvars.rent.minimum_balance(arguments.account_size);
				for prefund in [1, rent, rent + 42] {
					let payer_lamports = 1_000_000_000;
					let result = process(
						&mollusk,
						&Instruction::new_with_bytes(
							program_id,
							&initialize_data,
							vec![
								AccountMeta::new(authority, true),
								AccountMeta::new(counter, false),
								AccountMeta::new_readonly(
									solana_sdk_ids::system_program::id(),
									false,
								),
							],
						),
						&[
							(authority, system_account(payer_lamports)),
							(
								counter,
								Account {
									lamports: prefund,
									..Account::default()
								},
							),
							keyed_account_for_system_program(),
						],
					);
					require_ok(&result, "prefunded initialize");
					let account = find_account(&result, &counter, "prefunded initialize");
					verify_counter_state(&account, &arguments, bump);
					assert_eq!(account.owner, program_id);
					assert_eq!(account.lamports, prefund.max(rent));
					assert_eq!(
						find_account(&result, &authority, "prefunded initialize").lamports,
						payer_lamports - rent.saturating_sub(prefund)
					);
				}
			}
		}
		"vault" => {
			let authority = Pubkey::new_from_array(AUTHORITY_SEED);
			let (vault, bump) =
				Pubkey::find_program_address(&[b"vault", authority.as_ref()], &program_id);
			let ix_prefix = |name: &str| {
				arguments
					.ix_data
					.get(name)
					.cloned()
					.unwrap_or_else(|| fail(&format!("missing --ix {name}=<hex>")))
			};

			// 1. initialize
			let mut init_data = ix_prefix("initialize");
			if arguments.initialize_takes_bump {
				init_data.push(bump);
			}
			let init_res = process(
				&mollusk,
				&Instruction::new_with_bytes(
					program_id,
					&init_data,
					vec![
						AccountMeta::new(authority, true),
						AccountMeta::new(vault, false),
						AccountMeta::new_readonly(solana_sdk_ids::system_program::id(), false),
					],
				),
				&[
					(authority, system_account(1_000_000_000)),
					(vault, Account::default()),
					keyed_account_for_system_program(),
				],
			);
			steps.push(step("initialize", &init_res, &logs(&mollusk), ""));
			require_ok(&init_res, "vault initialize");
			let auth_acc = find_account(&init_res, &authority, "vault initialize");
			let vault_acc = find_account(&init_res, &vault, "vault initialize");
			if vault_acc.owner != program_id {
				fail("vault owner mismatch after initialize");
			}
			let init_vault_lamports = vault_acc.lamports;
			let init_auth_lamports = auth_acc.lamports;

			// 2. deposit 500_000 lamports
			let deposit_amount: u64 = 500_000;
			let mut dep_data = ix_prefix("deposit");
			dep_data.extend_from_slice(&deposit_amount.to_le_bytes());
			let dep_mollusk = load(&elf, &program_id);
			let dep_res = process(
				&dep_mollusk,
				&Instruction::new_with_bytes(
					program_id,
					&dep_data,
					vec![
						AccountMeta::new(authority, true),
						AccountMeta::new(vault, false),
						AccountMeta::new_readonly(solana_sdk_ids::system_program::id(), false),
					],
				),
				&[
					(authority, auth_acc),
					(vault, vault_acc),
					keyed_account_for_system_program(),
				],
			);
			steps.push(step("deposit", &dep_res, &logs(&dep_mollusk), ""));
			require_ok(&dep_res, "vault deposit");
			let auth_acc = find_account(&dep_res, &authority, "vault deposit");
			let vault_acc = find_account(&dep_res, &vault, "vault deposit");
			assert_eq!(vault_acc.lamports, init_vault_lamports + deposit_amount);
			assert_eq!(auth_acc.lamports, init_auth_lamports - deposit_amount);

			// 3. withdraw 500_000 lamports
			let mut wd_data = ix_prefix("withdraw");
			wd_data.extend_from_slice(&deposit_amount.to_le_bytes());
			let wd_mollusk = load(&elf, &program_id);
			let wd_res = process(
				&wd_mollusk,
				&Instruction::new_with_bytes(
					program_id,
					&wd_data,
					vec![
						AccountMeta::new(authority, true),
						AccountMeta::new(vault, false),
					],
				),
				&[(authority, auth_acc), (vault, vault_acc)],
			);
			steps.push(step("withdraw", &wd_res, &logs(&wd_mollusk), ""));
			require_ok(&wd_res, "vault withdraw");
			let auth_acc = find_account(&wd_res, &authority, "vault withdraw");
			let vault_acc = find_account(&wd_res, &vault, "vault withdraw");
			assert_eq!(vault_acc.lamports, init_vault_lamports);
			assert_eq!(auth_acc.lamports, init_auth_lamports);

			// 4. close
			let close_data = ix_prefix("close");
			let close_mollusk = load(&elf, &program_id);
			let close_res = process(
				&close_mollusk,
				&Instruction::new_with_bytes(
					program_id,
					&close_data,
					vec![
						AccountMeta::new(authority, true),
						AccountMeta::new(vault, false),
					],
				),
				&[(authority, auth_acc), (vault, vault_acc)],
			);
			steps.push(step("close", &close_res, &logs(&close_mollusk), ""));
			require_ok(&close_res, "vault close");
			let auth_acc = find_account(&close_res, &authority, "vault close");
			let vault_acc = find_account(&close_res, &vault, "vault close");
			assert_eq!(vault_acc.lamports, 0);
			assert_eq!(auth_acc.lamports, 1_000_000_000);

			if arguments.verify_prefund {
				let rent = mollusk.sysvars.rent.minimum_balance(arguments.account_size);
				for prefund in [1, rent, rent + 42] {
					let res = process(
						&mollusk,
						&Instruction::new_with_bytes(
							program_id,
							&init_data,
							vec![
								AccountMeta::new(authority, true),
								AccountMeta::new(vault, false),
								AccountMeta::new_readonly(
									solana_sdk_ids::system_program::id(),
									false,
								),
							],
						),
						&[
							(authority, system_account(1_000_000_000)),
							(
								vault,
								Account {
									lamports: prefund,
									..Account::default()
								},
							),
							keyed_account_for_system_program(),
						],
					);
					require_ok(&res, "vault prefunded initialize");
					let acc = find_account(&res, &vault, "vault prefunded initialize");
					assert_eq!(acc.owner, program_id);
					assert_eq!(acc.lamports, prefund.max(rent));
				}
			}
		}
		"treasury" => {
			let admin = Pubkey::new_from_array([1; 32]);
			let guardian = Pubkey::new_from_array([2; 32]);
			let new_guardian = Pubkey::new_from_array([3; 32]);
			let member1 = Pubkey::new_from_array([4; 32]);
			let member2 = Pubkey::new_from_array([5; 32]);
			let recipient = Pubkey::new_from_array([6; 32]);
			let (treasury, t_bump) =
				Pubkey::find_program_address(&[b"treasury", admin.as_ref()], &program_id);
			let (member1_pda, m1_bump) = Pubkey::find_program_address(
				&[b"member", treasury.as_ref(), member1.as_ref()],
				&program_id,
			);
			let (member2_pda, m2_bump) = Pubkey::find_program_address(
				&[b"member", treasury.as_ref(), member2.as_ref()],
				&program_id,
			);
			let (proposal0_pda, p0_bump) = Pubkey::find_program_address(
				&[b"proposal", treasury.as_ref(), &0u64.to_le_bytes()],
				&program_id,
			);
			let ix_prefix = |name: &str| {
				arguments
					.ix_data
					.get(name)
					.cloned()
					.unwrap_or_else(|| fail(&format!("missing --ix {name}=<hex>")))
			};

			// 0. init_treasury(threshold=1, guardian [, bump])
			let mut data = ix_prefix("init_treasury");
			data.push(1);
			data.extend_from_slice(guardian.as_ref());
			if arguments.initialize_takes_bump {
				data.push(t_bump);
			}
			let m = load(&elf, &program_id);
			let res = process(
				&m,
				&Instruction::new_with_bytes(
					program_id,
					&data,
					vec![
						AccountMeta::new(admin, true),
						AccountMeta::new(treasury, false),
						AccountMeta::new_readonly(solana_sdk_ids::system_program::id(), false),
					],
				),
				&[
					(admin, system_account(5_000_000_000)),
					(treasury, Account::default()),
					keyed_account_for_system_program(),
				],
			);
			steps.push(step("init_treasury", &res, &logs(&m), ""));
			require_ok(&res, "init_treasury");
			let mut admin_acc = find_account(&res, &admin, "init_treasury");
			let mut treasury_acc = find_account(&res, &treasury, "init_treasury");

			// 1. set_guardian(new_guardian)
			let mut data = ix_prefix("set_guardian");
			data.extend_from_slice(new_guardian.as_ref());
			let m = load(&elf, &program_id);
			let res = process(
				&m,
				&Instruction::new_with_bytes(
					program_id,
					&data,
					vec![
						AccountMeta::new_readonly(admin, true),
						AccountMeta::new(treasury, false),
					],
				),
				&[(admin, admin_acc.clone()), (treasury, treasury_acc)],
			);
			steps.push(step("set_guardian", &res, &logs(&m), ""));
			require_ok(&res, "set_guardian");
			treasury_acc = find_account(&res, &treasury, "set_guardian");

			// 2. set_paused(1) measured, then unpause(0) for subsequent steps
			let mut pause_data = ix_prefix("set_paused");
			pause_data.push(1);
			let m = load(&elf, &program_id);
			let res = process(
				&m,
				&Instruction::new_with_bytes(
					program_id,
					&pause_data,
					vec![
						AccountMeta::new_readonly(new_guardian, true),
						AccountMeta::new(treasury, false),
					],
				),
				&[
					(new_guardian, system_account(1_000_000)),
					(treasury, treasury_acc),
				],
			);
			steps.push(step("set_paused", &res, &logs(&m), ""));
			require_ok(&res, "set_paused(1)");
			treasury_acc = find_account(&res, &treasury, "set_paused(1)");

			let mut unpause_data = ix_prefix("set_paused");
			unpause_data.push(0);
			let res = process(
				&m,
				&Instruction::new_with_bytes(
					program_id,
					&unpause_data,
					vec![
						AccountMeta::new_readonly(new_guardian, true),
						AccountMeta::new(treasury, false),
					],
				),
				&[
					(new_guardian, system_account(1_000_000)),
					(treasury, treasury_acc),
				],
			);
			require_ok(&res, "set_paused(0)");
			treasury_acc = find_account(&res, &treasury, "set_paused(0)");

			// 3. deposit(1_000_000)
			let dep_amt: u64 = 1_000_000;
			let mut data = ix_prefix("deposit");
			data.extend_from_slice(&dep_amt.to_le_bytes());
			let before_t = treasury_acc.lamports;
			let m = load(&elf, &program_id);
			let res = process(
				&m,
				&Instruction::new_with_bytes(
					program_id,
					&data,
					vec![
						AccountMeta::new(admin, true),
						AccountMeta::new(treasury, false),
						AccountMeta::new_readonly(solana_sdk_ids::system_program::id(), false),
					],
				),
				&[
					(admin, admin_acc),
					(treasury, treasury_acc),
					keyed_account_for_system_program(),
				],
			);
			steps.push(step("deposit", &res, &logs(&m), ""));
			require_ok(&res, "treasury deposit");
			admin_acc = find_account(&res, &admin, "treasury deposit");
			treasury_acc = find_account(&res, &treasury, "treasury deposit");
			assert_eq!(treasury_acc.lamports, before_t + dep_amt);

			// 4. add_member (member1: role=3, limit=1_000_000) measured
			let mut data = ix_prefix("add_member");
			data.push(3);
			data.extend_from_slice(&1_000_000u64.to_le_bytes());
			if arguments.initialize_takes_bump {
				data.push(m1_bump);
			}
			let m = load(&elf, &program_id);
			let res = process(
				&m,
				&Instruction::new_with_bytes(
					program_id,
					&data,
					vec![
						AccountMeta::new(admin, true),
						AccountMeta::new(treasury, false),
						AccountMeta::new_readonly(member1, false),
						AccountMeta::new(member1_pda, false),
						AccountMeta::new_readonly(solana_sdk_ids::system_program::id(), false),
					],
				),
				&[
					(admin, admin_acc),
					(treasury, treasury_acc),
					(member1, system_account(1_000_000_000)),
					(member1_pda, Account::default()),
					keyed_account_for_system_program(),
				],
			);
			steps.push(step("add_member", &res, &logs(&m), ""));
			require_ok(&res, "add_member(1)");
			admin_acc = find_account(&res, &admin, "add_member(1)");
			treasury_acc = find_account(&res, &treasury, "add_member(1)");
			let mut member1_pda_acc = find_account(&res, &member1_pda, "add_member(1)");

			// setup: add_member(member2: role=1, limit=500_000)
			let mut data = ix_prefix("add_member");
			data.push(1);
			data.extend_from_slice(&500_000u64.to_le_bytes());
			if arguments.initialize_takes_bump {
				data.push(m2_bump);
			}
			let res = process(
				&m,
				&Instruction::new_with_bytes(
					program_id,
					&data,
					vec![
						AccountMeta::new(admin, true),
						AccountMeta::new(treasury, false),
						AccountMeta::new_readonly(member2, false),
						AccountMeta::new(member2_pda, false),
						AccountMeta::new_readonly(solana_sdk_ids::system_program::id(), false),
					],
				),
				&[
					(admin, admin_acc),
					(treasury, treasury_acc),
					(member2, system_account(1_000_000)),
					(member2_pda, Account::default()),
					keyed_account_for_system_program(),
				],
			);
			require_ok(&res, "add_member(2)");
			admin_acc = find_account(&res, &admin, "add_member(2)");
			treasury_acc = find_account(&res, &treasury, "add_member(2)");
			let member2_pda_acc = find_account(&res, &member2_pda, "add_member(2)");

			// 5. update_member(member1: role=3, limit=2_000_000, active=1)
			let mut data = ix_prefix("update_member");
			data.push(3);
			data.extend_from_slice(&2_000_000u64.to_le_bytes());
			data.push(1);
			let m = load(&elf, &program_id);
			let res = process(
				&m,
				&Instruction::new_with_bytes(
					program_id,
					&data,
					vec![
						AccountMeta::new_readonly(admin, true),
						AccountMeta::new_readonly(treasury, false),
						AccountMeta::new(member1_pda, false),
					],
				),
				&[
					(admin, admin_acc.clone()),
					(treasury, treasury_acc.clone()),
					(member1_pda, member1_pda_acc),
				],
			);
			steps.push(step("update_member", &res, &logs(&m), ""));
			require_ok(&res, "update_member");
			member1_pda_acc = find_account(&res, &member1_pda, "update_member");

			// 7. create_proposal(amount=250_000 [, bump])
			let prop_amt: u64 = 250_000;
			let mut data = ix_prefix("create_proposal");
			data.extend_from_slice(&prop_amt.to_le_bytes());
			if arguments.initialize_takes_bump {
				data.push(p0_bump);
			}
			let m = load(&elf, &program_id);
			let res = process(
				&m,
				&Instruction::new_with_bytes(
					program_id,
					&data,
					vec![
						AccountMeta::new(member1, true),
						AccountMeta::new(treasury, false),
						AccountMeta::new_readonly(member1_pda, false),
						AccountMeta::new_readonly(recipient, false),
						AccountMeta::new(proposal0_pda, false),
						AccountMeta::new_readonly(solana_sdk_ids::system_program::id(), false),
					],
				),
				&[
					(member1, system_account(1_000_000_000)),
					(treasury, treasury_acc),
					(member1_pda, member1_pda_acc.clone()),
					(recipient, system_account(1_000_000)),
					(proposal0_pda, Account::default()),
					keyed_account_for_system_program(),
				],
			);
			steps.push(step("create_proposal", &res, &logs(&m), ""));
			require_ok(&res, "create_proposal");
			treasury_acc = find_account(&res, &treasury, "create_proposal");
			let mut proposal0_acc = find_account(&res, &proposal0_pda, "create_proposal");

			// 8. approve_proposal (by member2)
			let data = ix_prefix("approve_proposal");
			let m = load(&elf, &program_id);
			let res = process(
				&m,
				&Instruction::new_with_bytes(
					program_id,
					&data,
					vec![
						AccountMeta::new_readonly(member2, true),
						AccountMeta::new_readonly(treasury, false),
						AccountMeta::new_readonly(member2_pda, false),
						AccountMeta::new(proposal0_pda, false),
					],
				),
				&[
					(member2, system_account(1_000_000)),
					(treasury, treasury_acc.clone()),
					(member2_pda, member2_pda_acc.clone()),
					(proposal0_pda, proposal0_acc),
				],
			);
			steps.push(step("approve_proposal", &res, &logs(&m), ""));
			require_ok(&res, "approve_proposal");
			proposal0_acc = find_account(&res, &proposal0_pda, "approve_proposal");

			// 9. execute_proposal (by member1)
			let data = ix_prefix("execute_proposal");
			let before_t = treasury_acc.lamports;
			let before_r = 1_000_000u64;
			let m = load(&elf, &program_id);
			let res = process(
				&m,
				&Instruction::new_with_bytes(
					program_id,
					&data,
					vec![
						AccountMeta::new_readonly(member1, true),
						AccountMeta::new(treasury, false),
						AccountMeta::new(member1_pda, false),
						AccountMeta::new(proposal0_pda, false),
						AccountMeta::new(recipient, false),
					],
				),
				&[
					(member1, system_account(1_000_000)),
					(treasury, treasury_acc),
					(member1_pda, member1_pda_acc),
					(proposal0_pda, proposal0_acc),
					(recipient, system_account(before_r)),
				],
			);
			steps.push(step("execute_proposal", &res, &logs(&m), ""));
			require_ok(&res, "execute_proposal");
			treasury_acc = find_account(&res, &treasury, "execute_proposal");
			let recipient_acc = find_account(&res, &recipient, "execute_proposal");
			assert_eq!(treasury_acc.lamports, before_t - prop_amt);
			assert_eq!(recipient_acc.lamports, before_r + prop_amt);

			// 6. remove_member (remove member2)
			let data = ix_prefix("remove_member");
			let before_admin = admin_acc.lamports;
			let m2_rent = member2_pda_acc.lamports;
			let m = load(&elf, &program_id);
			let res = process(
				&m,
				&Instruction::new_with_bytes(
					program_id,
					&data,
					vec![
						AccountMeta::new(admin, true),
						AccountMeta::new(treasury, false),
						AccountMeta::new_readonly(member2, false),
						AccountMeta::new(member2_pda, false),
					],
				),
				&[
					(admin, admin_acc),
					(treasury, treasury_acc),
					(member2, system_account(1_000_000)),
					(member2_pda, member2_pda_acc),
				],
			);
			steps.push(step("remove_member", &res, &logs(&m), ""));
			require_ok(&res, "remove_member");
			let after_admin = find_account(&res, &admin, "remove_member");
			let after_m2 = find_account(&res, &member2_pda, "remove_member");
			assert_eq!(after_m2.lamports, 0);
			assert_eq!(after_admin.lamports, before_admin + m2_rent);
		}
		other => fail(&format!("unknown case {other:?}")),
	}

	for step in &steps {
		if !step.ok {
			fail(&format!("{} did not complete successfully", step.name));
		}
	}
	println!("{}", render(&elf, &arguments, &steps));
}

/// Command line for one measurement run.
struct Arguments {
	so: String,
	program_id: String,
	case: String,
	hello_data: Vec<u8>,
	initialize_data: Vec<u8>,
	increment_data: Vec<u8>,
	ix_data: BTreeMap<String, Vec<u8>>,
	initialize_takes_bump: bool,
	verify_prefund: bool,
	expect_log: String,
	account_size: usize,
	account_discriminator: Vec<u8>,
	bump_offset: usize,
	count_offset: usize,
}

impl Arguments {
	fn parse() -> Self {
		let mut arguments = Arguments {
			so: String::new(),
			program_id: String::new(),
			case: "hello".to_owned(),
			hello_data: Vec::new(),
			initialize_data: Vec::new(),
			increment_data: Vec::new(),
			ix_data: BTreeMap::new(),
			initialize_takes_bump: false,
			verify_prefund: false,
			expect_log: String::new(),
			account_size: 0,
			account_discriminator: Vec::new(),
			bump_offset: 0,
			count_offset: 0,
		};

		let mut argv = std::env::args().skip(1);
		while let Some(flag) = argv.next() {
			let mut value = || {
				argv.next()
					.unwrap_or_else(|| fail(&format!("{flag} needs a value")))
			};
			match flag.as_str() {
				"--so" => arguments.so = value(),
				"--program-id" => arguments.program_id = value(),
				"--case" => arguments.case = value(),
				"--hello-data" => arguments.hello_data = decode_hex(&value()),
				"--initialize-data" => arguments.initialize_data = decode_hex(&value()),
				"--increment-data" => arguments.increment_data = decode_hex(&value()),
				"--ix" => {
					let raw = value();
					let Some((name, hex)) = raw.split_once('=') else {
						fail(&format!("--ix expects name=hex, got {raw:?}"));
					};
					arguments.ix_data.insert(name.to_owned(), decode_hex(hex));
				}
				"--initialize-takes-bump" => arguments.initialize_takes_bump = true,
				"--verify-prefund" => arguments.verify_prefund = true,
				"--expect-log" => arguments.expect_log = value(),
				"--account-size" => arguments.account_size = parse_usize(&value(), flag.as_str()),
				"--account-discriminator" => arguments.account_discriminator = decode_hex(&value()),
				"--bump-offset" => arguments.bump_offset = parse_usize(&value(), flag.as_str()),
				"--count-offset" => arguments.count_offset = parse_usize(&value(), flag.as_str()),
				other => fail(&format!("unknown flag {other:?}")),
			}
		}

		if arguments.so.is_empty() || arguments.program_id.is_empty() {
			fail("--so and --program-id are required");
		}
		if arguments.case == "counter" && arguments.account_size == 0 {
			fail("the counter case needs --account-size and the account layout offsets");
		}
		arguments
	}
}

/// One measured instruction.
struct Step {
	name: &'static str,
	compute_units: u64,
	ok: bool,
}

fn step(
	name: &'static str,
	result: &InstructionResult,
	program_logs: &[String],
	expect_log: &str,
) -> Step {
	let mut ok = result.program_result.is_ok();
	if !ok {
		for line in program_logs {
			eprintln!("{line}");
		}
	}
	// A program that returns success without doing its job would otherwise be
	// measured as a fast, valid result.
	if ok && !expect_log.is_empty() {
		let found = program_logs.iter().any(|line| line.contains(expect_log));
		if !found {
			ok = false;
			eprintln!("framework_verifier: {name} did not log {expect_log:?}; logs:");
			for line in program_logs {
				eprintln!("  {line}");
			}
		}
	}
	Step {
		name,
		compute_units: result.compute_units_consumed,
		ok,
	}
}

fn render(elf: &[u8], arguments: &Arguments, steps: &[Step]) -> String {
	let instructions = steps
		.iter()
		.map(|step| {
			format!(
				"{{\"name\":\"{}\",\"compute_units\":{},\"ok\":{}}}",
				step.name, step.compute_units, step.ok
			)
		})
		.collect::<Vec<_>>()
		.join(",");

	format!(
		"{{\"case\":\"{}\",\"program_id\":\"{}\",\"bytes\":{},\"instructions\":[{}]}}",
		arguments.case,
		arguments.program_id,
		elf.len(),
		instructions
	)
}

fn load(elf: &[u8], program_id: &Pubkey) -> Mollusk {
	let mut mollusk = Mollusk::default();
	mollusk.add_program_with_loader_and_elf(program_id, &LOADER_V3, elf);
	mollusk.logger = Some(Rc::new(RefCell::new(LogCollector::default())));
	mollusk
}

fn process(
	mollusk: &Mollusk,
	instruction: &Instruction,
	accounts: &[(Pubkey, Account)],
) -> InstructionResult {
	mollusk.process_instruction(instruction, accounts)
}

fn logs(mollusk: &Mollusk) -> Vec<String> {
	mollusk
		.logger
		.as_ref()
		.map(|logger| logger.borrow().get_recorded_content().to_vec())
		.unwrap_or_default()
}

/// The addressed user is the first instruction account in every framework.
fn hello_instruction(program_id: &Pubkey, data: &[u8]) -> Instruction {
	Instruction::new_with_bytes(
		*program_id,
		data,
		vec![AccountMeta::new_readonly(
			Pubkey::new_from_array(AUTHORITY_SEED),
			true,
		)],
	)
}

/// Asserts `initialize` left the account the layout describes: the expected
/// discriminator, the bump the program was given, and a zeroed count.
fn verify_counter_state(account: &Account, arguments: &Arguments, bump: u8) {
	let expected = format!(
		"discriminator {}, size {}, bump at {}, count at {}",
		to_hex(&arguments.account_discriminator),
		arguments.account_size,
		arguments.bump_offset,
		arguments.count_offset
	);
	if account.data.len() != arguments.account_size {
		fail(&format!(
			"counter account is {} bytes, expected {expected}",
			account.data.len()
		));
	}
	if !account.data.starts_with(&arguments.account_discriminator) {
		fail(&format!(
			"counter account is {:02x?}, expected {expected}",
			account.data
		));
	}
	if account.data[arguments.bump_offset] != bump {
		fail(&format!(
			"counter account stores bump {:02x}, expected {bump:02x}; {expected}",
			account.data[arguments.bump_offset]
		));
	}
	if stored_count(account, arguments) != 0 {
		fail(&format!(
			"counter is not zeroed after initialize; {expected}"
		));
	}
}

/// Asserts `increment` stored exactly one on top of the initialized count.
fn verify_counter_value(result: &InstructionResult, counter: &Pubkey, arguments: &Arguments) {
	let Some((_, account)) = result
		.resulting_accounts
		.iter()
		.find(|(candidate, _)| candidate == counter)
	else {
		fail("counter account missing after increment");
	};
	let stored = stored_count(account, arguments);
	if stored != 1 {
		fail(&format!("counter is {stored} after increment, expected 1"));
	}
}

/// Reads the little-endian count from wherever the layout puts it.
fn stored_count(account: &Account, arguments: &Arguments) -> u64 {
	let end = arguments.count_offset + 8;
	let bytes: [u8; 8] = account
		.data
		.get(arguments.count_offset..end)
		.unwrap_or_else(|| fail("counter account is too short to hold its count field"))
		.try_into()
		.expect("slice of eight bytes");
	u64::from_le_bytes(bytes)
}

fn to_hex(bytes: &[u8]) -> String {
	bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn require_ok(result: &InstructionResult, name: &str) {
	if result.program_result.is_err() {
		fail(&format!("{name} failed: {:?}", result.program_result));
	}
}

fn parse_usize(input: &str, flag: &str) -> usize {
	input
		.parse()
		.unwrap_or_else(|error| fail(&format!("{flag} needs a number: {error}")))
}

fn decode_hex(input: &str) -> Vec<u8> {
	let digits: Vec<u8> = input
		.bytes()
		.filter(|byte| !byte.is_ascii_whitespace())
		.collect();
	if digits.len() % 2 != 0 {
		fail(&format!("hex string has an odd length: {input:?}"));
	}
	digits
		.chunks(2)
		.map(|pair| {
			let text = std::str::from_utf8(pair).unwrap_or_else(|error| fail(&format!("{error}")));
			u8::from_str_radix(text, 16).unwrap_or_else(|error| fail(&format!("{error}")))
		})
		.collect()
}

fn fail(message: &str) -> ! {
	eprintln!("framework_verifier: {message}");
	std::process::exit(1);
}
