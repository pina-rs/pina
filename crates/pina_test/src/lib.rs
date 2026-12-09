//! <!-- {=cratePinaTestOverview|trim|linePrefix:"//! ":true} -->
//! `pina_test` is a Surfpool-backed integration test harness for Pina Solana programs. It manages isolated offline `OfflineSurfnet` instances on dynamic loopback ports, exposes `ProgramTest` with SIMD-0385 Transaction v1 defaults (plus `TransactionFormat::Legacy`), enables SIMD-0449 and SIMD-0512 features, records per-instruction compute units, and supports time travel and historical ABI migration fixture testing.<!-- {/cratePinaTestOverview} -->
//!
//! [`ProgramTest`] wraps [`OfflineSurfnet`] for zero-boilerplate deployment and
//! transaction submission, while [`OfflineSurfnet`] stays available when a test
//! manages deployment directly. Both stop deterministically on `stop()` or
//! `Drop` (including during a panic).

mod surfnet;

use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs::OpenOptions;
use std::future::Future;
use std::io::Write as _;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Mutex;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
pub use solana_account::Account;
pub use solana_instruction::AccountMeta;
pub use solana_instruction::Instruction;
pub use solana_instruction::error::InstructionError;
pub use solana_keypair::Keypair;
use solana_message::Message;
use solana_message::VersionedMessage;
use solana_message::v1;
/// The compute budget a transaction carries inside its message.
///
/// A v1 message states its compute unit limit, loaded accounts data size
/// limit, heap size, and priority fee directly instead of routing them through
/// compute-budget instructions. Build one from [`default_budget`] to match
/// legacy behavior and override only what a test needs.
pub use solana_message::v1::TransactionConfig;
pub use solana_pubkey::Pubkey;
pub use solana_rent::Rent;
use solana_rpc_client::api::client_error::Error as ClientError;
use solana_rpc_client::api::request::RpcRequest;
use solana_rpc_client::rpc_client::RpcClient;
pub use solana_signature::Signature;
pub use solana_signer::Signer;
use solana_transaction::versioned::VersionedTransaction;
pub use solana_transaction_error::TransactionError;

use crate::surfnet::ManagedSurfnet;
pub use crate::surfnet::PINA_SURFPOOL_CACHE_DIR;
pub use crate::surfnet::PINA_SURFPOOL_ENV;
pub use crate::surfnet::SIMD_0512_SHA512_SYSCALL_FEATURE;
pub use crate::surfnet::SURFPOOL_VERSION;
use crate::surfnet::StartupError;
use crate::surfnet::is_retryable_startup_failure;

/// Compute unit limit that matches the runtime's legacy default.
pub const DEFAULT_COMPUTE_UNIT_LIMIT: u32 = 200_000;

/// Loaded accounts data size limit matching the runtime's legacy default of
/// 64 MiB.
pub const DEFAULT_LOADED_ACCOUNTS_DATA_SIZE_LIMIT: u32 = 64 * 1024 * 1024;

/// Maximum bytecode chunk size per `surfnet_writeProgram` JSON-RPC request
/// (1 MiB; hex encoding doubles it to 2 MiB, staying well within Surfpool's
/// HTTP payload limit and matching `pina_cli`'s `WRITE_CHUNK_BYTES`).
const PROGRAM_CHUNK_BYTES: usize = 1024 * 1024;

/// The compute budget a transaction needs to behave like a legacy one.
///
/// Legacy and v0 transactions declare their limits with compute-budget
/// instructions, and the runtime supplies a default when none are present. V1
/// moves those limits into the message, so a transaction that wants the same
/// budget has to state it. This applies the runtime's legacy defaults so a
/// test can switch formats without reasoning about compute.
#[must_use]
pub const fn default_budget() -> TransactionConfig {
	TransactionConfig::empty()
		.with_compute_unit_limit(DEFAULT_COMPUTE_UNIT_LIMIT)
		.with_loaded_accounts_data_size_limit(DEFAULT_LOADED_ACCOUNTS_DATA_SIZE_LIMIT)
}

/// What one simulated transaction produced.
struct SimulationOutcome {
	/// Program log lines, in the order the runtime wrote them.
	logs: Vec<String>,
	/// Compute units the simulation charged.
	units: Option<u64>,
	/// Why the transaction failed, when it did.
	error: Option<serde_json::Value>,
}

/// The transaction format a test submits.
#[derive(Clone, Debug)]
pub enum TransactionFormat {
	/// The original format. The compute budget comes from compute-budget
	/// instructions the payer adds, and the message is limited to 1,232 bytes.
	Legacy,
	/// SIMD-0385. The compute budget is inline in the message, which raises
	/// the limit to 4,096 bytes but drops address lookup tables.
	V1(TransactionConfig),
}

static BENCHMARK_RECORD_LOCK: Mutex<()> = Mutex::new(());
const TEST_PAYER_SEED: [u8; 32] = [0xA5; 32];

/// Run an async integration-test body on a dedicated Tokio runtime.
///
/// Test bodies panic through this helper, so panics are intercepted while the
/// Surfpool runtime drains and then re-raised after shutdown completes. This
/// keeps failing tests from aborting the process while their instance tears
/// down in the background.
///
/// # Panics
///
/// Panics if Tokio cannot construct the test runtime, and re-panics with the
/// original payload when the test body panics.
pub fn run<F>(future: F) -> F::Output
where
	F: Future,
{
	let runtime = tokio::runtime::Builder::new_multi_thread()
		.enable_all()
		.build()
		.unwrap_or_else(|error| panic!("build Pina integration-test runtime: {error}"));

	match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| runtime.block_on(future))) {
		Ok(output) => output,
		Err(payload) => std::panic::resume_unwind(payload),
	}
}

/// Return whether the suite was started with `pina test --compatibility`.
///
/// Compatibility mode still runs the complete Surfpool suite. Tests can use
/// this signal to add expensive historical matrices while preserving all
/// current-flow assertions in the same run.
#[must_use]
pub fn compatibility_mode() -> bool {
	std::env::var_os("PINA_COMPATIBILITY").is_some_and(|value| value == "1")
}

/// An error from an isolated Pina integration-test operation.
#[derive(Debug, thiserror::Error)]
#[error("{operation}: {message}")]
pub struct TestError {
	operation: &'static str,
	message: String,
	#[source]
	client_error: Option<ClientError>,
}

impl TestError {
	/// Short name of the operation that failed.
	#[must_use]
	pub const fn operation(&self) -> &'static str {
		self.operation
	}

	/// Error text returned by the underlying runtime or RPC client.
	#[must_use]
	pub fn message(&self) -> &str {
		&self.message
	}

	/// Complete RPC client error retained for transaction execution failures.
	#[must_use]
	pub const fn client_error(&self) -> Option<&ClientError> {
		self.client_error.as_ref()
	}

	/// Transaction-level failure extracted from the retained RPC client error.
	#[must_use]
	pub fn transaction_error(&self) -> Option<TransactionError> {
		self.client_error
			.as_ref()
			.and_then(ClientError::get_transaction_error)
	}
}

/// Assert that a program rejected an instruction with a specific custom code.
///
/// This is the assertion a test usually wants: not "something failed" but "the
/// program refused this request for the reason it was supposed to". It reads
/// the structured [`TransactionError`] retained by [`ProgramTest`] rather than
/// matching rendered text, so it is unaffected by how the runtime words a
/// failure and cannot confuse the expected error with a different one that
/// happens to share digits.
///
/// The expected code accepts anything that converts into `u32`, so a generated
/// `#[error]` enum, a [`core::num::TryFromIntError`]-checked value, or a plain
/// `u32` all work.
///
/// # Panics
///
/// Panics with a message naming the expected and actual errors when the
/// transaction carried no error, carried a non-custom instruction error, or
/// carried a different custom code.
#[track_caller]
pub fn assert_custom_error(error: &TestError, expected: impl Into<u32>) {
	let expected = expected.into();
	let Some(transaction_error) = error.transaction_error() else {
		panic!(
			"expected the program to fail with custom error {expected}, but the transaction \
			 carried no transaction error: {error}"
		);
	};

	let actual = match &transaction_error {
		TransactionError::InstructionError(_index, InstructionError::Custom(code)) => *code,
		other => {
			panic!(
				"expected the program to fail with custom error {expected}, but it failed with \
				 {other:?}"
			)
		}
	};

	assert_eq!(
		actual, expected,
		"expected custom error {expected}, got custom error {actual}"
	);
}

/// Decode a fetched account's data with the program's own reader.
///
/// Tests otherwise reach into raw bytes — asserting `account.data[0]` for a
/// discriminator, `account.data[2..]` for a field — which silently keeps
/// passing against the wrong layout and cannot tell a decode failure from a
/// value assertion. Passing the program's generated reader here means a layout
/// change fails the test at the decode, and the error the program would return
/// stays available to assert on.
///
/// # Errors
///
/// Returns whatever `decode` returns, so the caller asserts on the program's
/// own error type instead of a flattened test error.
pub fn with_account_bytes<T, E>(
	account: &Account,
	decode: impl FnOnce(&[u8]) -> Result<T, E>,
) -> Result<T, E> {
	decode(&account.data)
}

/// Exact bytes and account metas captured from one historical client version.
///
/// `version` is diagnostic metadata. Pina never rewrites `data` or fills in
/// account metas on the host: the deployed program must accept the old request
/// exactly as a released client produced it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HistoricalInstruction {
	version: u32,
	data: Vec<u8>,
	accounts: Vec<AccountMeta>,
}

impl HistoricalInstruction {
	/// Create an immutable historical request from golden wire bytes.
	#[must_use]
	pub fn new(version: u32, data: impl Into<Vec<u8>>, accounts: Vec<AccountMeta>) -> Self {
		Self {
			version,
			data: data.into(),
			accounts,
		}
	}

	/// Historical migration version named by the fixture.
	#[must_use]
	pub const fn version(&self) -> u32 {
		self.version
	}

	/// Exact historical instruction bytes.
	#[must_use]
	pub fn data(&self) -> &[u8] {
		&self.data
	}

	/// Exact positional account list and privileges sent by the old client.
	#[must_use]
	pub fn accounts(&self) -> &[AccountMeta] {
		&self.accounts
	}

	fn instruction(&self, program_id: Pubkey) -> Instruction {
		Instruction::new_with_bytes(program_id, &self.data, self.accounts.clone())
	}
}

/// Exact event bytes captured from one released program version.
///
/// Keep these bytes as a golden fixture and decode them with the generated
/// client event for the version that emitted them (`<Event>V<n>` for an
/// earlier version). Events are versioned, not migrated, so nothing converts
/// an old record to the current schema. Encoding the fixture with the current
/// event type would only test the current schema and can conceal a broken
/// decoder.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HistoricalEvent {
	version: u32,
	data: Vec<u8>,
}

impl HistoricalEvent {
	/// Create one immutable event fixture from released wire bytes.
	#[must_use]
	pub fn new(version: u32, data: impl Into<Vec<u8>>) -> Self {
		Self {
			version,
			data: data.into(),
		}
	}

	/// Historical migration version named by the fixture.
	#[must_use]
	pub const fn version(&self) -> u32 {
		self.version
	}

	/// Exact discriminator, version, and payload bytes emitted historically.
	#[must_use]
	pub fn data(&self) -> &[u8] {
		&self.data
	}
}

/// Exact account state captured for one historical on-chain schema version.
///
/// The data includes the discriminator and migration version envelope. Tests
/// install these bytes directly instead of constructing them with the current
/// generated account type.
///
/// Without an explicit [`with_lamports`](Self::with_lamports) override, the
/// installed balance is the rent-exempt minimum at the running instance's
/// rates. The host cannot predict those rates: Surfpool applies mainnet rent,
/// which differs from `Rent::default()`, and a fixture funded at the wrong rate
/// either hides a rent deficit or leaves a surplus that distorts the migration
/// budget. The value returned by [`account`](Self::account) is the default-rate
/// estimate; the install step resolves the real one.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HistoricalAccount {
	version: u32,
	address: Pubkey,
	account: Account,
	lamports_explicit: bool,
}

impl HistoricalAccount {
	/// Create a rent-exempt, non-executable historical account fixture.
	#[must_use]
	pub fn new(version: u32, address: Pubkey, owner: Pubkey, data: impl Into<Vec<u8>>) -> Self {
		let data = data.into();
		let lamports = Rent::default().minimum_balance(data.len());

		Self {
			version,
			address,
			account: Account {
				lamports,
				data,
				owner,
				executable: false,
				rent_epoch: 0,
			},
			lamports_explicit: false,
		}
	}

	/// Override lamports to exercise rent deficits, surplus retention, or overflow.
	///
	/// An explicit balance is installed verbatim; the default is resolved
	/// against the running instance's rent schedule.
	#[must_use]
	pub const fn with_lamports(mut self, lamports: u64) -> Self {
		self.account.lamports = lamports;
		self.lamports_explicit = true;
		self
	}

	/// Historical migration version named by the fixture.
	#[must_use]
	pub const fn version(&self) -> u32 {
		self.version
	}

	/// Address where this state will be installed.
	#[must_use]
	pub const fn address(&self) -> Pubkey {
		self.address
	}

	/// Complete account state that will be installed.
	///
	/// The lamports are the default-rate estimate unless
	/// [`with_lamports`](Self::with_lamports) was called; installation resolves
	/// the rent-exempt minimum against the running instance otherwise.
	#[must_use]
	pub const fn account(&self) -> &Account {
		&self.account
	}
}

/// Exact pre-transaction state used to prove Solana rollback behavior.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AccountSnapshot {
	address: Pubkey,
	account: Account,
}

impl AccountSnapshot {
	/// Snapshotted account address.
	#[must_use]
	pub const fn address(&self) -> Pubkey {
		self.address
	}

	/// Complete snapshotted account state.
	#[must_use]
	pub const fn account(&self) -> &Account {
		&self.account
	}
}

/// A deployed Pina program running in its own isolated Surfpool instance.
///
/// `pina test` sets `PINA_SBF_ARTIFACT` before it runs the dedicated Surfpool
/// test package. The performance harness can instead supply a program manifest.
/// [`ProgramTest::start`] resolves the artifact, deploys the program, and leaves
/// tests to focus on instructions and state assertions.
pub struct ProgramTest {
	benchmark_program: Option<String>,
	default_format: TransactionFormat,
	program_id: Pubkey,
	surfnet: OfflineSurfnet,
}

impl ProgramTest {
	/// Start an offline Surfnet and deploy the artifact supplied by `pina test`.
	///
	/// # Errors
	///
	/// Returns an error when no supplied artifact names a file, or the Surfnet
	/// cannot start and deploy the program.
	pub async fn start(program_id: Pubkey) -> Result<Self, TestError> {
		let (artifact, benchmark_program) = artifact_from_env(&program_id)?;
		let mut test = Self::start_with_artifact(program_id, &artifact).await?;
		test.benchmark_program = benchmark_program;

		Ok(test)
	}

	/// Start an offline Surfnet and deploy an explicit SBF artifact.
	///
	/// Transactions default to [`TransactionFormat::V1`] with
	/// [`default_budget()`] (SIMD-0385, 4,096-byte envelope and inline compute
	/// budget). Call [`Self::with_transaction_format`] to override the default.
	///
	/// # Errors
	///
	/// Returns an error when `artifact` does not name a file or the Surfnet cannot
	/// start and deploy the program.
	pub async fn start_with_artifact(
		program_id: Pubkey,
		artifact: &Path,
	) -> Result<Self, TestError> {
		if !artifact.is_file() {
			return Err(test_error(
				"locate SBF program artifact",
				format_args!("missing file: {}", artifact.display()),
			));
		}

		let surfnet = OfflineSurfnet::start().await?;
		surfnet.deploy_program(program_id, artifact)?;

		Ok(Self {
			benchmark_program: None,
			default_format: TransactionFormat::V1(default_budget()),
			program_id,
			surfnet,
		})
	}

	/// Override the default [`TransactionFormat`] used by single-instruction
	/// helpers (`send`, `send_instruction`, `send_with_signers`, `simulate_logs`).
	#[must_use]
	pub const fn with_transaction_format(mut self, format: TransactionFormat) -> Self {
		self.default_format = format;
		self
	}

	/// Active default [`TransactionFormat`] for this test harness.
	#[must_use]
	pub const fn transaction_format(&self) -> &TransactionFormat {
		&self.default_format
	}

	/// Address where the program is deployed.
	#[must_use]
	pub const fn program_id(&self) -> Pubkey {
		self.program_id
	}

	/// Rent-exempt lamport minimum for `size` bytes at the running instance's
	/// rates.
	///
	/// Surfpool applies mainnet rent, which differs from `Rent::default()`. An
	/// assertion that funds or refunds an exact balance has to quote the
	/// runtime's schedule rather than the host default.
	///
	/// # Errors
	///
	/// Returns an error when the local RPC cannot answer the query.
	pub fn minimum_balance_for_rent_exemption(&self, size: usize) -> Result<u64, TestError> {
		self.surfnet.minimum_balance_for_rent_exemption(size)
	}

	/// Address of the pre-funded transaction payer.
	#[must_use]
	pub fn payer(&self) -> Pubkey {
		self.surfnet.payer()
	}

	/// Set this deployment's upgrade authority inside the isolated Surfnet.
	///
	/// This cheatcode configures loader state for bootstrap authorization tests.
	/// It does not send an on-chain authority-transfer instruction.
	///
	/// # Errors
	///
	/// Returns an error when the local RPC rejects the authority change.
	pub fn set_upgrade_authority(&self, authority: Option<Pubkey>) -> Result<(), TestError> {
		self.surfnet
			.inner
			.rpc_client()
			.send::<serde_json::Value>(
				RpcRequest::Custom {
					method: "surfnet_setProgramAuthority",
				},
				serde_json::json!([
					self.program_id.to_string(),
					authority.map(|key| key.to_string())
				]),
			)
			.map(|_| ())
			.map_err(|error| test_error("set program upgrade authority", error))
	}

	/// Build an instruction addressed to the deployed program.
	#[must_use]
	pub fn instruction(&self, data: &[u8], accounts: Vec<AccountMeta>) -> Instruction {
		Instruction::new_with_bytes(self.program_id, data, accounts)
	}

	/// Build, sign with the pre-funded payer, submit, and confirm one program
	/// instruction using the harness's default [`TransactionFormat`] (Transaction
	/// v1 by default).
	///
	/// # Errors
	///
	/// Returns an error when blockhash retrieval, submission, or confirmation fails.
	pub fn send(&self, data: &[u8], accounts: Vec<AccountMeta>) -> Result<Signature, TestError> {
		self.send_instruction(self.instruction(data, accounts))
	}

	/// Sign with the pre-funded payer, submit, and confirm one instruction using
	/// the harness's default [`TransactionFormat`] (Transaction v1 by default).
	///
	/// # Errors
	///
	/// Returns an error when blockhash retrieval, submission, or confirmation fails.
	pub fn send_instruction(&self, instruction: Instruction) -> Result<Signature, TestError> {
		self.surfnet.send_program_instruction_with_format(
			self.program_id,
			self.benchmark_program.as_deref(),
			instruction,
			&[],
			&self.default_format,
		)
	}

	/// Simulate one instruction without submitting it and return its logs using
	/// the harness's default [`TransactionFormat`] (Transaction v1 by default).
	///
	/// Because the transaction is never sent, this reads the `Program data:`
	/// records a program emitted even when it also returned an error.
	///
	/// # Errors
	///
	/// Returns an error when blockhash retrieval, signing, or simulation fails.
	pub fn simulate_logs(
		&self,
		data: &[u8],
		accounts: Vec<AccountMeta>,
	) -> Result<Vec<String>, TestError> {
		self.surfnet.simulate_program_logs_with_format(
			self.program_id,
			data,
			accounts,
			&self.default_format,
		)
	}

	/// Build and sign a transaction addressed to the deployed program.
	///
	/// Use this to prove a program accepts a wire format, or to carry an
	/// instruction whose data does not fit
	/// [`TransactionFormat::Legacy`]'s 1,232-byte limit.
	///
	/// # Errors
	///
	/// Returns an error when blockhash retrieval, message compilation, or
	/// signing fails.
	pub fn sign_transaction(
		&self,
		data: &[u8],
		accounts: Vec<AccountMeta>,
		format: &TransactionFormat,
	) -> Result<VersionedTransaction, TestError> {
		self.surfnet
			.sign_transaction(self.instruction(data, accounts), format)
	}

	/// Simulate a transaction and return the program log lines it produced.
	///
	/// # Errors
	///
	/// Returns an error when message construction, signing, or simulation fails.
	pub fn simulate_transaction_logs(
		&self,
		data: &[u8],
		accounts: Vec<AccountMeta>,
		format: &TransactionFormat,
	) -> Result<Vec<String>, TestError> {
		self.surfnet
			.simulate_transaction_logs(self.program_id, data, accounts, format)
	}

	/// Submit one instruction in `format` and confirm it.
	///
	/// Records compute units for the benchmark harness exactly like
	/// [`Self::send`], so a non-legacy path is measured rather than skipped.
	///
	/// # Errors
	///
	/// Returns an error when message construction, signing, submission, or
	/// confirmation fails.
	pub fn send_transaction(
		&self,
		data: &[u8],
		accounts: Vec<AccountMeta>,
		format: &TransactionFormat,
	) -> Result<Signature, TestError> {
		self.surfnet.send_program_transaction(
			self.program_id,
			self.benchmark_program.as_deref(),
			data,
			accounts,
			format,
		)
	}

	/// Submit and confirm one instruction with the payer and additional signers
	/// using the harness's default [`TransactionFormat`] (Transaction v1 by
	/// default).
	///
	/// The payer is always the transaction fee payer and first signer. Callers
	/// only provide program-specific signers.
	///
	/// # Errors
	///
	/// Returns an error when blockhash retrieval, signing, submission, or
	/// confirmation fails.
	pub fn send_with_signers(
		&self,
		instruction: Instruction,
		signers: &[&dyn Signer],
	) -> Result<Signature, TestError> {
		self.surfnet.send_program_instruction_with_format(
			self.program_id,
			self.benchmark_program.as_deref(),
			instruction,
			signers,
			&self.default_format,
		)
	}

	/// Submit and confirm a legacy transaction carrying several instructions in
	/// order, such as a compute-budget instruction followed by a program one.
	///
	/// The payer is always the fee payer and first signer; callers provide only
	/// the additional signers. The transaction is not recorded for the
	/// benchmark harness, because its consumption is not one instruction's.
	///
	/// For SIMD-0385 Transaction v1 multi-instruction workflows (which carry
	/// their compute budget inline instead of via `ComputeBudget` instructions),
	/// use [`Self::send_instructions_v1`] or [`Self::send_instructions_with_format`].
	///
	/// # Errors
	///
	/// Returns an error when blockhash retrieval, signing, submission, or
	/// confirmation fails.
	pub fn send_instructions(
		&self,
		instructions: &[Instruction],
		signers: &[&dyn Signer],
	) -> Result<Signature, TestError> {
		self.surfnet.send_instructions(instructions, signers)
	}

	/// Submit and confirm a transaction carrying several instructions in `format`.
	///
	/// # Errors
	///
	/// Returns an error when blockhash retrieval, message compilation, signing,
	/// submission, or confirmation fails.
	pub fn send_instructions_with_format(
		&self,
		instructions: &[Instruction],
		signers: &[&dyn Signer],
		format: &TransactionFormat,
	) -> Result<Signature, TestError> {
		self.surfnet
			.send_instructions_with_format(instructions, signers, format)
	}

	/// Submit and confirm a Transaction v1 carrying several instructions with an
	/// inline [`TransactionConfig`] budget (for example, multi-instruction staged
	/// account growth or post-quantum verification workflows).
	///
	/// # Errors
	///
	/// Returns an error when blockhash retrieval, message compilation, signing,
	/// submission, or confirmation fails.
	pub fn send_instructions_v1(
		&self,
		instructions: &[Instruction],
		signers: &[&dyn Signer],
		config: TransactionConfig,
	) -> Result<Signature, TestError> {
		self.surfnet.send_instructions_with_format(
			instructions,
			signers,
			&TransactionFormat::V1(config),
		)
	}

	/// Simulate a legacy transaction carrying `instructions` and return the
	/// compute units it consumed, which is exactly the limit it needs.
	///
	/// # Errors
	///
	/// Returns an error when signing or simulation fails, or when the simulated
	/// transaction fails.
	pub fn simulate_compute_units(
		&self,
		instructions: &[Instruction],
		signers: &[&dyn Signer],
	) -> Result<u64, TestError> {
		self.surfnet.simulate_compute_units(instructions, signers)
	}

	/// Simulate a transaction carrying `instructions` in `format` and return the
	/// compute units it consumed.
	///
	/// # Errors
	///
	/// Returns an error when signing or simulation fails, or when the simulated
	/// transaction fails.
	pub fn simulate_compute_units_with_format(
		&self,
		instructions: &[Instruction],
		signers: &[&dyn Signer],
		format: &TransactionFormat,
	) -> Result<u64, TestError> {
		self.surfnet
			.simulate_compute_units_with_format(instructions, signers, format)
	}

	/// Install exact historical account bytes owned by this program.
	///
	/// # Errors
	///
	/// Returns an error when Surfpool rejects the direct fixture update.
	pub fn install_historical_account(&self, fixture: &HistoricalAccount) -> Result<(), TestError> {
		if fixture.account.owner != self.program_id {
			return Err(test_error(
				"install historical account",
				format_args!(
					"fixture owner {} does not match deployed program {}",
					fixture.account.owner, self.program_id
				),
			));
		}

		self.surfnet.install_historical_account(fixture)
	}

	/// Submit one exact historical request to the latest deployed program.
	///
	/// # Errors
	///
	/// Returns an error when signing, submission, execution, or confirmation fails.
	pub fn send_historical_instruction(
		&self,
		fixture: &HistoricalInstruction,
		signers: &[&dyn Signer],
	) -> Result<Signature, TestError> {
		self.surfnet
			.send_historical_instruction(self.program_id, fixture, signers)
	}

	/// Capture complete state for accounts that a rejected migration may touch.
	///
	/// # Errors
	///
	/// Returns an error when any account cannot be fetched.
	pub fn snapshot_accounts(
		&self,
		addresses: &[Pubkey],
	) -> Result<Vec<AccountSnapshot>, TestError> {
		self.surfnet.snapshot_accounts(addresses)
	}

	/// Require a historical request to fail in program execution and prove that
	/// every protected account rolled back byte-for-byte.
	///
	/// Errors before program execution, such as missing transaction signatures or
	/// RPC failure, do not satisfy the assertion.
	///
	/// # Errors
	///
	/// Returns an error when the request succeeds, fails before execution, or any
	/// protected account differs after rejection.
	pub fn expect_historical_rejection_with_rollback(
		&self,
		fixture: &HistoricalInstruction,
		protected_accounts: &[Pubkey],
		signers: &[&dyn Signer],
	) -> Result<(), TestError> {
		self.surfnet.expect_historical_rejection_with_rollback(
			self.program_id,
			fixture,
			protected_accounts,
			signers,
		)
	}

	/// Move the Surfnet clock forward to an absolute slot.
	///
	/// Programs that read the `Clock` sysvar otherwise need their tests to
	/// parse sysvar bytes or to fake the sysvar account, because the runtime
	/// clock only advances with real slots. This advances it directly, so a
	/// time-dependent branch is reachable without waiting.
	///
	/// # Errors
	///
	/// Returns an error when the local RPC rejects the request.
	pub fn time_travel_to_slot(&self, slot: u64) -> Result<u64, TestError> {
		self.surfnet.time_travel_to_slot(slot)
	}

	/// Move the Surfnet clock forward to an absolute Unix timestamp.
	///
	/// The argument is **milliseconds**, matching the `Clock` sysvar's
	/// `unix_timestamp` granularity as surfpool accepts it; divide a seconds
	/// value before passing it.
	///
	/// # Errors
	///
	/// Returns an error when the local RPC rejects the request.
	pub fn time_travel_to_timestamp_millis(&self, timestamp_millis: u64) -> Result<u64, TestError> {
		self.surfnet
			.time_travel_to_timestamp_millis(timestamp_millis)
	}

	/// Fund an address inside the isolated Surfnet.
	///
	/// # Errors
	///
	/// Returns an error when the local RPC rejects or cannot confirm the airdrop.
	pub fn fund(&self, address: &Pubkey, lamports: u64) -> Result<Signature, TestError> {
		self.surfnet.fund(address, lamports)
	}

	/// Fetch an account from the isolated Surfnet.
	///
	/// # Errors
	///
	/// Returns an error when the account does not exist or the local RPC fails.
	pub fn account(&self, address: &Pubkey) -> Result<Account, TestError> {
		self.surfnet.account(address)
	}

	/// Fetch an address balance from the isolated Surfnet.
	///
	/// # Errors
	///
	/// Returns an error when the local RPC fails.
	pub fn balance(&self, address: &Pubkey) -> Result<u64, TestError> {
		self.surfnet.balance(address)
	}

	/// Return whether the deployed program account exists and is executable.
	///
	/// # Errors
	///
	/// Returns an error when the program account cannot be fetched.
	pub fn is_executable(&self) -> Result<bool, TestError> {
		self.surfnet.program_is_executable(&self.program_id)
	}

	/// Stop the owned Surfpool RPC servers and release their ports.
	///
	/// # Errors
	///
	/// Returns an error when both RPC servers do not confirm shutdown in time.
	pub fn stop(&mut self) -> Result<(), TestError> {
		self.surfnet.stop()
	}
}

/// A dynamically ported Surfpool instance with upstream network access off.
pub struct OfflineSurfnet {
	inner: ManagedSurfnet,
}

impl Drop for OfflineSurfnet {
	fn drop(&mut self) {
		let _ = self.stop();
	}
}

impl OfflineSurfnet {
	/// Build a system-program transfer instruction from the payer.
	fn transfer_instruction(&self, to: &Pubkey, lamports: u64) -> Instruction {
		let mut data = Vec::with_capacity(12);
		// System program `Transfer` enum tag = 2.
		data.extend_from_slice(&2u32.to_le_bytes());
		data.extend_from_slice(&lamports.to_le_bytes());

		Instruction::new_with_bytes(
			system_program_id(),
			&data,
			vec![
				AccountMeta::new(self.payer(), true),
				AccountMeta::new(*to, false),
			],
		)
	}

	/// Start an isolated Surfpool instance without contacting an upstream RPC.
	///
	/// # Errors
	///
	/// Returns an error when Surfpool cannot be found, cannot allocate ports,
	/// or fails to become ready.
	pub async fn start() -> Result<Self, TestError> {
		let inner = start_with_one_retry(|| {
			async {
				tokio::task::spawn_blocking(|| {
					ManagedSurfnet::start_offline(Keypair::new_from_array(TEST_PAYER_SEED))
				})
				.await
				.map_err(|error| StartupError::Spawn(std::io::Error::other(error)))?
			}
		})
		.await
		.map_err(|error| test_error("start offline Surfpool", error))?;

		Ok(Self { inner })
	}

	/// Address of the pre-funded transaction payer.
	#[must_use]
	pub fn payer(&self) -> Pubkey {
		self.inner.payer().pubkey()
	}

	/// Simulate one instruction addressed to `program_id` and return its logs.
	///
	/// The transaction is never submitted, so a failing program still yields
	/// the log lines it produced before the error.
	///
	/// # Errors
	///
	/// Returns an error when blockhash retrieval, signing, or simulation fails.
	pub fn simulate_program_logs(
		&self,
		program_id: Pubkey,
		data: &[u8],
		accounts: Vec<AccountMeta>,
	) -> Result<Vec<String>, TestError> {
		self.simulate_program_logs_with_format(
			program_id,
			data,
			accounts,
			&TransactionFormat::V1(default_budget()),
		)
	}

	/// Simulate one instruction addressed to `program_id` in `format` and return
	/// its logs, even if the program returned an error.
	///
	/// # Errors
	///
	/// Returns an error when blockhash retrieval, signing, or RPC simulation fails.
	pub fn simulate_program_logs_with_format(
		&self,
		program_id: Pubkey,
		data: &[u8],
		accounts: Vec<AccountMeta>,
		format: &TransactionFormat,
	) -> Result<Vec<String>, TestError> {
		let SimulationOutcome { logs, .. } = self.simulate_instructions(
			&[Instruction::new_with_bytes(program_id, data, accounts)],
			&[],
			format,
		)?;

		Ok(logs)
	}

	/// Build and sign a transaction for one instruction in `format`.
	///
	/// For [`TransactionFormat::V1`], the message carries its compute budget
	/// inline and appends signatures after the message, raising the limit to
	/// [`solana_message::v1::MAX_TRANSACTION_SIZE`] (4,096) bytes.
	///
	/// # Errors
	///
	/// Returns an error when blockhash retrieval, message compilation, or
	/// signing fails.
	pub fn sign_transaction(
		&self,
		instruction: Instruction,
		format: &TransactionFormat,
	) -> Result<VersionedTransaction, TestError> {
		self.sign_instructions(&[instruction], &[], format)
	}

	/// Build and sign a transaction carrying `instructions` with the payer and
	/// additional `signers` in `format`.
	///
	/// # Errors
	///
	/// Returns an error when blockhash retrieval, message compilation, or
	/// signing fails.
	pub fn sign_instructions(
		&self,
		instructions: &[Instruction],
		signers: &[&dyn Signer],
		format: &TransactionFormat,
	) -> Result<VersionedTransaction, TestError> {
		let rpc = self.inner.rpc_client();
		let payer = self.inner.payer();
		let blockhash = rpc
			.get_latest_blockhash()
			.map_err(|error| test_error("fetch latest blockhash", error))?;
		let message = match format {
			TransactionFormat::Legacy => {
				let mut message = Message::new(instructions, Some(&payer.pubkey()));
				message.recent_blockhash = blockhash;
				VersionedMessage::Legacy(message)
			}
			TransactionFormat::V1(config) => {
				VersionedMessage::V1(
					v1::Message::try_compile_with_config(
						&payer.pubkey(),
						instructions,
						blockhash,
						*config,
					)
					.map_err(|error| test_error("compile transaction message", error))?,
				)
			}
		};
		let mut transaction_signers: Vec<&dyn Signer> = Vec::with_capacity(signers.len() + 1);
		transaction_signers.push(payer);
		transaction_signers.extend_from_slice(signers);
		VersionedTransaction::try_new(message, &transaction_signers)
			.map_err(|error| test_error("sign program transaction", error))
	}

	/// Simulate a transaction and return the program log lines it produced.
	///
	/// # Errors
	///
	/// Returns an error when message construction, signing, or simulation
	/// fails, or when the simulated transaction fails.
	pub fn simulate_transaction_logs(
		&self,
		program_id: Pubkey,
		data: &[u8],
		accounts: Vec<AccountMeta>,
		format: &TransactionFormat,
	) -> Result<Vec<String>, TestError> {
		let SimulationOutcome {
			logs,
			units: _,
			error,
		} = self.simulate_instructions(
			&[Instruction::new_with_bytes(program_id, data, accounts)],
			&[],
			format,
		)?;

		if let Some(error) = error {
			return Err(test_error(
				"simulate program instruction",
				format_args!("{error}\n{}", logs.join("\n")),
			));
		}

		Ok(logs)
	}

	/// Simulate a transaction, returning its logs, consumed compute units, and
	/// the failure when the runtime rejected it.
	///
	/// V1 has no serde representation, so its transactions are submitted in
	/// their own wire form through a generic request; the other formats use the
	/// typed client.
	fn simulate_instructions(
		&self,
		instructions: &[Instruction],
		signers: &[&dyn Signer],
		format: &TransactionFormat,
	) -> Result<SimulationOutcome, TestError> {
		let transaction = self.sign_instructions(instructions, signers, format)?;

		if let VersionedMessage::V1(_) = &transaction.message {
			let encoding = BASE64_STANDARD.encode(wire_bytes(&transaction)?);
			let response: serde_json::Value = self
				.inner
				.rpc_client()
				.send(
					RpcRequest::SimulateTransaction,
					serde_json::json!([
						encoding,
						{ "encoding": "base64", "sigVerify": false },
					]),
				)
				.map_err(|error| test_error("simulate program instruction", error))?;

			return Ok(SimulationOutcome {
				logs: logs(&response),
				units: units(&response),
				error: simulation_error(&response),
			});
		}

		let simulation = self
			.inner
			.rpc_client()
			.simulate_transaction(&transaction)
			.map_err(|error| test_error("simulate program instruction", error))?;

		Ok(SimulationOutcome {
			logs: simulation.value.logs.unwrap_or_default(),
			units: simulation.value.units_consumed,
			error: simulation.value.err.map(|error| serde_json::json!(error)),
		})
	}

	/// Submit a signed transaction and wait for confirmation.
	///
	/// Supports legacy, v0, and SIMD-0385 Transaction v1 wire formats via
	/// `solana-rpc-client`'s wincode transaction serializer.
	///
	/// # Errors
	///
	/// Returns an error when submission or confirmation fails.
	pub fn submit_transaction(
		&self,
		transaction: &VersionedTransaction,
	) -> Result<Signature, TestError> {
		self.inner
			.rpc_client()
			.send_and_confirm_transaction(transaction)
			.map_err(execution_error)
	}

	/// Deploy an SBF artifact directly at its declared program address.
	///
	/// # Errors
	///
	/// Returns an error when the artifact cannot be read or deployed.
	pub fn deploy_program(&self, program_id: Pubkey, artifact: &Path) -> Result<(), TestError> {
		let bytes =
			std::fs::read(artifact).map_err(|error| test_error("deploy SBF program", error))?;
		if bytes.is_empty() {
			return Err(test_error(
				"deploy SBF program",
				format_args!("program artifact is empty: {}", artifact.display()),
			));
		}

		write_program_chunks(&self.inner.rpc_client(), program_id, &bytes)
	}

	/// Move the Surfnet clock forward to an absolute slot.
	///
	/// # Errors
	///
	/// Returns an error when the local RPC rejects the request.
	pub fn time_travel_to_slot(&self, slot: u64) -> Result<u64, TestError> {
		self.time_travel(
			"time travel to slot",
			serde_json::json!([{ "absoluteSlot": slot }]),
		)
	}

	/// Move the Surfnet clock forward to an absolute Unix timestamp.
	///
	/// The argument is **milliseconds**, matching what surfpool accepts;
	/// divide a seconds value before passing it.
	///
	/// # Errors
	///
	/// Returns an error when the local RPC rejects the request.
	pub fn time_travel_to_timestamp_millis(&self, timestamp_millis: u64) -> Result<u64, TestError> {
		self.time_travel(
			"time travel to timestamp",
			serde_json::json!([{ "absoluteTimestamp": timestamp_millis }]),
		)
	}

	fn time_travel(
		&self,
		operation: &'static str,
		params: serde_json::Value,
	) -> Result<u64, TestError> {
		let response: serde_json::Value = self
			.inner
			.rpc_client()
			.send(
				RpcRequest::Custom {
					method: "surfnet_timeTravel",
				},
				params,
			)
			.map_err(|error| test_error(operation, error))?;

		parse_time_travel_slot(&response).ok_or_else(|| {
			test_error(
				operation,
				format_args!("surfnet_timeTravel omitted absoluteSlot: {response}"),
			)
		})
	}

	/// Install one exact historical account fixture without running a transaction.
	///
	/// # Errors
	///
	/// Returns an error when Surfpool rejects the direct state update.
	pub fn install_historical_account(&self, fixture: &HistoricalAccount) -> Result<(), TestError> {
		let lamports = if fixture.lamports_explicit {
			fixture.account.lamports
		} else {
			self.minimum_balance_for_rent_exemption(fixture.account.data.len())?
		};

		self.inner
			.rpc_client()
			.send::<serde_json::Value>(
				RpcRequest::Custom {
					method: "surfnet_setAccount",
				},
				serde_json::json!([
					fixture.address.to_string(),
					{
						"lamports": lamports,
						"data": hex_encode(&fixture.account.data),
						"owner": fixture.account.owner.to_string(),
						"rentEpoch": fixture.account.rent_epoch,
						"executable": fixture.account.executable,
					}
				]),
			)
			.map(|_| ())
			.map_err(|error| test_error("install historical account", error))
	}

	/// Return whether the deployed account exists and is executable.
	///
	/// # Errors
	///
	/// Returns an error when the account cannot be fetched from the local RPC.
	pub fn program_is_executable(&self, program_id: &Pubkey) -> Result<bool, TestError> {
		self.inner
			.rpc_client()
			.get_account(program_id)
			.map(|account| account.executable)
			.map_err(|error| test_error("fetch deployed program account", error))
	}

	/// Sign, submit, and confirm one instruction with the pre-funded payer
	/// using Transaction v1 (`default_budget()`).
	///
	/// # Errors
	///
	/// Returns an error when blockhash retrieval, submission, or confirmation fails.
	pub fn send_instruction(&self, instruction: Instruction) -> Result<Signature, TestError> {
		self.send_instruction_with_signers_inner(
			instruction,
			&[],
			None,
			&TransactionFormat::V1(default_budget()),
		)
	}

	/// Sign, submit, and confirm one instruction with additional signers
	/// using Transaction v1 (`default_budget()`).
	///
	/// The pre-funded payer remains the fee payer and is added automatically.
	///
	/// # Errors
	///
	/// Returns an error when blockhash retrieval, signing, submission, or
	/// confirmation fails.
	pub fn send_instruction_with_signers(
		&self,
		instruction: Instruction,
		signers: &[&dyn Signer],
	) -> Result<Signature, TestError> {
		self.send_instruction_with_signers_inner(
			instruction,
			signers,
			None,
			&TransactionFormat::V1(default_budget()),
		)
	}

	fn send_program_instruction_with_format(
		&self,
		program_id: Pubkey,
		benchmark_program: Option<&str>,
		instruction: Instruction,
		signers: &[&dyn Signer],
		format: &TransactionFormat,
	) -> Result<Signature, TestError> {
		let record = (instruction.program_id == program_id)
			.then_some(benchmark_program)
			.flatten();

		self.send_instruction_with_signers_inner(instruction, signers, record, format)
	}

	/// Build, optionally measure, and submit one instruction in `format`.
	///
	/// # Errors
	///
	/// Returns an error when blockhash retrieval, message compilation, signing,
	/// submission, or confirmation fails.
	fn send_program_transaction(
		&self,
		program_id: Pubkey,
		benchmark_program: Option<&str>,
		data: &[u8],
		accounts: Vec<AccountMeta>,
		format: &TransactionFormat,
	) -> Result<Signature, TestError> {
		self.send_instruction_with_signers_inner(
			Instruction::new_with_bytes(program_id, data, accounts),
			&[],
			benchmark_program,
			format,
		)
	}

	/// Simulate one instruction in `format` and record what it consumed.
	///
	/// A failed simulation is recorded as unsuccessful rather than returned,
	/// so the caller still submits the transaction and a test that expects a
	/// rejection sees the same execution error with or without recording.
	fn record_transaction_compute_units(
		&self,
		program: &str,
		instruction: Instruction,
		signers: &[&dyn Signer],
		format: &TransactionFormat,
		output: &Path,
	) -> Result<(), TestError> {
		let data = instruction.data.clone();
		let SimulationOutcome { units, error, .. } =
			self.simulate_instructions(&[instruction], signers, format)?;
		let compute_units = units.ok_or_else(|| {
			test_error("record compute units", "simulation omitted compute units")
		})?;

		write_compute_units_to_path(
			&ComputeUnitSample {
				program,
				data: &data,
				compute_units,
				success: error.is_none(),
			},
			output,
		)
	}

	fn send_instruction_with_signers_inner(
		&self,
		instruction: Instruction,
		signers: &[&dyn Signer],
		record_program: Option<&str>,
		format: &TransactionFormat,
	) -> Result<Signature, TestError> {
		let record_file = std::env::var_os("PINA_CU_RECORD_FILE").map(PathBuf::from);
		self.send_instruction_with_signers_inner_to(
			instruction,
			signers,
			record_program,
			format,
			record_file.as_deref(),
		)
	}

	fn send_instruction_with_signers_inner_to(
		&self,
		instruction: Instruction,
		signers: &[&dyn Signer],
		record_program: Option<&str>,
		format: &TransactionFormat,
		record_file: Option<&Path>,
	) -> Result<Signature, TestError> {
		let data = instruction.data.clone();
		let transaction =
			self.sign_instructions(std::slice::from_ref(&instruction), signers, format)?;

		if let (Some(program), Some(output)) =
			(record_program.filter(|_| !data.is_empty()), record_file)
		{
			self.record_transaction_compute_units(program, instruction, signers, format, output)?;
		}

		self.submit_transaction(&transaction)
	}

	/// Sign, submit, and confirm a legacy transaction carrying several
	/// instructions, in order, with the payer as fee payer and first signer.
	///
	/// Nothing is recorded for the benchmark harness: a sample measures one
	/// instruction, and this transaction's consumption is the sum of all of
	/// them.
	///
	/// # Errors
	///
	/// Returns an error when blockhash retrieval, signing, submission, or
	/// confirmation fails.
	pub fn send_instructions(
		&self,
		instructions: &[Instruction],
		signers: &[&dyn Signer],
	) -> Result<Signature, TestError> {
		self.send_instructions_with_format(instructions, signers, &TransactionFormat::Legacy)
	}

	/// Sign, submit, and confirm a transaction carrying several instructions in
	/// `format`.
	///
	/// # Errors
	///
	/// Returns an error when blockhash retrieval, message compilation, signing,
	/// submission, or confirmation fails.
	pub fn send_instructions_with_format(
		&self,
		instructions: &[Instruction],
		signers: &[&dyn Signer],
		format: &TransactionFormat,
	) -> Result<Signature, TestError> {
		let transaction = self.sign_instructions(instructions, signers, format)?;

		self.submit_transaction(&transaction)
	}

	/// Simulate a legacy transaction carrying `instructions` and return the
	/// compute units it consumed.
	///
	/// This is the figure a transaction's compute unit limit has to cover: a
	/// transaction whose limit is lower fails, and one whose limit is equal or
	/// higher has the units it needs.
	///
	/// # Errors
	///
	/// Returns an error when signing or simulation fails, when the simulated
	/// transaction fails (with its logs), or when the runtime reports no
	/// consumption.
	pub fn simulate_compute_units(
		&self,
		instructions: &[Instruction],
		signers: &[&dyn Signer],
	) -> Result<u64, TestError> {
		self.simulate_compute_units_with_format(instructions, signers, &TransactionFormat::Legacy)
	}

	/// Simulate a transaction carrying `instructions` in `format` and return the
	/// compute units it consumed.
	///
	/// # Errors
	///
	/// Returns an error when signing or simulation fails, when the simulated
	/// transaction fails (with its logs), or when the runtime reports no
	/// consumption.
	pub fn simulate_compute_units_with_format(
		&self,
		instructions: &[Instruction],
		signers: &[&dyn Signer],
		format: &TransactionFormat,
	) -> Result<u64, TestError> {
		let SimulationOutcome { logs, units, error } =
			self.simulate_instructions(instructions, signers, format)?;

		if let Some(error) = error {
			return Err(test_error(
				"simulate transaction",
				format_args!("{error}\n{}", logs.join("\n")),
			));
		}

		units.ok_or_else(|| test_error("simulate transaction", "simulation omitted compute units"))
	}

	/// Submit exact historical bytes and account metas to `program_id`.
	///
	/// # Errors
	///
	/// Returns an error when signing, submission, execution, or confirmation fails.
	pub fn send_historical_instruction(
		&self,
		program_id: Pubkey,
		fixture: &HistoricalInstruction,
		signers: &[&dyn Signer],
	) -> Result<Signature, TestError> {
		self.send_instruction_with_signers(fixture.instruction(program_id), signers)
	}

	/// Capture complete state for a set of existing accounts.
	///
	/// # Errors
	///
	/// Returns an error when any account cannot be fetched.
	pub fn snapshot_accounts(
		&self,
		addresses: &[Pubkey],
	) -> Result<Vec<AccountSnapshot>, TestError> {
		addresses
			.iter()
			.map(|address| {
				self.account(address).map(|account| {
					AccountSnapshot {
						address: *address,
						account,
					}
				})
			})
			.collect()
	}

	/// Compare current account state with a previously captured exact snapshot.
	///
	/// # Errors
	///
	/// Returns an error naming the first account whose lamports, data, owner,
	/// executable flag, or rent epoch changed.
	pub fn assert_accounts_match(&self, snapshots: &[AccountSnapshot]) -> Result<(), TestError> {
		for snapshot in snapshots {
			let current = self.account(&snapshot.address)?;
			if current != snapshot.account {
				return Err(test_error(
					"assert transaction rollback",
					format_args!("account {} changed after rejection", snapshot.address),
				));
			}
		}

		Ok(())
	}

	/// Require program execution to reject a historical request and prove exact
	/// rollback for every protected account.
	///
	/// # Errors
	///
	/// Returns an error when execution succeeds, fails before the program runs,
	/// or any protected account changes.
	pub fn expect_historical_rejection_with_rollback(
		&self,
		program_id: Pubkey,
		fixture: &HistoricalInstruction,
		protected_accounts: &[Pubkey],
		signers: &[&dyn Signer],
	) -> Result<(), TestError> {
		let snapshots = self.snapshot_accounts(protected_accounts)?;
		match self.send_historical_instruction(program_id, fixture, signers) {
			Ok(signature) => {
				return Err(test_error(
					"assert historical rejection",
					format_args!(
						"version {} unexpectedly succeeded as transaction {signature}",
						fixture.version
					),
				));
			}
			Err(error)
				if matches!(
					error.transaction_error(),
					Some(TransactionError::InstructionError(..))
				) => {}
			Err(error) => return Err(error),
		}

		self.assert_accounts_match(&snapshots)
	}

	/// Fund an address inside the isolated Surfnet by transferring lamports
	/// from the pre-funded payer.
	///
	/// The transfer doubles as creation: the receiver starts as a system
	/// account holding the transferred balance, exactly like production
	/// funding flows.
	///
	/// # Errors
	///
	/// Returns an error when the transfer transaction cannot be signed,
	/// submitted, or confirmed.
	pub fn fund(&self, address: &Pubkey, lamports: u64) -> Result<Signature, TestError> {
		let instruction = self.transfer_instruction(address, lamports);

		self.send_instruction(instruction)
	}

	/// Fetch an account from the local RPC.
	///
	/// # Errors
	///
	/// Returns an error when the account does not exist or the local RPC fails.
	pub fn account(&self, address: &Pubkey) -> Result<Account, TestError> {
		self.inner
			.rpc_client()
			.get_account(address)
			.map_err(|error| test_error("fetch test account", error))
	}

	/// Rent-exempt lamport minimum for `size` bytes at the local RPC's rates.
	///
	/// # Errors
	///
	/// Returns an error when the local RPC cannot answer the query.
	pub fn minimum_balance_for_rent_exemption(&self, size: usize) -> Result<u64, TestError> {
		self.inner
			.rpc_client()
			.get_minimum_balance_for_rent_exemption(size)
			.map_err(|error| test_error("fetch rent-exempt minimum", error))
	}

	/// Fetch an address balance from the local RPC.
	///
	/// # Errors
	///
	/// Returns an error when the local RPC fails.
	pub fn balance(&self, address: &Pubkey) -> Result<u64, TestError> {
		self.inner
			.rpc_client()
			.get_balance(address)
			.map_err(|error| test_error("fetch test account balance", error))
	}

	/// Synchronously stop the owned Surfpool process and release its ports.
	///
	/// # Errors
	///
	/// Returns an error when the owned RPC listeners do not close in time.
	pub fn stop(&mut self) -> Result<(), TestError> {
		self.inner
			.stop()
			.map_err(|error| test_error("stop offline Surfpool", error))
	}
}

/// Stream program bytecode to `surfnet_writeProgram` in bounded chunks.
fn write_program_chunks(
	rpc: &RpcClient,
	program_id: Pubkey,
	bytes: &[u8],
) -> Result<(), TestError> {
	let program = program_id.to_string();

	for (index, chunk) in bytes.chunks(PROGRAM_CHUNK_BYTES).enumerate() {
		let offset = index * PROGRAM_CHUNK_BYTES;
		rpc.send::<serde_json::Value>(
			RpcRequest::Custom {
				method: "surfnet_writeProgram",
			},
			serde_json::json!([program, hex_encode(chunk), offset]),
		)
		.map_err(|error| test_error("deploy SBF program", error))?;
	}

	Ok(())
}

/// Encode bytes as lowercase hex for Surfpool JSON-RPC cheatcodes.
fn hex_encode(bytes: &[u8]) -> String {
	let mut hex = String::with_capacity(bytes.len() * 2);
	for byte in bytes {
		let _ = write!(hex, "{byte:02x}");
	}
	hex
}

/// Extract `absoluteSlot` from a `surfnet_timeTravel` JSON-RPC response.
fn parse_time_travel_slot(response: &serde_json::Value) -> Option<u64> {
	response
		.get("absoluteSlot")
		.and_then(serde_json::Value::as_u64)
}

/// Extract program log lines from a raw `simulateTransaction` JSON response.
fn logs(response: &serde_json::Value) -> Vec<String> {
	response
		.pointer("/value/logs")
		.and_then(serde_json::Value::as_array)
		.map(|entries| {
			entries
				.iter()
				.filter_map(serde_json::Value::as_str)
				.map(str::to_owned)
				.collect::<Vec<_>>()
		})
		.unwrap_or_default()
}

fn units(response: &serde_json::Value) -> Option<u64> {
	response
		.pointer("/value/unitsConsumed")
		.and_then(serde_json::Value::as_u64)
}

fn simulation_error(response: &serde_json::Value) -> Option<serde_json::Value> {
	response
		.pointer("/value/err")
		.filter(|error| !error.is_null())
		.cloned()
}

/// Encode a signed v1 transaction in the format the runtime deserializes.
///
/// A v1 message has no serde representation — its serialization contract is
/// `wincode` — so the typed client's `Serialize`-based transport would send
/// bytes no node can parse. The message and the header-sized signature array
/// are concatenated here instead, and the result is submitted base64-encoded.
fn wire_bytes(transaction: &VersionedTransaction) -> Result<Vec<u8>, TestError> {
	let VersionedMessage::V1(message) = &transaction.message else {
		return Err(test_error(
			"encode v1 transaction",
			"transaction message is not v1",
		));
	};

	let mut wire = VersionedMessage::V1(message.clone()).serialize();
	for signature in &transaction.signatures {
		wire.extend_from_slice(signature.as_ref());
	}

	Ok(wire)
}

/// How many leading instruction-data bytes a compute-unit sample keeps.
///
/// Pina discriminators are at most eight bytes wide, so this prefix always
/// contains the whole discriminator whatever width the program declares. The
/// consumer, which knows the width from the program source, decides how many
/// of these bytes identify the instruction.
const RECORDED_DISCRIMINATOR_BYTES: usize = 8;

/// One simulated single-instruction transaction, as the compute-unit record
/// stores it.
struct ComputeUnitSample<'data> {
	/// Benchmark name of the program under measurement.
	program: &'data str,
	/// The instruction's complete data; its prefix identifies the instruction.
	data: &'data [u8],
	/// Compute units the simulation charged.
	compute_units: u64,
	/// Whether the simulated transaction succeeded. A failed transaction
	/// usually stops early, so its figure says nothing about what the
	/// instruction costs when it does its work.
	success: bool,
}

impl ComputeUnitSample<'_> {
	/// The JSON line appended to the record file.
	///
	/// `discriminator` (the first byte) stays for the benchmark harness, which
	/// keys single-byte discriminators by it. `discriminatorBytes` carries
	/// enough of the data to identify a discriminator of any width.
	fn record(&self) -> serde_json::Value {
		let prefix = &self.data[..self.data.len().min(RECORDED_DISCRIMINATOR_BYTES)];
		let discriminator_bytes = hex_encode(prefix);

		serde_json::json!({
			"program": self.program,
			"discriminator": self.data.first(),
			"discriminatorBytes": discriminator_bytes,
			"computeUnits": self.compute_units,
			"success": self.success,
		})
	}
}

fn write_compute_units_to_path(
	sample: &ComputeUnitSample<'_>,
	output: &Path,
) -> Result<(), TestError> {
	let record = sample.record();
	let _guard = BENCHMARK_RECORD_LOCK
		.lock()
		.unwrap_or_else(std::sync::PoisonError::into_inner);
	let mut file = OpenOptions::new()
		.create(true)
		.append(true)
		.open(output)
		.map_err(|error| test_error("open compute-unit record", error))?;
	serde_json::to_writer(&mut file, &record)
		.map_err(|error| test_error("write compute-unit record", error))?;
	writeln!(file).map_err(|error| test_error("write compute-unit record", error))?;

	Ok(())
}

/// Run a Surfpool start, retrying once after a retryable startup failure.
///
/// The first failure is logged to stderr so a flaky port race stays visible in
/// test output. The retry is bounded to a single extra attempt, and a second
/// failure is returned as-is. A failed start drops its [`ManagedSurfnet`]
/// before returning, so its subprocess has already been stopped and reaped
/// before the next attempt allocates fresh ports.
async fn start_with_one_retry<T, F, Fut>(mut start: F) -> Result<T, StartupError>
where
	F: FnMut() -> Fut,
	Fut: Future<Output = Result<T, StartupError>>,
{
	match start().await {
		Err(error) if is_retryable_startup_failure(&error) => {
			eprintln!(
				"pina_test: Surfpool startup failed ({error}); retrying once with fresh ports"
			);
			start().await
		}
		result => result,
	}
}

fn test_error(operation: &'static str, error: impl std::fmt::Display) -> TestError {
	TestError {
		operation,
		message: error.to_string(),
		client_error: None,
	}
}

/// Build a `TestError` carrying one instruction error, for the in-crate tests.
///
/// The public surface extracts `TransactionError` from an RPC `ClientError`,
/// which cannot be constructed cheaply, so the extraction path is exercised
/// through this narrow constructor instead.
#[cfg(test)]
fn execution_error_with(instruction_error: InstructionError) -> TestError {
	TestError {
		operation: "execute program instruction",
		message: format!("{instruction_error:?}"),
		client_error: Some(ClientError::from(TransactionError::InstructionError(
			0,
			instruction_error,
		))),
	}
}

/// Read the panic payload the standard hook would have printed.
#[cfg(test)]
fn panic_message(panic: &(dyn std::any::Any + Send)) -> String {
	panic
		.downcast_ref::<String>()
		.cloned()
		.or_else(|| panic.downcast_ref::<&str>().map(|text| (*text).to_owned()))
		.unwrap_or_default()
}

fn execution_error(error: ClientError) -> TestError {
	TestError {
		operation: "execute program instruction",
		message: error.to_string(),
		client_error: Some(error),
	}
}

/// The system program, which owns lamports and account creation.
fn system_program_id() -> Pubkey {
	Pubkey::default()
}

/// Resolve the SBF artifact the performance harness recorded for a program.
///
/// The compute-unit workflow builds every program's ELF into its own
/// `--sbf-out-dir` and hands tests a manifest (`PINA_CU_MANIFEST`) that maps
/// program ids to artifact paths, so a test that only wants to inspect the
/// artifact — rather than run it through [`ProgramTest`] — can resolve the
/// same path without knowing where the workflow chose to place it. Returns
/// `None` when the manifest is unset or has no entry for `program_id`, leaving
/// the caller free to fall back to its own lookup.
#[must_use]
pub fn benchmark_artifact(program_id: &Pubkey) -> Option<PathBuf> {
	let manifest_path = std::env::var_os("PINA_CU_MANIFEST")?;
	let manifest = std::fs::read_to_string(manifest_path).ok()?;
	benchmark_artifact_from_manifest(&manifest, program_id)
}

/// The manifest-parsing half of [`benchmark_artifact`], split out so the
/// lookup's failure modes (missing entry, malformed JSON) stay testable
/// without mutating the process environment.
fn benchmark_artifact_from_manifest(manifest: &str, program_id: &Pubkey) -> Option<PathBuf> {
	let manifest: serde_json::Value = serde_json::from_str(manifest).ok()?;
	let artifact = manifest
		.get(program_id.to_string())?
		.get("artifact")?
		.as_str()?;
	Some(PathBuf::from(artifact))
}

fn artifact_from_env(program_id: &Pubkey) -> Result<(PathBuf, Option<String>), TestError> {
	if let Some(manifest_path) = std::env::var_os("PINA_CU_MANIFEST") {
		let manifest = std::fs::read_to_string(manifest_path)
			.map_err(|error| test_error("read compute-unit manifest", error))?;
		let manifest: serde_json::Value = serde_json::from_str(&manifest)
			.map_err(|error| test_error("parse compute-unit manifest", error))?;
		let entry = manifest.get(program_id.to_string()).ok_or_else(|| {
			test_error(
				"locate SBF program artifact",
				format_args!("benchmark manifest has no entry for {program_id}"),
			)
		})?;
		let artifact = entry
			.get("artifact")
			.and_then(serde_json::Value::as_str)
			.ok_or_else(|| test_error("locate SBF program artifact", "invalid artifact entry"))?;
		let program = entry
			.get("program")
			.and_then(serde_json::Value::as_str)
			.ok_or_else(|| test_error("locate SBF program artifact", "invalid program entry"))?;

		return artifact_path(OsString::from(artifact))
			.map(|path| (path, Some(program.to_owned())));
	}

	let artifact = std::env::var_os("PINA_SBF_ARTIFACT").ok_or_else(|| {
		test_error(
			"locate SBF program artifact",
			"PINA_SBF_ARTIFACT is not set; run this test with `pina test`",
		)
	})?;

	artifact_path(artifact).map(|path| (path, std::env::var("PINA_CU_PROGRAM").ok()))
}

fn artifact_path(artifact: OsString) -> Result<PathBuf, TestError> {
	let path = PathBuf::from(artifact);

	if !path.is_file() {
		return Err(test_error(
			"locate SBF program artifact",
			format_args!("missing file: {}", path.display()),
		));
	}

	Ok(path)
}

#[cfg(test)]
mod tests {
	use super::*;

	/// A custom code matches exactly.
	#[test]
	fn custom_error_assertion_accepts_the_expected_code() {
		let error = execution_error_with(InstructionError::Custom(6000));

		assert_custom_error(&error, 6000u32);
	}

	/// A different code fails, and the message names both so the failure is
	/// diagnosable without re-running the test.
	#[test]
	fn custom_error_assertion_rejects_a_different_code() {
		let error = execution_error_with(InstructionError::Custom(6000));

		let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
			assert_custom_error(&error, 6001u32);
		}))
		.expect_err("a mismatched code must fail the assertion");
		let message = panic_message(&*panic);

		assert!(
			message.contains("6001") && message.contains("6000"),
			"the failure must name expected and actual: {message}"
		);
	}

	/// A standard `InstructionError` is reported as itself rather than being
	/// mistaken for a custom code.
	#[test]
	fn custom_error_assertion_rejects_a_standard_error() {
		let error = execution_error_with(InstructionError::InvalidArgument);

		let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
			assert_custom_error(&error, 6000u32);
		}))
		.expect_err("a non-custom error must fail the assertion");
		let message = panic_message(&*panic);

		assert!(
			message.contains("InvalidArgument"),
			"the failure must report what was actually returned: {message}"
		);
	}

	/// An error carrying no transaction detail fails with a clear message
	/// instead of silently passing.
	#[test]
	fn custom_error_assertion_requires_transaction_detail() {
		let error = test_error("execute program instruction", "no detail");

		let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
			assert_custom_error(&error, 6000u32);
		}))
		.expect_err("missing detail must fail the assertion");
		let message = panic_message(&*panic);

		assert!(
			message.contains("no transaction error"),
			"the failure must say the detail was missing: {message}"
		);
	}

	/// The framework's reserved band is matched exactly, including codes above
	/// the range a user `#[error]` enum may occupy.
	#[test]
	fn custom_error_assertion_accepts_a_reserved_code() {
		let error = execution_error_with(InstructionError::Custom(0xFFFF_FFF8));

		assert_custom_error(&error, 0xFFFF_FFF8u32);
	}

	/// Decoding through the helper yields the value the decoder produced.
	#[test]
	fn account_data_helper_passes_the_fetched_bytes_to_the_decoder() {
		let account = solana_account::Account {
			lamports: 1,
			data: vec![7, 8, 9],
			owner: Pubkey::default(),
			executable: false,
			rent_epoch: 0,
		};

		let decoded = with_account_bytes(&account, |data| Ok::<u8, u32>(data.iter().sum::<u8>()))
			.unwrap_or_else(|error| panic!("decode succeeds: {error:?}"));

		assert_eq!(decoded, 24);
	}

	/// A decoder rejection is returned as the decoder's own error type rather
	/// than being flattened into a `TestError`, so a test can assert on the
	/// exact variant the program returned.
	#[test]
	fn account_data_helper_propagates_the_decoder_error() {
		let account = solana_account::Account {
			lamports: 1,
			data: vec![0; 4],
			owner: Pubkey::default(),
			executable: false,
			rent_epoch: 0,
		};

		let error = with_account_bytes(&account, |_data| Err::<u8, u32>(9))
			.expect_err("a rejected decode must surface the program error");

		assert_eq!(error, 9u32);
	}

	#[test]
	fn preserves_error_operation_and_source() {
		let error = test_error("deploy", "missing artifact");

		assert_eq!(error.operation(), "deploy");
		assert_eq!(error.message(), "missing artifact");
		assert_eq!(error.to_string(), "deploy: missing artifact");
	}

	/// A v1 transaction carries instruction data that cannot fit a legacy one.
	///
	/// This is the property an example built for the larger limit depends on:
	/// the same signed transaction that v1 accepts is too large for the 1,232
	/// bytes a legacy transaction allows, and the wire form round-trips so a
	/// node reconstructs the signed message exactly.
	#[test]
	fn wire_bytes_exceed_the_legacy_limit_and_round_trip() {
		let payer = Keypair::new_from_array(TEST_PAYER_SEED);
		let mut data = vec![0_u8; 3_000];
		data[0] = 7;
		let instruction = Instruction::new_with_bytes(Pubkey::new_unique(), &data, Vec::new());
		let message = v1::Message::try_compile_with_config(
			&payer.pubkey(),
			&[instruction],
			solana_hash::Hash::default(),
			default_budget(),
		)
		.unwrap_or_else(|error| panic!("compile an oversized v1 message: {error}"));
		let signers: Vec<&dyn Signer> = vec![&payer];
		let transaction = VersionedTransaction::try_new(VersionedMessage::V1(message), &signers)
			.unwrap_or_else(|error| panic!("sign an oversized v1 transaction: {error}"));

		let wire = wire_bytes(&transaction)
			.unwrap_or_else(|error| panic!("encode v1 wire bytes: {error}"));
		assert!(
			1_232 < wire.len() && wire.len() <= solana_message::v1::MAX_TRANSACTION_SIZE,
			"{} bytes must exceed the legacy limit and fit the v1 one",
			wire.len()
		);

		let encoded = BASE64_STANDARD.encode(&wire);
		let decoded = BASE64_STANDARD
			.decode(&encoded)
			.unwrap_or_else(|error| panic!("base64 survives the round trip: {error}"));
		assert_eq!(decoded, wire);
	}

	#[test]
	fn historical_fixtures_preserve_golden_bytes_and_account_metas() {
		let address = Pubkey::new_unique();
		let owner = Pubkey::new_unique();
		let account =
			HistoricalAccount::new(3, address, owner, [7, 3, 1, 2, 3]).with_lamports(42_000);
		assert_eq!(account.version(), 3);
		assert_eq!(account.address(), address);
		assert_eq!(account.account().owner, owner);
		assert_eq!(account.account().data, [7, 3, 1, 2, 3]);
		assert_eq!(account.account().lamports, 42_000);

		let metas = vec![
			AccountMeta::new(address, true),
			AccountMeta::new_readonly(owner, false),
		];
		let instruction = HistoricalInstruction::new(2, [9, 2, 4, 5], metas.clone());
		assert_eq!(instruction.version(), 2);
		assert_eq!(instruction.data(), [9, 2, 4, 5]);
		assert_eq!(instruction.accounts(), metas);

		let event = HistoricalEvent::new(1, [4, 1, 8, 7]);
		assert_eq!(event.version(), 1);
		assert_eq!(event.data(), [4, 1, 8, 7]);
	}

	#[test]
	fn detects_closed_rpc_listeners() {
		let listener = std::net::TcpListener::bind("127.0.0.1:0")
			.unwrap_or_else(|error| panic!("bind probe listener: {error}"));
		let address = listener
			.local_addr()
			.unwrap_or_else(|error| panic!("read probe listener address: {error}"));
		let url = format!("http://{address}");

		assert!(!crate::surfnet::rpc_listener_is_closed(&url));

		drop(listener);

		assert!(crate::surfnet::rpc_listener_is_closed(&url));
		assert!(!crate::surfnet::rpc_listener_is_closed("not-a-url"));
	}

	#[test]
	fn builds_offline_surfpool_cli_arguments() {
		let payer = Keypair::new_from_array(TEST_PAYER_SEED).pubkey();
		let genesis = solana_hash::Hash::new_from_array([9; 32]);
		let directory = Path::new("scratch");
		let launch = crate::surfnet::SurfnetLaunch {
			executable: std::ffi::OsStr::new("surfpool"),
			ports: crate::surfnet::SurfnetPorts {
				rpc: 18899,
				ws: 18900,
				studio: 18488,
			},
			payer_pubkey: payer,
			airdrop_lamports: crate::surfnet::TEST_PAYER_AIRDROP_LAMPORTS,
			genesis_hash: Some(genesis),
			tpu_quic_port_ephemeral: true,
			features: &[
				crate::surfnet::SIMD_0449_FEATURE_ID,
				SIMD_0512_SHA512_SYSCALL_FEATURE,
			],
			directory,
			ready_timeout: std::time::Duration::from_secs(5),
		};

		let args = crate::surfnet::arguments(&launch)
			.into_iter()
			.map(|arg| arg.to_string_lossy().into_owned())
			.collect::<Vec<_>>();

		assert_eq!(
			args,
			[
				"start",
				"--offline",
				"--host",
				"127.0.0.1",
				"--no-tui",
				"--no-studio",
				"--no-deploy",
				"--disable-instruction-profiling",
				"--block-production-mode",
				"transaction",
				"--slot-time",
				"1",
				"--db",
				":memory:",
				"--airdrop",
				&payer.to_string(),
				"--airdrop-amount",
				&crate::surfnet::TEST_PAYER_AIRDROP_LAMPORTS.to_string(),
				"--port",
				"18899",
				"--ws-port",
				"18900",
				"--studio-port",
				"18488",
				"--tpu-quic-port",
				"0",
				"--genesis-hash",
				&genesis.to_string(),
				"--feature",
				crate::surfnet::SIMD_0449_FEATURE_ID,
				"--feature",
				SIMD_0512_SHA512_SYSCALL_FEATURE,
				"--log-path",
				&directory.join("logs").to_string_lossy(),
			]
		);
	}

	#[test]
	fn parses_surfpool_help_capabilities_and_missing_executable() {
		assert_eq!(
			crate::surfnet::parse_capabilities("--genesis-hash <HASH>", ""),
			crate::surfnet::SurfpoolCapabilities {
				genesis_hash: true,
				tpu_quic_port: false,
				feature_flag: false,
			}
		);
		assert_eq!(
			crate::surfnet::parse_capabilities(
				"--genesis-hash --tpu-quic-port -f, --feature <FEATURE_PUBKEY>",
				"",
			),
			crate::surfnet::SurfpoolCapabilities {
				genesis_hash: true,
				tpu_quic_port: true,
				feature_flag: true,
			}
		);
		assert_eq!(
			crate::surfnet::parse_capabilities("--features-all --disable-feature <PUBKEY>", ""),
			crate::surfnet::SurfpoolCapabilities::default()
		);
		assert_eq!(
			crate::surfnet::parse_capabilities("usage: surfpool start --features-all", ""),
			crate::surfnet::SurfpoolCapabilities::default()
		);

		let missing = std::ffi::OsStr::new("pina-test-nonexistent-surfpool-binary");
		assert!(matches!(
			crate::surfnet::probe_capabilities(missing),
			Err(StartupError::MissingExecutable { .. })
		));
	}

	#[test]
	fn resolves_surfpool_with_env_cache_then_path_precedence()
	-> Result<(), Box<dyn std::error::Error>> {
		let temp = tempfile::tempdir()?;
		let cache_root = temp.path().join("cache");
		let managed = crate::surfnet::managed_surfpool_path(&cache_root);
		let path_dir = temp.path().join("bin");
		let path_bin = path_dir.join(crate::surfnet::surfpool_binary_name());

		let managed_parent = managed
			.parent()
			.ok_or_else(|| std::io::Error::other("managed path has no parent"))?;
		std::fs::create_dir_all(managed_parent)?;
		std::fs::create_dir_all(&path_dir)?;
		std::fs::write(&managed, b"#!/bin/sh\n")?;
		std::fs::write(&path_bin, b"#!/bin/sh\n")?;
		#[cfg(unix)]
		{
			use std::os::unix::fs::PermissionsExt;
			std::fs::set_permissions(&managed, std::fs::Permissions::from_mode(0o755))?;
			std::fs::set_permissions(&path_bin, std::fs::Permissions::from_mode(0o755))?;
		}
		let path_env = std::env::join_paths([&path_dir])?;

		// 1. PINA_SURFPOOL takes precedence over managed cache and PATH.
		let env_resolved = crate::surfnet::resolve_surfpool_from(
			Some(std::ffi::OsStr::new("/custom/surfpool")),
			Some(&cache_root),
			Some(&path_env),
		)?;
		assert_eq!(
			env_resolved,
			crate::surfnet::ResolvedSurfpool {
				executable: std::ffi::OsString::from("/custom/surfpool"),
				origin: crate::surfnet::SurfpoolOrigin::EnvOverride,
			}
		);

		// 2. Managed cache takes precedence over PATH when PINA_SURFPOOL is unset/empty.
		let cache_resolved = crate::surfnet::resolve_surfpool_from(
			Some(std::ffi::OsStr::new("")),
			Some(&cache_root),
			Some(&path_env),
		)?;
		assert_eq!(
			cache_resolved,
			crate::surfnet::ResolvedSurfpool {
				executable: managed.clone().into_os_string(),
				origin: crate::surfnet::SurfpoolOrigin::ManagedCache,
			}
		);

		// 3. Removing the managed binary falls back to PATH with a warning.
		std::fs::remove_file(&managed)?;
		let path_resolved =
			crate::surfnet::resolve_surfpool_from(None, Some(&cache_root), Some(&path_env))?;
		assert_eq!(
			path_resolved,
			crate::surfnet::ResolvedSurfpool {
				executable: path_bin.clone().into_os_string(),
				origin: crate::surfnet::SurfpoolOrigin::Path,
			}
		);
		let warning = crate::surfnet::path_fallback_warning(&path_resolved.executable);
		assert!(warning.contains("PATH"), "{warning}");
		assert!(warning.contains("pina tools install surfpool"), "{warning}");
		assert!(warning.contains(SURFPOOL_VERSION), "{warning}");

		// 4. Missing everywhere yields actionable install instructions.
		let empty_path = std::env::join_paths([temp.path().join("empty")])?;
		let error =
			crate::surfnet::resolve_surfpool_from(None, Some(&cache_root), Some(&empty_path))
				.expect_err("missing everywhere must fail");
		assert!(matches!(error, StartupError::MissingSurfpool { .. }));
		assert!(!crate::surfnet::is_retryable_startup_failure(&error));
		let message = error.to_string();
		assert!(message.contains("pina tools install surfpool"), "{message}");
		assert!(message.contains("pina tools install --all"), "{message}");
		assert!(message.contains(PINA_SURFPOOL_ENV), "{message}");
		assert!(
			message.contains(&managed.display().to_string()),
			"{message}"
		);

		Ok(())
	}

	#[test]
	fn allocates_distinct_loopback_ports() {
		let ports = crate::surfnet::SurfnetPorts::allocate()
			.unwrap_or_else(|error| panic!("allocate loopback ports: {error}"));

		assert_ne!(ports.rpc, ports.ws);
		assert_ne!(ports.ws, ports.studio);
		assert_ne!(ports.rpc, ports.studio);
	}

	#[test]
	fn encodes_hex_and_parses_time_travel_slot() {
		assert_eq!(hex_encode(&[]), "");
		assert_eq!(hex_encode(&[0x00, 0x0a, 0xff]), "000aff");
		assert_eq!(
			parse_time_travel_slot(&serde_json::json!({ "absoluteSlot": 42 })),
			Some(42)
		);
		assert_eq!(parse_time_travel_slot(&serde_json::json!({})), None);
	}

	#[test]
	fn owns_offline_lifecycle_and_reports_failed_operations() {
		run(async {
			let mut surfnet = OfflineSurfnet::start()
				.await
				.unwrap_or_else(|error| panic!("start offline Surfpool test instance: {error}"));
			assert_eq!(
				surfnet.payer(),
				Keypair::new_from_array(TEST_PAYER_SEED).pubkey(),
			);

			let missing = std::env::temp_dir().join("pina-test-missing-program.so");
			let program_id = Pubkey::new_unique();
			assert!(surfnet.deploy_program(program_id, &missing).is_err());
			assert!(surfnet.program_is_executable(&program_id).is_err());

			let slot = surfnet
				.time_travel_to_slot(250)
				.unwrap_or_else(|error| panic!("time travel to slot: {error}"));
			assert!(slot >= 250, "expected slot >= 250, got {slot}");

			let invalid_instruction = Instruction::new_with_bytes(program_id, &[], Vec::new());
			assert!(surfnet.send_instruction(invalid_instruction).is_err());
			surfnet
				.stop()
				.unwrap_or_else(|error| panic!("stop offline Surfpool test instance: {error}"));
		});
	}

	#[test]
	fn upgrade_authority_changes_report_a_missing_deployment() {
		run(async {
			let mut program = ProgramTest {
				benchmark_program: None,
				default_format: TransactionFormat::V1(default_budget()),
				program_id: Pubkey::new_from_array([39; 32]),
				surfnet: OfflineSurfnet::start().await.unwrap(),
			};

			assert!(matches!(
				program.transaction_format(),
				TransactionFormat::V1(_)
			));
			program = program.with_transaction_format(TransactionFormat::Legacy);
			assert!(matches!(
				program.transaction_format(),
				TransactionFormat::Legacy
			));

			for authority in [Some(program.payer()), None] {
				let error = program
					.set_upgrade_authority(authority)
					.expect_err("a missing deployment cannot change upgrade authority");

				assert_eq!(error.operation(), "set program upgrade authority");
			}

			program.stop().unwrap();
		});
	}

	#[test]
	fn v1_multi_instruction_and_inline_cu_budget_work_on_surfpool() {
		run(async {
			let mut surfnet = OfflineSurfnet::start()
				.await
				.unwrap_or_else(|error| panic!("start offline Surfpool test instance: {error}"));
			let recipient_a = Pubkey::new_from_array([11; 32]);
			let recipient_b = Pubkey::new_from_array([12; 32]);
			let ix_a = surfnet.transfer_instruction(&recipient_a, 1_000_000);
			let ix_b = surfnet.transfer_instruction(&recipient_b, 2_000_000);

			let v1_cu = surfnet
				.simulate_compute_units_with_format(
					&[ix_a.clone(), ix_b.clone()],
					&[],
					&TransactionFormat::V1(default_budget()),
				)
				.unwrap_or_else(|error| panic!("simulate v1 multi-ix: {error}"));
			let legacy_cu = surfnet
				.simulate_compute_units(&[ix_a.clone(), ix_b.clone()], &[])
				.unwrap_or_else(|error| panic!("simulate legacy multi-ix: {error}"));
			assert_eq!(
				v1_cu, legacy_cu,
				"v1 and legacy should consume identical CUs for the same instructions"
			);

			let exact_budget = default_budget().with_compute_unit_limit(
				u32::try_from(v1_cu).unwrap_or_else(|error| panic!("fits u32: {error}")),
			);
			surfnet
				.send_instructions_with_format(
					&[ix_a, ix_b],
					&[],
					&TransactionFormat::V1(exact_budget),
				)
				.unwrap_or_else(|error| panic!("send v1 multi-ix: {error}"));

			assert_eq!(surfnet.balance(&recipient_a).unwrap(), 1_000_000);
			assert_eq!(surfnet.balance(&recipient_b).unwrap(), 2_000_000);

			surfnet
				.stop()
				.unwrap_or_else(|error| panic!("stop offline Surfpool test instance: {error}"));
		});
	}

	#[test]
	#[allow(clippy::too_many_lines)]
	fn program_test_and_surfnet_v1_helpers_cover_all_paths() {
		run(async {
			let surfnet = OfflineSurfnet::start()
				.await
				.unwrap_or_else(|error| panic!("start offline Surfpool test instance: {error}"));
			let payer = surfnet.payer();
			let v1_format = TransactionFormat::V1(default_budget());

			// Build a valid System Program Transfer instruction payload (tag 2 LE + lamports LE).
			let transfer_payload = |lamports: u64| -> Vec<u8> {
				let mut data = Vec::with_capacity(12);
				data.extend_from_slice(&2_u32.to_le_bytes());
				data.extend_from_slice(&lamports.to_le_bytes());
				data
			};
			let transfer_accounts = |from: Pubkey, to: Pubkey| {
				vec![AccountMeta::new(from, true), AccountMeta::new(to, false)]
			};

			// Exercise `OfflineSurfnet` v1 helpers directly.
			let r_sim = Pubkey::new_from_array([21; 32]);
			let logs_default = surfnet
				.simulate_program_logs(
					system_program_id(),
					&transfer_payload(1_000_000),
					transfer_accounts(payer, r_sim),
				)
				.unwrap_or_else(|error| panic!("simulate_program_logs: {error}"));
			assert!(
				logs_default
					.iter()
					.any(|line| line.contains("Program 11111111111111111111111111111111 success")),
				"unexpected simulate_program_logs output: {logs_default:?}"
			);

			let logs_formatted = surfnet
				.simulate_program_logs_with_format(
					system_program_id(),
					&transfer_payload(1_000_000),
					transfer_accounts(payer, r_sim),
					&v1_format,
				)
				.unwrap_or_else(|error| panic!("simulate_program_logs_with_format: {error}"));
			assert!(
				logs_formatted
					.iter()
					.any(|line| line.contains("Program 11111111111111111111111111111111 success")),
				"unexpected simulate_program_logs_with_format output: {logs_formatted:?}"
			);

			let logs_tx = surfnet
				.simulate_transaction_logs(
					system_program_id(),
					&transfer_payload(1_000_000),
					transfer_accounts(payer, r_sim),
					&v1_format,
				)
				.unwrap_or_else(|error| panic!("simulate_transaction_logs: {error}"));
			assert!(
				logs_tx
					.iter()
					.any(|line| line.contains("Program 11111111111111111111111111111111 success")),
				"unexpected simulate_transaction_logs output: {logs_tx:?}"
			);

			let signed = surfnet
				.sign_transaction(surfnet.transfer_instruction(&r_sim, 1_000_000), &v1_format)
				.unwrap_or_else(|error| panic!("sign_transaction: {error}"));
			assert!(matches!(signed.message, VersionedMessage::V1(_)));
			assert_eq!(signed.signatures.len(), 1);
			assert_ne!(signed.signatures[0], Signature::default());

			let r_direct = Pubkey::new_from_array([22; 32]);
			let sig_direct = surfnet
				.send_program_instruction_with_format(
					system_program_id(),
					None,
					surfnet.transfer_instruction(&r_direct, 1_000_000),
					&[],
					&v1_format,
				)
				.unwrap_or_else(|error| panic!("send_program_instruction_with_format: {error}"));
			assert_ne!(sig_direct, Signature::default());
			assert_eq!(surfnet.balance(&r_direct).unwrap(), 1_000_000);

			let r_prog_tx = Pubkey::new_from_array([23; 32]);
			let sig_prog_tx = surfnet
				.send_program_transaction(
					system_program_id(),
					None,
					&transfer_payload(1_100_000),
					transfer_accounts(payer, r_prog_tx),
					&v1_format,
				)
				.unwrap_or_else(|error| panic!("send_program_transaction: {error}"));
			assert_ne!(sig_prog_tx, Signature::default());
			assert_eq!(surfnet.balance(&r_prog_tx).unwrap(), 1_100_000);

			// Exercise compute-unit recording for non-empty vs empty instruction data.
			let temp = tempfile::tempdir().unwrap();
			let recorded_path = temp.path().join("cu.ndjson");
			let r_record = Pubkey::new_from_array([24; 32]);
			surfnet
				.send_instruction_with_signers_inner_to(
					surfnet.transfer_instruction(&r_record, 1_050_000),
					&[],
					Some("demo_prog"),
					&v1_format,
					Some(&recorded_path),
				)
				.unwrap_or_else(|error| panic!("recorded send: {error}"));
			let recorded = std::fs::read_to_string(&recorded_path).unwrap();
			assert!(
				recorded.contains("\"program\":\"demo_prog\"")
					&& recorded.contains("\"computeUnits\":150")
					&& recorded.contains("\"success\":true"),
				"unexpected CU record: {recorded}"
			);

			let empty_path = temp.path().join("empty.ndjson");
			let empty_ix = Instruction::new_with_bytes(
				system_program_id(),
				&[],
				vec![AccountMeta::new(payer, true)],
			);
			let _ = surfnet.send_instruction_with_signers_inner_to(
				empty_ix,
				&[],
				Some("demo_prog"),
				&v1_format,
				Some(&empty_path),
			);
			assert!(
				!empty_path.exists(),
				"empty instruction data must not emit a compute-unit record"
			);

			// Exercise `ProgramTest` v1 methods directly against the live Surfnet.
			let program = ProgramTest {
				benchmark_program: None,
				default_format: TransactionFormat::V1(default_budget()),
				program_id: system_program_id(),
				surfnet,
			};
			assert!(matches!(
				program.transaction_format(),
				TransactionFormat::V1(_)
			));
			let program = program.with_transaction_format(TransactionFormat::Legacy);
			assert!(matches!(
				program.transaction_format(),
				TransactionFormat::Legacy
			));
			let mut program =
				program.with_transaction_format(TransactionFormat::V1(default_budget()));
			assert!(matches!(
				program.transaction_format(),
				TransactionFormat::V1(_)
			));

			let r_pt_ix = Pubkey::new_from_array([25; 32]);
			let sig_ix = program
				.send_instruction(program.instruction(
					&transfer_payload(1_200_000),
					transfer_accounts(payer, r_pt_ix),
				))
				.unwrap_or_else(|error| panic!("ProgramTest::send_instruction: {error}"));
			assert_ne!(sig_ix, Signature::default());
			assert_eq!(program.balance(&r_pt_ix).unwrap(), 1_200_000);

			let pt_logs = program
				.simulate_logs(
					&transfer_payload(1_000_000),
					transfer_accounts(payer, r_sim),
				)
				.unwrap_or_else(|error| panic!("ProgramTest::simulate_logs: {error}"));
			assert!(
				pt_logs
					.iter()
					.any(|line| line.contains("Program 11111111111111111111111111111111 success")),
				"unexpected ProgramTest::simulate_logs output: {pt_logs:?}"
			);

			let extra_signer = Keypair::new_from_array([0x55; 32]);
			program
				.fund(&extra_signer.pubkey(), 5_000_000)
				.unwrap_or_else(|error| panic!("fund extra_signer: {error}"));
			let r_pt_signer = Pubkey::new_from_array([26; 32]);
			let sig_signer = program
				.send_with_signers(
					program.instruction(
						&transfer_payload(1_300_000),
						transfer_accounts(extra_signer.pubkey(), r_pt_signer),
					),
					&[&extra_signer],
				)
				.unwrap_or_else(|error| panic!("ProgramTest::send_with_signers: {error}"));
			assert_ne!(sig_signer, Signature::default());
			assert_eq!(program.balance(&r_pt_signer).unwrap(), 1_300_000);

			let r_pt_fmt = Pubkey::new_from_array([27; 32]);
			let sig_fmt = program
				.send_instructions_with_format(
					&[program.instruction(
						&transfer_payload(1_400_000),
						transfer_accounts(payer, r_pt_fmt),
					)],
					&[],
					&v1_format,
				)
				.unwrap_or_else(|error| {
					panic!("ProgramTest::send_instructions_with_format: {error}")
				});
			assert_ne!(sig_fmt, Signature::default());
			assert_eq!(program.balance(&r_pt_fmt).unwrap(), 1_400_000);

			let r_pt_v1 = Pubkey::new_from_array([28; 32]);
			let sig_v1 = program
				.send_instructions_v1(
					&[program.instruction(
						&transfer_payload(1_500_000),
						transfer_accounts(payer, r_pt_v1),
					)],
					&[],
					default_budget().with_compute_unit_limit(200_000),
				)
				.unwrap_or_else(|error| panic!("ProgramTest::send_instructions_v1: {error}"));
			assert_ne!(sig_v1, Signature::default());
			assert_eq!(program.balance(&r_pt_v1).unwrap(), 1_500_000);

			let cu_v1 = program
				.simulate_compute_units_with_format(
					&[program.instruction(
						&transfer_payload(1_000_000),
						transfer_accounts(payer, r_sim),
					)],
					&[],
					&v1_format,
				)
				.unwrap_or_else(|error| {
					panic!("ProgramTest::simulate_compute_units_with_format: {error}")
				});
			assert_eq!(cu_v1, 150);

			program
				.stop()
				.unwrap_or_else(|error| panic!("stop program test: {error}"));
		});
	}

	#[test]
	fn installs_historical_state_and_proves_rejected_transaction_rollback() {
		run(async {
			let mut surfnet = OfflineSurfnet::start()
				.await
				.unwrap_or_else(|error| panic!("start offline Surfpool test instance: {error}"));
			let address = Pubkey::new_unique();
			let fixture = HistoricalAccount::new(0, address, Pubkey::new_unique(), [1, 0, 2, 3, 4])
				.with_lamports(1_000_000);
			surfnet
				.install_historical_account(&fixture)
				.unwrap_or_else(|error| panic!("install historical fixture: {error}"));
			assert_eq!(
				surfnet
					.account(&address)
					.unwrap_or_else(|error| panic!("fetch historical fixture: {error}")),
				*fixture.account()
			);

			let rejected = HistoricalInstruction::new(0, [9, 0], Vec::new());
			surfnet
				.expect_historical_rejection_with_rollback(
					system_program_id(),
					&rejected,
					&[address],
					&[],
				)
				.unwrap_or_else(|error| panic!("prove rollback: {error}"));

			let snapshots = surfnet
				.snapshot_accounts(&[address])
				.unwrap_or_else(|error| panic!("snapshot fixture: {error}"));
			let changed = fixture.clone().with_lamports(2_000_000);
			surfnet
				.install_historical_account(&changed)
				.unwrap_or_else(|error| panic!("mutate historical fixture: {error}"));
			assert!(surfnet.assert_accounts_match(&snapshots).is_err());

			surfnet
				.stop()
				.unwrap_or_else(|error| panic!("stop offline Surfpool test instance: {error}"));
		});
	}

	/// The compute budget program, which sets a transaction's limits.
	const COMPUTE_BUDGET_PROGRAM: Pubkey =
		Pubkey::from_str_const("ComputeBudget111111111111111111111111111111");

	/// `ComputeBudgetInstruction::SetComputeUnitLimit(units)`.
	fn set_compute_unit_limit(units: u64) -> Instruction {
		let units = u32::try_from(units).unwrap_or_else(|error| panic!("limit fits u32: {error}"));
		let mut data = vec![2];
		data.extend_from_slice(&units.to_le_bytes());

		Instruction::new_with_bytes(COMPUTE_BUDGET_PROGRAM, &data, Vec::new())
	}

	/// `ComputeBudgetInstruction::SetComputeUnitPrice(micro_lamports)`.
	fn set_compute_unit_price(micro_lamports: u64) -> Instruction {
		let mut data = vec![3];
		data.extend_from_slice(&micro_lamports.to_le_bytes());

		Instruction::new_with_bytes(COMPUTE_BUDGET_PROGRAM, &data, Vec::new())
	}

	/// The smallest limit, at or above `floor`, a transaction carrying the
	/// limit instruction followed by `rest` succeeds with.
	///
	/// Scans upward one unit at a time from `floor`, so the answer is the exact
	/// boundary rather than a bracket.
	fn smallest_passing_limit(surfnet: &OfflineSurfnet, floor: u64, rest: &[Instruction]) -> u64 {
		for limit in floor..floor + 1_000 {
			let mut instructions = vec![set_compute_unit_limit(limit)];
			instructions.extend_from_slice(rest);

			if surfnet.simulate_compute_units(&instructions, &[]).is_ok() {
				return limit;
			}
		}

		panic!("no limit within 1,000 units of {floor} let the transaction succeed");
	}

	#[test]
	fn records_the_full_discriminator_prefix_and_the_outcome() {
		let sample = ComputeUnitSample {
			program: "counter_program",
			data: &[9, 8, 7, 6, 5, 4, 3, 2, 1, 0],
			compute_units: 1_234,
			success: false,
		};

		assert_eq!(
			sample.record(),
			serde_json::json!({
				"program": "counter_program",
				"discriminator": 9,
				"discriminatorBytes": "0908070605040302",
				"computeUnits": 1_234,
				"success": false,
			})
		);

		let short = ComputeUnitSample {
			program: "counter_program",
			data: &[1],
			compute_units: 81,
			success: true,
		};
		assert_eq!(short.record()["discriminatorBytes"], "01");
		assert_eq!(short.record()["success"], true);
	}

	/// Find, by search rather than by assumption, what a compute-budget
	/// instruction adds to a transaction's consumption.
	///
	/// A transaction's limit has to cover every instruction it carries,
	/// including the compute-budget instructions that set the limit and the
	/// priority fee. This measures one instruction alone, then finds the
	/// smallest limit that still succeeds once each compute-budget instruction
	/// is added. `pina_cli`'s `COMPUTE_BUDGET_OVERHEAD` is the sum of the two
	/// costs pinned here.
	#[test]
	fn each_compute_budget_instruction_costs_150_compute_units() {
		run(async {
			let mut surfnet = OfflineSurfnet::start()
				.await
				.unwrap_or_else(|error| panic!("start offline Surfpool test instance: {error}"));
			let recipient = Pubkey::new_from_array([7; 32]);
			let transfer = surfnet.transfer_instruction(&recipient, 1_000_000_000);
			let measured = surfnet
				.simulate_compute_units(std::slice::from_ref(&transfer), &[])
				.unwrap_or_else(|error| panic!("measure the transfer alone: {error}"));

			let with_limit = smallest_passing_limit(&surfnet, 0, std::slice::from_ref(&transfer));
			let with_limit_and_price =
				smallest_passing_limit(&surfnet, 0, &[set_compute_unit_price(1), transfer.clone()]);

			assert_eq!(with_limit - measured, 150, "SetComputeUnitLimit cost");
			assert_eq!(
				with_limit_and_price - with_limit,
				150,
				"SetComputeUnitPrice cost"
			);

			// The boundary is exact: one unit less fails with the budget
			// exhausted, and the exact limit lands the transaction.
			let error = surfnet
				.send_instructions(
					&[set_compute_unit_limit(with_limit - 1), transfer.clone()],
					&[],
				)
				.expect_err("a limit one unit short must fail");
			assert!(
				matches!(
					error.transaction_error(),
					Some(TransactionError::InstructionError(
						1,
						InstructionError::ComputationalBudgetExceeded
					))
				),
				"unexpected failure: {error}"
			);
			surfnet
				.send_instructions(&[set_compute_unit_limit(with_limit), transfer], &[])
				.unwrap_or_else(|error| panic!("the exact limit must succeed: {error}"));

			surfnet
				.stop()
				.unwrap_or_else(|error| panic!("stop offline Surfpool test instance: {error}"));
		});
	}

	#[test]
	fn simulating_a_failed_transaction_reports_its_error() {
		run(async {
			let mut surfnet = OfflineSurfnet::start()
				.await
				.unwrap_or_else(|error| panic!("start offline Surfpool test instance: {error}"));
			let invalid = Instruction::new_with_bytes(system_program_id(), &[9, 0], Vec::new());

			let error = surfnet
				.simulate_compute_units(&[invalid], &[])
				.expect_err("an invalid system instruction must fail simulation");
			assert_eq!(error.operation(), "simulate transaction");

			surfnet
				.stop()
				.unwrap_or_else(|error| panic!("stop offline Surfpool test instance: {error}"));
		});
	}

	/// Replay scripted start outcomes and count how many attempts ran.
	fn scripted_start(
		outcomes: Vec<Result<u8, StartupError>>,
	) -> (Result<u8, StartupError>, usize) {
		let outcomes = std::cell::RefCell::new(outcomes.into_iter());
		let attempts = std::cell::Cell::new(0);
		let result = run(start_with_one_retry(|| {
			attempts.set(attempts.get() + 1);
			let outcome = outcomes
				.borrow_mut()
				.next()
				.unwrap_or_else(|| panic!("start ran more often than scripted"));
			async move { outcome }
		}));

		(result, attempts.get())
	}

	/// Port-race failures leave no running instance behind and draw fresh ports
	/// on the next attempt; every other failure is final.
	#[test]
	fn only_instance_free_startup_failures_are_retryable() {
		assert!(is_retryable_startup_failure(&StartupError::Exited {
			status: "exit status: 1".into(),
			log: "AddrInUse".into(),
		}));
		assert!(is_retryable_startup_failure(&StartupError::PortAllocation(
			std::io::Error::other("bind"),
		)));
		assert!(is_retryable_startup_failure(&StartupError::PortConflict {
			port: 18899,
		}));
		assert!(!is_retryable_startup_failure(
			&StartupError::MissingExecutable {
				executable: "surfpool".into(),
			}
		));
		assert!(!is_retryable_startup_failure(&StartupError::WorkDirectory(
			std::io::Error::other("tempdir"),
		)));
		assert!(!is_retryable_startup_failure(&StartupError::Spawn(
			std::io::Error::other("spawn"),
		)));
		assert!(!is_retryable_startup_failure(&StartupError::NotReady {
			timeout: std::time::Duration::from_secs(30),
			log: "timed out".into(),
		}));
	}

	/// A successful first start runs exactly once.
	#[test]
	fn a_successful_start_is_not_repeated() {
		let (result, attempts) = scripted_start(vec![Ok(1)]);

		assert!(matches!(result, Ok(1)));
		assert_eq!(attempts, 1);
	}

	/// The port race observed in CI recovers on the second attempt.
	#[test]
	fn an_aborted_start_is_retried_once() {
		let (result, attempts) = scripted_start(vec![
			Err(StartupError::Exited {
				status: "exit status: 1".into(),
				log: "AddrInUse".into(),
			}),
			Ok(2),
		]);

		assert!(matches!(result, Ok(2)));
		assert_eq!(attempts, 2);
	}

	/// The retry is bounded: a second failure is returned, not retried again.
	#[test]
	fn a_second_startup_failure_is_returned() {
		let (result, attempts) = scripted_start(vec![
			Err(StartupError::PortConflict { port: 18899 }),
			Err(StartupError::PortAllocation(std::io::Error::other(
				"second",
			))),
		]);

		assert!(
			matches!(result, Err(StartupError::PortAllocation(error)) if error.to_string() == "second")
		);
		assert_eq!(attempts, 2);
	}

	/// A non-retryable failure is returned from the first attempt.
	#[test]
	fn a_non_retryable_failure_is_not_retried() {
		let (result, attempts) = scripted_start(vec![Err(StartupError::NotReady {
			timeout: std::time::Duration::from_secs(5),
			log: "timed out".into(),
		})]);

		assert!(matches!(result, Err(StartupError::NotReady { .. })));
		assert_eq!(attempts, 1);
	}

	/// A recorded benchmark entry resolves to the artifact path.
	#[test]
	fn a_recorded_benchmark_entry_resolves_to_the_artifact() {
		let program_id = Pubkey::new_from_array([1; 32]);
		let manifest = serde_json::json!({
			program_id.to_string(): {
				"artifact": "/artifacts/program.so",
				"program": "example_program",
			},
			Pubkey::new_from_array([2; 32]).to_string(): {
				"artifact": "/artifacts/other.so",
				"program": "other_program",
			},
		})
		.to_string();

		let resolved = benchmark_artifact_from_manifest(&manifest, &program_id);

		assert_eq!(
			resolved.as_deref(),
			Some(std::path::Path::new("/artifacts/program.so"))
		);
	}

	/// A manifest with no entry for the program resolves to `None`, and so
	/// does malformed JSON, leaving the caller free to fall back to its own
	/// lookup instead of failing.
	#[test]
	fn a_missing_entry_or_malformed_manifest_resolves_to_none() {
		let program_id = Pubkey::new_from_array([1; 32]);
		let manifest = serde_json::json!({
			Pubkey::new_from_array([2; 32]).to_string(): {
				"artifact": "/artifacts/other.so",
				"program": "other_program",
			},
		})
		.to_string();

		assert!(benchmark_artifact_from_manifest(&manifest, &program_id).is_none());
		assert!(benchmark_artifact_from_manifest("{ not json", &program_id).is_none());
	}

	#[test]
	fn program_write_chunks_stream_expected_offsets_and_bounded_sizes() {
		use std::io::Read as _;
		use std::io::Write as _;
		use std::net::TcpListener;
		use std::net::TcpStream;
		use std::sync::Arc;
		use std::sync::atomic::AtomicBool;
		use std::sync::atomic::Ordering;

		assert_eq!(PROGRAM_CHUNK_BYTES, 1_048_576);

		let listener = TcpListener::bind("127.0.0.1:0")
			.unwrap_or_else(|error| panic!("bind mock writeProgram rpc: {error}"));
		let address = listener
			.local_addr()
			.unwrap_or_else(|error| panic!("mock writeProgram addr: {error}"));
		let stop = Arc::new(AtomicBool::new(false));
		let stop_flag = Arc::clone(&stop);

		let server = std::thread::spawn(move || -> Vec<(String, usize, u64)> {
			let mut recorded = Vec::new();
			while !stop_flag.load(Ordering::Relaxed) {
				let Ok((mut stream, _)) = listener.accept() else {
					break;
				};
				if stop_flag.load(Ordering::Relaxed) {
					break;
				}
				let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(2)));
				let mut raw = Vec::new();
				let mut header_end = None;
				let mut content_length = 0_usize;
				let mut chunk = vec![0_u8; 65536];
				while let Ok(read) = stream.read(&mut chunk) {
					if read == 0 {
						break;
					}
					raw.extend_from_slice(&chunk[..read]);
					if header_end.is_none()
						&& let Some(pos) = raw.windows(4).position(|window| window == b"\r\n\r\n")
					{
						let end = pos + 4;
						header_end = Some(end);
						let headers = String::from_utf8_lossy(&raw[..end]);
						for line in headers.lines() {
							if let Some((name, value)) = line.split_once(':')
								&& name.eq_ignore_ascii_case("content-length")
							{
								content_length = value.trim().parse().unwrap_or(0);
							}
						}
					}
					if let Some(end) = header_end
						&& raw.len() >= end + content_length
					{
						break;
					}
				}
				let Some(body_start) = header_end else {
					continue;
				};
				let body = &raw[body_start..body_start + content_length];
				let payload: serde_json::Value = serde_json::from_slice(body)
					.unwrap_or_else(|error| panic!("parse json-rpc body: {error}"));
				let params = payload["params"]
					.as_array()
					.unwrap_or_else(|| panic!("missing params array: {payload}"));
				let program = params[0].as_str().unwrap_or_default().to_owned();
				let hex_len = params[1].as_str().unwrap_or_default().len();
				let offset = params[2].as_u64().unwrap_or(u64::MAX);
				recorded.push((program, hex_len, offset));

				let reply = r#"{"jsonrpc":"2.0","result":null,"id":1}"#;
				let response = format!(
					"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: \
					 {}\r\nConnection: close\r\n\r\n{reply}",
					reply.len()
				);
				let _ = stream.write_all(response.as_bytes());
				let _ = stream.flush();
			}
			recorded
		});

		let program_id = Pubkey::new_from_array([9; 32]);
		let rpc = RpcClient::new(format!("http://{address}"));
		let bytes = vec![0xab_u8; PROGRAM_CHUNK_BYTES + 16];
		let write_result = write_program_chunks(&rpc, program_id, &bytes);
		stop.store(true, Ordering::Relaxed);
		let _ = TcpStream::connect(address);
		let recorded = server
			.join()
			.unwrap_or_else(|_| panic!("mock writeProgram server panicked"));
		write_result.unwrap_or_else(|error| panic!("write_program_chunks failed: {error}"));
		assert_eq!(
			recorded,
			vec![
				(program_id.to_string(), PROGRAM_CHUNK_BYTES * 2, 0),
				(program_id.to_string(), 32, PROGRAM_CHUNK_BYTES as u64),
			]
		);
	}

	#[test]
	fn offline_surfnet_rejects_empty_artifact_time_travels_by_timestamp_and_stops_cleanly() {
		run(async {
			let mut surfnet = OfflineSurfnet::start()
				.await
				.unwrap_or_else(|error| panic!("start offline Surfpool test instance: {error}"));
			let rpc_url = surfnet.inner.rpc_url().to_owned();

			// Empty artifact is rejected before touching RPC.
			let temp = tempfile::tempdir()
				.unwrap_or_else(|error| panic!("create temp dir for empty artifact: {error}"));
			let empty_so = temp.path().join("empty.so");
			std::fs::write(&empty_so, b"")
				.unwrap_or_else(|error| panic!("write empty artifact: {error}"));
			let empty_err = surfnet
				.deploy_program(Pubkey::new_from_array([5; 32]), &empty_so)
				.expect_err("empty artifact must be rejected");
			assert_eq!(empty_err.operation(), "deploy SBF program");
			assert!(empty_err.to_string().contains("empty"), "{empty_err}");

			// Timestamp time-travel advances beyond the current slot.
			let slot = surfnet
				.time_travel_to_slot(250)
				.unwrap_or_else(|error| panic!("time travel to slot: {error}"));
			assert!(slot >= 250, "expected slot >= 250, got {slot}");
			let ts_slot = surfnet
				.time_travel_to_timestamp_millis(2_500_000_000_000)
				.unwrap_or_else(|error| panic!("time travel to timestamp: {error}"));
			assert!(
				ts_slot > slot,
				"expected timestamp slot > {slot}, got {ts_slot}"
			);

			// Explicit stop closes the RPC listener BEFORE OfflineSurfnet is dropped.
			assert!(!crate::surfnet::rpc_listener_is_closed(&rpc_url));
			surfnet
				.stop()
				.unwrap_or_else(|error| panic!("stop offline Surfpool test instance: {error}"));
			assert!(
				crate::surfnet::rpc_listener_is_closed(&rpc_url),
				"explicit stop must close RPC listener before Drop"
			);
		});
	}

	#[test]
	fn dropping_offline_surfnet_without_stop_closes_its_listener() {
		run(async {
			let rpc_url = {
				let surfnet = OfflineSurfnet::start().await.unwrap_or_else(|error| {
					panic!("start offline Surfpool test instance: {error}")
				});
				let url = surfnet.inner.rpc_url().to_owned();
				assert!(!crate::surfnet::rpc_listener_is_closed(&url));
				url
			};
			assert!(
				crate::surfnet::rpc_listener_is_closed(&rpc_url),
				"dropping OfflineSurfnet must stop Surfpool and close its RPC listener"
			);
		});
	}
}
