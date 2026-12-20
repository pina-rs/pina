//! Runtime contracts for generated, on-demand ABI migrations.
//!
//! Migration versions live immediately after an existing discriminator. The
//! framework owns these bytes. Normal generated accessors and patches do not
//! expose them.

use core::fmt::Debug;

use crate::HasDiscriminator;
use crate::IntoDiscriminator;
use crate::PinaProgramError;
use crate::ProgramError;
use crate::ProgramResult;

mod private {
	pub trait Sealed: Sized {
		fn from_u32_lossy(value: u32) -> Self;
	}

	impl Sealed for u8 {
		#[inline(always)]
		#[allow(
			clippy::cast_possible_truncation,
			reason = "callers only convert values already decoded from or bounded by u8"
		)]
		fn from_u32_lossy(value: u32) -> Self {
			value as Self
		}
	}

	impl Sealed for u16 {
		#[inline(always)]
		#[allow(
			clippy::cast_possible_truncation,
			reason = "callers only convert values already decoded from or bounded by u16"
		)]
		fn from_u32_lossy(value: u32) -> Self {
			value as Self
		}
	}

	impl Sealed for u32 {
		#[inline(always)]
		fn from_u32_lossy(value: u32) -> Self {
			value
		}
	}
}

/// Largest caller-owned migration workspace generated on the SBF stack.
///
/// `with_current_instruction_data` places the historical-normalization
/// workspace in its own stack frame, and the
/// caller's handler runs inside that frame. Generated code refuses to compile
/// beyond this bound so a migration-aware payload can never silently exhaust
/// the 4 KiB SBF stack budget.
pub const MAX_MIGRATION_WORKSPACE: usize = 1024;

/// All-ones one-byte discriminator reserved for the framework `Migrate`
/// instruction.
///
/// `#[discriminator]` rejects user variants that claim the reserved value, so
/// a program can route the reserved instruction before parsing its own
/// instruction enum:
///
/// ```rust,ignore
/// if is_migrate_instruction(data) {
///     return process_migrate(program_id, accounts, data);
/// }
/// ```
///
/// The reserved value is the all-ones value of the instruction discriminator's
/// own width, so the trigger must be the matching width too: a program with a
/// `u16` discriminator reserves `0xffff` and matches it with
/// [`is_migrate_instruction_u16`], not the one-byte [`is_migrate_instruction`],
/// which only tests a single byte. Each constant below pairs with the helper of
/// the same width. Comparing against the constant directly is also supported,
/// but a slice equality against its `to_le_bytes()` form compiles to a `memcmp`
/// call on SBF, which costs more compute than the helper's load-and-compare.
pub const MIGRATE_DISCRIMINATOR_U8: u8 = u8::MAX;

/// Two-byte reserved discriminator; see [`MIGRATE_DISCRIMINATOR_U8`]. Match it
/// with [`is_migrate_instruction_u16`].
pub const MIGRATE_DISCRIMINATOR_U16: u16 = u16::MAX;

/// Four-byte reserved discriminator; see [`MIGRATE_DISCRIMINATOR_U8`]. Match it
/// with [`is_migrate_instruction_u32`].
pub const MIGRATE_DISCRIMINATOR_U32: u32 = u32::MAX;

/// Eight-byte reserved discriminator; see [`MIGRATE_DISCRIMINATOR_U8`]. Match it
/// with [`is_migrate_instruction_u64`].
pub const MIGRATE_DISCRIMINATOR_U64: u64 = u64::MAX;

/// Whether `data` carries the reserved `Migrate` discriminator for a one-byte
/// instruction space, with an optional trailing `max_steps: u8` cap.
///
/// The comparison stays inline: a slice equality against an array compiles to
/// a `memcmp` call on SBF, and this check runs ahead of every instruction a
/// program that wires the reserved path dispatches.
#[inline]
#[must_use]
pub fn is_migrate_instruction(data: &[u8]) -> bool {
	data.len() <= 2 && data.first().copied() == Some(MIGRATE_DISCRIMINATOR_U8)
}

/// Whether `data` carries the reserved `Migrate` discriminator for a two-byte
/// instruction space, with an optional trailing `max_steps: u8` cap.
///
/// The length guard accepts `[0xff, 0xff]` and `[0xff, 0xff, max_steps]` while
/// rejecting shorter or longer payloads. Generated entrypoints select this
/// helper when the instruction discriminator's primitive is `u16`.
///
/// Like [`is_migrate_instruction`], the comparison stays inline. Comparing the
/// decoded little-endian value keeps it a load-and-compare rather than the
/// `memcmp` call a slice equality against `MIGRATE_DISCRIMINATOR_U16.to_le_bytes()`
/// would emit.
#[inline]
#[must_use]
pub fn is_migrate_instruction_u16(data: &[u8]) -> bool {
	data.len().wrapping_sub(2) <= 1
		&& u16::from_le_bytes([data[0], data[1]]) == MIGRATE_DISCRIMINATOR_U16
}

/// Whether `data` carries the reserved `Migrate` discriminator for a four-byte
/// instruction space, with an optional trailing `max_steps: u8` cap; see
/// [`is_migrate_instruction_u16`].
#[inline]
#[must_use]
pub fn is_migrate_instruction_u32(data: &[u8]) -> bool {
	data.len().wrapping_sub(4) <= 1
		&& u32::from_le_bytes([data[0], data[1], data[2], data[3]]) == MIGRATE_DISCRIMINATOR_U32
}

/// Whether `data` carries the reserved `Migrate` discriminator for an
/// eight-byte instruction space, with an optional trailing `max_steps: u8` cap;
/// see [`is_migrate_instruction_u16`].
#[inline]
#[must_use]
pub fn is_migrate_instruction_u64(data: &[u8]) -> bool {
	data.len().wrapping_sub(8) <= 1
		&& u64::from_le_bytes([
			data[0], data[1], data[2], data[3], data[4], data[5], data[6], data[7],
		]) == MIGRATE_DISCRIMINATOR_U64
}

/// Parse the optional trailing `max_steps: u8` cap from a reserved `Migrate`
/// instruction payload.
///
/// A payload containing only the `disc_len`-byte discriminator returns
/// `Ok(None)`, telling each account migration to advance up to its
/// `MigratableAccount::MAX_INLINE_STEPS`. A payload with one trailing non-zero
/// byte returns `Ok(Some(steps))`. A zero cap or unexpected payload length
/// fails closed with `InvalidInstructionData`.
#[inline]
pub fn parse_migrate_max_steps(data: &[u8], disc_len: usize) -> Result<Option<u16>, ProgramError> {
	let Some(tail) = data.get(disc_len..) else {
		return Err(ProgramError::InvalidInstructionData);
	};
	match tail {
		[] => Ok(None),
		[0] => Err(ProgramError::InvalidInstructionData),
		[steps] => Ok(Some(u16::from(*steps))),
		_ => Err(ProgramError::InvalidInstructionData),
	}
}

/// Integer encoding used by the program-wide migration version envelope.
///
/// Pina implements this trait only for `u8`, `u16`, and `u32`. A program picks
/// one encoding globally in `pina.toml`; generated code selects the matching
/// implementation for every migratable account, instruction, and event.
pub trait MigrationVersion:
	private::Sealed + Copy + Debug + Eq + Ord + Send + Sync + 'static
{
	/// Number of bytes occupied by this encoding.
	const BYTES: usize;

	/// Largest representable version, normalized to `u32`.
	const MAX: u32;

	/// Decode one little-endian version from the start of `bytes`.
	fn read_le(bytes: &[u8]) -> Result<Self, ProgramError>;

	/// Encode this version at the start of `bytes`.
	fn write_le(self, bytes: &mut [u8]) -> ProgramResult;

	/// Normalize this version for generated dispatch tables and diagnostics.
	fn into_u32(self) -> u32;

	/// Convert a generated version number into this encoding.
	fn try_from_u32(value: u32) -> Result<Self, ProgramError>;
}

macro_rules! impl_migration_version {
	($type:ty) => {
		impl MigrationVersion for $type {
			const BYTES: usize = size_of::<Self>();
			const MAX: u32 = <$type>::MAX as u32;

			#[inline(always)]
			fn read_le(bytes: &[u8]) -> Result<Self, ProgramError> {
				let source = bytes
					.get(..<Self as MigrationVersion>::BYTES)
					.ok_or(PinaProgramError::DataTooShort)?;
				let mut encoded = [0_u8; size_of::<Self>()];
				encoded.copy_from_slice(source);

				Ok(Self::from_le_bytes(encoded))
			}

			#[inline(always)]
			fn write_le(self, bytes: &mut [u8]) -> ProgramResult {
				let destination = bytes
					.get_mut(..<Self as MigrationVersion>::BYTES)
					.ok_or(PinaProgramError::DataTooShort)?;
				destination.copy_from_slice(&self.to_le_bytes());

				Ok(())
			}

			#[inline(always)]
			fn into_u32(self) -> u32 {
				u32::from(self)
			}

			#[inline(always)]
			fn try_from_u32(value: u32) -> Result<Self, ProgramError> {
				Self::try_from(value).map_err(|_| PinaProgramError::InvalidMigrationVersion.into())
			}
		}
	};
}

impl_migration_version!(u8);
impl_migration_version!(u16);
impl_migration_version!(u32);

/// Relationship between a stored version and the generated current version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoredVersion<V> {
	/// The bytes use the current representation.
	Current(V),

	/// The bytes use a known or potentially supported historical representation.
	Stale {
		/// Version read from the wire envelope.
		stored: V,
		/// Current version compiled into the program.
		current: V,
	},

	/// The bytes were written by a newer or corrupt representation.
	Future {
		/// Version read from the wire envelope.
		stored: V,
		/// Current version compiled into the program.
		current: V,
	},
}

/// Framework-owned version envelope implemented by generated code.
///
/// The version starts immediately after the discriminator. Implementations are
/// generated from the checked-in migration history; application code should not
/// implement this trait manually.
pub trait HasMigrationVersion: HasDiscriminator {
	/// Program-wide integer encoding selected in `pina.toml`.
	type Version: MigrationVersion;

	/// Current schema version generated for this wire contract.
	const CURRENT_VERSION: Self::Version;

	/// Byte offset of the version field.
	const VERSION_OFFSET: usize = <Self::Type as IntoDiscriminator>::BYTES;

	/// Total byte length of the discriminator and version envelope.
	const MIGRATION_HEADER_SIZE: usize =
		Self::VERSION_OFFSET + <Self::Version as MigrationVersion>::BYTES;

	/// Read the version without attempting to decode a payload.
	#[inline(always)]
	fn read_migration_version(data: &[u8]) -> Result<Self::Version, ProgramError> {
		let bytes = data
			.get(Self::VERSION_OFFSET..Self::MIGRATION_HEADER_SIZE)
			.ok_or(PinaProgramError::DataTooShort)?;

		Self::Version::read_le(bytes)
	}

	/// Compare stored and current versions without trying historical decoders.
	#[inline(always)]
	fn inspect_migration_version(
		data: &[u8],
	) -> Result<StoredVersion<Self::Version>, ProgramError> {
		let stored = Self::read_migration_version(data)?;
		let current = Self::CURRENT_VERSION;

		#[allow(
			clippy::comparison_chain,
			reason = "direct < / > branches avoid LLVM lowering core::cmp::Ordering into an SBF lookup table"
		)]
		if stored < current {
			Ok(StoredVersion::Stale { stored, current })
		} else if stored > current {
			Ok(StoredVersion::Future { stored, current })
		} else {
			Ok(StoredVersion::Current(stored))
		}
	}

	/// Write the generated current version into an initialized envelope.
	#[inline(always)]
	fn write_current_migration_version(data: &mut [u8]) -> ProgramResult {
		Self::write_migration_version(Self::CURRENT_VERSION, data)
	}

	/// Write one generated historical or current version into an initialized
	/// envelope.
	///
	/// Account migrations commit the destination version and immediately
	/// validate the destination representation before proceeding or returning.
	/// Application code should write only the current version through
	/// [`Self::write_current_migration_version`].
	#[inline(always)]
	fn write_migration_version(version: Self::Version, data: &mut [u8]) -> ProgramResult {
		let bytes = data
			.get_mut(Self::VERSION_OFFSET..Self::MIGRATION_HEADER_SIZE)
			.ok_or(PinaProgramError::DataTooShort)?;

		version.write_le(bytes)
	}

	/// Require bytes that already use the current representation.
	///
	/// Historical dispatch calls [`Self::inspect_migration_version`] and selects
	/// an exact generated decoder. Ordinary current-only loaders use this method
	/// to avoid interpreting stale bytes as the latest layout.
	#[inline(always)]
	fn require_current_migration_version(data: &[u8]) -> ProgramResult {
		let stored = Self::read_migration_version(data)?;
		if stored < Self::CURRENT_VERSION {
			return Err(PinaProgramError::MigrationRequired.into());
		}
		if stored > Self::CURRENT_VERSION {
			return Err(PinaProgramError::InvalidMigrationVersion.into());
		}

		Ok(())
	}
}

/// A current instruction byte slice produced by historical normalization.
#[derive(Debug, PartialEq, Eq)]
pub enum CurrentInstructionData<'source, 'workspace> {
	/// The request already used the current representation.
	Current(&'source [u8]),
	/// A historical request was rewritten into caller-owned workspace.
	Migrated(&'workspace [u8]),
}

impl CurrentInstructionData<'_, '_> {
	/// Return the exact current instruction representation.
	#[must_use]
	#[allow(
		clippy::match_same_arms,
		reason = "the variants carry independent lifetimes"
	)]
	pub const fn as_bytes(&self) -> &[u8] {
		match self {
			Self::Current(data) => data,
			Self::Migrated(data) => data,
		}
	}

	/// Return whether a historical transition ran.
	#[must_use]
	pub const fn was_migrated(&self) -> bool {
		matches!(self, Self::Migrated(_))
	}
}

/// Generated conversion contract for one migratable instruction payload.
///
/// The caller owns the workspace, so the conversion needs no allocation and
/// the runtime stays allocator-free by default.
/// Generated implementations validate one exact historical representation,
/// clear the workspace, run adjacent transitions, validate the destination,
/// and commit the current version marker last.
pub trait MigratableInstruction: HasMigrationVersion {
	/// Exact current instruction length.
	const CURRENT_SIZE: usize;

	/// Largest temporary byte region needed by any supported transition path.
	const WORKING_SIZE: usize;

	/// Maximum adjacent transitions accepted during ordinary dispatch.
	const MAX_INLINE_STEPS: u16;

	/// Rewrite one exact stale request into the workspace.
	fn migrate_stale_instruction(data: &[u8], workspace: &mut [u8]) -> ProgramResult;

	/// Validate the current representation without interpreting a stale layout.
	fn validate_current_instruction(data: &[u8]) -> ProgramResult;
}

/// Normalize current or historical instruction bytes before account parsing
/// and business logic.
///
/// Unknown and future versions fail without consulting a historical decoder.
/// The workspace is cleared before any old bytes are copied into it, preventing
/// caller-controlled residue from becoming a newly added field. The result
/// keeps the version the client wrote, so a handler can tell a converted
/// request from a current one.
pub fn normalize_instruction_data<'source, 'workspace, T>(
	data: &'source [u8],
	workspace: &'workspace mut [u8],
) -> Result<NormalizedInstruction<'source, 'workspace, T::Version>, ProgramError>
where
	T: MigratableInstruction,
{
	if !T::matches_discriminator(data) {
		return Err(ProgramError::InvalidInstructionData);
	}

	let (data, source_version) = match T::inspect_migration_version(data)? {
		StoredVersion::Current(current) => {
			T::validate_current_instruction(data)?;
			(CurrentInstructionData::Current(data), current)
		}
		StoredVersion::Future { .. } => {
			return Err(PinaProgramError::InvalidMigrationVersion.into());
		}
		StoredVersion::Stale { stored, .. } => {
			if T::WORKING_SIZE < T::CURRENT_SIZE || workspace.len() < T::WORKING_SIZE {
				return Err(PinaProgramError::MigrationWorkspaceExceeded.into());
			}
			workspace[..T::WORKING_SIZE].fill(0);
			T::migrate_stale_instruction(data, &mut workspace[..T::WORKING_SIZE])?;
			T::write_current_migration_version(&mut workspace[..T::CURRENT_SIZE])?;
			T::validate_current_instruction(&workspace[..T::CURRENT_SIZE])?;
			(
				CurrentInstructionData::Migrated(&workspace[..T::CURRENT_SIZE]),
				stored,
			)
		}
	};

	Ok(NormalizedInstruction {
		data,
		source_version,
	})
}

/// Normalize current or historical instruction bytes and invoke `handler`
/// without zero-filling the migration workspace when `data` is already at the
/// current version.
///
/// Keeping `handler` at a single call site lets LLVM inline the handler on the
/// hot current-version path without spilling accounts, while the `#[cold]`
/// `#[inline(never)]` helper isolates stale-version normalization off the hot
/// path.
#[doc(hidden)]
#[inline(always)]
pub fn __with_current_instruction_data<T, R, const WORKING_SIZE: usize>(
	data: &[u8],
	handler: impl FnOnce(&[u8], T::Version) -> Result<R, ProgramError>,
) -> Result<R, ProgramError>
where
	T: MigratableInstruction,
{
	if !T::matches_discriminator(data) {
		return Err(ProgramError::InvalidInstructionData);
	}

	let migrated: [u8; WORKING_SIZE];
	let (current_bytes, source_version) = match T::inspect_migration_version(data)? {
		StoredVersion::Current(current) => {
			T::validate_current_instruction(data)?;
			(data, current)
		}
		StoredVersion::Future { .. } => {
			return Err(PinaProgramError::InvalidMigrationVersion.into());
		}
		StoredVersion::Stale { stored, .. } => {
			migrated = migrate_stale_instruction_array::<T, WORKING_SIZE>(data)?;
			(&migrated[..T::CURRENT_SIZE], stored)
		}
	};

	handler(current_bytes, source_version)
}

#[cold]
#[inline(never)]
fn migrate_stale_instruction_array<T, const WORKING_SIZE: usize>(
	data: &[u8],
) -> Result<[u8; WORKING_SIZE], ProgramError>
where
	T: MigratableInstruction,
{
	if T::WORKING_SIZE < T::CURRENT_SIZE || WORKING_SIZE < T::WORKING_SIZE {
		return Err(PinaProgramError::MigrationWorkspaceExceeded.into());
	}

	let mut workspace = [0_u8; WORKING_SIZE];
	T::migrate_stale_instruction(data, &mut workspace[..T::WORKING_SIZE])?;
	T::write_current_migration_version(&mut workspace[..T::CURRENT_SIZE])?;
	T::validate_current_instruction(&workspace[..T::CURRENT_SIZE])?;
	Ok(workspace)
}

/// A current instruction representation paired with the version the client
/// wrote.
///
/// The bytes always use the current layout. [`Self::source_version`] tells a
/// handler whether they arrived that way, so a field a transition filled in
/// can be told apart from one the client actually sent.
#[derive(Debug, PartialEq, Eq)]
pub struct NormalizedInstruction<'source, 'workspace, V> {
	data: CurrentInstructionData<'source, 'workspace>,
	source_version: V,
}

impl<V: Copy> NormalizedInstruction<'_, '_, V> {
	/// Return the exact current instruction representation.
	#[must_use]
	pub const fn as_bytes(&self) -> &[u8] {
		self.data.as_bytes()
	}

	/// Return the version the client wrote.
	#[must_use]
	pub const fn source_version(&self) -> V {
		self.source_version
	}

	/// Return whether a historical conversion ran.
	#[must_use]
	pub const fn was_migrated(&self) -> bool {
		self.data.was_migrated()
	}
}

/// Pure plan for one adjacent account migration.
///
/// Generated planning code validates the exact historical source and owns
/// `payload`. The payload cannot borrow account data because this type has no
/// source lifetime. The executor can therefore release every account borrow
/// before rent adjustment or resize. Multi-version histories execute one plan
/// at a time inside one atomic instruction; any failure after the first
/// mutation aborts the instruction and rolls every preceding step back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountMigrationPlan<P> {
	from_version: u32,
	to_version: u32,
	target_size: usize,
	working_size: usize,
	steps: u16,
	payload: P,
}

impl<P> AccountMigrationPlan<P> {
	/// Construct a generated migration plan.
	///
	/// # Errors
	///
	/// Returns `InvalidMigrationVersion` for a non-monotonic transition or a
	/// zero-step plan.
	pub fn try_new(
		from_version: u32,
		to_version: u32,
		target_size: usize,
		steps: u16,
		payload: P,
	) -> Result<Self, ProgramError> {
		Self::try_with_working_size(
			from_version,
			to_version,
			target_size,
			target_size,
			steps,
			payload,
		)
	}

	/// Construct a plan that needs a larger temporary account-data workspace.
	///
	/// `working_size` must be at least the final `target_size`. The executor grows
	/// to this size before applying the infallible rewrite and shrinks to the
	/// target only after the rewrite completes.
	#[inline]
	pub fn try_with_working_size(
		from_version: u32,
		to_version: u32,
		target_size: usize,
		working_size: usize,
		steps: u16,
		payload: P,
	) -> Result<Self, ProgramError> {
		if from_version >= to_version || steps == 0 || working_size < target_size {
			return Err(PinaProgramError::InvalidMigrationVersion.into());
		}

		Ok(Self {
			from_version,
			to_version,
			target_size,
			working_size,
			steps,
			payload,
		})
	}

	/// Stored source version validated by the planner.
	#[must_use]
	pub const fn from_version(&self) -> u32 {
		self.from_version
	}

	/// Adjacent destination version.
	#[must_use]
	pub const fn to_version(&self) -> u32 {
		self.to_version
	}

	/// Final physical account-data length.
	#[must_use]
	pub const fn target_size(&self) -> usize {
		self.target_size
	}

	/// Largest account-data length needed while adjacent transitions run.
	#[must_use]
	pub const fn working_size(&self) -> usize {
		self.working_size
	}

	/// Number of logical adjacent transitions represented by this plan.
	#[must_use]
	pub const fn steps(&self) -> u16 {
		self.steps
	}

	/// Consume the envelope and return its generated payload.
	#[must_use]
	pub fn into_payload(self) -> P {
		self.payload
	}
}

/// Generated conversion contract for one migratable account type.
///
/// Planning is fallible and effect-free. Applying an accepted plan is
/// infallible so application code cannot catch an error after a partial rewrite
/// and continue executing. The executor still validates the final bytes before
/// committing the current version marker.
///
/// `#[account(migrations)]` also generates an immutable
/// `<Account>::try_from_bytes_versioned` accessor that borrows one exact
/// stored representation without migrating it, for accounts the current
/// transaction cannot mark writable.
pub trait MigratableAccount: HasMigrationVersion {
	/// Owned generated plan data. It must not contain account-data references.
	type Plan: 'static;

	/// Maximum number of adjacent transitions allowed during ordinary dispatch.
	const MAX_INLINE_STEPS: u16;

	/// Validate the selected historical representation and build a detached plan
	/// for its immediate successor.
	fn plan_migration(data: &[u8]) -> Result<AccountMigrationPlan<Self::Plan>, ProgramError>;

	/// Validate the selected historical representation and build a detached plan
	/// advancing up to `max_steps` logical transitions (at least one).
	///
	/// Generated implementations with consecutive automatic fixed transitions
	/// collapse runs within `max_steps` into one direct in-place rewrite,
	/// skipping redundant intermediate resizes and validations.
	fn plan_migration_bounded(
		data: &[u8],
		max_steps: u16,
	) -> Result<AccountMigrationPlan<Self::Plan>, ProgramError> {
		let _ = max_steps;
		Self::plan_migration(data)
	}

	/// Rewrite `destination` according to a successfully preflighted plan.
	fn apply_migration(plan: Self::Plan, destination: &mut [u8]);

	/// Validate an exact generated destination representation without requiring
	/// its version bytes to have been committed yet.
	fn validate_migration_destination(version: u32, data: &[u8]) -> ProgramResult;

	/// Validate the complete current representation, including the committed
	/// version envelope.
	#[inline(always)]
	fn validate_current_migration(data: &[u8]) -> ProgramResult {
		Self::require_current_migration_version(data)?;
		Self::validate_migration_destination(Self::CURRENT_VERSION.into_u32(), data)
	}
}

/// Result of an on-demand account migration attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountMigrationOutcome<V> {
	/// The account was already current and passed current-layout validation.
	AlreadyCurrent {
		/// Current version read from the account.
		version: V,
	},

	/// The account reached the generated current representation.
	Migrated {
		/// Historical version read before mutation.
		from: V,
		/// Current version written after destination validation.
		to: V,
		/// Logical transitions represented by the generated plan.
		steps: u16,
	},

	/// The account advanced through a bounded chunk of transitions and stopped
	/// at a valid intermediate version below `current`.
	///
	/// Subsequent `Migrate` calls continue from `to` until the account reaches
	/// `current`.
	PartiallyMigrated {
		/// Historical version read before mutation.
		from: V,
		/// Validated intermediate version committed on chain.
		to: V,
		/// Current version compiled into the program.
		current: V,
		/// Logical transitions executed in this chunk.
		steps: u16,
	},
}

/// Typed destination writer passed to compact manual account transitions.
///
/// Wraps the resized destination slice so a manual transition writes fields
/// through the generated `*Patch` type while the framework preserves the
/// account's discriminator bytes and verifies the exact planned length.
#[cfg(feature = "compact")]
pub struct CompactMigrationWriter<'a, T: crate::PinaPodCompact> {
	destination: &'a mut [u8],
	discriminator: &'a [u8],
	_marker: core::marker::PhantomData<T>,
}

#[cfg(feature = "compact")]
impl<'a, T: crate::PinaPodCompact> CompactMigrationWriter<'a, T> {
	/// Create a writer targeting `destination` and preserving `discriminator`.
	#[doc(hidden)]
	#[inline]
	#[must_use]
	pub fn new(destination: &'a mut [u8], discriminator: &'a [u8]) -> Self {
		Self {
			destination,
			discriminator,
			_marker: core::marker::PhantomData,
		}
	}

	/// Initialize the destination representation from a generated `PinaPod`
	/// patch and restore the leading discriminator bytes.
	///
	/// Any trailing bytes past the active encoded length are zeroed so callers
	/// that reserve spare capacity (for example `To::MAX_SIZE`) leave a clean
	/// compact buffer.
	///
	/// # Errors
	///
	/// Propagates any [`crate::PinaPodError`] from `patch.initialize`, or
	/// returns [`crate::PinaPodError::InvalidLength`] (zeroing the buffer) when
	/// the encoded length exceeds the planned destination slice or is shorter
	/// than the discriminator.
	#[inline]
	pub fn write<P: crate::PinaPodPatch<T>>(
		&mut self,
		patch: P,
	) -> Result<usize, crate::PinaPodError> {
		let encoded = patch.initialize(self.destination)?;
		if encoded > self.destination.len() || self.discriminator.len() > encoded {
			self.destination.fill(0);
			return Err(crate::PinaPodError::InvalidLength);
		}
		self.destination[encoded..].fill(0);
		self.destination[..self.discriminator.len()].copy_from_slice(self.discriminator);
		Ok(encoded)
	}
}

/// Decode a little-endian migration version of width `bytes` (`1`, `2`, or `4`)
/// starting at `offset` in `data`.
#[cfg(any(feature = "account-resize", test))]
#[inline]
pub(crate) fn read_version_le(data: &[u8], offset: usize, bytes: u8) -> Result<u32, ProgramError> {
	match bytes {
		1 => {
			data.get(offset)
				.copied()
				.map(u32::from)
				.ok_or_else(|| PinaProgramError::DataTooShort.into())
		}
		2 => {
			let slice = data
				.get(offset..offset.saturating_add(2))
				.ok_or(PinaProgramError::DataTooShort)?;
			Ok(u32::from(u16::from_le_bytes([slice[0], slice[1]])))
		}
		_ => {
			let slice = data
				.get(offset..offset.saturating_add(4))
				.ok_or(PinaProgramError::DataTooShort)?;
			Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
		}
	}
}

/// Validate the reserved `Migrate` instruction account layout:
/// `[payer, systemProgram, ...migratable]`.
///
/// Shared between [`__validate_migrate_request_v0`] and [`MigrateContext::new`]
/// so v0-only programs do not need the `account-resize` feature and multi-version
/// programs share one copy of the validation loop.
fn validate_migrate_accounts_layout<'account>(
	program_id: &'account crate::Address,
	accounts: &'account mut [crate::AccountView],
) -> Result<
	(
		Option<&'account crate::AccountView>,
		&'account mut [crate::AccountView],
	),
	ProgramError,
> {
	use crate::AccountInfoValidation;

	let Some((payer, rest)) = accounts.split_first_mut() else {
		return Err(ProgramError::NotEnoughAccountKeys);
	};
	// Slot 1 is the system program: rent transfers invoke it, so the runtime
	// requires it in the instruction's account list.
	let Some((system_program, migratable)) = rest.split_first_mut() else {
		return Err(ProgramError::NotEnoughAccountKeys);
	};
	system_program.assert_address(&crate::system::ID)?;
	// The program-address filler marks an absent payer. A present payer must
	// be writable because it is the only account that can fund a rent deficit.
	let payer = if payer.address() == program_id {
		None
	} else {
		payer.assert_writable()?;
		Some(&*payer)
	};
	for (position, account) in migratable.iter().enumerate() {
		if account.address() == program_id {
			continue;
		}
		if payer.is_some_and(|payer| payer.address() == account.address()) {
			return Err(PinaProgramError::DuplicateMutableAccount.into());
		}
		crate::impls::validate_writable(*account)?;
		crate::impls::validate_owner(*account, program_id)?;
		// The same account may appear once: a second slot would let one
		// invocation mutate shared bytes twice.
		if migratable
			.iter()
			.skip(position + 1)
			.any(|other| other.address() == account.address())
		{
			return Err(PinaProgramError::DuplicateMutableAccount.into());
		}
	}

	Ok((payer, migratable))
}

#[cfg(feature = "account-resize")]
#[inline]
fn matches_disc_le(bytes: &[u8], disc_le: u64, disc_len: u8) -> bool {
	match disc_len {
		1 => bytes.first().copied().map(u64::from) == Some(disc_le),
		2 => {
			bytes
				.get(..2)
				.is_some_and(|slice| u64::from(u16::from_le_bytes([slice[0], slice[1]])) == disc_le)
		}
		4 => {
			bytes.get(..4).is_some_and(|slice| {
				u64::from(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]])) == disc_le
			})
		}
		8 => {
			bytes.get(..8).is_some_and(|slice| {
				u64::from_le_bytes([
					slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
				]) == disc_le
			})
		}
		_ => {
			let len = usize::from(disc_len);
			let expected = disc_le.to_le_bytes();
			expected
				.get(..len)
				.is_some_and(|prefix| bytes.get(..len) == Some(prefix))
		}
	}
}

/// Validate the reserved `Migrate` instruction header and account layout for
/// programs whose migratable accounts are all at version `0`, returning the
/// migratable account slice (`accounts[2..]`).
///
/// Lives outside `#[cfg(feature = "account-resize")]` so v0-only programs keep
/// the exact `Migrate` wire and client contract without enabling
/// `account-resize` or linking `Rent::get`, `SystemTransfer`, `resize`, or the
/// multi-step migration executor.
#[doc(hidden)]
#[inline(always)]
pub fn __validate_migrate_request_v0<'account>(
	program_id: &'account crate::Address,
	expected_program_id: Option<&crate::Address>,
	accounts: &'account mut [crate::AccountView],
	data: &[u8],
	disc_bytes: usize,
) -> Result<&'account [crate::AccountView], ProgramError> {
	if let Some(expected) = expected_program_id
		&& pinocchio::hint::unlikely(program_id.ne(expected))
	{
		return Err(ProgramError::IncorrectProgramId);
	}

	let _max_steps = parse_migrate_max_steps(data, disc_bytes)?;
	let (_payer, migratable) = validate_migrate_accounts_layout(program_id, accounts)?;
	Ok(&*migratable)
}

#[cfg(feature = "account-resize")]
mod executor {
	use pinocchio::Resize;
	use pinocchio::cpi::Signer;
	use pinocchio::sysvars::Sysvar;
	use pinocchio::sysvars::rent::Rent;
	use pinocchio_system::instructions::Transfer as SystemTransfer;

	use super::AccountMigrationOutcome;
	use super::MigratableAccount;
	use super::MigrationVersion;
	use super::matches_disc_le;
	use super::parse_migrate_max_steps;
	use super::read_version_le;
	use super::validate_migrate_accounts_layout;
	use crate::AccountInfoValidation;
	use crate::AccountView;
	use crate::Address;
	use crate::MAX_PERMITTED_DATA_INCREASE;
	use crate::PinaProgramError;
	use crate::ProgramError;
	use crate::ProgramResult;

	#[cold]
	#[inline(never)]
	#[allow(
		clippy::needless_pass_by_value,
		reason = "the divergent boundary owns the error passed from either return branch"
	)]
	fn abort_after_mutation(error: ProgramError) -> ! {
		#[cfg(any(target_os = "solana", target_arch = "bpf"))]
		{
			let _ = error;
			panic!("account migration invariant failed after mutation")
		}

		#[cfg(not(any(target_os = "solana", target_arch = "bpf")))]
		{
			panic!("account migration invariant failed after mutation: {error:?}")
		}
	}

	fn finish_after_mutation<T>(result: Result<T, ProgramError>) -> T {
		match result {
			Ok(value) => value,
			Err(error) => abort_after_mutation(error),
		}
	}

	/// Shared state for one in-flight account migration.
	struct MigrationCtx<'account, 'payer, 'signers> {
		account: &'account mut AccountView,
		payer: Option<&'payer AccountView>,
		signers: &'signers [Signer<'signers, 'signers>],
		#[cfg(test)]
		rent: Option<Rent>,
		/// Caller-declared ceiling on the lamports this migration may transfer.
		///
		/// Zero permits no payer transfers. Normalize the public optional budget
		/// before entering the migration loop.
		max_lamports: u64,
		original_size: usize,
		transferred: u64,
		from: u32,
	}

	/// Type-erased metadata extracted from an [`super::AccountMigrationPlan`].
	#[derive(Clone, Copy)]
	struct PlannedStepMeta {
		from: u32,
		to: u32,
		steps: u16,
		target_size: usize,
		working_size: usize,
	}

	/// Non-generic runner passed into a contract's single-step callback so
	/// `T::Plan` stays typed on the stack (zero `unsafe`) while all preflight,
	/// rent, transfer, and working-buffer preparation compiles once across all
	/// migratable account types.
	#[doc(hidden)]
	pub struct MigrationStepRunner<'a, 'account, 'payer, 'signers> {
		ctx: &'a mut MigrationCtx<'account, 'payer, 'signers>,
		ops: &'a MigrateOps,
		target_version: u32,
		is_first_step: bool,
	}

	impl MigrationStepRunner<'_, '_, '_, '_> {
		#[inline]
		fn remaining_steps(&self) -> u16 {
			#[allow(
				clippy::cast_possible_truncation,
				reason = "invoke_ops bounds `target_version - ctx.from` by `MAX_INLINE_STEPS <= u16::MAX` or `max_steps: u16`"
			)]
			{
				(self.target_version - self.ctx.from) as u16
			}
		}

		#[inline]
		fn gate_result<R>(&self, result: Result<R, ProgramError>) -> Result<R, ProgramError> {
			if self.is_first_step {
				result
			} else {
				Ok(finish_after_mutation(result))
			}
		}

		/// Validate a planned step's version bounds, growth limit, rent budget,
		/// and funding payer, then apply its first effect (catchable on the
		/// first step) and prepare the working buffer.
		///
		/// Returns `allocated_working_size` for post-apply shrink checks.
		#[inline(never)]
		fn preflight_and_prepare(&mut self, meta: &PlannedStepMeta) -> Result<usize, ProgramError> {
			let header_size = self.ops.header_size;
			let preflight = (|| {
				if meta.from != self.ctx.from
					|| meta.to > self.target_version
					|| meta.to - self.ctx.from != u32::from(meta.steps)
					|| meta.target_size < header_size
				{
					return Err(PinaProgramError::MigrationUnavailable.into());
				}

				let current_size = self.ctx.account.data_len();
				let allocated_working_size = current_size.max(meta.working_size);
				if allocated_working_size
					.checked_sub(self.ctx.original_size)
					.is_some_and(|growth| growth > MAX_PERMITTED_DATA_INCREASE)
				{
					return Err(PinaProgramError::MigrationAccountGrowthExceeded.into());
				}

				let funding = if meta.working_size > current_size {
					#[cfg(test)]
					let rent = match self.ctx.rent {
						Some(rent) => rent,
						None => Rent::get()?,
					};
					#[cfg(not(test))]
					let rent = Rent::get()?;
					let target_minimum = rent.try_minimum_balance(meta.working_size)?;
					target_minimum.saturating_sub(self.ctx.account.lamports())
				} else {
					0
				};
				let next_transferred = self.ctx.transferred.checked_add(funding);
				// Growth limits bound new bytes, not the existing account's
				// rent deficit. Funding therefore requires an explicit ceiling
				// even for one-byte growth.
				if next_transferred.is_none_or(|total| total > self.ctx.max_lamports) {
					return Err(PinaProgramError::MigrationLamportBudgetExceeded.into());
				}
				// Account for the planned funding up front so the post-mutation
				// tail carries no budget bookkeeping after the transfer call:
				// on the host the transfer CPI can never succeed, and any
				// statement after it would be unreachable in coverage.
				// `apply_first_effect` rolls this back when the first step
				// fails before producing an effect.
				self.ctx.transferred = next_transferred.unwrap_or(u64::MAX);

				if funding > 0 {
					let payer = self
						.ctx
						.payer
						.ok_or_else(|| ProgramError::from(PinaProgramError::MigrationRequired))?;
					validate_funding_payer(payer, self.ctx.account, !self.ctx.signers.is_empty())?;
				}

				Ok((allocated_working_size, funding))
			})();
			let (allocated_working_size, mut funding) = self.gate_result(preflight)?;

			if self.is_first_step {
				self.ctx
					.apply_first_effect(&mut funding, meta.working_size)?;
			}
			self.ctx.prepare_working_buffer(funding, meta.working_size);

			Ok(allocated_working_size)
		}
	}

	/// Compile-time-constant operation metadata for one [`MigratableAccount`]
	/// contract.
	///
	/// Stored in `.rodata` both inline inside [`MigrateVtable`] and via
	/// `const` promotion in [`MigrateAccount::invoke_signed`], avoiding runtime
	/// stack vtable construction at every inline migration call site.
	#[derive(Clone, Copy)]
	pub(super) struct MigrateOps {
		/// Byte length of the discriminator (`1`, `2`, `4`, or `8`).
		pub(super) disc_len: u8,
		/// Byte offset of the version envelope immediately after the discriminator.
		pub(super) version_offset: usize,
		/// Byte width of the version integer (`1`, `2`, or `4`).
		pub(super) version_bytes: u8,
		/// Total byte length of discriminator + version header.
		pub(super) header_size: usize,
		/// Maximum adjacent versions migrated inline without an explicit cap.
		pub(super) max_inline_steps: u16,
		/// Validates the complete current representation.
		pub(super) validate_current: fn(&[u8]) -> ProgramResult,
		/// Executes one planned step for `T`; `None` for v0-only contracts so
		/// they link no plan/apply code in mixed migration rosters.
		pub(super) run_one_step:
			Option<fn(&mut MigrationStepRunner<'_, '_, '_, '_>) -> ProgramResult>,
	}

	/// Type-erased vtable for one [`MigratableAccount`] contract.
	///
	/// Placed directly in `.rodata` by `#[discriminator(entrypoint)]` and
	/// consumed by [`__dispatch_migrate_table`], so every program compiles only
	/// one copy of the migration executor regardless of how many migratable
	/// accounts it defines.
	#[doc(hidden)]
	#[derive(Clone, Copy)]
	pub struct MigrateVtable {
		/// Little-endian discriminator value (active prefix is `..ops.disc_len`).
		pub(super) disc_le: u64,
		/// Current schema version compiled into the program.
		pub(super) current_version: u32,
		/// Compile-time-constant operations and layout offsets.
		pub(super) ops: MigrateOps,
	}

	fn run_one_step_for<T: MigratableAccount>(
		runner: &mut MigrationStepRunner<'_, '_, '_, '_>,
	) -> ProgramResult {
		let remaining_steps = runner.remaining_steps();
		let plan = runner.gate_result(
			runner
				.ctx
				.account
				.try_borrow()
				.and_then(|data| T::plan_migration_bounded(&data, remaining_steps)),
		)?;

		let meta = PlannedStepMeta {
			from: plan.from_version(),
			to: plan.to_version(),
			steps: plan.steps(),
			target_size: plan.target_size(),
			working_size: plan.working_size(),
		};
		let payload = plan.into_payload();
		let allocated_working_size = runner.preflight_and_prepare(&meta)?;

		let mut data = finish_after_mutation(runner.ctx.account.try_borrow_mut());
		T::apply_migration(payload, &mut data);
		if allocated_working_size.saturating_sub(meta.target_size) != 0 {
			drop(data);
			finish_after_mutation(runner.ctx.account.resize(meta.target_size));
			data = finish_after_mutation(runner.ctx.account.try_borrow_mut());
		}
		finish_after_mutation(T::write_migration_version(
			<T::Version as super::private::Sealed>::from_u32_lossy(meta.to),
			&mut data,
		));
		if meta.to == T::CURRENT_VERSION.into_u32() {
			finish_after_mutation(T::validate_current_migration(&data));
		} else {
			finish_after_mutation(T::validate_migration_destination(meta.to, &data));
		}
		runner.ctx.from = meta.to;

		Ok(())
	}

	#[inline(always)]
	#[allow(
		clippy::cast_possible_truncation,
		reason = "Solana account discriminators are <= 8 bytes and migration version widths are <= 4 bytes"
	)]
	fn static_ops_for<T: MigratableAccount>() -> &'static MigrateOps {
		const {
			&MigrateOps {
				disc_len: <T::Type as crate::IntoDiscriminator>::BYTES as u8,
				version_offset: T::VERSION_OFFSET,
				version_bytes: <T::Version as MigrationVersion>::BYTES as u8,
				header_size: T::MIGRATION_HEADER_SIZE,
				max_inline_steps: T::MAX_INLINE_STEPS,
				validate_current: T::validate_current_migration,
				run_one_step: Some(run_one_step_for::<T>),
			}
		}
	}

	#[inline(always)]
	fn disc_le_u64_for<T: MigratableAccount>() -> u64 {
		let mut disc_le = [0_u8; 8];
		let disc_len = <T::Type as crate::IntoDiscriminator>::BYTES;
		T::write_discriminator(&mut disc_le[..disc_len]);
		u64::from_le_bytes(disc_le)
	}

	/// Build a compile-time [`MigrateVtable`] for contract `T` placed directly
	/// in `.rodata` by `#[discriminator(entrypoint)]`.
	#[doc(hidden)]
	#[inline(always)]
	#[must_use]
	#[allow(
		clippy::cast_possible_truncation,
		reason = "Solana account discriminators are <= 8 bytes and migration version widths are <= 4 bytes"
	)]
	pub const fn __migrate_vtable_for_const<T: MigratableAccount>(
		disc_value: u64,
		current_version: u32,
	) -> MigrateVtable {
		MigrateVtable {
			disc_le: disc_value,
			current_version,
			ops: MigrateOps {
				disc_len: <T::Type as crate::IntoDiscriminator>::BYTES as u8,
				version_offset: T::VERSION_OFFSET,
				version_bytes: <T::Version as MigrationVersion>::BYTES as u8,
				header_size: T::MIGRATION_HEADER_SIZE,
				max_inline_steps: T::MAX_INLINE_STEPS,
				validate_current: T::validate_current_migration,
				run_one_step: if current_version == 0 {
					None
				} else {
					Some(run_one_step_for::<T>)
				},
			},
		}
	}

	pub(super) enum ErasedMigrationOutcome {
		AlreadyCurrent {
			version: u32,
		},
		Migrated {
			from: u32,
			to: u32,
			steps: u16,
		},
		PartiallyMigrated {
			from: u32,
			to: u32,
			current: u32,
			steps: u16,
		},
	}

	impl ErasedMigrationOutcome {
		#[inline(always)]
		fn into_typed<V: MigrationVersion>(self) -> AccountMigrationOutcome<V> {
			match self {
				Self::AlreadyCurrent { version } => {
					AccountMigrationOutcome::AlreadyCurrent {
						version: V::from_u32_lossy(version),
					}
				}
				Self::Migrated { from, to, steps } => {
					AccountMigrationOutcome::Migrated {
						from: V::from_u32_lossy(from),
						to: V::from_u32_lossy(to),
						steps,
					}
				}
				Self::PartiallyMigrated {
					from,
					to,
					current,
					steps,
				} => {
					AccountMigrationOutcome::PartiallyMigrated {
						from: V::from_u32_lossy(from),
						to: V::from_u32_lossy(to),
						current: V::from_u32_lossy(current),
						steps,
					}
				}
			}
		}
	}

	impl MigrationCtx<'_, '_, '_> {
		/// Execute one planned rent transfer. Only reachable after the first
		/// effect, so a failure aborts the instruction.
		fn execute_funding_transfer(&mut self, funding: u64) -> ProgramResult {
			let payer = self.payer.expect("planned transfer validated the payer");
			SystemTransfer {
				from: payer,
				to: self.account,
				lamports: funding,
			}
			.invoke_signed(self.signers)
		}

		#[inline]
		fn prepare_working_buffer(&mut self, funding: u64, working_size: usize) {
			if funding > 0 {
				finish_after_mutation(self.execute_funding_transfer(funding));
			}
			if working_size.saturating_sub(self.account.data_len()) != 0 {
				// `pinocchio`'s `AccountView::resize` zero-fills every newly grown byte,
				// so a transition that skips an added field commits zeros rather than
				// realloc residue without needing a second pass over the tail.
				finish_after_mutation(self.account.resize(working_size));
			}
		}

		#[inline]
		fn apply_first_effect(&mut self, funding: &mut u64, working_size: usize) -> ProgramResult {
			if *funding > 0 {
				// The transfer is the first effect; its failure leaves the
				// account untouched and stays catchable, so the planned
				// funding is rolled back. Everything after it runs through
				// the aborting tail.
				if let Err(error) = self.execute_funding_transfer(*funding) {
					self.transferred = self.transferred.saturating_sub(*funding);
					return Err(error);
				}
				*funding = 0;
			} else if working_size > self.account.data_len() {
				// The resize is the first effect; its failure also leaves the
				// account untouched, and `AccountView::resize` zero-fills the
				// newly grown bytes before returning.
				self.account.resize(working_size)?;
			}

			Ok(())
		}
	}

	#[allow(
		clippy::trivially_copy_pass_by_ref,
		reason = "validation consistently receives borrowed account handles"
	)]
	pub(super) fn validate_funding_payer(
		payer: &AccountView,
		account: &AccountView,
		may_sign_as_pda: bool,
	) -> ProgramResult {
		payer.assert_writable()?;
		if payer.address() == account.address() {
			return Err(PinaProgramError::DuplicateMutableAccount.into());
		}
		if !may_sign_as_pda {
			payer.assert_signer()?;
		}

		Ok(())
	}

	/// Execute a generated account migration without refunding surplus lamports.
	///
	/// The planner validates historical bytes while they are immutably borrowed.
	/// The borrow ends before funding, resize, and rewrite. Growth uses `payer`
	/// only for the rent deficit and never charges more than `max_lamports`.
	/// Shrinkage retains every lamport in the migrated account. Preflight failures
	/// return normally. An invariant failure after the first successful mutation
	/// aborts the instruction so application code cannot catch it and commit a
	/// partial migration.
	#[must_use = "account migration has no effect until invoke or invoke_signed is called"]
	pub struct MigrateAccount<'account, 'payer, 'address> {
		/// Program-owned account to inspect and, when stale, migrate.
		pub account: &'account mut AccountView,

		/// Optional signer that may fund a rent deficit during growth.
		pub payer: Option<&'payer AccountView>,

		/// Executing program ID used to validate account ownership.
		pub program_id: &'address Address,

		/// Ceiling on the lamports this invocation may transfer from `payer`.
		///
		/// `None` permits no payer transfers, like `Some(0)`. Migrations that
		/// need no additional rent can still run without a declared budget.
		pub max_lamports: Option<u64>,
	}

	impl MigrateAccount<'_, '_, '_> {
		/// Migrate all the way to `T::CURRENT_VERSION` using transaction-level
		/// signatures.
		///
		/// Returns `MigrationUnavailable` when the account is more than
		/// `T::MAX_INLINE_STEPS` versions behind `T::CURRENT_VERSION`; use
		/// [`Self::invoke_chunked`] or the reserved `Migrate` instruction to
		/// advance such accounts across multiple transactions.
		#[inline(always)]
		pub fn invoke<T>(&mut self) -> Result<AccountMigrationOutcome<T::Version>, ProgramError>
		where
			T: MigratableAccount,
		{
			self.invoke_signed::<T>(&[])
		}

		/// Migrate all the way to `T::CURRENT_VERSION` with additional PDA
		/// signer seeds for the configured payer.
		#[inline(always)]
		pub fn invoke_signed<T>(
			&mut self,
			signers: &[Signer<'_, '_>],
		) -> Result<AccountMigrationOutcome<T::Version>, ProgramError>
		where
			T: MigratableAccount,
		{
			self.invoke_ops(
				static_ops_for::<T>(),
				disc_le_u64_for::<T>(),
				T::CURRENT_VERSION.into_u32(),
				signers,
				#[cfg(test)]
				None,
				None,
				false,
			)
			.map(ErasedMigrationOutcome::into_typed)
		}

		/// Advance at most `max_steps` adjacent transitions using
		/// transaction-level signatures, committing a valid intermediate version
		/// when the account remains behind `T::CURRENT_VERSION`.
		#[inline(always)]
		pub fn invoke_chunked<T>(
			&mut self,
			max_steps: u16,
		) -> Result<AccountMigrationOutcome<T::Version>, ProgramError>
		where
			T: MigratableAccount,
		{
			self.invoke_signed_chunked::<T>(&[], max_steps)
		}

		/// Advance at most `max_steps` adjacent transitions with PDA signer
		/// seeds, committing a valid intermediate version when the account
		/// remains behind `T::CURRENT_VERSION`.
		#[inline(always)]
		pub fn invoke_signed_chunked<T>(
			&mut self,
			signers: &[Signer<'_, '_>],
			max_steps: u16,
		) -> Result<AccountMigrationOutcome<T::Version>, ProgramError>
		where
			T: MigratableAccount,
		{
			self.invoke_ops(
				static_ops_for::<T>(),
				disc_le_u64_for::<T>(),
				T::CURRENT_VERSION.into_u32(),
				signers,
				#[cfg(test)]
				None,
				Some(max_steps),
				false,
			)
			.map(ErasedMigrationOutcome::into_typed)
		}

		#[cfg(test)]
		pub(super) fn invoke_with_rent<T>(
			&mut self,
			rent: Rent,
		) -> Result<AccountMigrationOutcome<T::Version>, ProgramError>
		where
			T: MigratableAccount,
		{
			self.invoke_ops(
				static_ops_for::<T>(),
				disc_le_u64_for::<T>(),
				T::CURRENT_VERSION.into_u32(),
				&[],
				Some(rent),
				None,
				false,
			)
			.map(ErasedMigrationOutcome::into_typed)
		}

		#[cfg(test)]
		pub(super) fn invoke_signed_with_rent<T>(
			&mut self,
			signers: &[Signer<'_, '_>],
			rent: Rent,
		) -> Result<AccountMigrationOutcome<T::Version>, ProgramError>
		where
			T: MigratableAccount,
		{
			self.invoke_ops(
				static_ops_for::<T>(),
				disc_le_u64_for::<T>(),
				T::CURRENT_VERSION.into_u32(),
				signers,
				Some(rent),
				None,
				false,
			)
			.map(ErasedMigrationOutcome::into_typed)
		}

		#[cfg(test)]
		pub(super) fn invoke_chunked_with_rent<T>(
			&mut self,
			rent: Rent,
			max_steps: u16,
		) -> Result<AccountMigrationOutcome<T::Version>, ProgramError>
		where
			T: MigratableAccount,
		{
			self.invoke_ops(
				static_ops_for::<T>(),
				disc_le_u64_for::<T>(),
				T::CURRENT_VERSION.into_u32(),
				&[],
				Some(rent),
				Some(max_steps),
				false,
			)
			.map(ErasedMigrationOutcome::into_typed)
		}

		#[inline(never)]
		#[allow(
			clippy::too_many_arguments,
			reason = "internal type-erased migration dispatch boundary"
		)]
		pub(super) fn invoke_ops(
			&mut self,
			ops: &MigrateOps,
			disc_le: u64,
			current_version: u32,
			signers: &[Signer<'_, '_>],
			#[cfg(test)] rent: Option<Rent>,
			chunk_max_steps: Option<u16>,
			prevalidated: bool,
		) -> Result<ErasedMigrationOutcome, ProgramError> {
			if !prevalidated {
				crate::impls::validate_writable(*self.account)?;
				crate::impls::validate_owner(*self.account, self.program_id)?;
			}

			let stored_u32 = {
				let data = self.account.try_borrow()?;
				if !prevalidated && !matches_disc_le(&data, disc_le, ops.disc_len) {
					return Err(ProgramError::InvalidAccountData);
				}

				let stored = read_version_le(&data, ops.version_offset, ops.version_bytes)?;
				match stored.cmp(&current_version) {
					core::cmp::Ordering::Equal => {
						(ops.validate_current)(&data)?;
						return Ok(ErasedMigrationOutcome::AlreadyCurrent { version: stored });
					}
					core::cmp::Ordering::Greater => {
						return Err(PinaProgramError::InvalidMigrationVersion.into());
					}
					core::cmp::Ordering::Less => stored,
				}
			};

			let target_version = match chunk_max_steps {
				Some(0) => return Err(PinaProgramError::MigrationUnavailable.into()),
				Some(max_steps) => {
					stored_u32
						.saturating_add(u32::from(max_steps))
						.min(current_version)
				}
				None => {
					let steps = current_version.saturating_sub(stored_u32);
					if steps > u32::from(ops.max_inline_steps) {
						return Err(PinaProgramError::MigrationUnavailable.into());
					}
					current_version
				}
			};

			self.migrate_stale_ops(
				ops,
				signers,
				#[cfg(test)]
				rent,
				stored_u32,
				target_version,
			)?;

			// Every step advances `from` monotonically from `stored_u32` to
			// `target_version`, and preflight bounded the span to `u16`.
			#[allow(
				clippy::cast_possible_truncation,
				reason = "target_version - stored_u32 is bounded by max_steps: u16 or max_inline_steps: u16"
			)]
			let completed_steps = (target_version - stored_u32) as u16;
			if target_version == current_version {
				Ok(ErasedMigrationOutcome::Migrated {
					from: stored_u32,
					to: current_version,
					steps: completed_steps,
				})
			} else {
				Ok(ErasedMigrationOutcome::PartiallyMigrated {
					from: stored_u32,
					to: target_version,
					current: current_version,
					steps: completed_steps,
				})
			}
		}

		#[cold]
		#[inline]
		fn migrate_stale_ops(
			&mut self,
			ops: &MigrateOps,
			signers: &[Signer<'_, '_>],
			#[cfg(test)] rent: Option<Rent>,
			stored: u32,
			target_version: u32,
		) -> ProgramResult {
			let Some(run_one_step) = ops.run_one_step else {
				return Err(PinaProgramError::MigrationUnavailable.into());
			};

			// Preflight the mutable borrow before funding. Step 0 stays
			// catchable before the first effect; once the first effect
			// succeeds, every later failure aborts the instruction so a
			// partial migration can never be caught and committed.
			self.account.check_borrow_mut()?;
			let original_size = self.account.data_len();
			let mut ctx = MigrationCtx {
				account: self.account,
				payer: self.payer,
				signers,
				#[cfg(test)]
				rent,
				max_lamports: self.max_lamports.unwrap_or(0),
				original_size,
				transferred: 0,
				from: stored,
			};

			let mut runner = MigrationStepRunner {
				ctx: &mut ctx,
				ops,
				target_version,
				is_first_step: true,
			};
			run_one_step(&mut runner)?;
			runner.is_first_step = false;

			while runner.ctx.from < target_version {
				let _ = run_one_step(&mut runner);
			}

			Ok(())
		}
	}

	/// One validated migratable account yielded by
	/// [`MigrateContext::for_each_account`].
	///
	/// Shares the instruction-wide lamport budget and optional `max_steps` cap
	/// across every account in the reserved `Migrate` invocation.
	pub struct MigrateSlot<'a> {
		account: &'a mut AccountView,
		payer: Option<&'a AccountView>,
		program_id: &'a Address,
		remaining_lamports: &'a mut u64,
		max_steps: Option<u16>,
		#[cfg(test)]
		rent: Option<Rent>,
		migrated_any: &'a mut bool,
	}

	impl MigrateSlot<'_> {
		/// Borrow this account's bytes immutably for discriminator matching and
		/// release the borrow before returning.
		#[inline]
		pub fn with_data<R>(&self, inspect: impl FnOnce(&[u8]) -> R) -> Result<R, ProgramError> {
			let data = self.account.try_borrow()?;
			Ok(inspect(&data))
		}

		/// Migrate this account using `ops`, advancing up to `max_steps`
		/// (or `ops.max_inline_steps` when no explicit cap was sent) and
		/// charging the instruction-wide lamport budget.
		#[inline]
		fn migrate_ops(
			&mut self,
			ops: &MigrateOps,
			disc_le: u64,
			current_version: u32,
			prevalidated: bool,
		) -> Result<ErasedMigrationOutcome, ProgramError> {
			let payer_lamports_before = self.payer.map_or(0, AccountView::lamports);
			let mut executor = MigrateAccount {
				account: self.account,
				payer: self.payer,
				program_id: self.program_id,
				max_lamports: Some(*self.remaining_lamports),
			};
			let step_limit = self.max_steps.unwrap_or(ops.max_inline_steps);
			let outcome = executor.invoke_ops(
				ops,
				disc_le,
				current_version,
				&[],
				#[cfg(test)]
				self.rent,
				Some(step_limit),
				prevalidated,
			)?;
			let spent = self.payer.map_or(0, |payer| {
				payer_lamports_before.saturating_sub(payer.lamports())
			});
			*self.remaining_lamports = self.remaining_lamports.saturating_sub(spent);
			*self.migrated_any = true;
			Ok(outcome)
		}

		/// Migrate this account as `T`, advancing up to `max_steps` (or
		/// `T::MAX_INLINE_STEPS` when no explicit cap was sent) and charging
		/// the instruction-wide lamport budget.
		#[inline(always)]
		pub fn migrate<T>(&mut self) -> Result<AccountMigrationOutcome<T::Version>, ProgramError>
		where
			T: MigratableAccount,
		{
			self.migrate_ops(
				static_ops_for::<T>(),
				disc_le_u64_for::<T>(),
				T::CURRENT_VERSION.into_u32(),
				false,
			)
			.map(ErasedMigrationOutcome::into_typed)
		}
	}

	/// Framework entry point for the self-describing, chunkable reserved
	/// `Migrate` instruction.
	///
	/// Account layout:
	/// - slot 0: funding payer — a writable signer, or the executing program's
	///   address when this invocation needs no funding;
	/// - slot 1: the system program (`11111111111111111111111111111111`);
	/// - slots `2..`: zero or more writable, program-owned accounts in **any
	///   order**, including multiple instances of the same account type. Any
	///   slot holding `program_id` is skipped as an omitted placeholder.
	///
	/// `max_lamports` caps the rent transfers of the whole reserved
	/// instruction: every account migrated through [`Self::for_each_account`]
	/// draws from one shared budget, so the payer can never be charged the cap
	/// once per account. `None` permits no payer transfers, like `Some(0)`.
	#[must_use]
	pub struct MigrateContext<'account> {
		program_id: &'account Address,
		payer: Option<&'account AccountView>,
		migratable: &'account mut [AccountView],
		remaining_lamports: u64,
		max_steps: Option<u16>,
		migrated_any: bool,
		#[cfg(test)]
		rent: Option<Rent>,
	}

	impl<'account> MigrateContext<'account> {
		/// Validate the reserved instruction's account layout up front before
		/// any account is mutated.
		///
		/// # Errors
		///
		/// Returns `NotEnoughAccountKeys` when the payer or system program slot
		/// is missing, `InvalidAccountData` when slot 1 is not the system
		/// program or a non-placeholder payer or migratable account is
		/// read-only, `InvalidAccountOwner` when a migratable account is not
		/// owned by `program_id`, and `DuplicateMutableAccount` when the payer
		/// aliases a migratable account or the same migratable account appears
		/// more than once.
		pub fn new(
			program_id: &'account Address,
			accounts: &'account mut [AccountView],
			max_lamports: Option<u64>,
		) -> Result<Self, ProgramError> {
			let (payer, migratable) = validate_migrate_accounts_layout(program_id, accounts)?;

			Ok(Self {
				program_id,
				payer,
				migratable,
				remaining_lamports: max_lamports.unwrap_or(0),
				max_steps: None,
				migrated_any: false,
				#[cfg(test)]
				rent: None,
			})
		}

		/// Override the per-account step limit for chunked execution.
		///
		/// `None` uses each contract's `MigratableAccount::MAX_INLINE_STEPS`.
		#[inline]
		pub const fn with_max_steps(mut self, max_steps: Option<u16>) -> Self {
			self.max_steps = max_steps;
			self
		}

		/// Same layout validation with an injected rent sysvar for tests.
		#[cfg(test)]
		pub(super) fn with_rent(
			program_id: &'account Address,
			accounts: &'account mut [AccountView],
			max_lamports: Option<u64>,
			rent: Rent,
		) -> Result<Self, ProgramError> {
			let mut context = Self::new(program_id, accounts, max_lamports)?;
			context.rent = Some(rent);

			Ok(context)
		}

		/// Visit every non-placeholder migratable account (`accounts[2..]`) in
		/// order, dispatching by discriminator through `dispatch`.
		///
		/// Every visited account shares the instruction-wide lamport budget and
		/// optional `max_steps` cap.
		pub fn for_each_account(
			&mut self,
			mut dispatch: impl FnMut(&mut MigrateSlot<'_>) -> ProgramResult,
		) -> ProgramResult {
			for account in self.migratable.iter_mut() {
				if account.address() == self.program_id {
					continue;
				}
				let mut slot = MigrateSlot {
					account,
					payer: self.payer,
					program_id: self.program_id,
					remaining_lamports: &mut self.remaining_lamports,
					max_steps: self.max_steps,
					#[cfg(test)]
					rent: self.rent,
					migrated_any: &mut self.migrated_any,
				};
				dispatch(&mut slot)?;
			}

			Ok(())
		}

		/// Whether this context processed at least one migratable account.
		#[must_use]
		pub const fn migrated_any(&self) -> bool {
			self.migrated_any
		}
	}

	/// Non-generic reserved-`Migrate` dispatcher driven by a [`MigrateVtable`]
	/// slice for programs with at least one multi-version account.
	#[doc(hidden)]
	#[cold]
	#[inline(never)]
	pub fn __dispatch_migrate_table(
		program_id: &Address,
		expected_program_id: Option<&Address>,
		accounts: &mut [AccountView],
		data: &[u8],
		disc_bytes: usize,
		max_lamports: Option<u64>,
		vtables: &[MigrateVtable],
	) -> ProgramResult {
		if let Some(expected) = expected_program_id
			&& pinocchio::hint::unlikely(program_id.ne(expected))
		{
			return Err(ProgramError::IncorrectProgramId);
		}

		let max_steps = parse_migrate_max_steps(data, disc_bytes)?;
		let mut migrate =
			MigrateContext::new(program_id, accounts, max_lamports)?.with_max_steps(max_steps);

		migrate.for_each_account(|slot| {
			let matched = slot.with_data(|bytes| {
				vtables
					.iter()
					.position(|vtable| matches_disc_le(bytes, vtable.disc_le, vtable.ops.disc_len))
			})?;
			let Some(index) = matched else {
				return Err(PinaProgramError::InvalidDiscriminator.into());
			};
			let vtable = &vtables[index];
			slot.migrate_ops(&vtable.ops, vtable.disc_le, vtable.current_version, true)?;
			Ok(())
		})
	}
}

#[cfg(feature = "account-resize")]
#[doc(hidden)]
pub use executor::__dispatch_migrate_table;
#[cfg(feature = "account-resize")]
#[doc(hidden)]
pub use executor::__migrate_vtable_for_const;
#[cfg(feature = "account-resize")]
pub use executor::MigrateAccount;
#[cfg(feature = "account-resize")]
pub use executor::MigrateContext;
#[cfg(feature = "account-resize")]
pub use executor::MigrateSlot;
#[cfg(feature = "account-resize")]
#[doc(hidden)]
pub use executor::MigrateVtable;
#[cfg(feature = "account-resize")]
#[doc(hidden)]
pub use executor::MigrationStepRunner;

/// Capability marker for the reserved `Migrate` route.
///
/// Deliberately named after the remedy: `#[discriminator(entrypoint)]` emits a
/// reference to it when a program has multi-version accounts (`current_version > 0`),
/// so a program that enables multi-version migrations without the
/// `account-resize` feature fails to resolve a symbol that spells out the
/// feature to enable. Programs whose migratable accounts are all at version `0`
/// route through [`__validate_migrate_request_v0`] and do not need `account-resize`.
#[cfg(feature = "account-resize")]
pub const ACCOUNT_RESIZE_FEATURE_REQUIRED_FOR_MIGRATE_ROUTE: () = ();

#[cfg(test)]
#[allow(unsafe_code)]
mod tests {
	extern crate std;

	#[cfg(feature = "account-resize")]
	use pinocchio::AccountView;
	#[cfg(feature = "account-resize")]
	use pinocchio::Address;
	#[cfg(feature = "account-resize")]
	use pinocchio::account::NOT_BORROWED;
	#[cfg(feature = "account-resize")]
	use pinocchio::account::RuntimeAccount;
	#[cfg(feature = "account-resize")]
	use pinocchio::sysvars::rent::Rent;

	#[cfg(feature = "account-resize")]
	use super::executor::validate_funding_payer;
	use super::*;
	#[cfg(feature = "account-resize")]
	use crate::MAX_PERMITTED_DATA_INCREASE;

	#[test]
	fn reserved_instruction_identification_matches_one_byte_discriminator_with_optional_max_steps()
	{
		assert!(is_migrate_instruction(&[MIGRATE_DISCRIMINATOR_U8]));
		assert!(is_migrate_instruction(&[MIGRATE_DISCRIMINATOR_U8, 1]));
		assert!(is_migrate_instruction(&[
			MIGRATE_DISCRIMINATOR_U8,
			MIGRATE_DISCRIMINATOR_U8
		]));
		assert!(!is_migrate_instruction(&[]));
		assert!(!is_migrate_instruction(&[0x00]));
		assert!(!is_migrate_instruction(&[0x00, 1]));
		assert!(!is_migrate_instruction(&[MIGRATE_DISCRIMINATOR_U8, 1, 2]));
	}

	#[test]
	fn reserved_instruction_identification_matches_each_declared_width_with_optional_max_steps() {
		// Each width matches its bare all-ones discriminator and its discriminator
		// plus a single trailing `max_steps: u8` byte.
		assert!(is_migrate_instruction_u16(
			&MIGRATE_DISCRIMINATOR_U16.to_le_bytes()
		));
		assert!(is_migrate_instruction_u16(&[0xff, 0xff, 4]));
		assert!(is_migrate_instruction_u32(
			&MIGRATE_DISCRIMINATOR_U32.to_le_bytes()
		));
		assert!(is_migrate_instruction_u32(&[0xff, 0xff, 0xff, 0xff, 4]));
		assert!(is_migrate_instruction_u64(
			&MIGRATE_DISCRIMINATOR_U64.to_le_bytes()
		));
		assert!(is_migrate_instruction_u64(&[
			0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 4
		]));

		// Wrong lengths are rejected rather than prefix-matched.
		assert!(!is_migrate_instruction_u16(&[]));
		assert!(!is_migrate_instruction_u16(&[0xff]));
		assert!(!is_migrate_instruction_u16(&[0xff, 0xff, 1, 2]));
		assert!(!is_migrate_instruction_u32(&[0xff, 0xff]));
		assert!(!is_migrate_instruction_u32(&[0xff; 3]));
		assert!(!is_migrate_instruction_u32(&[0xff; 6]));
		assert!(!is_migrate_instruction_u64(&[0xff; 4]));
		assert!(!is_migrate_instruction_u64(&[0xff; 7]));
		assert!(!is_migrate_instruction_u64(&[0xff; 10]));

		// A same-length payload that is not all-ones is not the reserved value.
		assert!(!is_migrate_instruction_u16(&[0xff, 0x00]));
		assert!(!is_migrate_instruction_u16(&[0x00, 0xff]));
		assert!(!is_migrate_instruction_u16(&[0xff, 0x00, 1]));
		assert!(!is_migrate_instruction_u32(&[0xff, 0xff, 0xff, 0x00]));
		assert!(!is_migrate_instruction_u64(&[
			0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00
		]));

		// The one-byte trigger must not satisfy a wider width: it is a
		// different instruction space.
		assert!(!is_migrate_instruction_u16(&[MIGRATE_DISCRIMINATOR_U8]));
		assert!(!is_migrate_instruction_u32(&[MIGRATE_DISCRIMINATOR_U8]));
		assert!(!is_migrate_instruction_u64(&[MIGRATE_DISCRIMINATOR_U8]));

		// Wider 4- and 8-byte discriminators are never one-byte instructions.
		assert!(!is_migrate_instruction(
			&MIGRATE_DISCRIMINATOR_U32.to_le_bytes()
		));
		assert!(!is_migrate_instruction(
			&MIGRATE_DISCRIMINATOR_U64.to_le_bytes()
		));
	}

	#[test]
	fn parse_migrate_max_steps_handles_default_valid_zero_and_malformed_payloads() {
		assert_eq!(parse_migrate_max_steps(&[0xff], 1), Ok(None));
		assert_eq!(parse_migrate_max_steps(&[0xff, 1], 1), Ok(Some(1)));
		assert_eq!(parse_migrate_max_steps(&[0xff, 255], 1), Ok(Some(255)));
		assert_eq!(parse_migrate_max_steps(&[0xff, 0xff], 2), Ok(None));
		assert_eq!(parse_migrate_max_steps(&[0xff, 0xff, 3], 2), Ok(Some(3)));
		assert_eq!(
			parse_migrate_max_steps(&[0xff, 0], 1),
			Err(ProgramError::InvalidInstructionData)
		);
		assert_eq!(
			parse_migrate_max_steps(&[], 1),
			Err(ProgramError::InvalidInstructionData)
		);
		assert_eq!(
			parse_migrate_max_steps(&[0xff, 1, 2], 1),
			Err(ProgramError::InvalidInstructionData)
		);
	}

	#[test]
	fn each_reserved_constant_is_the_all_ones_value_of_its_width() {
		// The helper pairs are written against these constants, so the
		// constants themselves are the contract the guard matches.
		assert_eq!(MIGRATE_DISCRIMINATOR_U8, 0xff);
		assert_eq!(MIGRATE_DISCRIMINATOR_U16, 0xffff);
		assert_eq!(MIGRATE_DISCRIMINATOR_U32, 0xffff_ffff);
		assert_eq!(MIGRATE_DISCRIMINATOR_U64, 0xffff_ffff_ffff_ffff);
	}

	struct U8Versioned;

	impl HasDiscriminator for U8Versioned {
		type Type = u16;

		const VALUE: Self::Type = 0x1234;
	}

	impl HasMigrationVersion for U8Versioned {
		type Version = u8;

		const CURRENT_VERSION: Self::Version = 2;
	}

	struct VersionedInstruction;

	impl HasDiscriminator for VersionedInstruction {
		type Type = u8;

		const VALUE: Self::Type = 7;
	}

	impl HasMigrationVersion for VersionedInstruction {
		type Version = u8;

		const CURRENT_VERSION: Self::Version = 1;
	}

	impl MigratableInstruction for VersionedInstruction {
		const CURRENT_SIZE: usize = 4;
		const MAX_INLINE_STEPS: u16 = 1;
		const WORKING_SIZE: usize = 4;

		fn migrate_stale_instruction(data: &[u8], workspace: &mut [u8]) -> ProgramResult {
			if data.len() != 3 || data[0] != Self::VALUE || data[1] != 0 {
				return Err(ProgramError::InvalidInstructionData);
			}
			workspace[..3].copy_from_slice(data);
			workspace[3] = 99;
			Ok(())
		}

		fn validate_current_instruction(data: &[u8]) -> ProgramResult {
			if data.len() != <Self as MigratableInstruction>::CURRENT_SIZE
				|| data[0] != Self::VALUE
				|| data[1] != Self::CURRENT_VERSION
				|| data[3] != 99
			{
				return Err(ProgramError::InvalidInstructionData);
			}
			Ok(())
		}
	}

	#[test]
	fn version_lives_immediately_after_discriminator() {
		let mut bytes = [0_u8; 5];
		U8Versioned::write_discriminator(&mut bytes);
		U8Versioned::write_current_migration_version(&mut bytes)
			.unwrap_or_else(|error| panic!("write version: {error:?}"));

		assert_eq!(U8Versioned::VERSION_OFFSET, 2);
		assert_eq!(U8Versioned::MIGRATION_HEADER_SIZE, 3);
		assert_eq!(bytes[..3], [0x34, 0x12, 2]);
		assert_eq!(
			U8Versioned::inspect_migration_version(&bytes),
			Ok(StoredVersion::Current(2))
		);
	}

	#[test]
	fn classifies_stale_and_future_versions_without_payload_decode() {
		let stale = [0x34, 0x12, 1];
		let future = [0x34, 0x12, 3];

		assert_eq!(
			U8Versioned::inspect_migration_version(&stale),
			Ok(StoredVersion::Stale {
				stored: 1,
				current: 2,
			})
		);
		assert_eq!(
			U8Versioned::inspect_migration_version(&future),
			Ok(StoredVersion::Future {
				stored: 3,
				current: 2,
			})
		);
		assert_eq!(
			U8Versioned::require_current_migration_version(&stale),
			Err(PinaProgramError::MigrationRequired.into())
		);
		assert_eq!(
			U8Versioned::require_current_migration_version(&future),
			Err(PinaProgramError::InvalidMigrationVersion.into())
		);
	}

	#[test]
	fn every_version_codec_is_little_endian_and_bounds_checked() {
		let mut u8_bytes = [0_u8; 1];
		42_u8
			.write_le(&mut u8_bytes)
			.unwrap_or_else(|error| panic!("write u8: {error:?}"));
		assert_eq!(u8::read_le(&u8_bytes), Ok(42));

		let mut u16_bytes = [0_u8; 2];
		0x1234_u16
			.write_le(&mut u16_bytes)
			.unwrap_or_else(|error| panic!("write u16: {error:?}"));
		assert_eq!(u16_bytes, [0x34, 0x12]);
		assert_eq!(u16::read_le(&u16_bytes), Ok(0x1234));

		let mut u32_bytes = [0_u8; 4];
		0x1234_5678_u32
			.write_le(&mut u32_bytes)
			.unwrap_or_else(|error| panic!("write u32: {error:?}"));
		assert_eq!(u32_bytes, [0x78, 0x56, 0x34, 0x12]);
		assert_eq!(u32::read_le(&u32_bytes), Ok(0x1234_5678));

		assert_eq!(
			u32::read_le(&[1, 2, 3]),
			Err(PinaProgramError::DataTooShort.into())
		);
		assert_eq!(
			u8::try_from_u32(256),
			Err(PinaProgramError::InvalidMigrationVersion.into())
		);
	}

	#[test]
	fn migration_plans_must_be_monotonic_and_nonempty() {
		assert_eq!(
			AccountMigrationPlan::try_new(0, 2, 64, 2, 7_u8),
			Ok(AccountMigrationPlan {
				from_version: 0,
				to_version: 2,
				target_size: 64,
				working_size: 64,
				steps: 2,
				payload: 7,
			})
		);
		assert_eq!(
			AccountMigrationPlan::try_new(2, 2, 64, 1, ()),
			Err(PinaProgramError::InvalidMigrationVersion.into())
		);
		assert_eq!(
			AccountMigrationPlan::try_new(2, 1, 64, 1, ()),
			Err(PinaProgramError::InvalidMigrationVersion.into())
		);
		assert_eq!(
			AccountMigrationPlan::try_new(1, 2, 64, 0, ()),
			Err(PinaProgramError::InvalidMigrationVersion.into())
		);
	}

	#[test]
	fn historical_instruction_normalization_clears_workspace_and_commits_version_last() {
		let mut workspace = [0xaa; 4];
		let normalized =
			normalize_instruction_data::<VersionedInstruction>(&[7, 0, 42], &mut workspace)
				.unwrap_or_else(|error| panic!("normalize instruction: {error:?}"));

		assert!(normalized.was_migrated());
		assert_eq!(normalized.as_bytes(), [7, 1, 42, 99]);
	}

	#[test]
	fn current_instruction_hot_path_does_not_touch_workspace() {
		let current = [7, 1, 42, 99];
		let mut workspace = [0xaa; 4];
		let normalized =
			normalize_instruction_data::<VersionedInstruction>(&current, &mut workspace)
				.unwrap_or_else(|error| panic!("normalize instruction: {error:?}"));

		assert!(!normalized.was_migrated());
		assert_eq!(normalized.as_bytes(), current);
		assert_eq!(workspace, [0xaa; 4]);
	}

	#[test]
	fn instruction_normalization_rejects_forged_versions_lengths_and_workspace() {
		for rejected in [&[7, 2, 42, 99][..], &[7, 0, 42, 13][..], &[8, 0, 42][..]] {
			let mut workspace = [0xaa; 4];
			assert!(
				normalize_instruction_data::<VersionedInstruction>(rejected, &mut workspace)
					.is_err()
			);
		}

		let mut short_workspace = [0xaa; 3];
		assert_eq!(
			normalize_instruction_data::<VersionedInstruction>(&[7, 0, 42], &mut short_workspace,),
			Err(PinaProgramError::MigrationWorkspaceExceeded.into())
		);
		assert_eq!(short_workspace, [0xaa; 3]);
	}

	#[test]
	fn instruction_normalization_reports_the_version_the_client_wrote() {
		let mut workspace = [0xaa; 4];
		let converted =
			normalize_instruction_data::<VersionedInstruction>(&[7, 0, 42], &mut workspace);
		let converted = converted.unwrap_or_else(|error| panic!("normalize: {error:?}"));
		assert_eq!(converted.source_version(), 0);

		let current = [7, 1, 42, 99];
		let mut workspace = [0xaa; 4];
		let unchanged =
			normalize_instruction_data::<VersionedInstruction>(&current, &mut workspace);
		let unchanged = unchanged.unwrap_or_else(|error| panic!("normalize: {error:?}"));
		assert_eq!(unchanged.source_version(), 1);
	}

	#[test]
	fn with_current_instruction_data_fast_paths_current_and_handles_stale_and_errors() {
		struct SmallWorkingInstruction;

		impl HasDiscriminator for SmallWorkingInstruction {
			type Type = u8;

			const VALUE: Self::Type = 7;
		}

		impl HasMigrationVersion for SmallWorkingInstruction {
			type Version = u8;

			const CURRENT_VERSION: Self::Version = 1;
		}

		impl MigratableInstruction for SmallWorkingInstruction {
			const CURRENT_SIZE: usize = 4;
			const MAX_INLINE_STEPS: u16 = 1;
			const WORKING_SIZE: usize = 3;

			fn migrate_stale_instruction(_data: &[u8], _workspace: &mut [u8]) -> ProgramResult {
				Ok(())
			}

			fn validate_current_instruction(_data: &[u8]) -> ProgramResult {
				Ok(())
			}
		}

		// Current version borrows `data` directly without copying into a workspace.
		let current = [7, 1, 42, 99];
		let current_ptr = current.as_ptr();
		let observed = __with_current_instruction_data::<VersionedInstruction, _, 4>(
			&current,
			|bytes, version| {
				assert_eq!(bytes.as_ptr(), current_ptr);
				assert_eq!(bytes, &current);
				Ok(version)
			},
		);
		assert_eq!(observed, Ok(1));

		// Stale version converts into the cold stack workspace and preserves source version.
		let stale = [7, 0, 42];
		let migrated = __with_current_instruction_data::<VersionedInstruction, _, 4>(
			&stale,
			|bytes, version| {
				assert_eq!(bytes, &[7, 1, 42, 99]);
				Ok(version)
			},
		);
		assert_eq!(migrated, Ok(0));

		fn noop_handler(_: &[u8], _: u8) -> ProgramResult {
			Ok(())
		}
		assert_eq!(noop_handler(&[], 0), Ok(()));

		// Wrong discriminator, future version, invalid stale payload, and undersized
		// workspaces all fail cleanly.
		assert_eq!(
			__with_current_instruction_data::<VersionedInstruction, (), 4>(
				&[8, 1, 42, 99],
				noop_handler,
			),
			Err(ProgramError::InvalidInstructionData)
		);
		assert_eq!(
			__with_current_instruction_data::<VersionedInstruction, (), 4>(
				&[7, 2, 42, 99],
				noop_handler,
			),
			Err(PinaProgramError::InvalidMigrationVersion.into())
		);
		assert_eq!(
			__with_current_instruction_data::<VersionedInstruction, (), 4>(
				&[7, 1, 42, 13],
				noop_handler,
			),
			Err(ProgramError::InvalidInstructionData)
		);
		assert_eq!(
			__with_current_instruction_data::<VersionedInstruction, (), 4>(
				&[7, 0, 42, 13],
				noop_handler,
			),
			Err(ProgramError::InvalidInstructionData)
		);
		assert_eq!(
			__with_current_instruction_data::<VersionedInstruction, (), 3>(&stale, noop_handler),
			Err(PinaProgramError::MigrationWorkspaceExceeded.into())
		);
		assert_eq!(
			__with_current_instruction_data::<SmallWorkingInstruction, (), 4>(&stale, noop_handler,),
			Err(PinaProgramError::MigrationWorkspaceExceeded.into())
		);
		assert_eq!(
			SmallWorkingInstruction::migrate_stale_instruction(&[], &mut []),
			Ok(())
		);
		assert_eq!(
			SmallWorkingInstruction::validate_current_instruction(&[]),
			Ok(())
		);
	}

	#[cfg(feature = "account-resize")]
	#[repr(C)]
	struct TestAccount<const N: usize> {
		header: RuntimeAccount,
		data: [u8; N],
	}

	#[cfg(feature = "account-resize")]
	impl<const N: usize> TestAccount<N> {
		fn new(address: Address, owner: Address, lamports: u64, data: &[u8]) -> Self {
			assert!(data.len() <= N);
			let mut stored = Self {
				header: RuntimeAccount {
					borrow_state: NOT_BORROWED,
					is_signer: 1,
					is_writable: 1,
					executable: 0,
					padding: (data.len() as u32).to_le_bytes(),
					address,
					owner,
					lamports,
					data_len: data.len() as u64,
				},
				data: [0; N],
			};
			stored.data[..data.len()].copy_from_slice(data);

			stored
		}

		fn view(&mut self) -> AccountView {
			unsafe { AccountView::new_unchecked(core::ptr::addr_of_mut!(self.header)) }
		}
	}

	#[cfg(feature = "account-resize")]
	struct GrowingAccount;

	#[cfg(feature = "account-resize")]
	impl HasDiscriminator for GrowingAccount {
		type Type = u8;

		const VALUE: Self::Type = 7;
	}

	#[cfg(feature = "account-resize")]
	impl HasMigrationVersion for GrowingAccount {
		type Version = u8;

		const CURRENT_VERSION: Self::Version = 1;
	}

	#[cfg(feature = "account-resize")]
	impl MigratableAccount for GrowingAccount {
		type Plan = u8;

		const MAX_INLINE_STEPS: u16 = 1;

		fn plan_migration(data: &[u8]) -> Result<AccountMigrationPlan<Self::Plan>, ProgramError> {
			if data.len() != 3 || data[0] != Self::VALUE || data[1] != 0 {
				return Err(ProgramError::InvalidAccountData);
			}

			AccountMigrationPlan::try_new(0, 1, 4, 1, data[2])
		}

		fn apply_migration(plan: Self::Plan, destination: &mut [u8]) {
			destination[2] = plan;
			destination[3] = 99;
		}

		fn validate_migration_destination(_: u32, data: &[u8]) -> ProgramResult {
			if data.len() != 4 || data[0] != Self::VALUE || data[3] != 99 {
				return Err(ProgramError::InvalidAccountData);
			}

			Ok(())
		}
	}

	#[cfg(feature = "account-resize")]
	struct ShrinkingAccount;

	#[cfg(feature = "account-resize")]
	impl HasDiscriminator for ShrinkingAccount {
		type Type = u8;

		const VALUE: Self::Type = 8;
	}

	#[cfg(feature = "account-resize")]
	impl HasMigrationVersion for ShrinkingAccount {
		type Version = u8;

		const CURRENT_VERSION: Self::Version = 1;
	}

	#[cfg(feature = "account-resize")]
	impl MigratableAccount for ShrinkingAccount {
		type Plan = u8;

		const MAX_INLINE_STEPS: u16 = 1;

		fn plan_migration(data: &[u8]) -> Result<AccountMigrationPlan<Self::Plan>, ProgramError> {
			if data.len() != 4 || data[0] != Self::VALUE || data[1] != 0 {
				return Err(ProgramError::InvalidAccountData);
			}

			AccountMigrationPlan::try_new(0, 1, 3, 1, data[3])
		}

		fn apply_migration(plan: Self::Plan, destination: &mut [u8]) {
			destination[2] = plan;
		}

		fn validate_migration_destination(_: u32, data: &[u8]) -> ProgramResult {
			if data.len() != 3 || data[0] != Self::VALUE {
				return Err(ProgramError::InvalidAccountData);
			}

			Ok(())
		}
	}

	#[cfg(feature = "account-resize")]
	struct AdversarialPlanAccount;

	#[cfg(feature = "account-resize")]
	impl HasDiscriminator for AdversarialPlanAccount {
		type Type = u8;

		const VALUE: Self::Type = 9;
	}

	#[cfg(feature = "account-resize")]
	impl HasMigrationVersion for AdversarialPlanAccount {
		type Version = u8;

		const CURRENT_VERSION: Self::Version = 1;
	}

	#[cfg(feature = "account-resize")]
	impl MigratableAccount for AdversarialPlanAccount {
		type Plan = ();

		const MAX_INLINE_STEPS: u16 = 1;

		fn plan_migration(data: &[u8]) -> Result<AccountMigrationPlan<Self::Plan>, ProgramError> {
			match data {
				[Self::VALUE, 0, 0] => AccountMigrationPlan::try_new(0, 1, 3, 2, ()),
				[Self::VALUE, 0, 1] => AccountMigrationPlan::try_new(0, 1, 1, 1, ()),
				[Self::VALUE, 0, 2] => {
					AccountMigrationPlan::try_with_working_size(
						0,
						1,
						3,
						MAX_PERMITTED_DATA_INCREASE + 4,
						1,
						(),
					)
				}
				[Self::VALUE, 0, 4] => {
					AccountMigrationPlan::try_with_working_size(
						0,
						1,
						3,
						MAX_PERMITTED_DATA_INCREASE + 3,
						1,
						(),
					)
				}
				_ => Err(ProgramError::InvalidAccountData),
			}
		}

		fn apply_migration((): Self::Plan, _: &mut [u8]) {}

		fn validate_migration_destination(_: u32, _: &[u8]) -> ProgramResult {
			Ok(())
		}
	}

	#[cfg(feature = "account-resize")]
	struct InvalidDestinationAccount;

	#[cfg(feature = "account-resize")]
	impl HasDiscriminator for InvalidDestinationAccount {
		type Type = u8;

		const VALUE: Self::Type = 10;
	}

	#[cfg(feature = "account-resize")]
	impl HasMigrationVersion for InvalidDestinationAccount {
		type Version = u8;

		const CURRENT_VERSION: Self::Version = 1;
	}

	#[cfg(feature = "account-resize")]
	impl MigratableAccount for InvalidDestinationAccount {
		type Plan = ();

		const MAX_INLINE_STEPS: u16 = 1;

		fn plan_migration(data: &[u8]) -> Result<AccountMigrationPlan<Self::Plan>, ProgramError> {
			if data != [Self::VALUE, 0, 42] {
				return Err(ProgramError::InvalidAccountData);
			}

			AccountMigrationPlan::try_new(0, 1, 3, 1, ())
		}

		fn apply_migration((): Self::Plan, destination: &mut [u8]) {
			destination[2] = 99;
		}

		fn validate_migration_destination(_: u32, data: &[u8]) -> ProgramResult {
			if data != [Self::VALUE, 0, 42] && data != [Self::VALUE, 1, 42] {
				return Err(ProgramError::InvalidAccountData);
			}

			Ok(())
		}
	}

	#[cfg(feature = "account-resize")]
	struct TwoStepAccount;

	#[cfg(feature = "account-resize")]
	impl HasDiscriminator for TwoStepAccount {
		type Type = u8;

		const VALUE: Self::Type = 11;
	}

	#[cfg(feature = "account-resize")]
	impl HasMigrationVersion for TwoStepAccount {
		type Version = u8;

		const CURRENT_VERSION: Self::Version = 2;
	}

	#[cfg(feature = "account-resize")]
	impl MigratableAccount for TwoStepAccount {
		type Plan = u32;

		const MAX_INLINE_STEPS: u16 = 2;

		fn plan_migration(data: &[u8]) -> Result<AccountMigrationPlan<Self::Plan>, ProgramError> {
			match data {
				[Self::VALUE, 0, 5] => AccountMigrationPlan::try_new(0, 1, 4, 1, 0),
				[Self::VALUE, 1, 5, 9] => AccountMigrationPlan::try_new(1, 2, 5, 1, 1),
				_ => Err(ProgramError::InvalidAccountData),
			}
		}

		fn apply_migration(plan: Self::Plan, destination: &mut [u8]) {
			match plan {
				0 => destination[3] = 9,
				1 => destination[4] = 7,
				_ => {}
			}
		}

		fn validate_migration_destination(version: u32, data: &[u8]) -> ProgramResult {
			match (version, data) {
				(1, [Self::VALUE, _, 5, 9]) | (2, [Self::VALUE, _, 5, 9, 7]) => Ok(()),
				_ => Err(ProgramError::InvalidAccountData),
			}
		}
	}

	/// A two-hop ladder whose second hop grows, so the funding transfer runs
	/// from the post-mutation tail of the executor.
	#[cfg(feature = "account-resize")]
	struct FundedLadderAccount;

	#[cfg(feature = "account-resize")]
	impl HasDiscriminator for FundedLadderAccount {
		type Type = u8;

		const VALUE: Self::Type = 12;
	}

	#[cfg(feature = "account-resize")]
	impl HasMigrationVersion for FundedLadderAccount {
		type Version = u8;

		const CURRENT_VERSION: Self::Version = 2;
	}

	#[cfg(feature = "account-resize")]
	impl MigratableAccount for FundedLadderAccount {
		type Plan = u32;

		const MAX_INLINE_STEPS: u16 = 2;

		fn plan_migration(data: &[u8]) -> Result<AccountMigrationPlan<Self::Plan>, ProgramError> {
			match data {
				[Self::VALUE, 0, 5] => AccountMigrationPlan::try_new(0, 1, 4, 1, 0),
				[Self::VALUE, 1, 5, 9] => AccountMigrationPlan::try_new(1, 2, 5, 1, 1),
				_ => Err(ProgramError::InvalidAccountData),
			}
		}

		fn apply_migration(plan: Self::Plan, destination: &mut [u8]) {
			match plan {
				0 => destination[3] = 9,
				1 => destination[4] = 7,
				_ => {}
			}
		}

		fn validate_migration_destination(version: u32, data: &[u8]) -> ProgramResult {
			match (version, data) {
				(1, [Self::VALUE, _, 5, 9]) | (2, [Self::VALUE, _, 5, 9, 7]) => Ok(()),
				_ => Err(ProgramError::InvalidAccountData),
			}
		}
	}

	#[cfg(feature = "account-resize")]
	struct StepBudgetAccount;

	#[cfg(feature = "account-resize")]
	impl HasDiscriminator for StepBudgetAccount {
		type Type = u8;

		const VALUE: Self::Type = 11;
	}

	#[cfg(feature = "account-resize")]
	impl HasMigrationVersion for StepBudgetAccount {
		type Version = u8;

		const CURRENT_VERSION: Self::Version = 2;
	}

	#[cfg(feature = "account-resize")]
	impl MigratableAccount for StepBudgetAccount {
		type Plan = u32;

		const MAX_INLINE_STEPS: u16 = 1;

		fn plan_migration(data: &[u8]) -> Result<AccountMigrationPlan<Self::Plan>, ProgramError> {
			TwoStepAccount::plan_migration(data)
		}

		fn apply_migration(plan: Self::Plan, destination: &mut [u8]) {
			TwoStepAccount::apply_migration(plan, destination);
		}

		fn validate_migration_destination(version: u32, data: &[u8]) -> ProgramResult {
			TwoStepAccount::validate_migration_destination(version, data)
		}
	}

	#[cfg(feature = "account-resize")]
	struct PlannerFailureAfterMutation;

	#[cfg(feature = "account-resize")]
	impl HasDiscriminator for PlannerFailureAfterMutation {
		type Type = u8;

		const VALUE: Self::Type = 12;
	}

	#[cfg(feature = "account-resize")]
	impl HasMigrationVersion for PlannerFailureAfterMutation {
		type Version = u8;

		const CURRENT_VERSION: Self::Version = 2;
	}

	#[cfg(feature = "account-resize")]
	impl MigratableAccount for PlannerFailureAfterMutation {
		type Plan = ();

		const MAX_INLINE_STEPS: u16 = 2;

		fn plan_migration(data: &[u8]) -> Result<AccountMigrationPlan<Self::Plan>, ProgramError> {
			match data {
				[Self::VALUE, 0, 5] => AccountMigrationPlan::try_new(0, 1, 3, 1, ()),
				_ => Err(ProgramError::InvalidAccountData),
			}
		}

		fn apply_migration((): Self::Plan, _: &mut [u8]) {}

		fn validate_migration_destination(_: u32, _: &[u8]) -> ProgramResult {
			Ok(())
		}
	}

	#[cfg(feature = "account-resize")]
	fn test_rent() -> Rent {
		Rent::from_bytes(&1_u64.to_le_bytes())
			.unwrap_or_else(|error| panic!("create test rent: {error:?}"))
	}

	#[cfg(feature = "account-resize")]
	#[test]
	fn migrate_context_validates_the_funding_slot_and_system_program() {
		let program_id = Address::new_from_array([9; 32]);

		assert_eq!(
			MigrateContext::new(&program_id, &mut [], Some(0)).err(),
			Some(ProgramError::NotEnoughAccountKeys)
		);

		// A payer slot without the system program slot is just as unusable.
		let mut payer_only =
			[
				TestAccount::<8>::new(Address::new_from_array([1; 32]), program_id, 500, &[])
					.view(),
			];
		assert_eq!(
			MigrateContext::new(&program_id, &mut payer_only, Some(0)).err(),
			Some(ProgramError::NotEnoughAccountKeys)
		);

		// A payer that is not the program-address placeholder must be writable.
		let mut stored_payer =
			TestAccount::<8>::new(Address::new_from_array([1; 32]), program_id, 500, &[]);
		stored_payer.header.is_writable = 0;
		let mut system = TestAccount::<8>::new(crate::system::ID, program_id, 0, &[]);
		let mut stored_target = TestAccount::<8>::new(
			Address::new_from_array([2; 32]),
			program_id,
			500,
			&[7, 0, 42],
		);
		let mut views = [stored_payer.view(), system.view(), stored_target.view()];
		assert!(matches!(
			MigrateContext::new(&program_id, &mut views, Some(0)),
			Err(ProgramError::InvalidAccountData)
		));

		// The rent transfers invoke the system program, so its slot must name it.
		let mut stored_payer =
			TestAccount::<8>::new(Address::new_from_array([1; 32]), program_id, 500, &[]);
		let mut wrong_system =
			TestAccount::<8>::new(Address::new_from_array([7; 32]), program_id, 0, &[]);
		let mut stored_target = TestAccount::<8>::new(
			Address::new_from_array([2; 32]),
			program_id,
			500,
			&[7, 0, 42],
		);
		let mut views = [
			stored_payer.view(),
			wrong_system.view(),
			stored_target.view(),
		];
		assert!(MigrateContext::new(&program_id, &mut views, Some(0)).is_err());

		// Every migratable slot must be owned by the executing program.
		let mut stored_payer =
			TestAccount::<8>::new(Address::new_from_array([1; 32]), program_id, 500, &[]);
		let mut system = TestAccount::<8>::new(crate::system::ID, program_id, 0, &[]);
		let mut foreign = TestAccount::<8>::new(
			Address::new_from_array([2; 32]),
			Address::new_from_array([8; 32]),
			500,
			&[7, 0, 42],
		);
		let mut views = [stored_payer.view(), system.view(), foreign.view()];
		assert_eq!(
			MigrateContext::new(&program_id, &mut views, Some(0)).err(),
			Some(ProgramError::InvalidAccountOwner)
		);

		// The program address in the payer slot marks an absent payer.
		let mut placeholder = TestAccount::<8>::new(program_id, program_id, 0, &[]);
		let mut system = TestAccount::<8>::new(crate::system::ID, program_id, 0, &[]);
		let mut stored_target = TestAccount::<8>::new(
			Address::new_from_array([2; 32]),
			program_id,
			500,
			&[7, 0, 42],
		);
		let mut views = [placeholder.view(), system.view(), stored_target.view()];
		let context = MigrateContext::new(&program_id, &mut views, Some(0))
			.unwrap_or_else(|error| panic!("valid layout: {error:?}"));
		assert!(!context.migrated_any());
	}

	#[cfg(feature = "account-resize")]
	#[test]
	fn migrate_context_visits_non_placeholder_accounts_and_tracks_migrated_any() {
		let program_id = Address::new_from_array([9; 32]);
		let mut placeholder = TestAccount::<8>::new(program_id, program_id, 0, &[]);
		let mut system = TestAccount::<8>::new(crate::system::ID, program_id, 0, &[]);
		let mut stored = TestAccount::<8>::new(
			Address::new_from_array([2; 32]),
			program_id,
			10_000,
			&[7, 0, 42],
		);
		let mut views = [placeholder.view(), system.view(), stored.view()];
		let mut context = MigrateContext::with_rent(&program_id, &mut views, Some(0), test_rent())
			.unwrap_or_else(|error| panic!("valid layout: {error:?}"));

		let mut outcomes = std::vec::Vec::new();
		context
			.for_each_account(|slot| {
				let disc = slot.with_data(|bytes| bytes[0])?;
				assert_eq!(disc, 7);
				outcomes.push(slot.migrate::<GrowingAccount>()?);
				Ok(())
			})
			.unwrap_or_else(|error| panic!("migrate slot: {error:?}"));
		assert_eq!(
			outcomes,
			std::vec![AccountMigrationOutcome::Migrated {
				from: 0,
				to: 1,
				steps: 1,
			}]
		);
		assert!(context.migrated_any());
	}

	#[cfg(feature = "account-resize")]
	#[test]
	fn migrate_context_rejects_duplicate_readonly_and_payer_aliased_accounts() {
		let program_id = Address::new_from_array([9; 32]);
		let mut placeholder = TestAccount::<8>::new(program_id, program_id, 0, &[]);
		let mut system = TestAccount::<8>::new(crate::system::ID, program_id, 0, &[]);
		let mut stored = TestAccount::<8>::new(
			Address::new_from_array([2; 32]),
			program_id,
			10_000,
			&[7, 0, 42],
		);
		let duplicate = stored.view();
		let mut views = [placeholder.view(), system.view(), stored.view(), duplicate];
		assert_eq!(
			MigrateContext::new(&program_id, &mut views, Some(0)).err(),
			Some(PinaProgramError::DuplicateMutableAccount.into())
		);

		// A read-only migratable account must be rejected up front.
		let mut placeholder = TestAccount::<8>::new(program_id, program_id, 0, &[]);
		let mut system = TestAccount::<8>::new(crate::system::ID, program_id, 0, &[]);
		let mut readonly = TestAccount::<8>::new(
			Address::new_from_array([3; 32]),
			program_id,
			10_000,
			&[7, 0, 42],
		);
		readonly.header.is_writable = 0;
		let mut views = [placeholder.view(), system.view(), readonly.view()];
		assert_eq!(
			MigrateContext::new(&program_id, &mut views, Some(0)).err(),
			Some(ProgramError::InvalidAccountData)
		);

		// A payer that aliases a migratable account must be rejected up front.
		let mut payer = TestAccount::<8>::new(
			Address::new_from_array([4; 32]),
			program_id,
			10_000,
			&[7, 0, 42],
		);
		let mut system = TestAccount::<8>::new(crate::system::ID, program_id, 0, &[]);
		let aliased = payer.view();
		let mut views = [payer.view(), system.view(), aliased];
		assert_eq!(
			MigrateContext::new(&program_id, &mut views, Some(0)).err(),
			Some(PinaProgramError::DuplicateMutableAccount.into())
		);
	}

	#[cfg(feature = "account-resize")]
	#[test]
	fn migrate_context_rejects_slots_with_the_wrong_discriminator() {
		let program_id = Address::new_from_array([9; 32]);
		let mut placeholder = TestAccount::<8>::new(program_id, program_id, 0, &[]);
		let mut system = TestAccount::<8>::new(crate::system::ID, program_id, 0, &[]);
		let mut stored = TestAccount::<8>::new(
			Address::new_from_array([2; 32]),
			program_id,
			10_000,
			&[8, 0, 11, 42],
		);
		let mut views = [placeholder.view(), system.view(), stored.view()];
		let mut context = MigrateContext::with_rent(&program_id, &mut views, Some(0), test_rent())
			.unwrap_or_else(|error| panic!("valid layout: {error:?}"));

		assert_eq!(
			context.for_each_account(|slot| slot.migrate::<GrowingAccount>().map(|_| ())),
			Err(ProgramError::InvalidAccountData)
		);
	}

	#[cfg(feature = "account-resize")]
	#[test]
	fn migrate_context_skips_absent_slots_and_honors_the_lamport_cap() {
		let program_id = Address::new_from_array([9; 32]);
		let mut placeholder = TestAccount::<8>::new(program_id, program_id, 0, &[]);
		let mut system = TestAccount::<8>::new(crate::system::ID, program_id, 0, &[]);
		let mut absent = TestAccount::<8>::new(program_id, program_id, 0, &[]);
		let mut stored = TestAccount::<8>::new(
			Address::new_from_array([2; 32]),
			program_id,
			10_000,
			&[7, 0, 42],
		);
		let mut views = [
			placeholder.view(),
			system.view(),
			absent.view(),
			stored.view(),
		];
		let mut context = MigrateContext::with_rent(&program_id, &mut views, Some(0), test_rent())
			.unwrap_or_else(|error| panic!("valid layout: {error:?}"));

		let mut visited = 0_usize;
		assert_eq!(
			context.for_each_account(|slot| {
				visited += 1;
				slot.migrate::<GrowingAccount>().map(|_| ())
			}),
			Ok(())
		);
		assert_eq!(visited, 1);
		assert!(context.migrated_any());

		// A growing step whose rent deficit exceeds the cap fails closed.
		let mut payer =
			TestAccount::<8>::new(Address::new_from_array([1; 32]), program_id, 10_000, &[]);
		let mut system = TestAccount::<8>::new(crate::system::ID, program_id, 0, &[]);
		let mut poor =
			TestAccount::<8>::new(Address::new_from_array([3; 32]), program_id, 0, &[7, 0, 42]);
		let mut views = [payer.view(), system.view(), poor.view()];
		let mut context = MigrateContext::with_rent(&program_id, &mut views, Some(0), test_rent())
			.unwrap_or_else(|error| panic!("valid layout: {error:?}"));
		assert_eq!(
			context.for_each_account(|slot| slot.migrate::<GrowingAccount>().map(|_| ())),
			Err(PinaProgramError::MigrationLamportBudgetExceeded.into())
		);
	}

	#[cfg(feature = "account-resize")]
	#[test]
	fn funding_payer_accepts_transaction_or_pda_authority_without_allowing_aliases() {
		let owner = Address::new_from_array([9; 32]);
		let mut stored_account =
			TestAccount::<8>::new(Address::new_from_array([1; 32]), owner, 0, &[7, 0, 42]);
		let mut stored_payer =
			TestAccount::<8>::new(Address::new_from_array([2; 32]), owner, 100, &[]);
		stored_payer.header.is_signer = 0;
		let account = stored_account.view();
		let payer = stored_payer.view();

		assert_eq!(
			validate_funding_payer(&payer, &account, false),
			Err(ProgramError::MissingRequiredSignature)
		);
		assert_eq!(validate_funding_payer(&payer, &account, true), Ok(()));

		stored_payer.header.is_writable = 0;
		let payer = stored_payer.view();
		assert_eq!(
			validate_funding_payer(&payer, &account, true),
			Err(ProgramError::InvalidAccountData)
		);

		let mut duplicate =
			TestAccount::<8>::new(Address::new_from_array([1; 32]), owner, 100, &[]);
		let duplicate = duplicate.view();
		assert_eq!(
			validate_funding_payer(&duplicate, &account, true),
			Err(PinaProgramError::DuplicateMutableAccount.into())
		);
	}

	#[cfg(feature = "account-resize")]
	#[test]
	fn executor_grows_rewrites_validates_and_commits_version() {
		let owner = Address::new_from_array([9; 32]);
		let mut stored =
			TestAccount::<32>::new(Address::new_from_array([1; 32]), owner, 1_000, &[7, 0, 42]);
		let mut account = stored.view();
		let outcome = MigrateAccount {
			account: &mut account,
			payer: None,
			program_id: &owner,
			max_lamports: Some(0),
		}
		.invoke_with_rent::<GrowingAccount>(test_rent())
		.unwrap_or_else(|error| panic!("migrate account: {error:?}"));

		assert_eq!(
			outcome,
			AccountMigrationOutcome::Migrated {
				from: 0,
				to: 1,
				steps: 1,
			}
		);
		assert_eq!(account.data_len(), 4);
		assert_eq!(
			account
				.try_borrow()
				.unwrap_or_else(|error| panic!("borrow migrated data: {error:?}"))
				.as_ref(),
			[7, 1, 42, 99]
		);
	}

	#[cfg(feature = "account-resize")]
	#[test]
	fn executor_replans_each_adjacent_variable_length_step_atomically() {
		let owner = Address::new_from_array([9; 32]);
		let mut stored =
			TestAccount::<32>::new(Address::new_from_array([1; 32]), owner, 10_000, &[11, 0, 5]);
		let mut account = stored.view();
		let outcome = MigrateAccount {
			account: &mut account,
			payer: None,
			program_id: &owner,
			max_lamports: Some(0),
		}
		.invoke_with_rent::<TwoStepAccount>(test_rent())
		.unwrap_or_else(|error| panic!("migrate two-step account: {error:?}"));

		assert_eq!(
			outcome,
			AccountMigrationOutcome::Migrated {
				from: 0,
				to: 2,
				steps: 2,
			}
		);
		assert_eq!(account.data_len(), 5);
		assert_eq!(&*account.try_borrow().unwrap(), &[11, 2, 5, 9, 7]);
	}

	#[cfg(feature = "account-resize")]
	#[test]
	fn executor_shrinks_without_refunding_application_lamports() {
		let owner = Address::new_from_array([9; 32]);
		let mut stored = TestAccount::<32>::new(
			Address::new_from_array([1; 32]),
			owner,
			10_000,
			&[8, 0, 11, 42],
		);
		let mut account = stored.view();
		let before = account.lamports();
		let outcome = MigrateAccount {
			account: &mut account,
			payer: None,
			program_id: &owner,
			max_lamports: Some(0),
		}
		.invoke_with_rent::<ShrinkingAccount>(test_rent())
		.unwrap_or_else(|error| panic!("migrate account: {error:?}"));

		assert_eq!(
			outcome,
			AccountMigrationOutcome::Migrated {
				from: 0,
				to: 1,
				steps: 1,
			}
		);
		assert_eq!(account.data_len(), 3);
		assert_eq!(account.lamports(), before);
		assert_eq!(
			account
				.try_borrow()
				.unwrap_or_else(|error| panic!("borrow migrated data: {error:?}"))
				.as_ref(),
			[8, 1, 42]
		);
	}

	#[cfg(feature = "account-resize")]
	#[test]
	fn executor_rejects_future_versions_without_mutation() {
		let owner = Address::new_from_array([9; 32]);
		let original = [7, 2, 42, 99];
		let mut stored =
			TestAccount::<32>::new(Address::new_from_array([1; 32]), owner, 1_000, &original);
		let mut account = stored.view();
		let result = MigrateAccount {
			account: &mut account,
			payer: None,
			program_id: &owner,
			max_lamports: Some(0),
		}
		.invoke_with_rent::<GrowingAccount>(test_rent());

		assert_eq!(
			result,
			Err(PinaProgramError::InvalidMigrationVersion.into())
		);
		assert_eq!(
			account
				.try_borrow()
				.unwrap_or_else(|error| panic!("borrow rejected data: {error:?}"))
				.as_ref(),
			original
		);
	}

	#[cfg(feature = "account-resize")]
	#[test]
	fn public_executor_entrypoints_return_already_current_without_syscalls() {
		let owner = Address::new_from_array([9; 32]);
		let mut stored = TestAccount::<8>::new(
			Address::new_from_array([1; 32]),
			owner,
			1_000,
			&[7, 1, 42, 99],
		);
		let mut account = stored.view();
		let mut migration = MigrateAccount {
			account: &mut account,
			payer: None,
			program_id: &owner,
			max_lamports: Some(0),
		};
		assert_eq!(
			migration.invoke::<GrowingAccount>(),
			Ok(AccountMigrationOutcome::AlreadyCurrent { version: 1 })
		);
		assert_eq!(
			migration.invoke_signed::<GrowingAccount>(&[]),
			Ok(AccountMigrationOutcome::AlreadyCurrent { version: 1 })
		);
		assert_eq!(
			VersionedInstruction::validate_current_instruction(&[7, 1, 42, 13]),
			Err(ProgramError::InvalidInstructionData)
		);
	}

	#[cfg(feature = "account-resize")]
	#[test]
	fn public_executor_propagates_unavailable_rent_before_mutation() {
		let owner = Address::new_from_array([9; 32]);
		let original = [7, 0, 42];
		let mut stored =
			TestAccount::<8>::new(Address::new_from_array([1; 32]), owner, 0, &original);
		let mut account = stored.view();
		let result = MigrateAccount {
			account: &mut account,
			payer: None,
			program_id: &owner,
			max_lamports: Some(u64::MAX),
		}
		.invoke::<GrowingAccount>();

		assert_eq!(result, Err(ProgramError::UnsupportedSysvar));
		assert_eq!(&*account.try_borrow().unwrap(), &original);
	}

	#[cfg(feature = "account-resize")]
	#[test]
	fn executor_funds_growth_only_from_a_valid_explicit_payer() {
		let owner = Address::new_from_array([9; 32]);
		let mut stored_account =
			TestAccount::<8>::new(Address::new_from_array([1; 32]), owner, 0, &[7, 0, 42]);
		let mut stored_payer =
			TestAccount::<0>::new(Address::new_from_array([2; 32]), owner, 1_000, &[]);
		let mut account = stored_account.view();
		let payer = stored_payer.view();
		let outcome = MigrateAccount {
			account: &mut account,
			payer: Some(&payer),
			program_id: &owner,
			max_lamports: Some(u64::MAX),
		}
		.invoke_with_rent::<GrowingAccount>(test_rent())
		.unwrap_or_else(|error| panic!("funded migration: {error:?}"));

		assert!(matches!(
			outcome,
			AccountMigrationOutcome::Migrated {
				from: 0,
				to: 1,
				steps: 1
			}
		));
		assert_eq!(&*account.try_borrow().unwrap(), &[7, 1, 42, 99]);
	}

	#[cfg(feature = "account-resize")]
	#[test]
	fn executor_rejects_invalid_or_borrowed_payers_before_account_mutation() {
		let owner = Address::new_from_array([9; 32]);
		let original = [7, 0, 42];
		let mut stored_account =
			TestAccount::<8>::new(Address::new_from_array([1; 32]), owner, 0, &original);
		let mut stored_readonly_payer =
			TestAccount::<0>::new(Address::new_from_array([2; 32]), owner, 1_000, &[]);
		stored_readonly_payer.header.is_writable = 0;
		let mut account = stored_account.view();
		let readonly_payer = stored_readonly_payer.view();
		assert_eq!(
			MigrateAccount {
				account: &mut account,
				payer: Some(&readonly_payer),
				program_id: &owner,
				max_lamports: Some(u64::MAX),
			}
			.invoke_with_rent::<GrowingAccount>(test_rent()),
			Err(ProgramError::InvalidAccountData)
		);
		assert_eq!(&*account.try_borrow().unwrap(), &original);

		let mut stored_account =
			TestAccount::<8>::new(Address::new_from_array([3; 32]), owner, 0, &original);
		let mut stored_borrowed_payer =
			TestAccount::<1>::new(Address::new_from_array([4; 32]), owner, 1_000, &[0]);
		let mut account = stored_account.view();
		let borrowed_payer = stored_borrowed_payer.view();
		let payer_guard = borrowed_payer
			.try_borrow()
			.unwrap_or_else(|error| panic!("borrow payer: {error:?}"));
		assert_eq!(
			MigrateAccount {
				account: &mut account,
				payer: Some(&borrowed_payer),
				program_id: &owner,
				max_lamports: Some(u64::MAX),
			}
			.invoke_with_rent::<GrowingAccount>(test_rent()),
			Err(ProgramError::AccountBorrowFailed)
		);
		drop(payer_guard);
		assert_eq!(&*account.try_borrow().unwrap(), &original);
	}

	#[cfg(feature = "account-resize")]
	#[test]
	fn invalid_rent_is_rejected_before_account_or_payer_mutation() {
		let owner = Address::new_from_array([9; 32]);
		let original = [7, 0, 42];
		let mut stored =
			TestAccount::<8>::new(Address::new_from_array([1; 32]), owner, 0, &original);
		let mut account = stored.view();
		let rent = Rent::from_bytes(&u64::MAX.to_le_bytes())
			.unwrap_or_else(|error| panic!("construct invalid rent: {error:?}"));
		let result = MigrateAccount {
			account: &mut account,
			payer: None,
			program_id: &owner,
			max_lamports: Some(u64::MAX),
		}
		.invoke_with_rent::<GrowingAccount>(rent);

		assert_eq!(result, Err(ProgramError::InvalidArgument));
		assert_eq!(&*account.try_borrow().unwrap(), &original);
	}

	#[cfg(feature = "account-resize")]
	#[test]
	fn executor_rejects_untrusted_account_boundaries_before_mutation() {
		let program_id = Address::new_from_array([9; 32]);

		let mut wrong_owner = TestAccount::<8>::new(
			Address::new_from_array([1; 32]),
			Address::new_from_array([8; 32]),
			1_000,
			&[7, 0, 42],
		);
		let mut account = wrong_owner.view();
		assert_eq!(
			MigrateAccount {
				account: &mut account,
				payer: None,
				program_id: &program_id,
				max_lamports: Some(0),
			}
			.invoke_with_rent::<GrowingAccount>(test_rent()),
			Err(ProgramError::InvalidAccountOwner)
		);
		assert_eq!(&*account.try_borrow().unwrap(), &[7, 0, 42]);

		let mut readonly = TestAccount::<8>::new(
			Address::new_from_array([2; 32]),
			program_id,
			1_000,
			&[7, 0, 42],
		);
		readonly.header.is_writable = 0;
		let mut account = readonly.view();
		assert_eq!(
			MigrateAccount {
				account: &mut account,
				payer: None,
				program_id: &program_id,
				max_lamports: Some(0),
			}
			.invoke_with_rent::<GrowingAccount>(test_rent()),
			Err(ProgramError::InvalidAccountData)
		);
		assert_eq!(&*account.try_borrow().unwrap(), &[7, 0, 42]);

		for rejected in [&[8, 0, 42][..], &[7, 0, 42, 13][..], &[7, 1, 42, 13][..]] {
			let mut stored = TestAccount::<8>::new(
				Address::new_from_array([3; 32]),
				program_id,
				1_000,
				rejected,
			);
			let mut account = stored.view();
			assert!(
				MigrateAccount {
					account: &mut account,
					payer: None,
					program_id: &program_id,
					max_lamports: Some(0),
				}
				.invoke_with_rent::<GrowingAccount>(test_rent())
				.is_err()
			);
			assert_eq!(&*account.try_borrow().unwrap(), rejected);
		}
	}

	#[cfg(feature = "account-resize")]
	#[test]
	fn executor_enforces_plan_step_header_and_growth_budgets() {
		let owner = Address::new_from_array([9; 32]);
		// A plan that does not describe exactly the next adjacent step
		// (`[9, 0, 0]`) or whose target sits below the migration header
		// (`[9, 0, 1]`) cannot be applied and reports `MigrationUnavailable`.
		for source in [[9, 0, 0], [9, 0, 1]] {
			let mut stored =
				TestAccount::<8>::new(Address::new_from_array([1; 32]), owner, 1_000, &source);
			let mut account = stored.view();
			assert_eq!(
				MigrateAccount {
					account: &mut account,
					payer: None,
					program_id: &owner,
					max_lamports: Some(u64::MAX),
				}
				.invoke_with_rent::<AdversarialPlanAccount>(test_rent()),
				Err(PinaProgramError::MigrationUnavailable.into())
			);
			assert_eq!(&*account.try_borrow().unwrap(), &source);
		}

		// A plan whose working size exceeds the instruction's original size by
		// more than `MAX_PERMITTED_DATA_INCREASE` reports the growth code.
		let source = [9, 0, 2];
		let mut stored =
			TestAccount::<8>::new(Address::new_from_array([1; 32]), owner, 1_000, &source);
		let mut account = stored.view();
		assert_eq!(
			MigrateAccount {
				account: &mut account,
				payer: None,
				program_id: &owner,
				max_lamports: Some(u64::MAX),
			}
			.invoke_with_rent::<AdversarialPlanAccount>(test_rent()),
			Err(PinaProgramError::MigrationAccountGrowthExceeded.into())
		);
		assert_eq!(&*account.try_borrow().unwrap(), &source);

		let mut stored =
			TestAccount::<8>::new(Address::new_from_array([1; 32]), owner, 1_000, &[11, 0, 5]);
		let mut account = stored.view();
		assert_eq!(
			MigrateAccount {
				account: &mut account,
				payer: None,
				program_id: &owner,
				max_lamports: Some(u64::MAX),
			}
			.invoke_with_rent::<StepBudgetAccount>(test_rent()),
			Err(PinaProgramError::MigrationUnavailable.into())
		);
	}

	/// The three executor budget failures must each carry their own code so a
	/// developer can tell the workspace, realloc-growth, and lamport-cap
	/// conditions apart without a debugger.
	#[cfg(feature = "account-resize")]
	#[test]
	fn executor_budget_failures_are_separately_diagnosable() {
		let owner = Address::new_from_array([9; 32]);

		// Workspace: the caller's stack buffer is smaller than WORKING_SIZE.
		let mut short_workspace = [0_u8; 3];
		let workspace =
			normalize_instruction_data::<VersionedInstruction>(&[7, 0, 42], &mut short_workspace)
				.expect_err("a workspace below WORKING_SIZE must fail");
		assert_eq!(
			workspace,
			PinaProgramError::MigrationWorkspaceExceeded.into()
		);

		// Growth: one step needs more than the runtime's per-instruction
		// growth cap over the account's size at instruction start.
		let mut stored =
			TestAccount::<8>::new(Address::new_from_array([1; 32]), owner, 1_000, &[9, 0, 2]);
		let mut account = stored.view();
		let growth = MigrateAccount {
			account: &mut account,
			payer: None,
			program_id: &owner,
			max_lamports: Some(u64::MAX),
		}
		.invoke_with_rent::<AdversarialPlanAccount>(test_rent())
		.expect_err("growth beyond MAX_PERMITTED_DATA_INCREASE must fail");
		assert_eq!(
			growth,
			PinaProgramError::MigrationAccountGrowthExceeded.into()
		);

		// Lamports: the rent deficit exceeds the explicit budget.
		let mut stored =
			TestAccount::<8>::new(Address::new_from_array([1; 32]), owner, 0, &[7, 0, 42]);
		let mut account = stored.view();
		let lamports = MigrateAccount {
			account: &mut account,
			payer: None,
			program_id: &owner,
			max_lamports: Some(0),
		}
		.invoke_with_rent::<GrowingAccount>(test_rent())
		.expect_err("a rent deficit beyond max_lamports must fail");
		assert_eq!(
			lamports,
			PinaProgramError::MigrationLamportBudgetExceeded.into()
		);

		// A developer triaging a failed migration must be able to tell the
		// three remedies apart from the code alone.
		assert_ne!(workspace, growth);
		assert_ne!(workspace, lamports);
		assert_ne!(growth, lamports);
	}

	/// Even one byte of growth may charge the whole existing rent deficit.
	/// An omitted or insufficient cap must reject it before any effect.
	#[cfg(feature = "account-resize")]
	#[test]
	fn funded_growth_requires_an_explicit_sufficient_lamport_budget() {
		let owner = Address::new_from_array([9; 32]);
		let mut payer =
			TestAccount::<32>::new(Address::new_from_array([8; 32]), owner, 1_000_000, &[]);
		let payer = payer.view();
		let required = test_rent().try_minimum_balance(4).unwrap();
		let incremental = required - test_rent().try_minimum_balance(3).unwrap();
		assert!(required > incremental);

		for max_lamports in [None, Some(0), Some(incremental), Some(required - 1)] {
			let mut stored =
				TestAccount::<8>::new(Address::new_from_array([1; 32]), owner, 0, &[7, 0, 42]);
			let mut account = stored.view();
			let result = MigrateAccount {
				account: &mut account,
				payer: Some(&payer),
				program_id: &owner,
				max_lamports,
			}
			.invoke_with_rent::<GrowingAccount>(test_rent());

			assert_eq!(
				result,
				Err(PinaProgramError::MigrationLamportBudgetExceeded.into())
			);
			assert_eq!(account.lamports(), 0);
			assert_eq!(&*account.try_borrow().unwrap(), &[7, 0, 42]);
			assert_eq!(payer.lamports(), 1_000_000);
		}

		let mut stored =
			TestAccount::<8>::new(Address::new_from_array([1; 32]), owner, 0, &[7, 0, 42]);
		let mut account = stored.view();
		MigrateAccount {
			account: &mut account,
			payer: Some(&payer),
			program_id: &owner,
			max_lamports: Some(required),
		}
		.invoke_with_rent::<GrowingAccount>(test_rent())
		.expect("an explicit cap equal to the full deficit permits the migration");
		assert_eq!(&*account.try_borrow().unwrap(), &[7, 1, 42, 99]);
	}

	/// No-funding migrations still work through the reserved route without a cap.
	#[cfg(feature = "account-resize")]
	#[test]
	fn absent_route_budget_permits_only_rent_free_slots() {
		let owner = Address::new_from_array([9; 32]);
		let mut payer =
			TestAccount::<0>::new(Address::new_from_array([1; 32]), owner, 1_000_000, &[]);
		let mut system = TestAccount::<0>::new(crate::system::ID, owner, 0, &[]);
		let prepaid = test_rent().try_minimum_balance(4).unwrap();
		let mut funded = TestAccount::<8>::new(
			Address::new_from_array([2; 32]),
			owner,
			prepaid,
			&[7, 0, 42],
		);
		let mut poor =
			TestAccount::<8>::new(Address::new_from_array([3; 32]), owner, 0, &[7, 0, 42]);
		let mut views = [payer.view(), system.view(), funded.view(), poor.view()];
		let mut context = MigrateContext::with_rent(&owner, &mut views, None, test_rent()).unwrap();

		assert_eq!(
			context.for_each_account(|slot| {
				slot.migrate::<GrowingAccount>()?;
				Ok(())
			}),
			Err(PinaProgramError::MigrationLamportBudgetExceeded.into())
		);
		assert_eq!(&*views[2].try_borrow().unwrap(), &[7, 1, 42, 99]);
		assert_eq!(views[2].lamports(), prepaid);
		assert_eq!(&*views[3].try_borrow().unwrap(), &[7, 0, 42]);
		assert_eq!(views[3].lamports(), 0);
		assert_eq!(views[0].lamports(), 1_000_000);
	}

	/// A stale account beyond the generated `MAX_INLINE_STEPS` reports
	/// `MigrationUnavailable`; the identical bytes migrate once the ladder
	/// exposes enough inline steps, which is the documented remedy.
	#[cfg(feature = "account-resize")]
	#[test]
	fn ladder_beyond_max_inline_steps_reports_unavailable_and_rebalancing_succeeds() {
		let owner = Address::new_from_array([9; 32]);
		let source = [11, 0, 5];

		// `StepBudgetAccount` shares `TwoStepAccount`'s two adjacent
		// transitions but declares a one-step ladder, so a v0 account sits
		// beyond `MAX_INLINE_STEPS`.
		assert_eq!(
			<StepBudgetAccount as MigratableAccount>::MAX_INLINE_STEPS,
			1
		);
		let mut stored =
			TestAccount::<32>::new(Address::new_from_array([1; 32]), owner, 10_000, &source);
		let mut account = stored.view();
		assert_eq!(
			MigrateAccount {
				account: &mut account,
				payer: None,
				program_id: &owner,
				max_lamports: Some(0),
			}
			.invoke_with_rent::<StepBudgetAccount>(test_rent()),
			Err(PinaProgramError::MigrationUnavailable.into())
		);

		// `TwoStepAccount` declares a two-step ladder for the same contract,
		// so the same bytes reach v2 without funding: the fix is exposing
		// enough inline steps (or rebalancing the ladder), not changing the
		// account.
		let mut stored =
			TestAccount::<32>::new(Address::new_from_array([1; 32]), owner, 10_000, &source);
		let mut account = stored.view();
		let outcome = MigrateAccount {
			account: &mut account,
			payer: None,
			program_id: &owner,
			max_lamports: Some(0),
		}
		.invoke_with_rent::<TwoStepAccount>(test_rent())
		.unwrap_or_else(|error| panic!("rebalanced ladder: {error:?}"));
		assert_eq!(
			outcome,
			AccountMigrationOutcome::Migrated {
				from: 0,
				to: 2,
				steps: 2,
			}
		);
		assert_eq!(&*account.try_borrow().unwrap(), &[11, 2, 5, 9, 7]);
	}

	#[cfg(feature = "account-resize")]
	#[test]
	fn adversarial_fixture_contracts_reject_every_unmodeled_shape() {
		assert_eq!(
			ShrinkingAccount::plan_migration(&[8, 0, 1]),
			Err(ProgramError::InvalidAccountData)
		);
		assert_eq!(
			ShrinkingAccount::validate_migration_destination(1, &[8, 1]),
			Err(ProgramError::InvalidAccountData)
		);
		assert_eq!(
			AdversarialPlanAccount::plan_migration(&[9, 0, 3]),
			Err(ProgramError::InvalidAccountData)
		);
		AdversarialPlanAccount::apply_migration((), &mut []);
		assert_eq!(
			AdversarialPlanAccount::validate_migration_destination(1, &[]),
			Ok(())
		);
		assert_eq!(
			InvalidDestinationAccount::plan_migration(&[10, 0, 41]),
			Err(ProgramError::InvalidAccountData)
		);
		assert_eq!(
			InvalidDestinationAccount::validate_migration_destination(1, &[10, 1, 99]),
			Err(ProgramError::InvalidAccountData)
		);
		assert_eq!(
			InvalidDestinationAccount::validate_migration_destination(1, &[10, 1, 42]),
			Ok(())
		);
		assert_eq!(
			TwoStepAccount::plan_migration(&[11, 2, 5, 9, 7]),
			Err(ProgramError::InvalidAccountData)
		);
		assert_eq!(
			FundedLadderAccount::plan_migration(&[12, 2, 5, 9, 7]),
			Err(ProgramError::InvalidAccountData)
		);
		FundedLadderAccount::apply_migration(9, &mut [0_u8; 1]);
		assert_eq!(
			FundedLadderAccount::validate_migration_destination(2, &[12, 2, 5]),
			Err(ProgramError::InvalidAccountData)
		);
		let mut ignored = [0_u8; 1];
		TwoStepAccount::apply_migration(2, &mut ignored);
		assert_eq!(
			TwoStepAccount::validate_migration_destination(3, &ignored),
			Err(ProgramError::InvalidAccountData)
		);
		let plan = StepBudgetAccount::plan_migration(&[11, 0, 5])
			.unwrap_or_else(|error| panic!("delegate migration plan: {error:?}"));
		let mut destination = [11, 0, 5, 0];
		StepBudgetAccount::apply_migration(plan.into_payload(), &mut destination);
		assert_eq!(
			StepBudgetAccount::validate_migration_destination(1, &[11, 1, 5, 9]),
			Ok(())
		);
	}

	#[cfg(feature = "account-resize")]
	#[test]
	fn executor_aborts_instead_of_returning_an_error_after_mutation() {
		const RETURNED_EXIT_CODE: i32 = 86;
		for scenario in ["destination", "planner"] {
			let output = std::process::Command::new(
				std::env::current_exe()
					.unwrap_or_else(|error| panic!("locate test binary: {error}")),
			)
			.arg("--exact")
			.arg("migration::tests::post_mutation_invariant_failure_child")
			.arg("--nocapture")
			.env("PINA_TEST_POST_MUTATION_ABORT_CHILD", scenario)
			.output()
			.unwrap_or_else(|error| panic!("run {scenario} abort probe: {error}"));

			assert!(!output.status.success(), "{scenario} failure was returned");
			assert_ne!(output.status.code(), Some(RETURNED_EXIT_CODE),);
		}
	}

	#[cfg(feature = "account-resize")]
	#[test]
	fn executor_aborts_when_a_later_hop_needs_funding() {
		let output = std::process::Command::new(
			std::env::current_exe().unwrap_or_else(|error| panic!("locate test binary: {error}")),
		)
		.arg("--exact")
		.arg("migration::tests::funded_ladder_transfer_failure_child")
		.arg("--nocapture")
		.env("PINA_TEST_FUNDED_LADDER_CHILD", "funded")
		.output()
		.unwrap_or_else(|error| panic!("run funded ladder probe: {error}"));

		assert!(
			!output.status.success(),
			"a second-hop funding failure was returned instead of aborting"
		);
		assert_ne!(output.status.code(), Some(86));
	}

	#[cfg(feature = "account-resize")]
	#[test]
	fn funded_ladder_transfer_failure_child() {
		let Some(scenario) = std::env::var_os("PINA_TEST_FUNDED_LADDER_CHILD") else {
			return;
		};
		assert_eq!(scenario, "funded");

		let owner = Address::new_from_array([9; 32]);
		let rent = test_rent();
		// Exactly rent-exempt at the v1 size: hop one resizes for free, and
		// hop two must then fund one more lamport of rent from the payer.
		let start = rent
			.try_minimum_balance(4)
			.unwrap_or_else(|error| panic!("rent for v1: {error}"));
		let mut stored =
			TestAccount::<32>::new(Address::new_from_array([1; 32]), owner, start, &[12, 0, 5]);
		let mut stored_payer =
			TestAccount::<32>::new(Address::new_from_array([2; 32]), owner, 10_000, &[]);
		let mut account = stored.view();
		let payer = stored_payer.view();

		let outcome = MigrateAccount {
			account: &mut account,
			payer: Some(&payer),
			program_id: &owner,
			max_lamports: Some(u64::MAX),
		}
		.invoke_with_rent::<FundedLadderAccount>(rent);

		// Reaching this point means the post-mutation transfer was returned
		// as a catchable error instead of aborting the instruction.
		assert!(
			matches!(outcome, Err(ProgramError::InvalidArgument)),
			"the funded ladder must abort at the second transfer: {outcome:?}"
		);
	}

	#[cfg(feature = "account-resize")]
	#[test]
	fn post_mutation_invariant_failure_child() {
		const RETURNED_EXIT_CODE: i32 = 86;
		let Some(scenario) = std::env::var_os("PINA_TEST_POST_MUTATION_ABORT_CHILD") else {
			return;
		};

		let owner = Address::new_from_array([9; 32]);
		if scenario == "destination" {
			let mut stored =
				TestAccount::<8>::new(Address::new_from_array([1; 32]), owner, 1_000, &[10, 0, 42]);
			let mut account = stored.view();
			let _result = MigrateAccount {
				account: &mut account,
				payer: None,
				program_id: &owner,
				max_lamports: Some(0),
			}
			.invoke_with_rent::<InvalidDestinationAccount>(test_rent());
		} else {
			let mut stored =
				TestAccount::<8>::new(Address::new_from_array([1; 32]), owner, 1_000, &[12, 0, 5]);
			let mut account = stored.view();
			let _result = MigrateAccount {
				account: &mut account,
				payer: None,
				program_id: &owner,
				max_lamports: Some(0),
			}
			.invoke_with_rent::<PlannerFailureAfterMutation>(test_rent());
		}

		std::process::exit(RETURNED_EXIT_CODE);
	}

	#[cfg(feature = "account-resize")]
	#[test]
	fn executor_requires_explicitly_capped_funding() {
		let owner = Address::new_from_array([9; 32]);
		let mut stored =
			TestAccount::<8>::new(Address::new_from_array([1; 32]), owner, 0, &[7, 0, 42]);
		let mut account = stored.view();
		assert_eq!(
			MigrateAccount {
				account: &mut account,
				payer: None,
				program_id: &owner,
				max_lamports: Some(0),
			}
			.invoke_with_rent::<GrowingAccount>(test_rent()),
			Err(PinaProgramError::MigrationLamportBudgetExceeded.into())
		);

		assert_eq!(account.lamports(), 0);
		assert_eq!(account.data_len(), 3);
		assert_eq!(&*account.try_borrow().unwrap(), &[7, 0, 42]);

		assert_eq!(
			MigrateAccount {
				account: &mut account,
				payer: None,
				program_id: &owner,
				max_lamports: Some(u64::MAX),
			}
			.invoke_with_rent::<GrowingAccount>(test_rent()),
			Err(PinaProgramError::MigrationRequired.into())
		);
		assert_eq!(&*account.try_borrow().unwrap(), &[7, 0, 42]);
	}

	#[cfg(feature = "account-resize")]
	#[test]
	fn executor_zero_fills_prefunded_first_effect_resize_and_validates_once_per_step() {
		use core::sync::atomic::AtomicUsize;
		use core::sync::atomic::Ordering;

		use pinocchio::Resize as _;

		static VALIDATE_DEST_CALLS: AtomicUsize = AtomicUsize::new(0);
		static VALIDATE_CURRENT_CALLS: AtomicUsize = AtomicUsize::new(0);

		struct ResidueCheckAccount;

		impl HasDiscriminator for ResidueCheckAccount {
			type Type = u8;

			const VALUE: Self::Type = 21;
		}

		impl HasMigrationVersion for ResidueCheckAccount {
			type Version = u8;

			const CURRENT_VERSION: Self::Version = 2;
		}

		impl MigratableAccount for ResidueCheckAccount {
			type Plan = u32;

			const MAX_INLINE_STEPS: u16 = 2;

			fn plan_migration(
				data: &[u8],
			) -> Result<AccountMigrationPlan<Self::Plan>, ProgramError> {
				match data {
					[Self::VALUE, 0, _] => AccountMigrationPlan::try_new(0, 1, 4, 1, 0),
					[Self::VALUE, 1, _, 0] => AccountMigrationPlan::try_new(1, 2, 5, 1, 1),
					_ => Err(ProgramError::InvalidAccountData),
				}
			}

			fn apply_migration(_plan: Self::Plan, _destination: &mut [u8]) {
				// Deliberately leave newly grown tail bytes untouched: both the
				// first-effect resize (step 0 -> 1) and the subsequent resize
				// (step 1 -> 2) must have zero-filled them.
			}

			fn validate_migration_destination(version: u32, data: &[u8]) -> ProgramResult {
				VALIDATE_DEST_CALLS.fetch_add(1, Ordering::Relaxed);
				match (version, data) {
					(1, [Self::VALUE, 1, 42, 0]) | (2, [Self::VALUE, 2, 42, 0, 0]) => Ok(()),
					_ => Err(ProgramError::InvalidAccountData),
				}
			}

			fn validate_current_migration(data: &[u8]) -> ProgramResult {
				VALIDATE_CURRENT_CALLS.fetch_add(1, Ordering::Relaxed);
				Self::require_current_migration_version(data)?;
				match data {
					[Self::VALUE, 2, 42, 0, 0] => Ok(()),
					_ => Err(ProgramError::InvalidAccountData),
				}
			}
		}

		assert_eq!(
			ResidueCheckAccount::plan_migration(&[]),
			Err(ProgramError::InvalidAccountData)
		);
		assert_eq!(
			ResidueCheckAccount::validate_migration_destination(1, &[]),
			Err(ProgramError::InvalidAccountData)
		);
		assert_eq!(
			ResidueCheckAccount::validate_current_migration(&[21, 2, 0]),
			Err(ProgramError::InvalidAccountData)
		);

		VALIDATE_DEST_CALLS.store(0, Ordering::Relaxed);
		VALIDATE_CURRENT_CALLS.store(0, Ordering::Relaxed);

		let owner = Address::new_from_array([9; 32]);
		// Start with 5 non-zero bytes, shrink to 3 so bytes [3..5] hold
		// non-zero realloc residue, then migrate from 3 -> 4 -> 5 bytes.
		let mut stored = TestAccount::<8>::new(
			Address::new_from_array([3; 32]),
			owner,
			10_000,
			&[21, 0, 42, 0xAA, 0xBB],
		);
		let mut account = stored.view();
		account.resize(3).expect("shrink to leave residue");

		let outcome = MigrateAccount {
			account: &mut account,
			payer: None,
			program_id: &owner,
			max_lamports: Some(0),
		}
		.invoke_with_rent::<ResidueCheckAccount>(test_rent())
		.expect("prefunded grow migration");

		assert_eq!(
			outcome,
			AccountMigrationOutcome::Migrated {
				from: 0,
				to: 2,
				steps: 2,
			}
		);
		assert_eq!(&*account.try_borrow().unwrap(), &[21, 2, 42, 0, 0]);
		// Step 0->1 calls validate_migration_destination once; step 1->2 calls
		// validate_current_migration once (no double validation or finish re-check).
		assert_eq!(VALIDATE_DEST_CALLS.load(Ordering::Relaxed), 1);
		assert_eq!(VALIDATE_CURRENT_CALLS.load(Ordering::Relaxed), 1);
	}

	#[cfg(feature = "account-resize")]
	#[test]
	#[allow(unsafe_code)]
	fn stale_resized_migrated_account_returns_migration_required_on_all_loaders() {
		use crate::AccountInfoValidation as _;
		use crate::AsAccount as _;
		use crate::PinaAccount;
		use crate::PinaPodFixed;

		#[repr(C)]
		#[derive(Clone, Copy)]
		struct ResizedEnvelopedZc {
			discriminator: [u8; 1],
			migration_version: [u8; 1],
			value: [u8; 8],
			added: [u8; 4],
		}

		impl pinapod::ZcValidate for ResizedEnvelopedZc {
			const TRIVIALLY_VALID: bool = true;

			fn validate_ref(_: &Self) -> Result<(), pinapod::PinaPodError> {
				Ok(())
			}
		}

		// SAFETY: `ResizedEnvelopedZc` is `#[repr(C)]`, alignment 1, no padding, all bit patterns valid.
		unsafe impl pinapod::ZcElem for ResizedEnvelopedZc {}

		struct ResizedEnveloped;

		impl pinapod::PinaPod for ResizedEnveloped {}

		// SAFETY: `ResizedEnvelopedZc` is the complete fixed representation of `ResizedEnveloped`.
		unsafe impl PinaPodFixed for ResizedEnveloped {
			type Zc = ResizedEnvelopedZc;
		}

		impl HasDiscriminator for ResizedEnveloped {
			type Type = u8;

			const VALUE: Self::Type = 33;
		}

		impl HasMigrationVersion for ResizedEnveloped {
			type Version = u8;

			const CURRENT_VERSION: Self::Version = 1;
		}

		impl PinaAccount for ResizedEnveloped {
			const HAS_HISTORICAL_MIGRATIONS: bool = true;

			fn require_current_migration_envelope(data: &[u8]) -> ProgramResult {
				<Self as HasMigrationVersion>::require_current_migration_version(data)?;
				Ok(())
			}

			fn write_zc_discriminator(value: &mut <Self as PinaPodFixed>::Zc) {
				value.discriminator = [Self::VALUE];
				value.migration_version = [Self::CURRENT_VERSION];
			}
		}

		let owner = Address::new_from_array([9; 32]);
		// Verify current-version initialization and read succeed cleanly.
		let mut current_bytes = [0_u8; 14];
		<ResizedEnveloped as PinaAccount>::initialize(&mut current_bytes, |zc| {
			zc.value = 7_u64.to_le_bytes();
			zc.added = 3_u32.to_le_bytes();
			Ok(())
		})
		.expect("initialize current version");
		assert!(ResizedEnveloped::validate_account_data(&current_bytes).is_ok());
		let current_ref = ResizedEnveloped::try_from_bytes(&current_bytes).expect("read current");
		assert!(<ResizedEnvelopedZc as pinapod::ZcValidate>::validate_ref(current_ref).is_ok());
		assert_eq!(current_ref.value, 7_u64.to_le_bytes());
		assert_eq!(
			ResizedEnveloped::try_from_bytes_mut(&mut current_bytes)
				.expect("read current mut")
				.added,
			3_u32.to_le_bytes()
		);

		// v0 had 10 bytes (disc + version=0 + value); v1 has 14 bytes.
		let mut stale_bytes = [33_u8, 0, 1, 2, 3, 4, 5, 6, 7, 8];
		assert_eq!(
			ResizedEnveloped::validate_account_data(&stale_bytes),
			Err(PinaProgramError::MigrationRequired.into())
		);
		assert_eq!(
			ResizedEnveloped::try_from_bytes(&stale_bytes).err(),
			Some(PinaProgramError::MigrationRequired.into())
		);
		assert_eq!(
			ResizedEnveloped::try_from_bytes_mut(&mut stale_bytes).err(),
			Some(PinaProgramError::MigrationRequired.into())
		);

		let mut stored_stale =
			TestAccount::<16>::new(Address::new_from_array([4; 32]), owner, 1_000, &stale_bytes);
		let mut stale_view = stored_stale.view();
		assert_eq!(
			stale_view.as_account::<ResizedEnveloped>(&owner).err(),
			Some(PinaProgramError::MigrationRequired.into())
		);
		assert_eq!(
			stale_view.as_account_mut::<ResizedEnveloped>(&owner).err(),
			Some(PinaProgramError::MigrationRequired.into())
		);
		assert_eq!(
			stale_view.assert_type::<ResizedEnveloped>(&owner).err(),
			Some(PinaProgramError::MigrationRequired.into())
		);
		assert_eq!(
			crate::__load_account_inlined::<ResizedEnveloped>(&stale_view, &owner).err(),
			Some(PinaProgramError::MigrationRequired.into())
		);
		assert_eq!(
			crate::__load_account_mut_inlined::<ResizedEnveloped>(&mut stale_view, &owner).err(),
			Some(PinaProgramError::MigrationRequired.into())
		);

		// Future version at wrong size returns InvalidMigrationVersion.
		let future_bytes = [33_u8, 2, 0, 0];
		assert_eq!(
			ResizedEnveloped::validate_account_data(&future_bytes),
			Err(PinaProgramError::InvalidMigrationVersion.into())
		);

		// Current version at wrong size still returns InvalidAccountSize / InvalidAccountData.
		let mut truncated_current = [33_u8, 1, 0, 0];
		assert_eq!(
			ResizedEnveloped::validate_account_data(&truncated_current),
			Err(ProgramError::InvalidAccountData)
		);
		assert_eq!(
			ResizedEnveloped::try_from_bytes(&truncated_current).err(),
			Some(ProgramError::InvalidAccountData)
		);
		assert_eq!(
			ResizedEnveloped::try_from_bytes_mut(&mut truncated_current).err(),
			Some(ProgramError::InvalidAccountData)
		);
		let mut stored_truncated = TestAccount::<16>::new(
			Address::new_from_array([5; 32]),
			owner,
			1_000,
			&truncated_current,
		);
		let truncated_view = stored_truncated.view();
		assert_eq!(
			truncated_view.as_account::<ResizedEnveloped>(&owner).err(),
			Some(PinaProgramError::InvalidAccountSize.into())
		);

		// Wrong discriminator at wrong size still returns InvalidAccountData / InvalidAccountSize.
		let mut wrong_disc = [99_u8, 0, 0, 0];
		assert_eq!(
			ResizedEnveloped::validate_account_data(&wrong_disc),
			Err(ProgramError::InvalidAccountData)
		);
		assert_eq!(
			ResizedEnveloped::try_from_bytes(&wrong_disc).err(),
			Some(ProgramError::InvalidAccountData)
		);
		assert_eq!(
			ResizedEnveloped::try_from_bytes_mut(&mut wrong_disc).err(),
			Some(ProgramError::InvalidAccountData)
		);
		let mut stored_wrong_disc =
			TestAccount::<16>::new(Address::new_from_array([6; 32]), owner, 1_000, &wrong_disc);
		let mut wrong_disc_view = stored_wrong_disc.view();
		assert_eq!(
			wrong_disc_view.as_account::<ResizedEnveloped>(&owner).err(),
			Some(PinaProgramError::InvalidAccountSize.into())
		);
		assert_eq!(
			wrong_disc_view
				.as_account_mut::<ResizedEnveloped>(&owner)
				.err(),
			Some(PinaProgramError::InvalidAccountSize.into())
		);
		assert_eq!(
			wrong_disc_view
				.assert_type::<ResizedEnveloped>(&owner)
				.err(),
			Some(PinaProgramError::InvalidAccountSize.into())
		);
		assert_eq!(
			crate::__load_account_inlined::<ResizedEnveloped>(&wrong_disc_view, &owner).err(),
			Some(PinaProgramError::InvalidAccountSize.into())
		);
		assert_eq!(
			crate::__load_account_mut_inlined::<ResizedEnveloped>(&mut wrong_disc_view, &owner)
				.err(),
			Some(PinaProgramError::InvalidAccountSize.into())
		);
	}

	#[cfg(feature = "compact")]
	#[test]
	fn compact_migration_writer_restores_discriminator_and_rejects_mismatched_lengths() {
		struct FakeCompact;

		impl crate::PinaPod for FakeCompact {}

		// SAFETY: test-only mock compact layout validating exact lengths in `MIN_SIZE..=MAX_SIZE`.
		unsafe impl crate::PinaPodCompact for FakeCompact {
			type Header = [u8; 3];

			const HEADER_SIZE: usize = 3;
			const MAX_SIZE: usize = 8;
			const MIN_SIZE: usize = 3;
			const TAIL_ALIGNMENT: usize = 1;

			fn validate(_data: &[u8]) -> Result<(), crate::PinaPodError> {
				Ok(())
			}

			fn validate_storage_len(len: usize) -> Result<(), crate::PinaPodError> {
				if (Self::MIN_SIZE..=Self::MAX_SIZE).contains(&len) {
					Ok(())
				} else {
					Err(crate::PinaPodError::InvalidLength)
				}
			}
		}

		struct FakePatch {
			written_len: usize,
			fill_byte: u8,
		}

		impl crate::PinaPodPatch<FakeCompact> for FakePatch {
			fn updated_len(&self, _data: &[u8]) -> Result<usize, crate::PinaPodError> {
				Ok(self.written_len)
			}

			fn update(&self, data: &mut [u8]) -> Result<usize, crate::PinaPodError> {
				self.initialize(data)
			}

			fn initialize(&self, data: &mut [u8]) -> Result<usize, crate::PinaPodError> {
				data.fill(self.fill_byte);
				Ok(self.written_len)
			}
		}

		let mut buf = [0_u8; 5];
		let mut writer = CompactMigrationWriter::<FakeCompact>::new(&mut buf, &[0xAB, 0xCD]);
		let written = writer
			.write(FakePatch {
				written_len: 5,
				fill_byte: 0x55,
			})
			.expect("matching length succeeds");
		assert_eq!(written, 5);
		assert_eq!(buf, [0xAB, 0xCD, 0x55, 0x55, 0x55]);

		// Discriminator filling the exact destination slice succeeds.
		let mut exact_buf = [0_u8; 2];
		let mut exact_writer =
			CompactMigrationWriter::<FakeCompact>::new(&mut exact_buf, &[0xDE, 0xAD]);
		assert_eq!(
			exact_writer.write(FakePatch {
				written_len: 2,
				fill_byte: 0x11,
			}),
			Ok(2)
		);
		assert_eq!(exact_buf, [0xDE, 0xAD]);

		// Shorter encoded length within planned spare capacity succeeds and leaves
		// trailing bytes zeroed.
		let mut buf = [0x99_u8; 5];
		let mut writer = CompactMigrationWriter::<FakeCompact>::new(&mut buf, &[0xAB]);
		assert_eq!(
			writer.write(FakePatch {
				written_len: 4,
				fill_byte: 0x77,
			}),
			Ok(4)
		);
		assert_eq!(buf, [0xAB, 0x77, 0x77, 0x77, 0x00]);

		// Encoded length exceeding destination slice fails closed and zeroes buffer.
		let mut buf = [0x99_u8; 5];
		let mut writer = CompactMigrationWriter::<FakeCompact>::new(&mut buf, &[0xAB]);
		assert_eq!(
			writer.write(FakePatch {
				written_len: 6,
				fill_byte: 0x77,
			}),
			Err(crate::PinaPodError::InvalidLength)
		);
		assert_eq!(buf, [0_u8; 5]);

		// Discriminator longer than encoded slice fails closed and zeroes buffer.
		let mut buf = [0x99_u8; 2];
		let mut writer = CompactMigrationWriter::<FakeCompact>::new(&mut buf, &[1, 2, 3]);
		assert_eq!(
			writer.write(FakePatch {
				written_len: 2,
				fill_byte: 0x77,
			}),
			Err(crate::PinaPodError::InvalidLength)
		);
		assert_eq!(buf, [0_u8; 2]);
		assert_eq!(
			<FakeCompact as crate::PinaPodCompact>::validate(&buf),
			Ok(())
		);
		assert_eq!(
			<FakeCompact as crate::PinaPodCompact>::validate_storage_len(3),
			Ok(())
		);
		assert_eq!(
			<FakeCompact as crate::PinaPodCompact>::validate_storage_len(1),
			Err(crate::PinaPodError::InvalidLength)
		);
		let sample_patch = FakePatch {
			written_len: 3,
			fill_byte: 0x33,
		};
		assert_eq!(
			<FakePatch as crate::PinaPodPatch<FakeCompact>>::updated_len(&sample_patch, &buf),
			Ok(3)
		);
		let mut update_buf = [0_u8; 3];
		assert_eq!(
			<FakePatch as crate::PinaPodPatch<FakeCompact>>::update(&sample_patch, &mut update_buf),
			Ok(3)
		);
	}

	#[cfg(feature = "account-resize")]
	#[test]
	fn chunked_migration_advances_ten_step_account_across_multiple_invocations() {
		struct TenStepAccount;

		impl HasDiscriminator for TenStepAccount {
			type Type = u8;

			const VALUE: Self::Type = 55;
		}

		impl HasMigrationVersion for TenStepAccount {
			type Version = u8;

			const CURRENT_VERSION: Self::Version = 10;
		}

		impl MigratableAccount for TenStepAccount {
			type Plan = u32;

			const MAX_INLINE_STEPS: u16 = 8;

			fn plan_migration(
				data: &[u8],
			) -> Result<AccountMigrationPlan<Self::Plan>, ProgramError> {
				if data.len() != 3 || data[0] != Self::VALUE {
					return Err(ProgramError::InvalidAccountData);
				}
				let version = u32::from(data[1]);
				if version >= 10 {
					return Err(ProgramError::InvalidAccountData);
				}
				AccountMigrationPlan::try_new(version, version + 1, 3, 1, version)
			}

			fn apply_migration(plan: Self::Plan, destination: &mut [u8]) {
				destination[2] = destination[2].wrapping_add(u8::try_from(plan + 1).unwrap_or(0));
			}

			fn validate_migration_destination(version: u32, data: &[u8]) -> ProgramResult {
				if data.len() == 3 && data[0] == Self::VALUE && version <= 10 {
					Ok(())
				} else {
					Err(ProgramError::InvalidAccountData)
				}
			}
		}

		assert_eq!(
			TenStepAccount::plan_migration(&[55, 0]),
			Err(ProgramError::InvalidAccountData)
		);
		assert_eq!(
			TenStepAccount::plan_migration(&[55, 10, 0]),
			Err(ProgramError::InvalidAccountData)
		);
		assert_eq!(
			TenStepAccount::validate_migration_destination(11, &[55, 10, 0]),
			Err(ProgramError::InvalidAccountData)
		);

		let owner = Address::new_from_array([9; 32]);

		// Inline `invoke` still fails closed when total steps exceed `MAX_INLINE_STEPS`.
		let mut stored =
			TestAccount::<8>::new(Address::new_from_array([1; 32]), owner, 10_000, &[55, 0, 0]);
		let mut account = stored.view();
		assert_eq!(
			MigrateAccount {
				account: &mut account,
				payer: None,
				program_id: &owner,
				max_lamports: Some(0),
			}
			.invoke_with_rent::<TenStepAccount>(test_rent()),
			Err(PinaProgramError::MigrationUnavailable.into())
		);
		// Zero-step chunk cap fails closed before any mutation.
		assert_eq!(
			MigrateAccount {
				account: &mut account,
				payer: None,
				program_id: &owner,
				max_lamports: Some(0),
			}
			.invoke_chunked_with_rent::<TenStepAccount>(test_rent(), 0),
			Err(PinaProgramError::MigrationUnavailable.into())
		);
		assert_eq!(&*account.try_borrow().unwrap(), &[55, 0, 0]);

		// Public `invoke_chunked` and `invoke_signed_chunked` work without syscalls on same-size steps.
		assert_eq!(
			MigrateAccount {
				account: &mut account,
				payer: None,
				program_id: &owner,
				max_lamports: Some(0),
			}
			.invoke_chunked::<TenStepAccount>(3),
			Ok(AccountMigrationOutcome::PartiallyMigrated {
				from: 0,
				to: 3,
				current: 10,
				steps: 3,
			})
		);
		assert_eq!(&*account.try_borrow().unwrap(), &[55, 3, 6]);
		assert_eq!(
			MigrateAccount {
				account: &mut account,
				payer: None,
				program_id: &owner,
				max_lamports: Some(0),
			}
			.invoke_signed_chunked::<TenStepAccount>(&[], 5),
			Ok(AccountMigrationOutcome::PartiallyMigrated {
				from: 3,
				to: 8,
				current: 10,
				steps: 5,
			})
		);
		assert_eq!(&*account.try_borrow().unwrap(), &[55, 8, 36]);
		assert_eq!(
			MigrateAccount {
				account: &mut account,
				payer: None,
				program_id: &owner,
				max_lamports: Some(0),
			}
			.invoke_chunked::<TenStepAccount>(4),
			Ok(AccountMigrationOutcome::Migrated {
				from: 8,
				to: 10,
				steps: 2,
			})
		);
		assert_eq!(&*account.try_borrow().unwrap(), &[55, 10, 55]);

		// Through `MigrateContext`, default (`None`) caps at `MAX_INLINE_STEPS` (8),
		// so v0 -> v8 -> v10 completes in two reserved `Migrate` calls, and explicit
		// `with_max_steps(Some(4))` caps at 4 steps per account.
		let mut placeholder = TestAccount::<0>::new(owner, owner, 0, &[]);
		let mut system = TestAccount::<0>::new(crate::system::ID, owner, 0, &[]);
		let mut acct_a =
			TestAccount::<8>::new(Address::new_from_array([2; 32]), owner, 10_000, &[55, 0, 0]);
		let mut acct_b =
			TestAccount::<8>::new(Address::new_from_array([3; 32]), owner, 10_000, &[55, 0, 0]);
		let mut views = [
			placeholder.view(),
			system.view(),
			acct_a.view(),
			acct_b.view(),
		];

		let mut outcomes = std::vec::Vec::new();
		MigrateContext::with_rent(&owner, &mut views, Some(0), test_rent())
			.unwrap()
			.with_max_steps(Some(4))
			.for_each_account(|slot| {
				outcomes.push(slot.migrate::<TenStepAccount>()?);
				Ok(())
			})
			.expect("chunk 1 (max_steps = 4)");
		assert_eq!(
			outcomes,
			std::vec![
				AccountMigrationOutcome::PartiallyMigrated {
					from: 0,
					to: 4,
					current: 10,
					steps: 4,
				},
				AccountMigrationOutcome::PartiallyMigrated {
					from: 0,
					to: 4,
					current: 10,
					steps: 4,
				},
			]
		);

		outcomes.clear();
		MigrateContext::with_rent(&owner, &mut views, Some(0), test_rent())
			.unwrap()
			.for_each_account(|slot| {
				outcomes.push(slot.migrate::<TenStepAccount>()?);
				Ok(())
			})
			.expect("chunk 2 (default MAX_INLINE_STEPS = 8 finishes remaining 6 steps)");
		assert_eq!(
			outcomes,
			std::vec![
				AccountMigrationOutcome::Migrated {
					from: 4,
					to: 10,
					steps: 6,
				},
				AccountMigrationOutcome::Migrated {
					from: 4,
					to: 10,
					steps: 6,
				},
			]
		);
		assert_eq!(&*views[2].try_borrow().unwrap(), &[55, 10, 55]);
		assert_eq!(&*views[3].try_borrow().unwrap(), &[55, 10, 55]);
	}

	#[cfg(feature = "account-resize")]
	#[test]
	fn collapsed_multi_hop_plan_respects_step_bounds_and_rejects_mismatched_spans() {
		use core::sync::atomic::AtomicUsize;
		use core::sync::atomic::Ordering;

		static APPLY_CALLS: AtomicUsize = AtomicUsize::new(0);

		struct CollapsedAccount;

		impl HasDiscriminator for CollapsedAccount {
			type Type = u8;

			const VALUE: Self::Type = 56;
		}

		impl HasMigrationVersion for CollapsedAccount {
			type Version = u8;

			const CURRENT_VERSION: Self::Version = 3;
		}

		impl MigratableAccount for CollapsedAccount {
			type Plan = (u32, u32);

			const MAX_INLINE_STEPS: u16 = 8;

			fn plan_migration(
				data: &[u8],
			) -> Result<AccountMigrationPlan<Self::Plan>, ProgramError> {
				Self::plan_migration_bounded(data, 1)
			}

			fn plan_migration_bounded(
				data: &[u8],
				max_steps: u16,
			) -> Result<AccountMigrationPlan<Self::Plan>, ProgramError> {
				let from = u32::from(data[1]);
				let (to, steps) = match (from, max_steps) {
					// v0 -> v1 -> v2 collapses when max_steps >= 2.
					(0, 2..) => (2, 2),
					(0, 1) => (1, 1),
					(1, _) => (2, 1),
					_ => (3, 1),
				};
				AccountMigrationPlan::try_new(from, to, 3, steps, (from, to))
			}

			fn apply_migration(plan: Self::Plan, destination: &mut [u8]) {
				APPLY_CALLS.fetch_add(1, Ordering::Relaxed);
				match plan {
					(0, 2) => destination[2] += 11,
					(0, 1) => destination[2] += 1,
					(1, 2) => destination[2] += 10,
					_ => destination[2] += 100,
				}
			}

			fn validate_migration_destination(_version: u32, _data: &[u8]) -> ProgramResult {
				Ok(())
			}
		}

		// Verify 1-step `plan_migration` still produces a single hop.
		let single = CollapsedAccount::plan_migration(&[56, 0, 0]).expect("v0 single hop");
		assert_eq!(single.to_version(), 1);
		assert_eq!(single.steps(), 1);

		let owner = Address::new_from_array([7; 32]);

		// Full migration v0 -> v3 runs ONLY 2 apply calls: collapsed (0->2) + manual (2->3).
		APPLY_CALLS.store(0, Ordering::Relaxed);
		let mut full =
			TestAccount::<8>::new(Address::new_from_array([1; 32]), owner, 10_000, &[56, 0, 0]);
		let mut view = full.view();
		assert_eq!(
			MigrateAccount {
				account: &mut view,
				payer: None,
				program_id: &owner,
				max_lamports: Some(0),
			}
			.invoke::<CollapsedAccount>(),
			Ok(AccountMigrationOutcome::Migrated {
				from: 0,
				to: 3,
				steps: 3,
			})
		);
		assert_eq!(APPLY_CALLS.load(Ordering::Relaxed), 2);
		assert_eq!(&*view.try_borrow().unwrap(), &[56, 3, 111]);

		// Chunking with max_steps = 1 executes v0 -> v1 without overshooting to v2.
		APPLY_CALLS.store(0, Ordering::Relaxed);
		let mut chunked =
			TestAccount::<8>::new(Address::new_from_array([2; 32]), owner, 10_000, &[56, 0, 0]);
		let mut chunk_view = chunked.view();
		assert_eq!(
			MigrateAccount {
				account: &mut chunk_view,
				payer: None,
				program_id: &owner,
				max_lamports: Some(0),
			}
			.invoke_chunked::<CollapsedAccount>(1),
			Ok(AccountMigrationOutcome::PartiallyMigrated {
				from: 0,
				to: 1,
				current: 3,
				steps: 1,
			})
		);
		assert_eq!(APPLY_CALLS.load(Ordering::Relaxed), 1);
		assert_eq!(&*chunk_view.try_borrow().unwrap(), &[56, 1, 1]);

		// Next chunk of 2 finishes v1 -> v2 -> v3.
		assert_eq!(
			MigrateAccount {
				account: &mut chunk_view,
				payer: None,
				program_id: &owner,
				max_lamports: Some(0),
			}
			.invoke_chunked::<CollapsedAccount>(2),
			Ok(AccountMigrationOutcome::Migrated {
				from: 1,
				to: 3,
				steps: 2,
			})
		);
		assert_eq!(APPLY_CALLS.load(Ordering::Relaxed), 3);
		assert_eq!(&*chunk_view.try_borrow().unwrap(), &[56, 3, 111]);

		// Adversarial planners that overshoot `target_version` or lie about `steps` fail closed.
		struct BadMultiHopAccount;
		impl HasDiscriminator for BadMultiHopAccount {
			type Type = u8;

			const VALUE: Self::Type = 57;
		}
		impl HasMigrationVersion for BadMultiHopAccount {
			type Version = u8;

			const CURRENT_VERSION: Self::Version = 3;
		}
		impl MigratableAccount for BadMultiHopAccount {
			type Plan = ();

			const MAX_INLINE_STEPS: u16 = 8;

			fn plan_migration(
				data: &[u8],
			) -> Result<AccountMigrationPlan<Self::Plan>, ProgramError> {
				if data[2] == 0 {
					// Overshoots target_version (1) when called with max_steps = 1.
					AccountMigrationPlan::try_new(0, 2, 3, 2, ())
				} else {
					// Mismatched steps (claims 1 step for 0 -> 2).
					AccountMigrationPlan::try_new(0, 2, 3, 1, ())
				}
			}

			fn apply_migration(_plan: Self::Plan, _destination: &mut [u8]) {}

			fn validate_migration_destination(_version: u32, _data: &[u8]) -> ProgramResult {
				Ok(())
			}
		}

		let mut bad_a =
			TestAccount::<8>::new(Address::new_from_array([3; 32]), owner, 10_000, &[57, 0, 0]);
		let mut bad_a_view = bad_a.view();
		assert_eq!(
			MigrateAccount {
				account: &mut bad_a_view,
				payer: None,
				program_id: &owner,
				max_lamports: Some(0),
			}
			.invoke_chunked::<BadMultiHopAccount>(1),
			Err(PinaProgramError::MigrationUnavailable.into())
		);
		let mut bad_b =
			TestAccount::<8>::new(Address::new_from_array([4; 32]), owner, 10_000, &[57, 0, 1]);
		let mut bad_b_view = bad_b.view();
		assert_eq!(
			MigrateAccount {
				account: &mut bad_b_view,
				payer: None,
				program_id: &owner,
				max_lamports: Some(0),
			}
			.invoke::<BadMultiHopAccount>(),
			Err(PinaProgramError::MigrationUnavailable.into())
		);
		// Touch the unreachable trait methods directly for test coverage cleanliness.
		BadMultiHopAccount::apply_migration((), &mut []);
		assert_eq!(
			BadMultiHopAccount::validate_migration_destination(0, &[]),
			Ok(())
		);
	}

	#[cfg(feature = "account-resize")]
	#[test]
	fn plan_next_step_and_zero_grown_tail_edge_cases() {
		let owner = Address::new_from_array([7; 32]);

		// 1. Non-zero `from` with `max_steps = 1` must compute `target_version - ctx.from == 1`
		//    (not `+`), preventing a collapsible planner from overshooting `target_version`.
		struct FromOneCollapsible;
		impl HasDiscriminator for FromOneCollapsible {
			type Type = u8;

			const VALUE: Self::Type = 58;
		}
		impl HasMigrationVersion for FromOneCollapsible {
			type Version = u8;

			const CURRENT_VERSION: Self::Version = 3;
		}
		impl MigratableAccount for FromOneCollapsible {
			type Plan = u32;

			const MAX_INLINE_STEPS: u16 = 8;

			fn plan_migration(
				data: &[u8],
			) -> Result<AccountMigrationPlan<Self::Plan>, ProgramError> {
				Self::plan_migration_bounded(data, 1)
			}

			fn plan_migration_bounded(
				data: &[u8],
				max_steps: u16,
			) -> Result<AccountMigrationPlan<Self::Plan>, ProgramError> {
				let from = u32::from(data[1]);
				let (to, steps) = match (from, max_steps) {
					(1, 2..) => (3, 2),
					(1, 1) => (2, 1),
					_ => (from + 1, 1),
				};
				AccountMigrationPlan::try_new(from, to, 3, steps, to)
			}

			fn apply_migration(plan: Self::Plan, destination: &mut [u8]) {
				destination[2] = plan as u8;
			}

			fn validate_migration_destination(_version: u32, _data: &[u8]) -> ProgramResult {
				Ok(())
			}
		}

		let single = FromOneCollapsible::plan_migration(&[58, 1, 0]).expect("single");
		assert_eq!(single.to_version(), 2);
		let collapsed =
			FromOneCollapsible::plan_migration_bounded(&[58, 1, 0], 2).expect("collapsed");
		assert_eq!(collapsed.to_version(), 3);
		assert_eq!(collapsed.steps(), 2);
		let mut from_one = TestAccount::<8>::new(
			Address::new_from_array([10; 32]),
			owner,
			10_000,
			&[58, 1, 0],
		);
		let mut from_one_view = from_one.view();
		assert_eq!(
			MigrateAccount {
				account: &mut from_one_view,
				payer: None,
				program_id: &owner,
				max_lamports: Some(0),
			}
			.invoke_chunked::<FromOneCollapsible>(1),
			Ok(AccountMigrationOutcome::PartiallyMigrated {
				from: 1,
				to: 2,
				current: 3,
				steps: 1,
			})
		);
		assert_eq!(&*from_one_view.try_borrow().unwrap(), &[58, 2, 2]);
		assert_eq!(
			MigrateAccount {
				account: &mut from_one_view,
				payer: None,
				program_id: &owner,
				max_lamports: Some(0),
			}
			.invoke::<FromOneCollapsible>(),
			Ok(AccountMigrationOutcome::Migrated {
				from: 2,
				to: 3,
				steps: 1,
			})
		);
		assert_eq!(&*from_one_view.try_borrow().unwrap(), &[58, 3, 3]);

		// 2. Destination size equal to `MIGRATION_HEADER_SIZE` (zero-byte payload) is valid.
		struct HeaderOnlyTarget;
		impl HasDiscriminator for HeaderOnlyTarget {
			type Type = u8;

			const VALUE: Self::Type = 59;
		}
		impl HasMigrationVersion for HeaderOnlyTarget {
			type Version = u8;

			const CURRENT_VERSION: Self::Version = 1;
		}
		impl MigratableAccount for HeaderOnlyTarget {
			type Plan = ();

			const MAX_INLINE_STEPS: u16 = 1;

			fn plan_migration(
				_data: &[u8],
			) -> Result<AccountMigrationPlan<Self::Plan>, ProgramError> {
				AccountMigrationPlan::try_new(0, 1, Self::MIGRATION_HEADER_SIZE, 1, ())
			}

			fn apply_migration(_plan: Self::Plan, _destination: &mut [u8]) {}

			fn validate_migration_destination(_version: u32, _data: &[u8]) -> ProgramResult {
				Ok(())
			}
		}

		let mut shrinking = TestAccount::<8>::new(
			Address::new_from_array([11; 32]),
			owner,
			10_000,
			&[59, 0, 99],
		);
		let mut shrinking_view = shrinking.view();
		assert_eq!(
			MigrateAccount {
				account: &mut shrinking_view,
				payer: None,
				program_id: &owner,
				max_lamports: Some(0),
			}
			.invoke::<HeaderOnlyTarget>(),
			Ok(AccountMigrationOutcome::Migrated {
				from: 0,
				to: 1,
				steps: 1,
			})
		);
		assert_eq!(&*shrinking_view.try_borrow().unwrap(), &[59, 1]);
		assert_eq!(
			HeaderOnlyTarget::validate_migration_destination(0, &[]),
			Ok(())
		);

		// 3. `zero_grown_tail` zeroes stale realloc residue beyond the old length even when
		//    the transition does not overwrite the grown bytes.
		struct SparseGrower;
		impl HasDiscriminator for SparseGrower {
			type Type = u8;

			const VALUE: Self::Type = 60;
		}
		impl HasMigrationVersion for SparseGrower {
			type Version = u8;

			const CURRENT_VERSION: Self::Version = 1;
		}
		impl MigratableAccount for SparseGrower {
			type Plan = ();

			const MAX_INLINE_STEPS: u16 = 1;

			fn plan_migration(
				_data: &[u8],
			) -> Result<AccountMigrationPlan<Self::Plan>, ProgramError> {
				AccountMigrationPlan::try_new(0, 1, 5, 1, ())
			}

			fn apply_migration(_plan: Self::Plan, _destination: &mut [u8]) {}

			fn validate_migration_destination(_version: u32, _data: &[u8]) -> ProgramResult {
				Ok(())
			}
		}

		let mut dirty = TestAccount::<8>::new(
			Address::new_from_array([12; 32]),
			owner,
			10_000,
			&[60, 0, 42],
		);
		// Simulate non-zero residue in the realloc slack region after `data_len`.
		dirty.data[3..].fill(0xAA);
		let mut dirty_view = dirty.view();
		assert_eq!(
			MigrateAccount {
				account: &mut dirty_view,
				payer: None,
				program_id: &owner,
				max_lamports: Some(0),
			}
			.invoke_with_rent::<SparseGrower>(test_rent()),
			Ok(AccountMigrationOutcome::Migrated {
				from: 0,
				to: 1,
				steps: 1,
			})
		);
		assert_eq!(&*dirty_view.try_borrow().unwrap(), &[60, 1, 42, 0, 0]);
		assert_eq!(SparseGrower::validate_migration_destination(0, &[]), Ok(()));
	}

	#[test]
	fn read_version_le_covers_all_widths_and_bounds() {
		let mut buf = [0_u8; 8];
		buf[1] = 7;
		assert_eq!(read_version_le(&buf, 1, 1), Ok(7));

		buf[2..4].copy_from_slice(&0x1234_u16.to_le_bytes());
		assert_eq!(read_version_le(&buf, 2, 2), Ok(0x1234));

		buf[4..8].copy_from_slice(&0x1234_5678_u32.to_le_bytes());
		assert_eq!(read_version_le(&buf, 4, 4), Ok(0x1234_5678));

		assert_eq!(
			read_version_le(&[1], 1, 1),
			Err(PinaProgramError::DataTooShort.into())
		);
		assert_eq!(
			read_version_le(&[1, 2], 1, 2),
			Err(PinaProgramError::DataTooShort.into())
		);
		assert_eq!(
			read_version_le(&[1, 2, 3, 4], 1, 4),
			Err(PinaProgramError::DataTooShort.into())
		);
	}

	#[cfg(feature = "account-resize")]
	#[test]
	fn dispatch_migrate_table_v0_and_vtable_cover_all_branches() {
		struct V0Contract;
		impl HasDiscriminator for V0Contract {
			type Type = u8;

			const VALUE: Self::Type = 71;
		}
		impl HasMigrationVersion for V0Contract {
			type Version = u8;

			const CURRENT_VERSION: Self::Version = 0;
		}
		impl MigratableAccount for V0Contract {
			type Plan = ();

			const MAX_INLINE_STEPS: u16 = 0;

			fn plan_migration(
				_data: &[u8],
			) -> Result<AccountMigrationPlan<Self::Plan>, ProgramError> {
				Err(PinaProgramError::MigrationUnavailable.into())
			}

			fn apply_migration(_plan: Self::Plan, _destination: &mut [u8]) {}

			fn validate_migration_destination(_version: u32, data: &[u8]) -> ProgramResult {
				if data.len() == 4 {
					Ok(())
				} else {
					Err(PinaProgramError::InvalidAccountSize.into())
				}
			}
		}

		// Custom non-Copy Plan proves zero-unsafe callback inversion preserves
		// arbitrary user Plan types without Copy/Clone bounds.
		struct NonCopyPlan(u8);
		struct MultiStepCustom;
		impl HasDiscriminator for MultiStepCustom {
			type Type = u8;

			const VALUE: Self::Type = 72;
		}
		impl HasMigrationVersion for MultiStepCustom {
			type Version = u16;

			const CURRENT_VERSION: Self::Version = 2;
		}
		impl MigratableAccount for MultiStepCustom {
			type Plan = NonCopyPlan;

			const MAX_INLINE_STEPS: u16 = 2;

			fn plan_migration(
				data: &[u8],
			) -> Result<AccountMigrationPlan<Self::Plan>, ProgramError> {
				let v = Self::read_migration_version(data)?;
				match v {
					0 => AccountMigrationPlan::try_new(0, 1, 4, 1, NonCopyPlan(0x55)),
					1 => AccountMigrationPlan::try_new(1, 2, 4, 1, NonCopyPlan(0xAA)),
					_ => Err(PinaProgramError::MigrationUnavailable.into()),
				}
			}

			fn apply_migration(plan: Self::Plan, destination: &mut [u8]) {
				destination[3] = plan.0;
			}

			fn validate_migration_destination(_version: u32, data: &[u8]) -> ProgramResult {
				if data.len() == 4 {
					Ok(())
				} else {
					Err(PinaProgramError::InvalidAccountSize.into())
				}
			}
		}

		// Exercise mock trait hooks so test-only helpers stay 100% covered.
		assert!(V0Contract::plan_migration(&[]).is_err());
		V0Contract::apply_migration((), &mut []);
		assert!(V0Contract::validate_migration_destination(0, &[0; 3]).is_err());
		assert!(MultiStepCustom::plan_migration(&[72, 9, 0, 0]).is_err());
		assert!(MultiStepCustom::validate_migration_destination(1, &[0; 3]).is_err());

		let program_id = Address::new_from_array([9; 32]);
		let wrong_program = Address::new_from_array([8; 32]);

		// Exercise all discriminator widths (1, 2, 4, 8) and invalid width.
		assert!(matches_disc_le(&[0x42, 0], 0x42, 1));
		assert!(!matches_disc_le(&[], 0x42, 1));
		assert!(matches_disc_le(&[0x34, 0x12, 0], 0x1234, 2));
		assert!(!matches_disc_le(&[0x34], 0x1234, 2));
		assert!(matches_disc_le(&[0x78, 0x56, 0x34, 0x12], 0x1234_5678, 4));
		assert!(!matches_disc_le(&[0x78, 0x56], 0x1234_5678, 4));
		assert!(matches_disc_le(
			&[0x08, 0x07, 0x06, 0x05, 0x04, 0x03, 0x02, 0x01],
			0x0102_0304_0506_0708,
			8,
		));
		assert!(!matches_disc_le(&[0x08, 0x07], 0x0102_0304_0506_0708, 8));
		assert!(matches_disc_le(&[0x01, 0x02, 0x03, 0x04], 0x0003_0201, 3));
		assert!(!matches_disc_le(&[0x01, 0x02, 0x09, 0x04], 0x0003_0201, 3));
		assert!(!matches_disc_le(&[0x01, 0x02], 0x0003_0201, 3));
		assert!(!matches_disc_le(&[1, 2], 0x0201, 9));

		// Exercise read_version_le across 1/2/4-byte widths at an offset >= 256
		// so wide header offsets never truncate.
		let mut wide_buf = [0_u8; 270];
		wide_buf[260] = 7;
		assert_eq!(read_version_le(&wide_buf, 260, 1), Ok(7));
		wide_buf[260..262].copy_from_slice(&0x0302_u16.to_le_bytes());
		assert_eq!(read_version_le(&wide_buf, 260, 2), Ok(0x0302));
		wide_buf[260..264].copy_from_slice(&0x0403_0201_u32.to_le_bytes());
		assert_eq!(read_version_le(&wide_buf, 260, 4), Ok(0x0403_0201));
		assert_eq!(
			read_version_le(&wide_buf[..260], 260, 1),
			Err(PinaProgramError::DataTooShort.into())
		);
		assert_eq!(
			read_version_le(&wide_buf[..261], 260, 2),
			Err(PinaProgramError::DataTooShort.into())
		);
		assert_eq!(
			read_version_le(&wide_buf[..263], 260, 4),
			Err(PinaProgramError::DataTooShort.into())
		);

		// Exercise `private::Sealed::from_u32_lossy` across all three version widths.
		assert_eq!(<u8 as private::Sealed>::from_u32_lossy(3), 3_u8);
		assert_eq!(<u16 as private::Sealed>::from_u32_lossy(300), 300_u16);
		assert_eq!(<u32 as private::Sealed>::from_u32_lossy(70_000), 70_000_u32);

		let mut payer = TestAccount::<0>::new(
			Address::new_from_array([1; 32]),
			crate::system::ID,
			10_000,
			&[],
		);
		let mut sys = TestAccount::<0>::new(crate::system::ID, crate::system::ID, 1, &[]);
		let mut placeholder = TestAccount::<0>::new(program_id, program_id, 1, &[]);
		let mut v0_acc = TestAccount::<8>::new(
			Address::new_from_array([2; 32]),
			program_id,
			10_000,
			&[71, 0, 1, 2],
		);
		let mut unknown_acc = TestAccount::<8>::new(
			Address::new_from_array([3; 32]),
			program_id,
			10_000,
			&[99, 0, 1, 2],
		);
		let mut multi_acc = TestAccount::<8>::new(
			Address::new_from_array([5; 32]),
			program_id,
			10_000,
			&[72, 0, 0, 0],
		);

		// Program ID mismatch rejected before touching accounts.
		let mut views = [payer.view(), sys.view(), v0_acc.view()];
		assert_eq!(
			__validate_migrate_request_v0(
				&wrong_program,
				Some(&program_id),
				&mut views,
				&[MIGRATE_DISCRIMINATOR_U8],
				1,
			)
			.err(),
			Some(ProgramError::IncorrectProgramId)
		);

		// Valid v0 request returns the migratable slice for both checked and skipped IDs.
		let mut views = [payer.view(), sys.view(), placeholder.view(), v0_acc.view()];
		let migratable = __validate_migrate_request_v0(
			&program_id,
			Some(&program_id),
			&mut views,
			&[MIGRATE_DISCRIMINATOR_U8],
			1,
		)
		.expect("valid v0 request");
		assert_eq!(migratable.len(), 2);

		let migratable = __validate_migrate_request_v0(
			&program_id,
			None,
			&mut views,
			&[MIGRATE_DISCRIMINATOR_U8, 1],
			1,
		)
		.expect("valid v0 request without program_id check");
		assert_eq!(migratable.len(), 2);

		// Full vtable dispatch with const-constructed mixed roster (v0 + v0->v2 non-Copy Plan):
		let vtables = [
			__migrate_vtable_for_const::<V0Contract>(
				u64::from(V0Contract::VALUE),
				u32::from(V0Contract::CURRENT_VERSION),
			),
			__migrate_vtable_for_const::<MultiStepCustom>(
				u64::from(MultiStepCustom::VALUE),
				u32::from(MultiStepCustom::CURRENT_VERSION),
			),
		];
		assert!(vtables[0].ops.run_one_step.is_none());
		assert!(vtables[1].ops.run_one_step.is_some());

		// Inline `MigrateAccount::invoke` rejects mismatched discriminators
		// (`!prevalidated` path).
		let mut wrong_disc_view = unknown_acc.view();
		assert_eq!(
			MigrateAccount {
				account: &mut wrong_disc_view,
				payer: None,
				program_id: &program_id,
				max_lamports: Some(0),
			}
			.invoke::<MultiStepCustom>(),
			Err(ProgramError::InvalidAccountData)
		);

		// Exact `MAX_PERMITTED_DATA_INCREASE` growth passes the growth guard and
		// proceeds to the lamport-budget check rather than reporting growth exceeded.
		let mut exact_growth =
			TestAccount::<8>::new(Address::new_from_array([10; 32]), program_id, 0, &[9, 0, 4]);
		let mut exact_growth_view = exact_growth.view();
		assert_eq!(
			MigrateAccount {
				account: &mut exact_growth_view,
				payer: None,
				program_id: &program_id,
				max_lamports: Some(0),
			}
			.invoke_with_rent::<AdversarialPlanAccount>(test_rent()),
			Err(PinaProgramError::MigrationLamportBudgetExceeded.into())
		);

		// Writable non-signer payer is rejected without PDA signers, but passes
		// payer validation when PDA signers are provided (hitting the host CPI stub).
		let mut unsigned_payer = TestAccount::<0>::new(
			Address::new_from_array([11; 32]),
			crate::system::ID,
			100_000,
			&[],
		);
		unsigned_payer.header.is_signer = 0;
		let mut underfunded = TestAccount::<8>::new(
			Address::new_from_array([12; 32]),
			program_id,
			0,
			&[7, 0, 42],
		);
		let unsigned_payer_view = unsigned_payer.view();
		let mut underfunded_view = underfunded.view();
		assert_eq!(
			MigrateAccount {
				account: &mut underfunded_view,
				payer: Some(&unsigned_payer_view),
				program_id: &program_id,
				max_lamports: Some(u64::MAX),
			}
			.invoke_with_rent::<GrowingAccount>(test_rent()),
			Err(ProgramError::MissingRequiredSignature)
		);
		let seeds = [pinocchio::cpi::Seed::from(b"payer".as_slice())];
		let signer = pinocchio::cpi::Signer::from(&seeds);
		let mut underfunded_view_signed = underfunded.view();
		let signed_result = MigrateAccount {
			account: &mut underfunded_view_signed,
			payer: Some(&unsigned_payer_view),
			program_id: &program_id,
			max_lamports: Some(u64::MAX),
		}
		.invoke_signed_with_rent::<GrowingAccount>(&[signer], test_rent());
		assert_ne!(signed_result, Err(ProgramError::MissingRequiredSignature));

		// Program ID mismatch on full vtable dispatch.
		let mut views = [payer.view(), sys.view(), v0_acc.view()];
		assert_eq!(
			__dispatch_migrate_table(
				&wrong_program,
				Some(&program_id),
				&mut views,
				&[MIGRATE_DISCRIMINATOR_U8],
				1,
				Some(0),
				&vtables,
			),
			Err(ProgramError::IncorrectProgramId)
		);

		// Unknown discriminator on full vtable dispatch.
		let mut views = [payer.view(), sys.view(), unknown_acc.view()];
		assert_eq!(
			__dispatch_migrate_table(
				&program_id,
				Some(&program_id),
				&mut views,
				&[MIGRATE_DISCRIMINATOR_U8],
				1,
				Some(0),
				&vtables,
			),
			Err(PinaProgramError::InvalidDiscriminator.into())
		);

		// Chunked 1-step then finish on mixed roster (v0 current + v0->v1->v2).
		let mut views = [
			payer.view(),
			sys.view(),
			placeholder.view(),
			v0_acc.view(),
			multi_acc.view(),
		];
		assert_eq!(
			__dispatch_migrate_table(
				&program_id,
				Some(&program_id),
				&mut views,
				&[MIGRATE_DISCRIMINATOR_U8, 1],
				1,
				Some(0),
				&vtables,
			),
			Ok(())
		);
		assert_eq!(&*multi_acc.view().try_borrow().unwrap(), &[72, 1, 0, 0x55]);

		let mut views = [payer.view(), sys.view(), multi_acc.view()];
		assert_eq!(
			__dispatch_migrate_table(
				&program_id,
				None,
				&mut views,
				&[MIGRATE_DISCRIMINATOR_U8],
				1,
				Some(0),
				&vtables,
			),
			Ok(())
		);
		assert_eq!(&*multi_acc.view().try_borrow().unwrap(), &[72, 2, 0, 0xAA]);

		// Defensive `run_one_step: None` on a stale account returns MigrationUnavailable.
		let mut stale = TestAccount::<8>::new(
			Address::new_from_array([6; 32]),
			program_id,
			10_000,
			&[72, 0, 0, 0],
		);
		let mut no_step_ops = vtables[1].ops;
		no_step_ops.run_one_step = None;
		let mut stale_view = stale.view();
		let mut exec = MigrateAccount {
			account: &mut stale_view,
			payer: None,
			program_id: &program_id,
			max_lamports: Some(0),
		};
		assert!(matches!(
			exec.invoke_ops(&no_step_ops, u64::from(MultiStepCustom::VALUE), 2, &[], None, None, false),
			Err(error) if error == ProgramError::from(PinaProgramError::MigrationUnavailable)
		));
	}
}
