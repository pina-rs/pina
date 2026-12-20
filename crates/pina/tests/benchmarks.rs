//! Performance benchmarks for core pina operations.
//!
//! These tests measure the native execution time of key pina operations that
//! contribute to on-chain compute unit consumption. While they do not directly
//! measure Solana CU (which requires a BPF VM), they provide reproducible
//! performance baselines for the most performance-sensitive code paths.
//!
//! ## Running
//!
//! ```sh
//! cargo test -p pina --test benchmarks -- --nocapture
//! ```

use std::hint::black_box;
use std::time::Instant;

use pina::AccountView;
use pina::Address;
use pina::HasDiscriminator;
use pina::IntoDiscriminator;
use pina::PodU64;
use pina::create_program_address;
use pina::try_find_program_address;
use pinocchio::account::NOT_BORROWED;
use pinocchio::account::RuntimeAccount;

// ---------------------------------------------------------------------------
// Test helpers
// ---------------------------------------------------------------------------

const SYSTEM_ID: Address = pina::address!("11111111111111111111111111111111");
const ITERATIONS: u32 = 1_000;

/// Run a closure `ITERATIONS` times and return the total and average duration.
fn bench<F: FnMut()>(label: &str, mut f: F) {
	// Warm up
	for _ in 0..10 {
		f();
	}

	let start = Instant::now();
	for _ in 0..ITERATIONS {
		f();
	}
	let elapsed = start.elapsed();
	let avg_ns = elapsed.as_nanos() / u128::from(ITERATIONS);

	eprintln!("[BENCH] {label}: total={elapsed:?}, avg={avg_ns}ns ({ITERATIONS} iterations)");
}

// ---------------------------------------------------------------------------
// Discriminator enum for benchmarks
// ---------------------------------------------------------------------------

#[pina::discriminator(crate = ::pina)]
#[derive(Debug, PartialEq)]
pub enum BenchInstruction {
	Initialize = 0,
	Update = 1,
	Close = 2,
}

#[pina::discriminator(crate = ::pina, primitive = u16)]
#[derive(Debug, PartialEq)]
pub enum BenchInstruction16 {
	Initialize = 0,
	Update = 1,
	Close = 2,
}

#[pina::discriminator(crate = ::pina, primitive = u32)]
#[derive(Debug, PartialEq)]
pub enum BenchInstruction32 {
	Initialize = 0,
	Update = 1,
	Close = 2,
}

#[pina::discriminator(crate = ::pina)]
#[derive(Debug, PartialEq)]
pub enum BenchAccountType {
	TestState = 1,
}

#[pina::account(crate = ::pina, discriminator = BenchAccountType)]
#[pina::pda(crate = ::pina, seeds = [b"bench-state", authority: Address], bump = bump)]
pub struct TestState {
	pub bump: u8,
	pub count: u64,
	pub authority: Address,
}

/// Compact instruction fixture for decode benchmarking.
#[cfg(feature = "compact")]
#[pina::instruction(crate = ::pina, discriminator = BenchInstruction::Update, compact)]
pub struct BenchCompactIx {
	/// Monotonic sequence number.
	pub nonce: u64,
	/// Variable-length signature or payload tail.
	pub payload: pina::Vec<u8, 1280>,
}

// ---------------------------------------------------------------------------
// Discriminator matching benchmarks
// ---------------------------------------------------------------------------

#[test]
fn benchmark_discriminator_u8_from_bytes() {
	bench("discriminator u8 from_bytes", || {
		let data = black_box([2u8, 0, 0, 0]);
		let _ = black_box(u8::discriminator_from_bytes(&data));
	});
}

#[test]
fn benchmark_discriminator_u8_matches() {
	let data = [2u8, 0, 0, 0];
	bench("discriminator u8 matches", || {
		let _ = black_box(2u8.matches_discriminator(black_box(&data)));
	});
}

#[test]
fn benchmark_discriminator_enum_from_bytes() {
	bench("discriminator enum (u8) from_bytes", || {
		let data = black_box([1u8]);
		let _ = black_box(BenchInstruction::discriminator_from_bytes(&data));
	});
}

#[test]
fn benchmark_discriminator_u16_from_bytes() {
	bench("discriminator u16 from_bytes", || {
		let data = black_box([1u8, 0]);
		let _ = black_box(BenchInstruction16::discriminator_from_bytes(&data));
	});
}

#[test]
fn benchmark_discriminator_u32_from_bytes() {
	bench("discriminator u32 from_bytes", || {
		let data = black_box([1u8, 0, 0, 0]);
		let _ = black_box(BenchInstruction32::discriminator_from_bytes(&data));
	});
}

#[test]
fn benchmark_discriminator_write() {
	let mut bytes = [0u8; 4];
	bench("discriminator u32 write", || {
		let val: u32 = black_box(0xDEAD_BEEF);
		val.write_discriminator(black_box(&mut bytes));
	});
}

/// The checked write adds one length comparison, which is the entire cost of
/// switching a manual implementation from the unchecked form.
#[test]
fn benchmark_try_discriminator_write() {
	let mut bytes = [0u8; 4];
	bench("discriminator u32 try_write", || {
		let val: u32 = black_box(0xDEAD_BEEF);
		let _ = black_box(val.try_write_discriminator(black_box(&mut bytes)));
	});
}

#[test]
fn benchmark_has_discriminator_matches() {
	bench("HasDiscriminator matches (TestState)", || {
		let data = black_box([BenchAccountType::TestState as u8]);
		let _ = black_box(TestState::matches_discriminator(&data));
	});
}

// ---------------------------------------------------------------------------
// PDA derivation benchmarks
// ---------------------------------------------------------------------------

#[test]
fn benchmark_pda_try_find_simple() {
	bench("PDA try_find_program_address (1 seed)", || {
		let _ = black_box(try_find_program_address(
			black_box(&[b"test-seed"]),
			black_box(&SYSTEM_ID),
		));
	});
}

#[test]
fn benchmark_pda_try_find_two_seeds() {
	let authority = [42u8; 32];
	bench("PDA try_find_program_address (2 seeds)", || {
		let _ = black_box(try_find_program_address(
			black_box(&[b"counter", &authority]),
			black_box(&SYSTEM_ID),
		));
	});
}

#[test]
fn benchmark_pda_try_find_three_seeds() {
	let authority = [42u8; 32];
	let seed = 12345u64.to_le_bytes();
	bench("PDA try_find_program_address (3 seeds)", || {
		let _ = black_box(try_find_program_address(
			black_box(&[b"escrow", &authority, &seed]),
			black_box(&SYSTEM_ID),
		));
	});
}

#[test]
fn benchmark_pda_create_program_address() {
	let (_, bump) = try_find_program_address(&[b"bench-pda"], &SYSTEM_ID)
		.unwrap_or_else(|| panic!("expected PDA"));
	let bump_seed = [bump];

	bench("PDA create_program_address (with bump)", || {
		let _ = black_box(create_program_address(
			black_box(&[b"bench-pda", &bump_seed]),
			black_box(&SYSTEM_ID),
		));
	});
}

#[test]
fn benchmark_pda_create_program_address_two_seeds() {
	let authority = [42u8; 32];
	let (_, bump) = try_find_program_address(&[b"counter", &authority], &SYSTEM_ID)
		.unwrap_or_else(|| panic!("expected PDA"));
	let bump_seed = [bump];

	bench("PDA create_program_address (2 seeds + bump)", || {
		let _ = black_box(create_program_address(
			black_box(&[b"counter", &authority, &bump_seed]),
			black_box(&SYSTEM_ID),
		));
	});
}

#[test]
fn benchmark_pda_creation_validation_paths() {
	let authority = [42u8; 32];
	let seeds: &[&[u8]] = &[b"profile", &authority];
	let (expected_address, bump) =
		try_find_program_address(seeds, &SYSTEM_ID).unwrap_or_else(|| panic!("expected PDA"));
	let bump_seed = [bump];
	let seeds_with_bump: &[&[u8]] = &[b"profile", &authority, &bump_seed];

	bench("PDA creation validation (legacy assertion chain)", || {
		let canonical = black_box(try_find_program_address(
			black_box(seeds),
			black_box(&SYSTEM_ID),
		));
		let asserted = black_box(create_program_address(
			black_box(seeds_with_bump),
			black_box(&SYSTEM_ID),
		));
		let builder = black_box(create_program_address(
			black_box(seeds_with_bump),
			black_box(&SYSTEM_ID),
		));

		let _ = black_box((canonical, asserted, builder));
	});

	bench("PDA creation validation (checked builder)", || {
		let canonical = black_box(try_find_program_address(
			black_box(seeds),
			black_box(&SYSTEM_ID),
		));
		let valid = canonical.is_some_and(|(address, derived_bump)| {
			address == expected_address && derived_bump == bump
		});

		black_box(valid);
	});

	// What `CreateProgramAccountWithUncheckedBump` pays instead: one
	// derivation plus an address comparison, no canonical search.
	bench("PDA creation validation (unchecked bump)", || {
		let derived = black_box(create_program_address(
			black_box(seeds_with_bump),
			black_box(&SYSTEM_ID),
		));
		let valid = derived.is_ok_and(|address| address == expected_address);
		black_box(valid);
	});
}

// ---------------------------------------------------------------------------
// Stored-bump validation benchmarks
// ---------------------------------------------------------------------------

#[test]
#[allow(unsafe_code)]
fn benchmark_pda_assert_stored_bump() {
	#[repr(C)]
	struct StoredAccount {
		header: RuntimeAccount,
		data: [u8; TestState::SIZE],
	}

	let authority = Address::new_from_array([42; 32]);
	let (address, bump) = TestState::find_pda(&authority, &SYSTEM_ID);
	let mut stored = StoredAccount {
		header: RuntimeAccount {
			borrow_state: NOT_BORROWED,
			is_signer: 0,
			is_writable: 1,
			executable: 0,
			padding: [0; 4],
			address,
			owner: SYSTEM_ID,
			lamports: 1,
			data_len: TestState::SIZE as u64,
		},
		data: [0; TestState::SIZE],
	};
	TestState::initialize(&mut stored.data, |state| {
		state.bump = bump;
		state.authority = authority;
		Ok(())
	})
	.unwrap_or_else(|error| panic!("valid benchmark account: {error:?}"));
	// SAFETY: the C layout places the complete data buffer immediately after
	// its initialized header, and `stored` stays in place while the view is used.
	let account = unsafe { AccountView::new_unchecked(core::ptr::addr_of_mut!(stored.header)) };

	bench("PDA assert_stored_bump (typed account)", || {
		black_box(TestState::assert_stored_bump(
			black_box(&account),
			black_box(bump),
			black_box(&authority),
			black_box(&SYSTEM_ID),
		))
		.unwrap_or_else(|error| panic!("stored bump and address must validate: {error:?}"));
	});
}

// ---------------------------------------------------------------------------
// Compact PDA loader benchmarks
// ---------------------------------------------------------------------------

/// What the generated `with_stored_bump_pda` and `with_checked_pda` pay for
/// address validation, isolated from compact parsing.
#[test]
fn benchmark_compact_pda_loader_address_checks() {
	let authority = [42u8; 32];
	let seeds: &[&[u8]] = &[b"compact-state", &authority];
	let (expected_address, bump) =
		try_find_program_address(seeds, &SYSTEM_ID).unwrap_or_else(|| panic!("expected PDA"));
	let bump_seed = [bump];
	let seeds_with_bump: &[&[u8]] = &[b"compact-state", &authority, &bump_seed];

	// `with_stored_bump_pda`: one derivation from the stored bump plus an
	// address compare.
	bench("compact PDA loader (stored bump)", || {
		let derived = black_box(create_program_address(
			black_box(seeds_with_bump),
			black_box(&SYSTEM_ID),
		));
		let valid = derived.is_ok_and(|address| address == expected_address);
		black_box(valid);
	});

	// `with_checked_pda`: the canonical search plus the same compare.
	bench("compact PDA loader (canonical search)", || {
		let canonical = black_box(try_find_program_address(
			black_box(seeds),
			black_box(&SYSTEM_ID),
		));
		let valid = canonical.is_some_and(|(address, derived_bump)| {
			address == expected_address && derived_bump == bump
		});
		black_box(valid);
	});
}

// ---------------------------------------------------------------------------
// Instruction parsing benchmarks
// ---------------------------------------------------------------------------

#[test]
fn benchmark_parse_instruction() {
	bench("parse_instruction (valid discriminator)", || {
		let data = black_box(&[1u8]);
		let _ = black_box(pina::parse_instruction::<BenchInstruction>(
			black_box(&SYSTEM_ID),
			black_box(&SYSTEM_ID),
			data,
		));
	});
}

#[test]
fn benchmark_parse_instruction_invalid() {
	bench("parse_instruction (invalid discriminator)", || {
		let data = black_box(&[99u8]);
		let _ = black_box(pina::parse_instruction::<BenchInstruction>(
			black_box(&SYSTEM_ID),
			black_box(&SYSTEM_ID),
			data,
		));
	});
}

#[test]
fn benchmark_parse_instruction_wrong_program_id() {
	let wrong_id = pina::address!("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
	bench("parse_instruction (wrong program ID)", || {
		let data = black_box(&[0u8]);
		let _ = black_box(pina::parse_instruction::<BenchInstruction>(
			black_box(&SYSTEM_ID),
			black_box(&wrong_id),
			data,
		));
	});
}

// ---------------------------------------------------------------------------
// Account deserialization benchmarks
// ---------------------------------------------------------------------------

#[test]
fn benchmark_account_try_from_bytes() {
	let mut bytes = vec![0u8; TestState::SIZE];
	TestState::initialize(&mut bytes, |state| {
		state.bump = 42;
		state.count.set(999);
		state.authority = [7u8; 32].into();
		Ok(())
	})
	.unwrap_or_else(|error| panic!("valid account storage: {error:?}"));

	bench("PinaAccount try_from_bytes (TestState)", || {
		let _ = black_box(TestState::try_from_bytes(black_box(&bytes)));
	});
}

#[test]
fn benchmark_account_try_from_bytes_wrong_discriminator() {
	let mut data = vec![0u8; TestState::SIZE];
	data[0] = 99; // wrong discriminator
	bench("PinaAccount try_from_bytes (wrong discriminator)", || {
		let _ = black_box(TestState::try_from_bytes(black_box(&data)));
	});
}

// ---------------------------------------------------------------------------
// Pod type conversion benchmarks
// ---------------------------------------------------------------------------

#[test]
fn benchmark_pod_u64_from_native() {
	bench("PodU64::from", || {
		let _ = black_box(PodU64::from(black_box(42u64)));
	});
}

#[test]
fn benchmark_pod_u64_into_u64() {
	let pod = PodU64::from(42);
	bench("PodU64 -> u64 conversion", || {
		let _: u64 = black_box(black_box(pod).into());
	});
}

// ---------------------------------------------------------------------------
// Seed combination benchmarks
// ---------------------------------------------------------------------------

#[test]
fn benchmark_combine_seeds_with_bump() {
	let seed_a: &[u8] = b"escrow";
	let seed_b: &[u8] = &[1u8; 32];
	let bump = [42u8; 1];

	bench("combine_seeds_with_bump (2 seeds)", || {
		let _ = black_box(pina::combine_seeds_with_bump(
			black_box(&[seed_a, seed_b]),
			black_box(&bump),
		));
	});
}

#[test]
fn benchmark_combine_seeds_with_bump_many_seeds() {
	let seeds: Vec<&[u8]> = (0..10).map(|_| &[1u8][..]).collect();
	let bump = [7u8; 1];

	bench("combine_seeds_with_bump (10 seeds)", || {
		let _ = black_box(pina::combine_seeds_with_bump(
			black_box(&seeds),
			black_box(&bump),
		));
	});
}

// ---------------------------------------------------------------------------
// Symmetric aliasing, const PDA, zeroed init, and const rent benchmarks
// ---------------------------------------------------------------------------

#[allow(dead_code)]
#[derive(pina::Accounts)]
struct BenchTwoMutAccounts<'a> {
	payer: &'a AccountView,
	source: &'a mut AccountView,
	dest: &'a mut AccountView,
}

#[allow(dead_code)]
#[derive(pina::Accounts)]
struct BenchUniqueAccounts<'a> {
	authority: &'a AccountView,
	#[pina(unique)]
	vault: &'a mut AccountView,
	fee: &'a mut AccountView,
}

#[allow(dead_code)]
struct BenchFourUniqueAccounts<'a> {
	authority: &'a AccountView,
	vault: &'a mut AccountView,
	fee: &'a mut AccountView,
	recipient: &'a mut AccountView,
}

impl<'a> pina::ParseAccounts<'a> for BenchFourUniqueAccounts<'a> {
	const ACCOUNT_BOUND: usize = 4;
	const ACCOUNT_LIMIT: usize = 4;
	const ACCOUNT_MINIMUM: usize = 4;
	const ALIAS_LAYOUT: pina::__AliasLayout = pina::__AliasLayout {
		static_layout: true,
		mut_mask: [0b1110, 0, 0, 0],
		signer_mask: [0; 4],
		optional_mask: [0; 4],
		unique_mask: [0b0010, 0, 0, 0],
		remaining_mut_start: usize::MAX,
		remaining_mut_distinct: false,
	};

	fn parse_accounts(cursor: &mut pina::AccountsCursor<'a>) -> Result<Self, pina::ProgramError> {
		Ok(Self {
			authority: cursor.next()?,
			vault: cursor.next_mut()?,
			fee: cursor.next_mut()?,
			recipient: cursor.next_mut()?,
		})
	}
}

impl<'a> TryFrom<(&Address, &'a mut [AccountView])> for BenchFourUniqueAccounts<'a> {
	type Error = pina::ProgramError;

	fn try_from(
		(program_id, accounts): (&Address, &'a mut [AccountView]),
	) -> Result<Self, Self::Error> {
		pina::__parse_derived_accounts::<Self, true>(program_id, accounts)
	}
}

#[allow(dead_code)]
#[derive(pina::Accounts)]
struct BenchOptionalMutAccounts<'a> {
	authority: &'a AccountView,
	vault: &'a mut AccountView,
	opt_a: Option<&'a mut AccountView>,
	opt_b: Option<&'a mut AccountView>,
}

fn make_bench_account(key_byte: u8, writable: bool) -> RuntimeAccount {
	RuntimeAccount {
		borrow_state: NOT_BORROWED,
		is_signer: 0,
		is_writable: u8::from(writable),
		executable: 0,
		padding: [0; 4],
		address: Address::new_from_array([key_byte; 32]),
		owner: SYSTEM_ID,
		lamports: 1_000_000,
		data_len: 0,
	}
}

#[test]
#[allow(unsafe_code)]
fn benchmark_accounts_parse_two_mut_symmetric_aliasing() {
	let mut a = make_bench_account(1, false);
	let mut b = make_bench_account(2, true);
	let mut c = make_bench_account(3, true);
	// SAFETY: Each local RuntimeAccount stays pinned on the stack and outlives `views`.
	let mut views = [
		unsafe { AccountView::new_unchecked(core::ptr::from_mut(&mut a)) },
		unsafe { AccountView::new_unchecked(core::ptr::from_mut(&mut b)) },
		unsafe { AccountView::new_unchecked(core::ptr::from_mut(&mut c)) },
	];

	bench(
		"Accounts::try_from (1 ro + 2 mut, inline fast path)",
		|| {
			let parsed = BenchTwoMutAccounts::try_from((&SYSTEM_ID, black_box(&mut views[..])));
			let _ = black_box(parsed.is_ok());
		},
	);
}

#[test]
#[allow(unsafe_code)]
fn benchmark_accounts_parse_unique_aliasing() {
	let mut a = make_bench_account(1, false);
	let mut b = make_bench_account(2, true);
	let mut c = make_bench_account(3, true);
	// SAFETY: Each local RuntimeAccount stays pinned on the stack and outlives `views`.
	let mut views = [
		unsafe { AccountView::new_unchecked(core::ptr::from_mut(&mut a)) },
		unsafe { AccountView::new_unchecked(core::ptr::from_mut(&mut b)) },
		unsafe { AccountView::new_unchecked(core::ptr::from_mut(&mut c)) },
	];

	bench("Accounts::try_from (1 ro + 1 unique mut + 1 mut)", || {
		let parsed = BenchUniqueAccounts::try_from((&SYSTEM_ID, black_box(&mut views[..])));
		let _ = black_box(parsed.is_ok());
	});
}

#[test]
#[allow(unsafe_code)]
fn benchmark_accounts_parse_four_unique_aliasing() {
	let mut a = make_bench_account(1, false);
	let mut b = make_bench_account(2, true);
	let mut c = make_bench_account(3, true);
	let mut d = make_bench_account(4, true);
	// SAFETY: Each local RuntimeAccount stays pinned on the stack and outlives `views`.
	let mut views = [
		unsafe { AccountView::new_unchecked(core::ptr::from_mut(&mut a)) },
		unsafe { AccountView::new_unchecked(core::ptr::from_mut(&mut b)) },
		unsafe { AccountView::new_unchecked(core::ptr::from_mut(&mut c)) },
		unsafe { AccountView::new_unchecked(core::ptr::from_mut(&mut d)) },
	];

	bench("Accounts::try_from (1 ro + 1 unique mut + 2 mut)", || {
		let parsed = BenchFourUniqueAccounts::try_from((&SYSTEM_ID, black_box(&mut views[..])));
		let _ = black_box(parsed.is_ok());
	});
}

#[test]
#[allow(unsafe_code)]
fn benchmark_accounts_parse_optional_mut_aliasing() {
	let mut a = make_bench_account(1, false);
	let mut b = make_bench_account(2, true);
	let mut c = make_bench_account(3, true);
	let mut d = RuntimeAccount {
		address: SYSTEM_ID,
		..make_bench_account(0, false)
	};
	// SAFETY: Each local RuntimeAccount stays pinned on the stack and outlives `views`.
	let mut views = [
		unsafe { AccountView::new_unchecked(core::ptr::from_mut(&mut a)) },
		unsafe { AccountView::new_unchecked(core::ptr::from_mut(&mut b)) },
		unsafe { AccountView::new_unchecked(core::ptr::from_mut(&mut c)) },
		unsafe { AccountView::new_unchecked(core::ptr::from_mut(&mut d)) },
	];

	let parsed = BenchOptionalMutAccounts::try_from((&SYSTEM_ID, &mut views[..]))
		.expect("optional-mutable benchmark fixture must parse");
	assert!(parsed.opt_a.is_some());
	assert!(parsed.opt_b.is_none());

	bench(
		"Accounts::try_from (1 ro + 1 mut + 2 opt mut, validate_opt_mut_aliasing_64)",
		|| {
			let parsed =
				BenchOptionalMutAccounts::try_from((&SYSTEM_ID, black_box(&mut views[..])));
			let _ = black_box(parsed.is_ok());
		},
	);
}

#[test]
fn benchmark_const_pda_vs_runtime_pda() {
	const STATIC_PDA: (Address, u8) = pina::find_program_address_const(&[b"config"], &SYSTEM_ID);

	bench("PDA compile-time const lookup", || {
		let _ = black_box(STATIC_PDA);
	});
	bench("PDA runtime try_find_program_address (same seed)", || {
		let _ = black_box(try_find_program_address(
			black_box(&[b"config"]),
			black_box(&SYSTEM_ID),
		));
	});
}

#[test]
fn benchmark_fixed_account_initialize_vs_initialize_zeroed() {
	use pina::PinaAccount;

	let mut buf_full = [0_u8; TestState::SIZE];

	bench("TestState::initialize (full zero-fill + init)", || {
		let res = TestState::initialize(black_box(&mut buf_full), |state| {
			state.bump = 255;
			state.count.set(7);
			state.authority = SYSTEM_ID;
			Ok(())
		});
		assert!(black_box(res.is_ok()));
	});

	bench(
		"TestState::__initialize_zeroed (fresh zeroed stack buf + init)",
		|| {
			let mut fresh_zeroed = [0_u8; TestState::SIZE];
			let res = <TestState as PinaAccount>::__initialize_zeroed(
				black_box(&mut fresh_zeroed),
				|state| {
					state.bump = 255;
					state.count.set(7);
					state.authority = SYSTEM_ID;
					Ok(())
				},
			);
			assert!(black_box(res.is_ok()));
		},
	);
}

#[cfg(feature = "const-rent")]
#[test]
fn benchmark_minimum_balance_const() {
	bench("minimum_balance_const (128 bytes)", || {
		let _ = black_box(pina::minimum_balance_const(black_box(128)));
	});
}

#[cfg(feature = "sha512")]
#[test]
fn benchmark_sha512_hash() {
	let payload = [0xab_u8; 128];
	bench("sha512::hash (128 bytes)", || {
		let _ = black_box(pina::sha512::hash(black_box(&payload)));
	});
}

#[cfg(feature = "ed25519")]
#[test]
fn benchmark_ed25519_verify_slices() {
	use ed25519_dalek::Signer as _;
	use ed25519_dalek::SigningKey;

	let signing_key = SigningKey::from_bytes(&[0x5a; 32]);
	let pubkey = Address::new_from_array(signing_key.verifying_key().to_bytes());
	let domain = b"pina:multisig:approve:v1";
	let payload = [0x33_u8; 64];
	let mut full = Vec::with_capacity(domain.len() + payload.len());
	full.extend_from_slice(domain);
	full.extend_from_slice(&payload);
	let signature = signing_key.sign(&full).to_bytes();

	#[cfg(debug_assertions)]
	const VERIFY_ITERATIONS: u32 = 16;
	#[cfg(not(debug_assertions))]
	const VERIFY_ITERATIONS: u32 = ITERATIONS;

	// Warm up
	for _ in 0..2 {
		let result = pina::ed25519::verify_slices(
			black_box(&pubkey),
			black_box(&[domain.as_slice(), payload.as_slice()]),
			black_box(&signature),
		);
		assert!(black_box(result.is_ok()));
	}

	let start = Instant::now();
	for _ in 0..VERIFY_ITERATIONS {
		let result = pina::ed25519::verify_slices(
			black_box(&pubkey),
			black_box(&[domain.as_slice(), payload.as_slice()]),
			black_box(&signature),
		);
		assert!(black_box(result.is_ok()));
	}
	let elapsed = start.elapsed();
	let avg_ns = elapsed.as_nanos() / u128::from(VERIFY_ITERATIONS);
	eprintln!(
		"[BENCH] ed25519::verify_slices (2 slices, 88 bytes): total={elapsed:?}, avg={avg_ns}ns ({VERIFY_ITERATIONS} iterations)"
	);
}

#[cfg(feature = "compact")]
#[test]
fn benchmark_compact_instruction_decode() {
	let sig = [0x5Au8; 666];
	let patch = BenchCompactIxPatch::new().nonce(42).replace_payload(&sig);
	let mut wire = [0u8; BenchCompactIx::MAX_SIZE];
	let written = BenchCompactIx::initialize(&mut wire, &patch)
		.unwrap_or_else(|error| panic!("initialize compact bench ix: {error:?}"));

	bench("compact instruction try_from_bytes (666 B tail)", || {
		let view = BenchCompactIx::try_from_bytes(black_box(&wire[..written]))
			.unwrap_or_else(|error| panic!("decode compact bench ix: {error:?}"));
		let _ = black_box(view.payload().len());
	});

	bench(
		"compact instruction initialize (666 B tail, no validation)",
		|| {
			let len = BenchCompactIx::initialize(black_box(&mut wire), black_box(&patch))
				.expect("initialize compact bench ix");
			let _ = black_box(len);
		},
	);
}

#[test]
fn benchmark_migration_current_instruction_dispatch() {
	use pina::MigratableInstruction as _;

	struct BenchVersionedIx;

	impl HasDiscriminator for BenchVersionedIx {
		type Type = u8;

		const VALUE: Self::Type = 7;
	}

	impl pina::HasMigrationVersion for BenchVersionedIx {
		type Version = u8;

		const CURRENT_VERSION: Self::Version = 1;
	}

	impl pina::MigratableInstruction for BenchVersionedIx {
		const CURRENT_SIZE: usize = 10;
		const MAX_INLINE_STEPS: u16 = 1;
		const WORKING_SIZE: usize = 64;

		fn migrate_stale_instruction(data: &[u8], workspace: &mut [u8]) -> pina::ProgramResult {
			workspace[..data.len()].copy_from_slice(data);
			Ok(())
		}

		fn validate_current_instruction(data: &[u8]) -> pina::ProgramResult {
			if data.len() == Self::CURRENT_SIZE {
				Ok(())
			} else {
				Err(pina::ProgramError::InvalidInstructionData)
			}
		}
	}

	let stale = [7_u8, 0, 1, 2, 3, 4, 5, 6, 7, 8];
	let migrated_len = pina::__with_current_instruction_data::<BenchVersionedIx, _, 64>(
		&stale,
		|bytes, version| {
			assert_eq!(version, 0);
			Ok(bytes.len())
		},
	)
	.expect("stale instruction migrates");
	assert_eq!(migrated_len, BenchVersionedIx::CURRENT_SIZE);
	assert_eq!(
		BenchVersionedIx::validate_current_instruction(&[7_u8, 1]),
		Err(pina::ProgramError::InvalidInstructionData)
	);

	let current = [7_u8, 1, 1, 2, 3, 4, 5, 6, 7, 8];
	bench(
		"migration __with_current_instruction_data (current fast path)",
		|| {
			let len = pina::__with_current_instruction_data::<BenchVersionedIx, _, 64>(
				black_box(&current),
				|bytes, version| Ok(bytes.len() + usize::from(version)),
			)
			.expect("current instruction fast path");
			let _ = black_box(len);
		},
	);
}

#[cfg(feature = "quantum")]
#[test]
fn benchmark_quantum_primitives() {
	let key = [0xABu8; 897];
	bench("quantum::hash_identity (897 B Falcon-512 pk)", || {
		let _ = black_box(pina::quantum::hash_identity(
			pina::quantum::SignatureScheme::Falcon512,
			black_box(&key),
		));
	});

	let mut state = [0u64; pina::quantum::KECCAK_P1600_LANES];
	bench("quantum::keccak_f1600 (24 rounds)", || {
		pina::quantum::keccak_f1600(black_box(&mut state));
	});
}

// ---------------------------------------------------------------------------
// SIMD-0449 direct account pointer entrypoint benchmarks
// ---------------------------------------------------------------------------

#[test]
#[allow(unsafe_code)]
fn benchmark_simd0449_entrypoint_dispatch() {
	use core::mem::size_of;

	use pinocchio::SUCCESS;
	use pinocchio::account::MAX_PERMITTED_DATA_INCREASE;
	use pinocchio::entrypoint::NON_DUP_MARKER;

	fn legacy_dispatch(input: pina::EntrypointInput, _program_id: &Address, _data: &[u8]) -> u64 {
		let mut storage = [const { core::mem::MaybeUninit::<AccountView>::uninit() }; 4];
		let parsed = input.parse_exact_route_with_mut::<4, false, 0b1110>(&mut storage);
		let ok = black_box(parsed.is_ok());
		u64::from(!ok)
	}

	fn direct_dispatch(
		input: pina::DirectEntrypointInput<'_>,
		_program_id: &Address,
		_data: &[u8],
	) -> u64 {
		let mut single = core::mem::MaybeUninit::<AccountView>::uninit();
		let parsed = input.parse_exact_route_with_mut::<4, false, 0b1110>(&mut single);
		let ok = black_box(parsed.is_ok());
		u64::from(!ok)
	}

	fn noop_process(
		_program_id: &Address,
		accounts: &mut [AccountView],
		data: &[u8],
	) -> pina::ProgramResult {
		black_box((accounts.len(), data.len()));
		Ok(())
	}

	let writables = [false, true, true, true];
	let ix_data = [0_u8; 1];
	let mut bytes = (writables.len() as u64).to_le_bytes().to_vec();
	let mut record_offsets = Vec::with_capacity(writables.len());

	for (index, &writable) in writables.iter().enumerate() {
		record_offsets.push(bytes.len());
		let mut header = [0_u8; size_of::<RuntimeAccount>()];
		header[0] = NON_DUP_MARKER;
		header[2] = u8::from(writable);
		header[8] = u8::try_from(index + 1).expect("index fits u8");
		header[40..72].copy_from_slice(SYSTEM_ID.as_ref());
		bytes.extend_from_slice(&header);
		bytes.resize(
			bytes.len() + MAX_PERMITTED_DATA_INCREASE.next_multiple_of(8) + size_of::<u64>(),
			0,
		);
	}

	bytes.extend_from_slice(&(ix_data.len() as u64).to_le_bytes());
	let ix_offset = bytes.len();
	bytes.extend_from_slice(&ix_data);
	bytes.extend_from_slice(SYSTEM_ID.as_ref());
	bytes.resize(bytes.len().next_multiple_of(size_of::<u64>()), 0);
	let ptr_table_offset = bytes.len();
	bytes.resize(
		ptr_table_offset + writables.len() * size_of::<*mut RuntimeAccount>(),
		0,
	);

	let mut words: Vec<u64> = bytes
		.chunks_exact(size_of::<u64>())
		.map(|chunk| {
			let mut word = [0_u8; 8];
			word.copy_from_slice(chunk);
			u64::from_ne_bytes(word)
		})
		.collect();

	let base = words.as_mut_ptr().cast::<u8>();
	// SAFETY: every record offset and `ptr_table_offset` is 8-byte aligned and
	// lies within `words` for the duration of the benchmark.
	let ix_ptr = unsafe {
		let ptr_table = base.add(ptr_table_offset).cast::<*mut RuntimeAccount>();
		for (i, &offset) in record_offsets.iter().enumerate() {
			ptr_table
				.add(i)
				.write(base.add(offset).cast::<RuntimeAccount>());
		}
		base.add(ix_offset)
	};

	bench(
		"entrypoint dispatch (legacy record walk, 1 ro + 3 mut)",
		|| {
			// SAFETY: `base` and `ix_ptr` point into the SIMD-0321/SIMD-0449 buffer.
			let status = unsafe {
				pina::__dispatch_entrypoint(black_box(base), black_box(ix_ptr), legacy_dispatch)
			};
			assert_eq!(black_box(status), SUCCESS);
		},
	);

	bench(
		"entrypoint dispatch (SIMD-0449 direct pointers, 1 ro + 3 mut)",
		|| {
			// SAFETY: `base` and `ix_ptr` point into the SIMD-0321/SIMD-0449 buffer.
			let status = unsafe {
				pina::__dispatch_entrypoint_direct(
					black_box(base),
					black_box(ix_ptr),
					direct_dispatch,
				)
			};
			assert_eq!(black_box(status), SUCCESS);
		},
	);

	bench(
		"entrypoint process (legacy record walk, 4 accounts)",
		|| {
			// SAFETY: `base` points into a valid loader buffer.
			let status =
				unsafe { pina::__process_entrypoint::<255>(black_box(base), noop_process) };
			assert_eq!(black_box(status), SUCCESS);
		},
	);

	bench(
		"entrypoint process (SIMD-0449 direct pointers, 4 accounts)",
		|| {
			// SAFETY: `base` and `ix_ptr` point into the SIMD-0321/SIMD-0449 buffer.
			let status = unsafe {
				pina::__process_entrypoint_direct(black_box(base), black_box(ix_ptr), noop_process)
			};
			assert_eq!(black_box(status), SUCCESS);
		},
	);
}

#[cfg(feature = "ed25519")]
#[test]
fn benchmark_ed25519_verify_batch_16() {
	use ed25519_dalek::Signer as _;
	use ed25519_dalek::SigningKey;

	const BATCH_ITERATIONS: u32 = 100;
	let message = b"pina:multisig:approve:v1:benchmark";
	let mut pks = Vec::with_capacity(16);
	let mut sigs = Vec::with_capacity(16);
	for i in 0..16_u8 {
		let mut seed = [0_u8; 32];
		seed[0] = i.wrapping_add(1);
		seed[31] = 0x5a ^ i;
		let sk = SigningKey::from_bytes(&seed);
		pks.push(Address::new_from_array(sk.verifying_key().to_bytes()));
		sigs.push(sk.sign(message).to_bytes());
	}
	let pk_refs: Vec<&Address> = pks.iter().collect();
	let sig_refs: Vec<&pina::ed25519::Signature> = sigs.iter().collect();

	// Warm up
	for _ in 0..5 {
		assert!(pina::ed25519::is_valid_batch_same_message(
			black_box(&pk_refs),
			black_box(message),
			black_box(&sig_refs),
		));
	}

	let start = Instant::now();
	for _ in 0..BATCH_ITERATIONS {
		let ok = pina::ed25519::is_valid_batch_same_message(
			black_box(&pk_refs),
			black_box(message),
			black_box(&sig_refs),
		);
		assert!(black_box(ok));
	}
	let elapsed = start.elapsed();
	let avg_ns = elapsed.as_nanos() / u128::from(BATCH_ITERATIONS);
	eprintln!(
		"[BENCH] ed25519 verify_batch_same_message (16 sigs): total={elapsed:?}, avg={avg_ns}ns ({BATCH_ITERATIONS} iterations)"
	);
}

// ---------------------------------------------------------------------------
// Summary
// ---------------------------------------------------------------------------

#[test]
fn benchmark_summary() {
	eprintln!();
	eprintln!("=== Pina Core Operation Benchmark Summary ===");
	eprintln!();
	eprintln!("  Run with: cargo test -p pina --test benchmarks -- --nocapture");
	eprintln!();
	eprintln!("  Operations measured:");
	eprintln!("    - Discriminator matching (u8, u16, u32, enum)");
	eprintln!("    - PDA derivation, creation-validation, and const-PDA lookup");
	eprintln!("    - Instruction parsing (valid, invalid, wrong program)");
	eprintln!("    - Account parsing and symmetric aliasing / #[pina(unique)] validation");
	eprintln!("    - Entrypoint dispatch and processing (legacy record walk vs SIMD-0449)");
	eprintln!("    - Account deserialization (try_from_bytes) and zeroed initialization");
	eprintln!("    - Pod type conversions (PodU64)");
	eprintln!("    - Seed combination (combine_seeds_with_bump)");
	eprintln!();
	eprintln!("  For actual CU measurement, run the counter_program CU benchmarks:");
	eprintln!("    cargo test -p counter_program --test cu_benchmarks -- --nocapture");
	eprintln!();
}
