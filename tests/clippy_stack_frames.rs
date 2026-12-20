//! End-to-end Clippy regression test proving Pina's proc macros pass under
//! `pina init`'s strict `stack-size-threshold = 768` and
//! `[lints.clippy] large_stack_frames = "deny"` without crate-level allows,
//! while user-written functions that exceed 768 bytes are still rejected.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

struct TempCrate {
	path: PathBuf,
}

impl TempCrate {
	fn new(prefix: &str) -> Self {
		let timestamp = std::time::SystemTime::now()
			.duration_since(std::time::UNIX_EPOCH)
			.unwrap()
			.as_nanos();
		let path = std::env::temp_dir().join(format!(
			"pina_clippy_stack_frames_{prefix}_{}_{}",
			std::process::id(),
			timestamp
		));
		fs::create_dir_all(path.join("src")).unwrap();
		fs::create_dir_all(path.join("migrations")).unwrap();
		Self { path }
	}
}

impl Drop for TempCrate {
	fn drop(&mut self) {
		let _ = fs::remove_dir_all(&self.path);
	}
}

const MANIFEST_JSON: &str = r#"{
	"abiVersion": "0.22",
	"programId": "AVPHHHgTZ8dfyCLy5umeYfR5ZeS7WMFenscoD5Bm355w",
	"versionType": "u8",
	"auto": ["accounts", "instructions", "events"],
	"contracts": {
		"account:1:01": {
			"rustName": "Vault",
			"versions": [
				{
					"schema": {
						"layout": "fixed",
						"fields": [
							{ "name": "authority", "rustType": "Address" },
							{ "name": "balance", "rustType": "u64" },
							{ "name": "bump", "rustType": "u8" }
						]
					}
				}
			]
		},
		"instruction:1:00": {
			"rustName": "InitInstruction",
			"envelope": false,
			"versions": [
				{
					"schema": {
						"layout": "fixed",
						"fields": []
					},
					"process": {
						"accounts": [
							{ "name": "a1", "writable": true, "signer": true }
						]
					}
				}
			]
		},
		"instruction:1:01": {
			"rustName": "DepositInstruction",
			"envelope": false,
			"versions": [
				{
					"schema": {
						"layout": "fixed",
						"fields": [
							{ "name": "amount", "rustType": "u64" }
						]
					},
					"process": {
						"accounts": [
							{ "name": "authority", "writable": true, "signer": true },
							{ "name": "vault", "writable": true, "pda": "vault" },
							{ "name": "system_program", "defaultValue": "publicKey:11111111111111111111111111111111" }
						]
					}
				}
			]
		},
		"instruction:1:02": {
			"rustName": "WithdrawInstruction",
			"envelope": false,
			"versions": [
				{
					"schema": {
						"layout": "fixed",
						"fields": [
							{ "name": "amount", "rustType": "u64" }
						]
					},
					"process": {
						"accounts": [
							{ "name": "authority", "writable": true, "signer": true },
							{ "name": "vault", "writable": true, "pda": "vault" }
						]
					}
				}
			]
		},
		"instruction:1:03": {
			"rustName": "CloseInstruction",
			"envelope": false,
			"versions": [
				{
					"schema": {
						"layout": "fixed",
						"fields": []
					},
					"process": {
						"accounts": [
							{ "name": "authority", "writable": true, "signer": true },
							{ "name": "vault", "writable": true, "pda": "vault" }
						]
					}
				}
			]
		},
		"event:1:01": {
			"rustName": "DepositEvent",
			"versions": [
				{
					"schema": {
						"layout": "fixed",
						"fields": [
							{ "name": "amount", "rustType": "u64" }
						]
					}
				}
			]
		}
	}
}
"#;

const CLEAN_LIB_RS: &str = r#"#![no_std]
#![allow(clippy::inline_always)]

use pina::*;

declare_id!("AVPHHHgTZ8dfyCLy5umeYfR5ZeS7WMFenscoD5Bm355w");

pub const VAULT_SEED: &[u8] = b"vault";

#[discriminator(entrypoint)]
pub enum VaultInstruction {
	Init = 0,
	Deposit = 1,
	Withdraw = 2,
	Close = 3,
}

#[discriminator]
pub enum VaultAccount {
	Vault = 1,
}

#[discriminator]
pub enum VaultEvent {
	Deposit = 1,
}

#[error]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VaultError {
	ZeroAmount = 0,
}

#[pod]
pub enum VaultTier {
	Standard = 0,
	Pro = 1,
}

#[pod]
pub struct VaultFee {
	pub bps: u16,
	pub tier: VaultTier,
	pub label: [u8; 64],
}

#[account(discriminator = VaultAccount::Vault)]
#[pda(seeds = [VAULT_SEED, authority: Address], bump = bump)]
pub struct Vault {
	pub authority: Address,
	pub balance: u64,
	pub bump: u8,
}

#[instruction(discriminator = VaultInstruction::Init)]
pub struct InitInstruction {}

#[instruction(discriminator = VaultInstruction::Deposit)]
pub struct DepositInstruction {
	#[pina(validate(value > 0, error = VaultError::ZeroAmount))]
	pub amount: u64,
}

#[instruction(discriminator = VaultInstruction::Withdraw)]
pub struct WithdrawInstruction {
	#[pina(validate(value > 0, error = VaultError::ZeroAmount))]
	pub amount: u64,
}

#[instruction(discriminator = VaultInstruction::Close)]
pub struct CloseInstruction {}

#[event(discriminator = VaultEvent::Deposit)]
pub struct DepositEvent {
	pub amount: u64,
}

#[derive(Accounts)]
pub struct InitAccounts<'a> {
	pub a1: WritableSignerAccount<'a>,
	pub a2: WritableAccount<'a>,
	pub a3: WritableAccount<'a>,
	pub a4: WritableAccount<'a>,
	pub a5: WritableAccount<'a>,
	pub a6: WritableAccount<'a>,
	#[pina(validate(program = system::ID))]
	pub a7: ReadonlyAccount<'a>,
	#[pina(validate(owner = ID))]
	pub a8: ReadonlyAccount<'a>,
	#[pina(validate(owner = ID))]
	pub a9: ReadonlyAccount<'a>,
	#[pina(validate(owner = ID))]
	pub a10: ReadonlyAccount<'a>,
	#[pina(validate(owner = ID))]
	pub a11: ReadonlyAccount<'a>,
	#[pina(validate(owner = ID))]
	pub a12: ReadonlyAccount<'a>,
	#[pina(remaining)]
	pub rem: ReadonlyAccounts<'a>,
}

#[derive(Accounts, Debug)]
pub struct DepositAccounts<'a> {
	pub authority: WritableSignerAccount<'a>,
	pub vault: WritableAccount<'a>,
	#[pina(validate(program = system::ID))]
	pub system_program: ReadonlyAccount<'a>,
}

#[derive(Accounts, Debug)]
pub struct WithdrawAccounts<'a> {
	pub authority: WritableSignerAccount<'a>,
	pub vault: WritableAccount<'a>,
}

#[derive(Accounts, Debug)]
pub struct CloseAccounts<'a> {
	pub authority: WritableSignerAccount<'a>,
	pub vault: WritableAccount<'a>,
}

impl<'a> ProcessAccountInfos<'a> for InitAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let _ = InitInstruction::try_from_bytes(data)?;
		Ok(())
	}
}

impl<'a> ProcessAccountInfos<'a> for DepositAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let ix = DepositInstruction::try_from_bytes(data)?;
		DepositEvent::emit(|event| {
			event.amount = ix.amount;
			Ok(())
		})
	}
}

impl<'a> ProcessAccountInfos<'a> for WithdrawAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let _ = WithdrawInstruction::try_from_bytes(data)?;
		Ok(())
	}
}

impl<'a> ProcessAccountInfos<'a> for CloseAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let _ = CloseInstruction::try_from_bytes(data)?;
		Ok(())
	}
}
"#;

const OVERSIZED_USER_FN: &str = r"
pub fn oversized_user_handler() -> u8 {
	let scratch = [1_u8; 900];
	scratch[0]
}
";

#[test]
fn macro_generated_impls_pass_clippy_large_stack_frames_while_user_code_is_still_denied() {
	let workspace_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
	let pina_path = workspace_root
		.join("crates/pina")
		.to_string_lossy()
		.replace('\\', "/");
	let target_dir = workspace_root.join("target/clippy-stack-frames-test");

	let temp = TempCrate::new("pina");
	let cargo_toml = format!(
		r#"[package]
name = "pina_clippy_stack_frames_fixture"
version = "0.1.0"
edition = "2024"

[dependencies]
pina = {{ path = "{pina_path}", default-features = false, features = ["account-resize", "logs", "derive", "validation"] }}

[lints.clippy]
large_stack_frames = "deny"
"#
	);
	fs::write(temp.path.join("Cargo.toml"), cargo_toml).unwrap();
	fs::copy(
		workspace_root.join("Cargo.lock"),
		temp.path.join("Cargo.lock"),
	)
	.unwrap();
	fs::write(
		temp.path.join("clippy.toml"),
		"stack-size-threshold = 768\n",
	)
	.unwrap();
	fs::write(temp.path.join("migrations/manifest.json"), MANIFEST_JSON).unwrap();
	fs::write(temp.path.join("src/lib.rs"), CLEAN_LIB_RS).unwrap();

	let clean = Command::new(env!("CARGO"))
		.args([
			"clippy",
			"--offline",
			"--all-targets",
			"--",
			"-D",
			"warnings",
		])
		.current_dir(&temp.path)
		.env("CARGO_TARGET_DIR", &target_dir)
		.env_remove("RUSTFLAGS")
		.env_remove("CARGO_ENCODED_RUSTFLAGS")
		.env_remove("LLVM_PROFILE_FILE")
		.output()
		.unwrap();
	assert!(
		clean.status.success(),
		"expected macro-generated impls to pass clippy under stack-size-threshold = 768 without \
		 crate-level allow or custom check-cfg\nstdout:\n{}\nstderr:\n{}",
		String::from_utf8_lossy(&clean.stdout),
		String::from_utf8_lossy(&clean.stderr),
	);

	let dirty_lib = format!("{CLEAN_LIB_RS}{OVERSIZED_USER_FN}");
	fs::write(temp.path.join("src/lib.rs"), dirty_lib).unwrap();

	let dirty = Command::new(env!("CARGO"))
		.args([
			"clippy",
			"--offline",
			"--all-targets",
			"--",
			"-D",
			"warnings",
		])
		.current_dir(&temp.path)
		.env("CARGO_TARGET_DIR", &target_dir)
		.env_remove("RUSTFLAGS")
		.env_remove("CARGO_ENCODED_RUSTFLAGS")
		.env_remove("LLVM_PROFILE_FILE")
		.output()
		.unwrap();
	assert!(
		!dirty.status.success(),
		"expected oversized user function to still be rejected by clippy::large_stack_frames"
	);
	let stderr = String::from_utf8_lossy(&dirty.stderr);
	assert!(
		stderr.contains("oversized_user_handler") && stderr.contains("large_stack_frames"),
		"expected clippy::large_stack_frames error on oversized_user_handler, got:\n{stderr}"
	);
}
