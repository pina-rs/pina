use pina::*;
const SEED_COUNTER: &[u8] = b"counter";
#[repr(u8)]
#[non_exhaustive]
pub enum PdaDisc {
    CounterState = 1,
    AllSeedState = 2,
    TodoState = 3,
    Compact = 4,
}
#[automatically_derived]
impl ::core::fmt::Debug for PdaDisc {
    #[inline]
    fn fmt(&self, f: &mut ::core::fmt::Formatter) -> ::core::fmt::Result {
        ::core::fmt::Formatter::write_str(
            f,
            match self {
                PdaDisc::CounterState => "CounterState",
                PdaDisc::AllSeedState => "AllSeedState",
                PdaDisc::TodoState => "TodoState",
                PdaDisc::Compact => "Compact",
            },
        )
    }
}
#[automatically_derived]
#[doc(hidden)]
unsafe impl ::core::clone::TrivialClone for PdaDisc {}
#[automatically_derived]
impl ::core::clone::Clone for PdaDisc {
    #[inline]
    fn clone(&self) -> PdaDisc {
        *self
    }
}
#[automatically_derived]
impl ::core::marker::Copy for PdaDisc {}
#[automatically_derived]
impl ::core::marker::StructuralPartialEq for PdaDisc {}
#[automatically_derived]
impl ::core::cmp::PartialEq for PdaDisc {
    #[inline]
    fn eq(&self, other: &PdaDisc) -> bool {
        let __self_discr = ::core::intrinsics::discriminant_value(self);
        let __arg1_discr = ::core::intrinsics::discriminant_value(other);
        __self_discr == __arg1_discr
    }
}
#[automatically_derived]
impl ::core::cmp::Eq for PdaDisc {}
const _: () = {
    if !(::core::mem::size_of::<u8>() <= ::pina::MAX_DISCRIMINATOR_SPACE) {
        {
            ::core::panicking::panic_fmt(
                format_args!(
                    "A discriminator with primitive `u8` (1 bytes) exceeds `MAX_DISCRIMINATOR_SPACE` and cannot be safely used for zero-copy layouts. Supported primitives: `u8`, `u16`, `u32`, `u64`.",
                ),
            );
        }
    }
};
impl ::core::convert::From<PdaDisc> for u8 {
    #[inline]
    fn from(enum_value: PdaDisc) -> Self {
        enum_value as Self
    }
}
impl ::core::convert::TryFrom<u8> for PdaDisc {
    type Error = ::pina::ProgramError;
    #[inline]
    fn try_from(number: u8) -> ::core::result::Result<Self, ::pina::ProgramError> {
        #![allow(non_upper_case_globals)]
        const __COUNTER_STATE: u8 = 1;
        const __ALL_SEED_STATE: u8 = 2;
        const __TODO_STATE: u8 = 3;
        const __COMPACT: u8 = 4;
        const _: () = {
            if !(__COUNTER_STATE != !0) {
                {
                    ::core::panicking::panic_fmt(
                        format_args!(
                            "discriminator value for `CounterState` is the all-ones value reserved by Pina for the framework `Migrate` instruction; choose another value",
                        ),
                    );
                }
            }
        };
        const _: () = {
            if !(__ALL_SEED_STATE != !0) {
                {
                    ::core::panicking::panic_fmt(
                        format_args!(
                            "discriminator value for `AllSeedState` is the all-ones value reserved by Pina for the framework `Migrate` instruction; choose another value",
                        ),
                    );
                }
            }
        };
        const _: () = {
            if !(__TODO_STATE != !0) {
                {
                    ::core::panicking::panic_fmt(
                        format_args!(
                            "discriminator value for `TodoState` is the all-ones value reserved by Pina for the framework `Migrate` instruction; choose another value",
                        ),
                    );
                }
            }
        };
        const _: () = {
            if !(__COMPACT != !0) {
                {
                    ::core::panicking::panic_fmt(
                        format_args!(
                            "discriminator value for `Compact` is the all-ones value reserved by Pina for the framework `Migrate` instruction; choose another value",
                        ),
                    );
                }
            }
        };
        #[deny(unreachable_patterns)]
        match number {
            __COUNTER_STATE => ::core::result::Result::Ok(Self::CounterState),
            __ALL_SEED_STATE => ::core::result::Result::Ok(Self::AllSeedState),
            __TODO_STATE => ::core::result::Result::Ok(Self::TodoState),
            __COMPACT => ::core::result::Result::Ok(Self::Compact),
            #[allow(unreachable_patterns)]
            _ => {
                ::core::result::Result::Err(
                    ::pina::PinaProgramError::InvalidDiscriminator.into(),
                )
            }
        }
    }
}
const _: () = if !(::core::mem::size_of::<PdaDisc>() == ::core::mem::size_of::<u8>()) {
    {
        ::core::panicking::panic_fmt(
            format_args!(
                "The size of the enum `PdaDisc` must match the size of its primitive representation\n\t\t\t\t`u8`.",
            ),
        );
    }
};
impl ::pina::IntoDiscriminator for PdaDisc {
    fn discriminator_from_bytes(
        bytes: &[u8],
    ) -> ::core::result::Result<Self, ::pina::ProgramError> {
        <u8 as ::pina::IntoDiscriminator>::discriminator_from_bytes(bytes)
            .and_then(|primitive| Self::try_from(primitive))
    }
    #[inline(always)]
    fn write_discriminator(&self, bytes: &mut [u8]) {
        (*self as u8).write_discriminator(bytes);
    }
    #[inline(always)]
    fn try_write_discriminator(
        &self,
        bytes: &mut [u8],
    ) -> ::core::result::Result<(), ::pina::ProgramError> {
        (*self as u8).try_write_discriminator(bytes)
    }
    #[inline(always)]
    fn matches_discriminator(&self, bytes: &[u8]) -> bool {
        (*self as u8).matches_discriminator(bytes)
    }
}
#[pinapod(crate = pina::pinapod, no_inherent)]
pub struct CounterState {
    #[pinapod(skip_accessor, skip_patch)]
    discriminator: [u8; PdaDisc::BYTES],
    pub authority: Address,
    pub bump: u8,
}
#[repr(C)]
pub struct CounterStateZc
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    discriminator: <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod,
    pub authority: <Address as pina::pinapod::ZcField>::Pod,
    pub bump: <u8 as pina::pinapod::ZcField>::Pod,
}
impl ::core::marker::Copy for CounterStateZc
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{}
#[allow(clippy::large_stack_frames)]
impl ::core::clone::Clone for CounterStateZc
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    fn clone(&self) -> Self {
        *self
    }
}
#[allow(clippy::large_stack_frames)]
impl ::core::cmp::PartialEq for CounterStateZc
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
    <Address as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
{
    fn eq(&self, other: &Self) -> ::core::primitive::bool {
        true && self.discriminator == other.discriminator
            && self.authority == other.authority && self.bump == other.bump
    }
}
impl ::core::cmp::Eq for CounterStateZc
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
    <Address as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
{}
#[allow(clippy::large_stack_frames)]
impl ::core::hash::Hash for CounterStateZc
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
    <Address as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
{
    fn hash<__State: ::core::hash::Hasher>(&self, state: &mut __State) {
        self.discriminator.hash(state);
        self.authority.hash(state);
        self.bump.hash(state);
    }
}
#[allow(clippy::large_stack_frames)]
impl ::core::fmt::Debug for CounterStateZc
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
    <Address as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
{
    fn fmt(&self, formatter: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
        formatter
            .debug_struct("CounterState")
            .field("discriminator", &self.discriminator)
            .field("authority", &self.authority)
            .field("bump", &self.bump)
            .finish()
    }
}
#[allow(clippy::large_stack_frames)]
impl CounterStateZc
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; PdaDisc::BYTES]: pina::pinapod::FromZc,
    Address: pina::pinapod::FromZc,
    u8: pina::pinapod::FromZc,
{
    /// Materialize the declared schema type from this stored representation.
    ///
    /// The result is a fully owned, self-contained value: snapshots,
    /// logging, tests, and off-chain decoding all want a shape a
    /// borrowed view cannot serve. For a value that reached the caller
    /// through a validating reader this always succeeds; a stored enum
    /// discriminant naming no variant is the only failure.
    #[inline]
    pub fn to_native(
        &self,
    ) -> ::core::result::Result<CounterState, pina::pinapod::PinaPodError> {
        ::core::result::Result::Ok(CounterState {
            discriminator: <[u8; PdaDisc::BYTES] as pina::pinapod::FromZc>::from_zc(
                &self.discriminator,
            )?,
            authority: <Address as pina::pinapod::FromZc>::from_zc(&self.authority)?,
            bump: <u8 as pina::pinapod::FromZc>::from_zc(&self.bump)?,
        })
    }
}
#[allow(clippy::large_stack_frames)]
impl pina::pinapod::FromZc for CounterState
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; PdaDisc::BYTES]: pina::pinapod::FromZc,
    Address: pina::pinapod::FromZc,
    u8: pina::pinapod::FromZc,
{
    #[inline]
    fn from_zc(
        pod: &Self::Pod,
    ) -> ::core::result::Result<Self, pina::pinapod::PinaPodError> {
        pod.to_native()
    }
}
#[allow(clippy::large_stack_frames)]
impl CounterState
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    /// Validate and attribute: names the first field whose stored value
    /// a reader would reject.
    ///
    /// Accepts exactly what [`PinaPodFixed::validate_prefix`](pinapod::PinaPodFixed::validate_prefix)
    /// accepts, so a diagnostic run after a rejected read answers
    /// *which field*, never *whether*. A nested schema field is
    /// attributed at its own name; call the nested `diagnose` on the
    /// field's bytes for one level deeper.
    #[inline]
    pub fn diagnose(
        data: &[::core::primitive::u8],
    ) -> ::core::result::Result<(), pina::pinapod::Diagnostic> {
        let size = ::core::mem::size_of::<CounterStateZc>();
        if data.len() < size {
            return ::core::result::Result::Err(
                pina::pinapod::Diagnostic::new(
                    "CounterState",
                    pina::pinapod::PinaPodError::BufferTooSmall,
                ),
            );
        }
        let value: &CounterStateZc = unsafe { &*data.as_ptr().cast::<CounterStateZc>() };
        <<[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.discriminator,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("discriminator", error))?;
        <<Address as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.authority,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("authority", error))?;
        <<u8 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.bump,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("bump", error))?;
        ::core::result::Result::Ok(())
    }
}
const _: () = if !(::core::mem::align_of::<CounterStateZc>() == 1) {
    ::core::panicking::panic(
        "assertion failed: ::core::mem::align_of::<CounterStateZc>() == 1",
    )
};
impl CounterStateZc {
    #[inline(always)]
    pub fn authority(&self) -> &<Address as pina::pinapod::ZcField>::Pod {
        &self.authority
    }
    #[inline(always)]
    pub fn bump(&self) -> <u8 as pina::pinapod::ZcField>::Pod {
        self.bump
    }
}
#[allow(clippy::large_stack_frames)]
impl pina::pinapod::ZcValidate for CounterStateZc
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    const TRIVIALLY_VALID: ::core::primitive::bool = true
        && <<[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID
        && <<Address as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID
        && <<u8 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID;
    #[inline(always)]
    fn validate_ref(
        value: &Self,
    ) -> ::core::result::Result<(), pina::pinapod::PinaPodError> {
        if Self::TRIVIALLY_VALID {
            return ::core::result::Result::Ok(());
        }
        <<[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.discriminator,
        )?;
        <<Address as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.authority,
        )?;
        <<u8 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.bump,
        )?;
        ::core::result::Result::Ok(())
    }
}
impl pina::pinapod::PinaPod for CounterState
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{}
unsafe impl pina::pinapod::PinaPodFixed for CounterState
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    type Zc = CounterStateZc;
}
unsafe impl pina::pinapod::ZcField for CounterState
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    type Pod = CounterStateZc;
}
unsafe impl pina::pinapod::ZcElem for CounterStateZc
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{}
const _: fn(Address) -> pina::Address = |value| value;
///The PDA seeds for `CounterState`.
pub struct CounterStateSeeds<'a> {
    ///The `authority` seed.
    pub authority: &'a pina::Address,
}
#[automatically_derived]
#[doc(hidden)]
unsafe impl<'a> ::core::clone::TrivialClone for CounterStateSeeds<'a> {}
#[automatically_derived]
impl<'a> ::core::clone::Clone for CounterStateSeeds<'a> {
    #[inline]
    fn clone(&self) -> CounterStateSeeds<'a> {
        let _: ::core::clone::AssertParamIsClone<&'a pina::Address>;
        *self
    }
}
#[automatically_derived]
impl<'a> ::core::marker::Copy for CounterStateSeeds<'a> {}
///The PDA seeds for `CounterState`, including the bump seed.
pub struct CounterStateSeedsWithBump<'a> {
    inner: CounterStateSeeds<'a>,
    _bump: [u8; 1],
}
#[allow(clippy::large_stack_frames)]
impl CounterState {
    /// Build the PDA seeds for this account.
    pub fn seeds<'a>(authority: &'a pina::Address) -> CounterStateSeeds<'a> {
        CounterStateSeeds { authority }
    }
    /// Find the canonical PDA for this account and its bump seed.
    pub fn try_find_pda(
        authority: &pina::Address,
        program_id: &pina::Address,
    ) -> ::core::option::Option<(pina::Address, u8)> {
        let seeds = Self::seeds(authority);
        pina::try_find_program_address(&seeds.as_slices(), program_id)
    }
    /// Find the canonical PDA for this account and its bump seed.
    ///
    /// # Panics
    ///
    /// Panics if no valid PDA exists for the given seeds.
    pub fn find_pda(
        authority: &pina::Address,
        program_id: &pina::Address,
    ) -> (pina::Address, u8) {
        Self::try_find_pda(authority, program_id)
            .unwrap_or_else(|| {
                ::core::panicking::panic_fmt(
                    format_args!("could not find program address from seeds"),
                );
            })
    }
    ///Assert that `account` is the PDA for the given seeds, using the stored `bump` field.
    pub fn assert_seeds(
        account: &pina::AccountView,
        authority: &pina::Address,
        program_id: &pina::Address,
    ) -> ::core::result::Result<(), pina::ProgramError> {
        let bump = pina::AsAccount::as_account::<Self>(account, program_id)?.bump;
        let seeds = Self::seeds(authority);
        if !pina::is_derived_address(
            account.address(),
            &seeds.as_slices(),
            bump,
            program_id,
        ) {
            return Err(pina::ProgramError::InvalidSeeds);
        }
        Ok(())
    }
    /**Assert that `account` is the PDA for the given seeds and that `stored_bump` equals its declared `bump` field.

Parses the account to validate its owner, type, and stored bump before checking the address. A mismatch returns `ProgramError::InvalidSeeds`, even if the supplied bump derives the account's address. Release any mutable account-data borrow before calling this method. Use [`Self::assert_seeds`] when no supplied bump needs comparison. This checks the stored bump, not its canonicality; canonical creation or a checked PDA loader must establish namespace uniqueness.*/
    pub fn assert_stored_bump(
        account: &pina::AccountView,
        stored_bump: u8,
        authority: &pina::Address,
        program_id: &pina::Address,
    ) -> ::core::result::Result<(), pina::ProgramError> {
        if stored_bump != pina::AsAccount::as_account::<Self>(account, program_id)?.bump
        {
            return Err(pina::ProgramError::InvalidSeeds);
        }
        let seeds = Self::seeds(authority);
        if !pina::is_derived_address(
            account.address(),
            &seeds.as_slices(),
            stored_bump,
            program_id,
        ) {
            return Err(pina::ProgramError::InvalidSeeds);
        }
        Ok(())
    }
    /**Load and validate `CounterState` and its stored-bump PDA address in one pass.

Re-derives the address from the stored `bump` with `sha256` and compares it, without the ed25519 curve check `create_program_address` adds: the program created the account through `invoke_signed`, which only signs for an off-curve address. See `pina::is_derived_address`.*/
    #[inline(always)]
    pub fn load_pda<'account>(
        account: &'account pina::AccountView,
        authority: &pina::Address,
        program_id: &pina::Address,
    ) -> ::core::result::Result<
        pina::Ref<'account, <Self as pina::PinaPodFixed>::Zc>,
        pina::ProgramError,
    > {
        pina::__load_pda_inlined::<
            Self,
            _,
        >(account, &Self::seeds(authority).as_slices(), program_id, |state| state.bump)
    }
    /**Mutably load and validate `CounterState` and its stored-bump PDA address in one pass.

Re-derives the address from the stored `bump` with `sha256` and compares it, without the ed25519 curve check `create_program_address` adds: the program created the account through `invoke_signed`, which only signs for an off-curve address. See `pina::is_derived_address`.*/
    #[inline(always)]
    pub fn load_pda_mut<'account>(
        account: &'account mut pina::AccountView,
        authority: &pina::Address,
        program_id: &pina::Address,
    ) -> ::core::result::Result<
        pina::RefMut<'account, <Self as pina::PinaPodFixed>::Zc>,
        pina::ProgramError,
    > {
        pina::__load_pda_mut_inlined::<
            Self,
            _,
        >(account, &Self::seeds(authority).as_slices(), program_id, |state| state.bump)
    }
    /**Load and validate `CounterState`, its canonical PDA address, and its stored `bump` in one pass.

Searches the seeds for the canonical bump and rejects both an account at any other address and a stored `bump` that is not that canonical bump. This is the fixed-account counterpart of `with_checked_pda`, and the only fixed-account loader that rejects a shadow account created at a noncanonical bump. The search costs more compute than the single derivation `load_pda` performs.

Use this method when an untrusted caller chooses which account the handler loads, or when the program must be certain that exactly one address exists for the seeds.*/
    #[inline(always)]
    pub fn load_checked_pda<'account>(
        account: &'account pina::AccountView,
        authority: &pina::Address,
        program_id: &pina::Address,
    ) -> ::core::result::Result<
        pina::Ref<'account, <Self as pina::PinaPodFixed>::Zc>,
        pina::ProgramError,
    > {
        pina::__load_checked_pda::<
            Self,
            _,
        >(account, &Self::seeds(authority).as_slices(), program_id, |state| state.bump)
    }
    /**Mutably load and validate `CounterState`, its canonical PDA address, and its stored `bump` in one pass.

Searches the seeds for the canonical bump and rejects both an account at any other address and a stored `bump` that is not that canonical bump. This is the fixed-account counterpart of `with_checked_pda`, and the only fixed-account loader that rejects a shadow account created at a noncanonical bump. The search costs more compute than the single derivation `load_pda_mut` performs.

Use this method when an untrusted caller chooses which account the handler loads, or when the program must be certain that exactly one address exists for the seeds.*/
    #[inline(always)]
    pub fn load_checked_pda_mut<'account>(
        account: &'account mut pina::AccountView,
        authority: &pina::Address,
        program_id: &pina::Address,
    ) -> ::core::result::Result<
        pina::RefMut<'account, <Self as pina::PinaPodFixed>::Zc>,
        pina::ProgramError,
    > {
        pina::__load_checked_pda_mut::<
            Self,
            _,
        >(account, &Self::seeds(authority).as_slices(), program_id, |state| state.bump)
    }
}
impl<'a> CounterStateSeeds<'a> {
    /// The seeds as byte slices, without the bump seed.
    pub fn as_slices(&self) -> [&[u8]; 2usize] {
        [SEED_COUNTER, self.authority.as_ref()]
    }
    /// Append the bump seed to the seeds.
    pub fn with_bump(&self, bump: u8) -> CounterStateSeedsWithBump<'a> {
        CounterStateSeedsWithBump {
            inner: *self,
            _bump: [bump],
        }
    }
}
impl<'a> CounterStateSeedsWithBump<'a> {
    /// The seeds as byte slices, including the bump seed.
    pub fn as_slices(&self) -> [&[u8]; 3usize] {
        [SEED_COUNTER, self.inner.authority.as_ref(), &self._bump]
    }
    /// The seeds as Pinocchio CPI seed values, including the bump seed.
    pub fn as_seed_array(&self) -> [pina::Seed<'_>; 3usize] {
        self.as_slices().map(pina::Seed::from)
    }
    /// The seeds as an owned PDA signer helper.
    pub fn to_signer(&self) -> pina::PdaSigner<'_, 3usize> {
        pina::PdaSigner::from_seed_array(self.as_seed_array())
    }
}
const _: fn(Address) -> pina::Address = |value| value;
const _: fn() = || {
    fn assert_mapping<T: pina::ZcField<Pod = pina::Address>>() {}
    fn assert_storage<T: pina::ZcElem>() {}
    assert_mapping::<Address>();
    assert_storage::<pina::Address>();
};
const _: () = {
    if !(::core::mem::align_of::<pina::Address>() == 1) {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::align_of::<pina::Address>() == 1",
        )
    }
};
const _: fn(u8) -> ::core::primitive::u8 = |value| value;
const _: fn() = || {
    fn assert_mapping<T: pina::ZcField<Pod = ::core::primitive::u8>>() {}
    fn assert_storage<T: pina::ZcElem>() {}
    assert_mapping::<u8>();
    assert_storage::<::core::primitive::u8>();
};
const _: () = {
    if !(::core::mem::align_of::<::core::primitive::u8>() == 1) {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::align_of::<::core::primitive::u8>() == 1",
        )
    }
};
const _: fn() = || {
    fn assert_storage<T: pina::ZcElem>() {}
    assert_storage::<CounterStateZc>();
};
const _: () = {
    if !(::core::mem::align_of::<CounterStateZc>() == 1) {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::align_of::<CounterStateZc>() == 1",
        )
    }
    if !(::core::mem::size_of::<CounterStateZc>()
        == PdaDisc::BYTES + 0usize + ::core::mem::size_of::<pina::Address>()
            + ::core::mem::size_of::<::core::primitive::u8>())
    {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::size_of::<CounterStateZc>() ==\n    PdaDisc::BYTES + 0usize + ::core::mem::size_of::<pina::Address>() +\n        ::core::mem::size_of::<::core::primitive::u8>()",
        )
    }
};
#[allow(clippy::large_stack_frames)]
impl CounterState {
    /// The exact number of bytes required by the `PinaPod` representation.
    pub const SIZE: usize = ::core::mem::size_of::<<Self as pina::PinaPodFixed>::Zc>();
    /// Validate `data` and return `PinaPod`'s immutable zero-copy companion.
    pub fn try_from_bytes(
        data: &[u8],
    ) -> Result<&<Self as pina::PinaPodFixed>::Zc, pina::ProgramError> {
        if data.len() != Self::SIZE
            || !<Self as pina::HasDiscriminator>::matches_discriminator(data)
        {
            return Err(pina::__account_header_error(data.len() != Self::SIZE));
        }
        <Self as pina::PinaPodFixed>::read_exact(data)
            .map_err(|_| pina::ProgramError::InvalidAccountData)
    }
    /// Initialize caller-owned storage with a complete typed configuration.
    ///
    /// `PinaPod` zeros the complete slice before calling `initialize`, then
    /// validates the finished representation once. The discriminator is written
    /// before the caller configures the remaining fields. If the closure or final
    /// structural or application validation fails, the complete slice is
    /// zeroed again. Application validation returns its declared `ProgramError`.
    ///
    /// # Errors
    ///
    /// Returns the generated invalid-data error when `data` has the wrong length,
    /// the closure fails, or structural validation rejects the representation.
    /// Application validation returns its declared `ProgramError`.
    pub fn initialize<'data>(
        data: &'data mut [u8],
        initialize: impl FnOnce(
            &mut <Self as pina::PinaPodFixed>::Zc,
        ) -> Result<(), pina::PinaPodError>,
    ) -> Result<&'data mut <Self as pina::PinaPodFixed>::Zc, pina::ProgramError> {
        <Self as pina::PinaAccount>::initialize(data, initialize)
    }
}
impl pina::HasDiscriminator for CounterState {
    type Type = PdaDisc;
    const VALUE: Self::Type = PdaDisc::CounterState;
}
impl pina::__AccountDiscriminatorKey for CounterState {
    const DISCRIMINATOR_WIDTH: usize = <PdaDisc as pina::IntoDiscriminator>::BYTES;
    const DISCRIMINATOR_LE: [u8; 8] = ((PdaDisc::CounterState) as u64).to_le_bytes();
}
impl pina::ClosableAccount for CounterState {
    #[inline(always)]
    fn matches_closable_data(data: &[u8]) -> bool {
        <Self as pina::PinaAccount>::validate_account_data(data).is_ok()
    }
}
#[doc(hidden)]
#[allow(dead_code, non_upper_case_globals)]
const __PINA_ACCOUNT_DISCRIMINATOR_SLOT_PdaDisc_CounterState: () = ();
#[allow(clippy::large_stack_frames)]
impl pina::AccountValidation for CounterStateZc {
    fn assert<F>(&self, condition: F) -> Result<&Self, pina::ProgramError>
    where
        F: Fn(&Self) -> bool,
    {
        if condition(self) {
            return Ok(self);
        }
        ::pina::solana_program_log::logger::log_message("Account is invalid".as_bytes());
        pina::log_caller();
        Err(pina::ProgramError::InvalidAccountData)
    }
    fn assert_msg<F>(&self, condition: F, msg: &str) -> Result<&Self, pina::ProgramError>
    where
        F: Fn(&Self) -> bool,
    {
        match pina::assert(
            condition(self),
            pina::ProgramError::InvalidAccountData,
            msg,
        ) {
            Err(err) => Err(err),
            Ok(()) => Ok(self),
        }
    }
    fn assert_mut<F>(&mut self, condition: F) -> Result<&mut Self, pina::ProgramError>
    where
        F: Fn(&Self) -> bool,
    {
        if condition(self) {
            return Ok(self);
        }
        ::pina::solana_program_log::logger::log_message("Account is invalid".as_bytes());
        pina::log_caller();
        Err(pina::ProgramError::InvalidAccountData)
    }
    fn assert_mut_msg<F>(
        &mut self,
        condition: F,
        msg: &str,
    ) -> Result<&mut Self, pina::ProgramError>
    where
        F: Fn(&Self) -> bool,
    {
        match pina::assert(
            condition(self),
            pina::ProgramError::InvalidAccountData,
            msg,
        ) {
            Err(err) => Err(err),
            Ok(()) => Ok(self),
        }
    }
}
#[allow(clippy::large_stack_frames)]
impl pina::PinaValidate for CounterStateZc {
    #[inline]
    fn validate(&self) -> pina::ProgramResult {
        Ok(())
    }
}
#[allow(clippy::large_stack_frames)]
impl pina::PinaAccount for CounterState {
    fn write_zc_discriminator(value: &mut <Self as pina::PinaPodFixed>::Zc) {
        <Self as pina::HasDiscriminator>::write_discriminator(&mut value.discriminator);
    }
    fn __initialize_zeroed<F>(
        data: &mut [u8],
        initialize: F,
    ) -> Result<&mut <Self as pina::PinaPodFixed>::Zc, pina::ProgramError>
    where
        F: FnOnce(
            &mut <Self as pina::PinaPodFixed>::Zc,
        ) -> Result<(), pina::PinaPodError>,
    {
        pina::__initialize_derived_zeroed::<Self, F>(data, initialize)
    }
}
#[pinapod(crate = pina::pinapod, no_inherent)]
pub struct AllSeedState {
    #[pinapod(skip_accessor, skip_patch)]
    discriminator: [u8; PdaDisc::BYTES],
    pub authority: Address,
    pub amount: PodU64,
    pub side: u8,
    pub tag: [u8; 8],
    pub width: PodU16,
    pub height: PodU32,
    pub bump: u8,
}
#[repr(C)]
pub struct AllSeedStateZc
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 8]: pina::pinapod::ZcField,
    <[u8; 8] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU16: pina::pinapod::ZcField,
    <PodU16 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU32: pina::pinapod::ZcField,
    <PodU32 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    discriminator: <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod,
    pub authority: <Address as pina::pinapod::ZcField>::Pod,
    pub amount: <PodU64 as pina::pinapod::ZcField>::Pod,
    pub side: <u8 as pina::pinapod::ZcField>::Pod,
    pub tag: <[u8; 8] as pina::pinapod::ZcField>::Pod,
    pub width: <PodU16 as pina::pinapod::ZcField>::Pod,
    pub height: <PodU32 as pina::pinapod::ZcField>::Pod,
    pub bump: <u8 as pina::pinapod::ZcField>::Pod,
}
impl ::core::marker::Copy for AllSeedStateZc
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 8]: pina::pinapod::ZcField,
    <[u8; 8] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU16: pina::pinapod::ZcField,
    <PodU16 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU32: pina::pinapod::ZcField,
    <PodU32 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{}
#[allow(clippy::large_stack_frames)]
impl ::core::clone::Clone for AllSeedStateZc
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 8]: pina::pinapod::ZcField,
    <[u8; 8] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU16: pina::pinapod::ZcField,
    <PodU16 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU32: pina::pinapod::ZcField,
    <PodU32 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    fn clone(&self) -> Self {
        *self
    }
}
#[allow(clippy::large_stack_frames)]
impl ::core::cmp::PartialEq for AllSeedStateZc
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 8]: pina::pinapod::ZcField,
    <[u8; 8] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU16: pina::pinapod::ZcField,
    <PodU16 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU32: pina::pinapod::ZcField,
    <PodU32 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
    <Address as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
    <PodU64 as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
    <[u8; 8] as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
    <PodU16 as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
    <PodU32 as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
{
    fn eq(&self, other: &Self) -> ::core::primitive::bool {
        true && self.discriminator == other.discriminator
            && self.authority == other.authority && self.amount == other.amount
            && self.side == other.side && self.tag == other.tag
            && self.width == other.width && self.height == other.height
            && self.bump == other.bump
    }
}
impl ::core::cmp::Eq for AllSeedStateZc
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 8]: pina::pinapod::ZcField,
    <[u8; 8] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU16: pina::pinapod::ZcField,
    <PodU16 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU32: pina::pinapod::ZcField,
    <PodU32 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
    <Address as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
    <PodU64 as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
    <[u8; 8] as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
    <PodU16 as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
    <PodU32 as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
{}
#[allow(clippy::large_stack_frames)]
impl ::core::hash::Hash for AllSeedStateZc
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 8]: pina::pinapod::ZcField,
    <[u8; 8] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU16: pina::pinapod::ZcField,
    <PodU16 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU32: pina::pinapod::ZcField,
    <PodU32 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
    <Address as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
    <PodU64 as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
    <[u8; 8] as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
    <PodU16 as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
    <PodU32 as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
{
    fn hash<__State: ::core::hash::Hasher>(&self, state: &mut __State) {
        self.discriminator.hash(state);
        self.authority.hash(state);
        self.amount.hash(state);
        self.side.hash(state);
        self.tag.hash(state);
        self.width.hash(state);
        self.height.hash(state);
        self.bump.hash(state);
    }
}
#[allow(clippy::large_stack_frames)]
impl ::core::fmt::Debug for AllSeedStateZc
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 8]: pina::pinapod::ZcField,
    <[u8; 8] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU16: pina::pinapod::ZcField,
    <PodU16 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU32: pina::pinapod::ZcField,
    <PodU32 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
    <Address as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
    <PodU64 as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
    <[u8; 8] as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
    <PodU16 as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
    <PodU32 as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
{
    fn fmt(&self, formatter: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
        formatter
            .debug_struct("AllSeedState")
            .field("discriminator", &self.discriminator)
            .field("authority", &self.authority)
            .field("amount", &self.amount)
            .field("side", &self.side)
            .field("tag", &self.tag)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("bump", &self.bump)
            .finish()
    }
}
#[allow(clippy::large_stack_frames)]
impl AllSeedStateZc
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 8]: pina::pinapod::ZcField,
    <[u8; 8] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU16: pina::pinapod::ZcField,
    <PodU16 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU32: pina::pinapod::ZcField,
    <PodU32 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; PdaDisc::BYTES]: pina::pinapod::FromZc,
    Address: pina::pinapod::FromZc,
    PodU64: pina::pinapod::FromZc,
    u8: pina::pinapod::FromZc,
    [u8; 8]: pina::pinapod::FromZc,
    PodU16: pina::pinapod::FromZc,
    PodU32: pina::pinapod::FromZc,
    u8: pina::pinapod::FromZc,
{
    /// Materialize the declared schema type from this stored representation.
    ///
    /// The result is a fully owned, self-contained value: snapshots,
    /// logging, tests, and off-chain decoding all want a shape a
    /// borrowed view cannot serve. For a value that reached the caller
    /// through a validating reader this always succeeds; a stored enum
    /// discriminant naming no variant is the only failure.
    #[inline]
    pub fn to_native(
        &self,
    ) -> ::core::result::Result<AllSeedState, pina::pinapod::PinaPodError> {
        ::core::result::Result::Ok(AllSeedState {
            discriminator: <[u8; PdaDisc::BYTES] as pina::pinapod::FromZc>::from_zc(
                &self.discriminator,
            )?,
            authority: <Address as pina::pinapod::FromZc>::from_zc(&self.authority)?,
            amount: <PodU64 as pina::pinapod::FromZc>::from_zc(&self.amount)?,
            side: <u8 as pina::pinapod::FromZc>::from_zc(&self.side)?,
            tag: <[u8; 8] as pina::pinapod::FromZc>::from_zc(&self.tag)?,
            width: <PodU16 as pina::pinapod::FromZc>::from_zc(&self.width)?,
            height: <PodU32 as pina::pinapod::FromZc>::from_zc(&self.height)?,
            bump: <u8 as pina::pinapod::FromZc>::from_zc(&self.bump)?,
        })
    }
}
#[allow(clippy::large_stack_frames)]
impl pina::pinapod::FromZc for AllSeedState
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 8]: pina::pinapod::ZcField,
    <[u8; 8] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU16: pina::pinapod::ZcField,
    <PodU16 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU32: pina::pinapod::ZcField,
    <PodU32 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; PdaDisc::BYTES]: pina::pinapod::FromZc,
    Address: pina::pinapod::FromZc,
    PodU64: pina::pinapod::FromZc,
    u8: pina::pinapod::FromZc,
    [u8; 8]: pina::pinapod::FromZc,
    PodU16: pina::pinapod::FromZc,
    PodU32: pina::pinapod::FromZc,
    u8: pina::pinapod::FromZc,
{
    #[inline]
    fn from_zc(
        pod: &Self::Pod,
    ) -> ::core::result::Result<Self, pina::pinapod::PinaPodError> {
        pod.to_native()
    }
}
#[allow(clippy::large_stack_frames)]
impl AllSeedState
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 8]: pina::pinapod::ZcField,
    <[u8; 8] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU16: pina::pinapod::ZcField,
    <PodU16 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU32: pina::pinapod::ZcField,
    <PodU32 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    /// Validate and attribute: names the first field whose stored value
    /// a reader would reject.
    ///
    /// Accepts exactly what [`PinaPodFixed::validate_prefix`](pinapod::PinaPodFixed::validate_prefix)
    /// accepts, so a diagnostic run after a rejected read answers
    /// *which field*, never *whether*. A nested schema field is
    /// attributed at its own name; call the nested `diagnose` on the
    /// field's bytes for one level deeper.
    #[inline]
    pub fn diagnose(
        data: &[::core::primitive::u8],
    ) -> ::core::result::Result<(), pina::pinapod::Diagnostic> {
        let size = ::core::mem::size_of::<AllSeedStateZc>();
        if data.len() < size {
            return ::core::result::Result::Err(
                pina::pinapod::Diagnostic::new(
                    "AllSeedState",
                    pina::pinapod::PinaPodError::BufferTooSmall,
                ),
            );
        }
        let value: &AllSeedStateZc = unsafe { &*data.as_ptr().cast::<AllSeedStateZc>() };
        <<[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.discriminator,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("discriminator", error))?;
        <<Address as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.authority,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("authority", error))?;
        <<PodU64 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.amount,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("amount", error))?;
        <<u8 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.side,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("side", error))?;
        <<[u8; 8] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.tag,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("tag", error))?;
        <<PodU16 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.width,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("width", error))?;
        <<PodU32 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.height,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("height", error))?;
        <<u8 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.bump,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("bump", error))?;
        ::core::result::Result::Ok(())
    }
}
const _: () = if !(::core::mem::align_of::<AllSeedStateZc>() == 1) {
    ::core::panicking::panic(
        "assertion failed: ::core::mem::align_of::<AllSeedStateZc>() == 1",
    )
};
impl AllSeedStateZc {
    #[inline(always)]
    pub fn authority(&self) -> &<Address as pina::pinapod::ZcField>::Pod {
        &self.authority
    }
    #[inline(always)]
    pub fn amount(&self) -> &<PodU64 as pina::pinapod::ZcField>::Pod {
        &self.amount
    }
    #[inline(always)]
    pub fn side(&self) -> <u8 as pina::pinapod::ZcField>::Pod {
        self.side
    }
    #[inline(always)]
    pub fn tag(&self) -> &<[u8; 8] as pina::pinapod::ZcField>::Pod {
        &self.tag
    }
    #[inline(always)]
    pub fn width(&self) -> &<PodU16 as pina::pinapod::ZcField>::Pod {
        &self.width
    }
    #[inline(always)]
    pub fn height(&self) -> &<PodU32 as pina::pinapod::ZcField>::Pod {
        &self.height
    }
    #[inline(always)]
    pub fn bump(&self) -> <u8 as pina::pinapod::ZcField>::Pod {
        self.bump
    }
}
#[allow(clippy::large_stack_frames)]
impl pina::pinapod::ZcValidate for AllSeedStateZc
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 8]: pina::pinapod::ZcField,
    <[u8; 8] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU16: pina::pinapod::ZcField,
    <PodU16 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU32: pina::pinapod::ZcField,
    <PodU32 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    const TRIVIALLY_VALID: ::core::primitive::bool = true
        && <<[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID
        && <<Address as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID
        && <<PodU64 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID
        && <<u8 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID
        && <<[u8; 8] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID
        && <<PodU16 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID
        && <<PodU32 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID
        && <<u8 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID;
    #[inline(always)]
    fn validate_ref(
        value: &Self,
    ) -> ::core::result::Result<(), pina::pinapod::PinaPodError> {
        if Self::TRIVIALLY_VALID {
            return ::core::result::Result::Ok(());
        }
        <<[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.discriminator,
        )?;
        <<Address as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.authority,
        )?;
        <<PodU64 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.amount,
        )?;
        <<u8 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.side,
        )?;
        <<[u8; 8] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.tag,
        )?;
        <<PodU16 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.width,
        )?;
        <<PodU32 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.height,
        )?;
        <<u8 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.bump,
        )?;
        ::core::result::Result::Ok(())
    }
}
impl pina::pinapod::PinaPod for AllSeedState
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 8]: pina::pinapod::ZcField,
    <[u8; 8] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU16: pina::pinapod::ZcField,
    <PodU16 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU32: pina::pinapod::ZcField,
    <PodU32 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{}
unsafe impl pina::pinapod::PinaPodFixed for AllSeedState
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 8]: pina::pinapod::ZcField,
    <[u8; 8] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU16: pina::pinapod::ZcField,
    <PodU16 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU32: pina::pinapod::ZcField,
    <PodU32 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    type Zc = AllSeedStateZc;
}
unsafe impl pina::pinapod::ZcField for AllSeedState
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 8]: pina::pinapod::ZcField,
    <[u8; 8] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU16: pina::pinapod::ZcField,
    <PodU16 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU32: pina::pinapod::ZcField,
    <PodU32 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    type Pod = AllSeedStateZc;
}
unsafe impl pina::pinapod::ZcElem for AllSeedStateZc
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 8]: pina::pinapod::ZcField,
    <[u8; 8] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU16: pina::pinapod::ZcField,
    <PodU16 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU32: pina::pinapod::ZcField,
    <PodU32 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{}
const _: fn(Address) -> ::pina::Address = |value| value;
///The PDA seeds for `AllSeedState`.
pub struct AllSeedStateSeeds<'a> {
    ///The `authority` seed.
    ///The `amount` seed.
    ///The `side` seed.
    ///The `tag` seed.
    ///The `width` seed.
    ///The `height` seed.
    pub authority: &'a ::pina::Address,
    pub amount: [u8; 8],
    pub side: [u8; 1],
    pub tag: [u8; 8usize],
    pub width: [u8; 2],
    pub height: [u8; 4],
}
#[automatically_derived]
#[doc(hidden)]
unsafe impl<'a> ::core::clone::TrivialClone for AllSeedStateSeeds<'a> {}
#[automatically_derived]
impl<'a> ::core::clone::Clone for AllSeedStateSeeds<'a> {
    #[inline]
    fn clone(&self) -> AllSeedStateSeeds<'a> {
        let _: ::core::clone::AssertParamIsClone<&'a ::pina::Address>;
        let _: ::core::clone::AssertParamIsClone<[u8; 8]>;
        let _: ::core::clone::AssertParamIsClone<[u8; 1]>;
        let _: ::core::clone::AssertParamIsClone<[u8; 8usize]>;
        let _: ::core::clone::AssertParamIsClone<[u8; 2]>;
        let _: ::core::clone::AssertParamIsClone<[u8; 4]>;
        *self
    }
}
#[automatically_derived]
impl<'a> ::core::marker::Copy for AllSeedStateSeeds<'a> {}
///The PDA seeds for `AllSeedState`, including the bump seed.
pub struct AllSeedStateSeedsWithBump<'a> {
    inner: AllSeedStateSeeds<'a>,
    _bump: [u8; 1],
}
#[allow(clippy::large_stack_frames)]
impl AllSeedState {
    /// Build the PDA seeds for this account.
    pub fn seeds<'a>(
        authority: &'a ::pina::Address,
        amount: u64,
        side: u8,
        tag: [u8; 8usize],
        width: u16,
        height: u32,
    ) -> AllSeedStateSeeds<'a> {
        AllSeedStateSeeds {
            authority,
            amount: amount.to_le_bytes(),
            side: [side],
            tag,
            width: width.to_le_bytes(),
            height: height.to_le_bytes(),
        }
    }
    /// Find the canonical PDA for this account and its bump seed.
    pub fn try_find_pda(
        authority: &::pina::Address,
        amount: u64,
        side: u8,
        tag: [u8; 8usize],
        width: u16,
        height: u32,
        program_id: &::pina::Address,
    ) -> ::core::option::Option<(::pina::Address, u8)> {
        let seeds = Self::seeds(authority, amount, side, tag, width, height);
        ::pina::try_find_program_address(&seeds.as_slices(), program_id)
    }
    /// Find the canonical PDA for this account and its bump seed.
    ///
    /// # Panics
    ///
    /// Panics if no valid PDA exists for the given seeds.
    pub fn find_pda(
        authority: &::pina::Address,
        amount: u64,
        side: u8,
        tag: [u8; 8usize],
        width: u16,
        height: u32,
        program_id: &::pina::Address,
    ) -> (::pina::Address, u8) {
        Self::try_find_pda(authority, amount, side, tag, width, height, program_id)
            .unwrap_or_else(|| {
                ::core::panicking::panic_fmt(
                    format_args!("could not find program address from seeds"),
                );
            })
    }
    ///Assert that `account` is the PDA for the given seeds, using the stored `bump` field.
    pub fn assert_seeds(
        account: &::pina::AccountView,
        authority: &::pina::Address,
        amount: u64,
        side: u8,
        tag: [u8; 8usize],
        width: u16,
        height: u32,
        program_id: &::pina::Address,
    ) -> ::core::result::Result<(), ::pina::ProgramError> {
        let bump = ::pina::AsAccount::as_account::<Self>(account, program_id)?.bump;
        let seeds = Self::seeds(authority, amount, side, tag, width, height);
        if !::pina::is_derived_address(
            account.address(),
            &seeds.as_slices(),
            bump,
            program_id,
        ) {
            return Err(::pina::ProgramError::InvalidSeeds);
        }
        Ok(())
    }
    /**Assert that `account` is the PDA for the given seeds and that `stored_bump` equals its declared `bump` field.

Parses the account to validate its owner, type, and stored bump before checking the address. A mismatch returns `ProgramError::InvalidSeeds`, even if the supplied bump derives the account's address. Release any mutable account-data borrow before calling this method. Use [`Self::assert_seeds`] when no supplied bump needs comparison. This checks the stored bump, not its canonicality; canonical creation or a checked PDA loader must establish namespace uniqueness.*/
    pub fn assert_stored_bump(
        account: &::pina::AccountView,
        stored_bump: u8,
        authority: &::pina::Address,
        amount: u64,
        side: u8,
        tag: [u8; 8usize],
        width: u16,
        height: u32,
        program_id: &::pina::Address,
    ) -> ::core::result::Result<(), ::pina::ProgramError> {
        if stored_bump
            != ::pina::AsAccount::as_account::<Self>(account, program_id)?.bump
        {
            return Err(::pina::ProgramError::InvalidSeeds);
        }
        let seeds = Self::seeds(authority, amount, side, tag, width, height);
        if !::pina::is_derived_address(
            account.address(),
            &seeds.as_slices(),
            stored_bump,
            program_id,
        ) {
            return Err(::pina::ProgramError::InvalidSeeds);
        }
        Ok(())
    }
    /**Load and validate `AllSeedState` and its stored-bump PDA address in one pass.

Re-derives the address from the stored `bump` with `sha256` and compares it, without the ed25519 curve check `create_program_address` adds: the program created the account through `invoke_signed`, which only signs for an off-curve address. See `pina::is_derived_address`.*/
    #[inline(always)]
    pub fn load_pda<'account>(
        account: &'account ::pina::AccountView,
        authority: &::pina::Address,
        amount: u64,
        side: u8,
        tag: [u8; 8usize],
        width: u16,
        height: u32,
        program_id: &::pina::Address,
    ) -> ::core::result::Result<
        ::pina::Ref<'account, <Self as ::pina::PinaPodFixed>::Zc>,
        ::pina::ProgramError,
    > {
        ::pina::__load_pda_inlined::<
            Self,
            _,
        >(
            account,
            &Self::seeds(authority, amount, side, tag, width, height).as_slices(),
            program_id,
            |state| state.bump,
        )
    }
    /**Mutably load and validate `AllSeedState` and its stored-bump PDA address in one pass.

Re-derives the address from the stored `bump` with `sha256` and compares it, without the ed25519 curve check `create_program_address` adds: the program created the account through `invoke_signed`, which only signs for an off-curve address. See `pina::is_derived_address`.*/
    #[inline(always)]
    pub fn load_pda_mut<'account>(
        account: &'account mut ::pina::AccountView,
        authority: &::pina::Address,
        amount: u64,
        side: u8,
        tag: [u8; 8usize],
        width: u16,
        height: u32,
        program_id: &::pina::Address,
    ) -> ::core::result::Result<
        ::pina::RefMut<'account, <Self as ::pina::PinaPodFixed>::Zc>,
        ::pina::ProgramError,
    > {
        ::pina::__load_pda_mut_inlined::<
            Self,
            _,
        >(
            account,
            &Self::seeds(authority, amount, side, tag, width, height).as_slices(),
            program_id,
            |state| state.bump,
        )
    }
    /**Load and validate `AllSeedState`, its canonical PDA address, and its stored `bump` in one pass.

Searches the seeds for the canonical bump and rejects both an account at any other address and a stored `bump` that is not that canonical bump. This is the fixed-account counterpart of `with_checked_pda`, and the only fixed-account loader that rejects a shadow account created at a noncanonical bump. The search costs more compute than the single derivation `load_pda` performs.

Use this method when an untrusted caller chooses which account the handler loads, or when the program must be certain that exactly one address exists for the seeds.*/
    #[inline(always)]
    pub fn load_checked_pda<'account>(
        account: &'account ::pina::AccountView,
        authority: &::pina::Address,
        amount: u64,
        side: u8,
        tag: [u8; 8usize],
        width: u16,
        height: u32,
        program_id: &::pina::Address,
    ) -> ::core::result::Result<
        ::pina::Ref<'account, <Self as ::pina::PinaPodFixed>::Zc>,
        ::pina::ProgramError,
    > {
        ::pina::__load_checked_pda::<
            Self,
            _,
        >(
            account,
            &Self::seeds(authority, amount, side, tag, width, height).as_slices(),
            program_id,
            |state| state.bump,
        )
    }
    /**Mutably load and validate `AllSeedState`, its canonical PDA address, and its stored `bump` in one pass.

Searches the seeds for the canonical bump and rejects both an account at any other address and a stored `bump` that is not that canonical bump. This is the fixed-account counterpart of `with_checked_pda`, and the only fixed-account loader that rejects a shadow account created at a noncanonical bump. The search costs more compute than the single derivation `load_pda_mut` performs.

Use this method when an untrusted caller chooses which account the handler loads, or when the program must be certain that exactly one address exists for the seeds.*/
    #[inline(always)]
    pub fn load_checked_pda_mut<'account>(
        account: &'account mut ::pina::AccountView,
        authority: &::pina::Address,
        amount: u64,
        side: u8,
        tag: [u8; 8usize],
        width: u16,
        height: u32,
        program_id: &::pina::Address,
    ) -> ::core::result::Result<
        ::pina::RefMut<'account, <Self as ::pina::PinaPodFixed>::Zc>,
        ::pina::ProgramError,
    > {
        ::pina::__load_checked_pda_mut::<
            Self,
            _,
        >(
            account,
            &Self::seeds(authority, amount, side, tag, width, height).as_slices(),
            program_id,
            |state| state.bump,
        )
    }
}
impl<'a> AllSeedStateSeeds<'a> {
    /// The seeds as byte slices, without the bump seed.
    pub fn as_slices(&self) -> [&[u8]; 7usize] {
        [
            b"test",
            self.authority.as_ref(),
            &self.amount,
            &self.side,
            &self.tag,
            &self.width,
            &self.height,
        ]
    }
    /// Append the bump seed to the seeds.
    pub fn with_bump(&self, bump: u8) -> AllSeedStateSeedsWithBump<'a> {
        AllSeedStateSeedsWithBump {
            inner: *self,
            _bump: [bump],
        }
    }
}
impl<'a> AllSeedStateSeedsWithBump<'a> {
    /// The seeds as byte slices, including the bump seed.
    pub fn as_slices(&self) -> [&[u8]; 8usize] {
        [
            b"test",
            self.inner.authority.as_ref(),
            &self.inner.amount,
            &self.inner.side,
            &self.inner.tag,
            &self.inner.width,
            &self.inner.height,
            &self._bump,
        ]
    }
    /// The seeds as Pinocchio CPI seed values, including the bump seed.
    pub fn as_seed_array(&self) -> [::pina::Seed<'_>; 8usize] {
        self.as_slices().map(::pina::Seed::from)
    }
    /// The seeds as an owned PDA signer helper.
    pub fn to_signer(&self) -> ::pina::PdaSigner<'_, 8usize> {
        ::pina::PdaSigner::from_seed_array(self.as_seed_array())
    }
}
const _: fn(Address) -> pina::Address = |value| value;
const _: fn() = || {
    fn assert_mapping<T: pina::ZcField<Pod = pina::Address>>() {}
    fn assert_storage<T: pina::ZcElem>() {}
    assert_mapping::<Address>();
    assert_storage::<pina::Address>();
};
const _: () = {
    if !(::core::mem::align_of::<pina::Address>() == 1) {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::align_of::<pina::Address>() == 1",
        )
    }
};
const _: fn(PodU64) -> pina::PodU64 = |value| value;
const _: fn() = || {
    fn assert_mapping<T: pina::ZcField<Pod = pina::PodU64>>() {}
    fn assert_storage<T: pina::ZcElem>() {}
    assert_mapping::<PodU64>();
    assert_storage::<pina::PodU64>();
};
const _: () = {
    if !(::core::mem::align_of::<pina::PodU64>() == 1) {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::align_of::<pina::PodU64>() == 1",
        )
    }
};
const _: fn(u8) -> ::core::primitive::u8 = |value| value;
const _: fn() = || {
    fn assert_mapping<T: pina::ZcField<Pod = ::core::primitive::u8>>() {}
    fn assert_storage<T: pina::ZcElem>() {}
    assert_mapping::<u8>();
    assert_storage::<::core::primitive::u8>();
};
const _: () = {
    if !(::core::mem::align_of::<::core::primitive::u8>() == 1) {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::align_of::<::core::primitive::u8>() == 1",
        )
    }
};
const _: fn([u8; 8]) -> [::core::primitive::u8; 8] = |value| value;
const _: fn() = || {
    fn assert_mapping<T: pina::ZcField<Pod = [::core::primitive::u8; 8]>>() {}
    fn assert_storage<T: pina::ZcElem>() {}
    assert_mapping::<[u8; 8]>();
    assert_storage::<[::core::primitive::u8; 8]>();
};
const _: () = {
    if !(::core::mem::align_of::<[::core::primitive::u8; 8]>() == 1) {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::align_of::<[::core::primitive::u8; 8]>() == 1",
        )
    }
};
const _: fn(PodU16) -> pina::PodU16 = |value| value;
const _: fn() = || {
    fn assert_mapping<T: pina::ZcField<Pod = pina::PodU16>>() {}
    fn assert_storage<T: pina::ZcElem>() {}
    assert_mapping::<PodU16>();
    assert_storage::<pina::PodU16>();
};
const _: () = {
    if !(::core::mem::align_of::<pina::PodU16>() == 1) {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::align_of::<pina::PodU16>() == 1",
        )
    }
};
const _: fn(PodU32) -> pina::PodU32 = |value| value;
const _: fn() = || {
    fn assert_mapping<T: pina::ZcField<Pod = pina::PodU32>>() {}
    fn assert_storage<T: pina::ZcElem>() {}
    assert_mapping::<PodU32>();
    assert_storage::<pina::PodU32>();
};
const _: () = {
    if !(::core::mem::align_of::<pina::PodU32>() == 1) {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::align_of::<pina::PodU32>() == 1",
        )
    }
};
const _: fn(u8) -> ::core::primitive::u8 = |value| value;
const _: fn() = || {
    fn assert_mapping<T: pina::ZcField<Pod = ::core::primitive::u8>>() {}
    fn assert_storage<T: pina::ZcElem>() {}
    assert_mapping::<u8>();
    assert_storage::<::core::primitive::u8>();
};
const _: () = {
    if !(::core::mem::align_of::<::core::primitive::u8>() == 1) {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::align_of::<::core::primitive::u8>() == 1",
        )
    }
};
const _: fn() = || {
    fn assert_storage<T: pina::ZcElem>() {}
    assert_storage::<AllSeedStateZc>();
};
const _: () = {
    if !(::core::mem::align_of::<AllSeedStateZc>() == 1) {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::align_of::<AllSeedStateZc>() == 1",
        )
    }
    if !(::core::mem::size_of::<AllSeedStateZc>()
        == PdaDisc::BYTES + 0usize + ::core::mem::size_of::<pina::Address>()
            + ::core::mem::size_of::<pina::PodU64>()
            + ::core::mem::size_of::<::core::primitive::u8>()
            + ::core::mem::size_of::<[::core::primitive::u8; 8]>()
            + ::core::mem::size_of::<pina::PodU16>()
            + ::core::mem::size_of::<pina::PodU32>()
            + ::core::mem::size_of::<::core::primitive::u8>())
    {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::size_of::<AllSeedStateZc>() ==\n    PdaDisc::BYTES + 0usize + ::core::mem::size_of::<pina::Address>() +\n                            ::core::mem::size_of::<pina::PodU64>() +\n                        ::core::mem::size_of::<::core::primitive::u8>() +\n                    ::core::mem::size_of::<[::core::primitive::u8; 8]>() +\n                ::core::mem::size_of::<pina::PodU16>() +\n            ::core::mem::size_of::<pina::PodU32>() +\n        ::core::mem::size_of::<::core::primitive::u8>()",
        )
    }
};
#[allow(clippy::large_stack_frames)]
impl AllSeedState {
    /// The exact number of bytes required by the `PinaPod` representation.
    pub const SIZE: usize = ::core::mem::size_of::<<Self as pina::PinaPodFixed>::Zc>();
    /// Validate `data` and return `PinaPod`'s immutable zero-copy companion.
    pub fn try_from_bytes(
        data: &[u8],
    ) -> Result<&<Self as pina::PinaPodFixed>::Zc, pina::ProgramError> {
        if data.len() != Self::SIZE
            || !<Self as pina::HasDiscriminator>::matches_discriminator(data)
        {
            return Err(pina::__account_header_error(data.len() != Self::SIZE));
        }
        <Self as pina::PinaPodFixed>::read_exact(data)
            .map_err(|_| pina::ProgramError::InvalidAccountData)
    }
    /// Initialize caller-owned storage with a complete typed configuration.
    ///
    /// `PinaPod` zeros the complete slice before calling `initialize`, then
    /// validates the finished representation once. The discriminator is written
    /// before the caller configures the remaining fields. If the closure or final
    /// structural or application validation fails, the complete slice is
    /// zeroed again. Application validation returns its declared `ProgramError`.
    ///
    /// # Errors
    ///
    /// Returns the generated invalid-data error when `data` has the wrong length,
    /// the closure fails, or structural validation rejects the representation.
    /// Application validation returns its declared `ProgramError`.
    pub fn initialize<'data>(
        data: &'data mut [u8],
        initialize: impl FnOnce(
            &mut <Self as pina::PinaPodFixed>::Zc,
        ) -> Result<(), pina::PinaPodError>,
    ) -> Result<&'data mut <Self as pina::PinaPodFixed>::Zc, pina::ProgramError> {
        <Self as pina::PinaAccount>::initialize(data, initialize)
    }
}
impl pina::HasDiscriminator for AllSeedState {
    type Type = PdaDisc;
    const VALUE: Self::Type = PdaDisc::AllSeedState;
}
impl pina::__AccountDiscriminatorKey for AllSeedState {
    const DISCRIMINATOR_WIDTH: usize = <PdaDisc as pina::IntoDiscriminator>::BYTES;
    const DISCRIMINATOR_LE: [u8; 8] = ((PdaDisc::AllSeedState) as u64).to_le_bytes();
}
impl pina::ClosableAccount for AllSeedState {
    #[inline(always)]
    fn matches_closable_data(data: &[u8]) -> bool {
        <Self as pina::PinaAccount>::validate_account_data(data).is_ok()
    }
}
#[doc(hidden)]
#[allow(dead_code, non_upper_case_globals)]
const __PINA_ACCOUNT_DISCRIMINATOR_SLOT_PdaDisc_AllSeedState: () = ();
#[allow(clippy::large_stack_frames)]
impl pina::AccountValidation for AllSeedStateZc {
    fn assert<F>(&self, condition: F) -> Result<&Self, pina::ProgramError>
    where
        F: Fn(&Self) -> bool,
    {
        if condition(self) {
            return Ok(self);
        }
        ::pina::solana_program_log::logger::log_message("Account is invalid".as_bytes());
        pina::log_caller();
        Err(pina::ProgramError::InvalidAccountData)
    }
    fn assert_msg<F>(&self, condition: F, msg: &str) -> Result<&Self, pina::ProgramError>
    where
        F: Fn(&Self) -> bool,
    {
        match pina::assert(
            condition(self),
            pina::ProgramError::InvalidAccountData,
            msg,
        ) {
            Err(err) => Err(err),
            Ok(()) => Ok(self),
        }
    }
    fn assert_mut<F>(&mut self, condition: F) -> Result<&mut Self, pina::ProgramError>
    where
        F: Fn(&Self) -> bool,
    {
        if condition(self) {
            return Ok(self);
        }
        ::pina::solana_program_log::logger::log_message("Account is invalid".as_bytes());
        pina::log_caller();
        Err(pina::ProgramError::InvalidAccountData)
    }
    fn assert_mut_msg<F>(
        &mut self,
        condition: F,
        msg: &str,
    ) -> Result<&mut Self, pina::ProgramError>
    where
        F: Fn(&Self) -> bool,
    {
        match pina::assert(
            condition(self),
            pina::ProgramError::InvalidAccountData,
            msg,
        ) {
            Err(err) => Err(err),
            Ok(()) => Ok(self),
        }
    }
}
#[allow(clippy::large_stack_frames)]
impl pina::PinaValidate for AllSeedStateZc {
    #[inline]
    fn validate(&self) -> pina::ProgramResult {
        Ok(())
    }
}
#[allow(clippy::large_stack_frames)]
impl pina::PinaAccount for AllSeedState {
    fn write_zc_discriminator(value: &mut <Self as pina::PinaPodFixed>::Zc) {
        <Self as pina::HasDiscriminator>::write_discriminator(&mut value.discriminator);
    }
    fn __initialize_zeroed<F>(
        data: &mut [u8],
        initialize: F,
    ) -> Result<&mut <Self as pina::PinaPodFixed>::Zc, pina::ProgramError>
    where
        F: FnOnce(
            &mut <Self as pina::PinaPodFixed>::Zc,
        ) -> Result<(), pina::PinaPodError>,
    {
        pina::__initialize_derived_zeroed::<Self, F>(data, initialize)
    }
}
pub struct VaultState {
    pub user: Address,
}
const _: fn(Address) -> pina::Address = |value| value;
///The PDA seeds for `VaultState`.
pub struct VaultStateSeeds<'a> {
    ///The `user` seed.
    pub user: &'a pina::Address,
}
#[automatically_derived]
#[doc(hidden)]
unsafe impl<'a> ::core::clone::TrivialClone for VaultStateSeeds<'a> {}
#[automatically_derived]
impl<'a> ::core::clone::Clone for VaultStateSeeds<'a> {
    #[inline]
    fn clone(&self) -> VaultStateSeeds<'a> {
        let _: ::core::clone::AssertParamIsClone<&'a pina::Address>;
        *self
    }
}
#[automatically_derived]
impl<'a> ::core::marker::Copy for VaultStateSeeds<'a> {}
///The PDA seeds for `VaultState`, including the bump seed.
pub struct VaultStateSeedsWithBump<'a> {
    inner: VaultStateSeeds<'a>,
    _bump: [u8; 1],
}
#[allow(clippy::large_stack_frames)]
impl VaultState {
    /// Build the PDA seeds for this account.
    pub fn seeds<'a>(user: &'a pina::Address) -> VaultStateSeeds<'a> {
        VaultStateSeeds { user }
    }
    /// Find the canonical PDA for this account and its bump seed.
    pub fn try_find_pda(
        user: &pina::Address,
        program_id: &pina::Address,
    ) -> ::core::option::Option<(pina::Address, u8)> {
        let seeds = Self::seeds(user);
        pina::try_find_program_address(&seeds.as_slices(), program_id)
    }
    /// Find the canonical PDA for this account and its bump seed.
    ///
    /// # Panics
    ///
    /// Panics if no valid PDA exists for the given seeds.
    pub fn find_pda(
        user: &pina::Address,
        program_id: &pina::Address,
    ) -> (pina::Address, u8) {
        Self::try_find_pda(user, program_id)
            .unwrap_or_else(|| {
                ::core::panicking::panic_fmt(
                    format_args!("could not find program address from seeds"),
                );
            })
    }
}
impl<'a> VaultStateSeeds<'a> {
    /// The seeds as byte slices, without the bump seed.
    pub fn as_slices(&self) -> [&[u8]; 2usize] {
        [b"vault", self.user.as_ref()]
    }
    /// Append the bump seed to the seeds.
    pub fn with_bump(&self, bump: u8) -> VaultStateSeedsWithBump<'a> {
        VaultStateSeedsWithBump {
            inner: *self,
            _bump: [bump],
        }
    }
}
impl<'a> VaultStateSeedsWithBump<'a> {
    /// The seeds as byte slices, including the bump seed.
    pub fn as_slices(&self) -> [&[u8]; 3usize] {
        [b"vault", self.inner.user.as_ref(), &self._bump]
    }
    /// The seeds as Pinocchio CPI seed values, including the bump seed.
    pub fn as_seed_array(&self) -> [pina::Seed<'_>; 3usize] {
        self.as_slices().map(pina::Seed::from)
    }
    /// The seeds as an owned PDA signer helper.
    pub fn to_signer(&self) -> pina::PdaSigner<'_, 3usize> {
        pina::PdaSigner::from_seed_array(self.as_seed_array())
    }
}
/// Interleaved constant and variable seeds: the derived slice order must
/// match this declaration order exactly — the IDL publishes declaration
/// order, and a client deriving from the published order must land on the
/// same address the program verifies.
pub struct InterleavedSeedState {
    pub user: Address,
}
const _: fn(Address) -> pina::Address = |value| value;
///The PDA seeds for `InterleavedSeedState`.
pub struct InterleavedSeedStateSeeds<'a> {
    ///The `user` seed.
    pub user: &'a pina::Address,
}
#[automatically_derived]
#[doc(hidden)]
unsafe impl<'a> ::core::clone::TrivialClone for InterleavedSeedStateSeeds<'a> {}
#[automatically_derived]
impl<'a> ::core::clone::Clone for InterleavedSeedStateSeeds<'a> {
    #[inline]
    fn clone(&self) -> InterleavedSeedStateSeeds<'a> {
        let _: ::core::clone::AssertParamIsClone<&'a pina::Address>;
        *self
    }
}
#[automatically_derived]
impl<'a> ::core::marker::Copy for InterleavedSeedStateSeeds<'a> {}
///The PDA seeds for `InterleavedSeedState`, including the bump seed.
pub struct InterleavedSeedStateSeedsWithBump<'a> {
    inner: InterleavedSeedStateSeeds<'a>,
    _bump: [u8; 1],
}
#[allow(clippy::large_stack_frames)]
impl InterleavedSeedState {
    /// Build the PDA seeds for this account.
    pub fn seeds<'a>(user: &'a pina::Address) -> InterleavedSeedStateSeeds<'a> {
        InterleavedSeedStateSeeds { user }
    }
    /// Find the canonical PDA for this account and its bump seed.
    pub fn try_find_pda(
        user: &pina::Address,
        program_id: &pina::Address,
    ) -> ::core::option::Option<(pina::Address, u8)> {
        let seeds = Self::seeds(user);
        pina::try_find_program_address(&seeds.as_slices(), program_id)
    }
    /// Find the canonical PDA for this account and its bump seed.
    ///
    /// # Panics
    ///
    /// Panics if no valid PDA exists for the given seeds.
    pub fn find_pda(
        user: &pina::Address,
        program_id: &pina::Address,
    ) -> (pina::Address, u8) {
        Self::try_find_pda(user, program_id)
            .unwrap_or_else(|| {
                ::core::panicking::panic_fmt(
                    format_args!("could not find program address from seeds"),
                );
            })
    }
}
impl<'a> InterleavedSeedStateSeeds<'a> {
    /// The seeds as byte slices, without the bump seed.
    pub fn as_slices(&self) -> [&[u8]; 3usize] {
        [b"prefix", self.user.as_ref(), b"suffix"]
    }
    /// Append the bump seed to the seeds.
    pub fn with_bump(&self, bump: u8) -> InterleavedSeedStateSeedsWithBump<'a> {
        InterleavedSeedStateSeedsWithBump {
            inner: *self,
            _bump: [bump],
        }
    }
}
impl<'a> InterleavedSeedStateSeedsWithBump<'a> {
    /// The seeds as byte slices, including the bump seed.
    pub fn as_slices(&self) -> [&[u8]; 4usize] {
        [b"prefix", self.inner.user.as_ref(), b"suffix", &self._bump]
    }
    /// The seeds as Pinocchio CPI seed values, including the bump seed.
    pub fn as_seed_array(&self) -> [pina::Seed<'_>; 4usize] {
        self.as_slices().map(pina::Seed::from)
    }
    /// The seeds as an owned PDA signer helper.
    pub fn to_signer(&self) -> pina::PdaSigner<'_, 4usize> {
        pina::PdaSigner::from_seed_array(self.as_seed_array())
    }
}
#[pinapod(crate = pina::pinapod, no_inherent)]
pub struct TodoState {
    #[pinapod(skip_accessor, skip_patch)]
    discriminator: [u8; PdaDisc::BYTES],
    pub owner: Address,
    pub bump: u8,
}
#[repr(C)]
pub struct TodoStateZc
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    discriminator: <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod,
    pub owner: <Address as pina::pinapod::ZcField>::Pod,
    pub bump: <u8 as pina::pinapod::ZcField>::Pod,
}
impl ::core::marker::Copy for TodoStateZc
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{}
#[allow(clippy::large_stack_frames)]
impl ::core::clone::Clone for TodoStateZc
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    fn clone(&self) -> Self {
        *self
    }
}
#[allow(clippy::large_stack_frames)]
impl ::core::cmp::PartialEq for TodoStateZc
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
    <Address as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
{
    fn eq(&self, other: &Self) -> ::core::primitive::bool {
        true && self.discriminator == other.discriminator && self.owner == other.owner
            && self.bump == other.bump
    }
}
impl ::core::cmp::Eq for TodoStateZc
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
    <Address as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
{}
#[allow(clippy::large_stack_frames)]
impl ::core::hash::Hash for TodoStateZc
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
    <Address as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
{
    fn hash<__State: ::core::hash::Hasher>(&self, state: &mut __State) {
        self.discriminator.hash(state);
        self.owner.hash(state);
        self.bump.hash(state);
    }
}
#[allow(clippy::large_stack_frames)]
impl ::core::fmt::Debug for TodoStateZc
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
    <Address as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
{
    fn fmt(&self, formatter: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
        formatter
            .debug_struct("TodoState")
            .field("discriminator", &self.discriminator)
            .field("owner", &self.owner)
            .field("bump", &self.bump)
            .finish()
    }
}
#[allow(clippy::large_stack_frames)]
impl TodoStateZc
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; PdaDisc::BYTES]: pina::pinapod::FromZc,
    Address: pina::pinapod::FromZc,
    u8: pina::pinapod::FromZc,
{
    /// Materialize the declared schema type from this stored representation.
    ///
    /// The result is a fully owned, self-contained value: snapshots,
    /// logging, tests, and off-chain decoding all want a shape a
    /// borrowed view cannot serve. For a value that reached the caller
    /// through a validating reader this always succeeds; a stored enum
    /// discriminant naming no variant is the only failure.
    #[inline]
    pub fn to_native(
        &self,
    ) -> ::core::result::Result<TodoState, pina::pinapod::PinaPodError> {
        ::core::result::Result::Ok(TodoState {
            discriminator: <[u8; PdaDisc::BYTES] as pina::pinapod::FromZc>::from_zc(
                &self.discriminator,
            )?,
            owner: <Address as pina::pinapod::FromZc>::from_zc(&self.owner)?,
            bump: <u8 as pina::pinapod::FromZc>::from_zc(&self.bump)?,
        })
    }
}
#[allow(clippy::large_stack_frames)]
impl pina::pinapod::FromZc for TodoState
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; PdaDisc::BYTES]: pina::pinapod::FromZc,
    Address: pina::pinapod::FromZc,
    u8: pina::pinapod::FromZc,
{
    #[inline]
    fn from_zc(
        pod: &Self::Pod,
    ) -> ::core::result::Result<Self, pina::pinapod::PinaPodError> {
        pod.to_native()
    }
}
#[allow(clippy::large_stack_frames)]
impl TodoState
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    /// Validate and attribute: names the first field whose stored value
    /// a reader would reject.
    ///
    /// Accepts exactly what [`PinaPodFixed::validate_prefix`](pinapod::PinaPodFixed::validate_prefix)
    /// accepts, so a diagnostic run after a rejected read answers
    /// *which field*, never *whether*. A nested schema field is
    /// attributed at its own name; call the nested `diagnose` on the
    /// field's bytes for one level deeper.
    #[inline]
    pub fn diagnose(
        data: &[::core::primitive::u8],
    ) -> ::core::result::Result<(), pina::pinapod::Diagnostic> {
        let size = ::core::mem::size_of::<TodoStateZc>();
        if data.len() < size {
            return ::core::result::Result::Err(
                pina::pinapod::Diagnostic::new(
                    "TodoState",
                    pina::pinapod::PinaPodError::BufferTooSmall,
                ),
            );
        }
        let value: &TodoStateZc = unsafe { &*data.as_ptr().cast::<TodoStateZc>() };
        <<[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.discriminator,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("discriminator", error))?;
        <<Address as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.owner,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("owner", error))?;
        <<u8 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.bump,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("bump", error))?;
        ::core::result::Result::Ok(())
    }
}
const _: () = if !(::core::mem::align_of::<TodoStateZc>() == 1) {
    ::core::panicking::panic(
        "assertion failed: ::core::mem::align_of::<TodoStateZc>() == 1",
    )
};
impl TodoStateZc {
    #[inline(always)]
    pub fn owner(&self) -> &<Address as pina::pinapod::ZcField>::Pod {
        &self.owner
    }
    #[inline(always)]
    pub fn bump(&self) -> <u8 as pina::pinapod::ZcField>::Pod {
        self.bump
    }
}
#[allow(clippy::large_stack_frames)]
impl pina::pinapod::ZcValidate for TodoStateZc
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    const TRIVIALLY_VALID: ::core::primitive::bool = true
        && <<[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID
        && <<Address as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID
        && <<u8 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID;
    #[inline(always)]
    fn validate_ref(
        value: &Self,
    ) -> ::core::result::Result<(), pina::pinapod::PinaPodError> {
        if Self::TRIVIALLY_VALID {
            return ::core::result::Result::Ok(());
        }
        <<[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.discriminator,
        )?;
        <<Address as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.owner,
        )?;
        <<u8 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.bump,
        )?;
        ::core::result::Result::Ok(())
    }
}
impl pina::pinapod::PinaPod for TodoState
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{}
unsafe impl pina::pinapod::PinaPodFixed for TodoState
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    type Zc = TodoStateZc;
}
unsafe impl pina::pinapod::ZcField for TodoState
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    type Pod = TodoStateZc;
}
unsafe impl pina::pinapod::ZcElem for TodoStateZc
where
    [u8; PdaDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; PdaDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    Address: pina::pinapod::ZcField,
    <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{}
const _: fn(Address) -> ::pina::Address = |value| value;
///The PDA seeds for `TodoState`.
pub struct TodoStateSeeds<'a> {
    ///The `owner` seed.
    pub owner: &'a ::pina::Address,
}
#[automatically_derived]
#[doc(hidden)]
unsafe impl<'a> ::core::clone::TrivialClone for TodoStateSeeds<'a> {}
#[automatically_derived]
impl<'a> ::core::clone::Clone for TodoStateSeeds<'a> {
    #[inline]
    fn clone(&self) -> TodoStateSeeds<'a> {
        let _: ::core::clone::AssertParamIsClone<&'a ::pina::Address>;
        *self
    }
}
#[automatically_derived]
impl<'a> ::core::marker::Copy for TodoStateSeeds<'a> {}
///The PDA seeds for `TodoState`, including the bump seed.
pub struct TodoStateSeedsWithBump<'a> {
    inner: TodoStateSeeds<'a>,
    _bump: [u8; 1],
}
#[allow(clippy::large_stack_frames)]
impl TodoState {
    /// Build the PDA seeds for this account.
    pub fn seeds<'a>(owner: &'a ::pina::Address) -> TodoStateSeeds<'a> {
        TodoStateSeeds { owner }
    }
    /// Find the canonical PDA for this account and its bump seed.
    pub fn try_find_pda(
        owner: &::pina::Address,
        program_id: &::pina::Address,
    ) -> ::core::option::Option<(::pina::Address, u8)> {
        let seeds = Self::seeds(owner);
        ::pina::try_find_program_address(&seeds.as_slices(), program_id)
    }
    /// Find the canonical PDA for this account and its bump seed.
    ///
    /// # Panics
    ///
    /// Panics if no valid PDA exists for the given seeds.
    pub fn find_pda(
        owner: &::pina::Address,
        program_id: &::pina::Address,
    ) -> (::pina::Address, u8) {
        Self::try_find_pda(owner, program_id)
            .unwrap_or_else(|| {
                ::core::panicking::panic_fmt(
                    format_args!("could not find program address from seeds"),
                );
            })
    }
    ///Assert that `account` is the PDA for the given seeds, using the stored `bump` field.
    pub fn assert_seeds(
        account: &::pina::AccountView,
        owner: &::pina::Address,
        program_id: &::pina::Address,
    ) -> ::core::result::Result<(), ::pina::ProgramError> {
        let bump = ::pina::AsAccount::as_account::<Self>(account, program_id)?.bump;
        let seeds = Self::seeds(owner);
        if !::pina::is_derived_address(
            account.address(),
            &seeds.as_slices(),
            bump,
            program_id,
        ) {
            return Err(::pina::ProgramError::InvalidSeeds);
        }
        Ok(())
    }
    /**Assert that `account` is the PDA for the given seeds and that `stored_bump` equals its declared `bump` field.

Parses the account to validate its owner, type, and stored bump before checking the address. A mismatch returns `ProgramError::InvalidSeeds`, even if the supplied bump derives the account's address. Release any mutable account-data borrow before calling this method. Use [`Self::assert_seeds`] when no supplied bump needs comparison. This checks the stored bump, not its canonicality; canonical creation or a checked PDA loader must establish namespace uniqueness.*/
    pub fn assert_stored_bump(
        account: &::pina::AccountView,
        stored_bump: u8,
        owner: &::pina::Address,
        program_id: &::pina::Address,
    ) -> ::core::result::Result<(), ::pina::ProgramError> {
        if stored_bump
            != ::pina::AsAccount::as_account::<Self>(account, program_id)?.bump
        {
            return Err(::pina::ProgramError::InvalidSeeds);
        }
        let seeds = Self::seeds(owner);
        if !::pina::is_derived_address(
            account.address(),
            &seeds.as_slices(),
            stored_bump,
            program_id,
        ) {
            return Err(::pina::ProgramError::InvalidSeeds);
        }
        Ok(())
    }
    /**Load and validate `TodoState` and its stored-bump PDA address in one pass.

Re-derives the address from the stored `bump` with `sha256` and compares it, without the ed25519 curve check `create_program_address` adds: the program created the account through `invoke_signed`, which only signs for an off-curve address. See `pina::is_derived_address`.*/
    #[inline(always)]
    pub fn load_pda<'account>(
        account: &'account ::pina::AccountView,
        owner: &::pina::Address,
        program_id: &::pina::Address,
    ) -> ::core::result::Result<
        ::pina::Ref<'account, <Self as ::pina::PinaPodFixed>::Zc>,
        ::pina::ProgramError,
    > {
        ::pina::__load_pda_inlined::<
            Self,
            _,
        >(account, &Self::seeds(owner).as_slices(), program_id, |state| state.bump)
    }
    /**Mutably load and validate `TodoState` and its stored-bump PDA address in one pass.

Re-derives the address from the stored `bump` with `sha256` and compares it, without the ed25519 curve check `create_program_address` adds: the program created the account through `invoke_signed`, which only signs for an off-curve address. See `pina::is_derived_address`.*/
    #[inline(always)]
    pub fn load_pda_mut<'account>(
        account: &'account mut ::pina::AccountView,
        owner: &::pina::Address,
        program_id: &::pina::Address,
    ) -> ::core::result::Result<
        ::pina::RefMut<'account, <Self as ::pina::PinaPodFixed>::Zc>,
        ::pina::ProgramError,
    > {
        ::pina::__load_pda_mut_inlined::<
            Self,
            _,
        >(account, &Self::seeds(owner).as_slices(), program_id, |state| state.bump)
    }
    /**Load and validate `TodoState`, its canonical PDA address, and its stored `bump` in one pass.

Searches the seeds for the canonical bump and rejects both an account at any other address and a stored `bump` that is not that canonical bump. This is the fixed-account counterpart of `with_checked_pda`, and the only fixed-account loader that rejects a shadow account created at a noncanonical bump. The search costs more compute than the single derivation `load_pda` performs.

Use this method when an untrusted caller chooses which account the handler loads, or when the program must be certain that exactly one address exists for the seeds.*/
    #[inline(always)]
    pub fn load_checked_pda<'account>(
        account: &'account ::pina::AccountView,
        owner: &::pina::Address,
        program_id: &::pina::Address,
    ) -> ::core::result::Result<
        ::pina::Ref<'account, <Self as ::pina::PinaPodFixed>::Zc>,
        ::pina::ProgramError,
    > {
        ::pina::__load_checked_pda::<
            Self,
            _,
        >(account, &Self::seeds(owner).as_slices(), program_id, |state| state.bump)
    }
    /**Mutably load and validate `TodoState`, its canonical PDA address, and its stored `bump` in one pass.

Searches the seeds for the canonical bump and rejects both an account at any other address and a stored `bump` that is not that canonical bump. This is the fixed-account counterpart of `with_checked_pda`, and the only fixed-account loader that rejects a shadow account created at a noncanonical bump. The search costs more compute than the single derivation `load_pda_mut` performs.

Use this method when an untrusted caller chooses which account the handler loads, or when the program must be certain that exactly one address exists for the seeds.*/
    #[inline(always)]
    pub fn load_checked_pda_mut<'account>(
        account: &'account mut ::pina::AccountView,
        owner: &::pina::Address,
        program_id: &::pina::Address,
    ) -> ::core::result::Result<
        ::pina::RefMut<'account, <Self as ::pina::PinaPodFixed>::Zc>,
        ::pina::ProgramError,
    > {
        ::pina::__load_checked_pda_mut::<
            Self,
            _,
        >(account, &Self::seeds(owner).as_slices(), program_id, |state| state.bump)
    }
}
impl<'a> TodoStateSeeds<'a> {
    /// The seeds as byte slices, without the bump seed.
    pub fn as_slices(&self) -> [&[u8]; 2usize] {
        [b"todo", self.owner.as_ref()]
    }
    /// Append the bump seed to the seeds.
    pub fn with_bump(&self, bump: u8) -> TodoStateSeedsWithBump<'a> {
        TodoStateSeedsWithBump {
            inner: *self,
            _bump: [bump],
        }
    }
}
impl<'a> TodoStateSeedsWithBump<'a> {
    /// The seeds as byte slices, including the bump seed.
    pub fn as_slices(&self) -> [&[u8]; 3usize] {
        [b"todo", self.inner.owner.as_ref(), &self._bump]
    }
    /// The seeds as Pinocchio CPI seed values, including the bump seed.
    pub fn as_seed_array(&self) -> [::pina::Seed<'_>; 3usize] {
        self.as_slices().map(::pina::Seed::from)
    }
    /// The seeds as an owned PDA signer helper.
    pub fn to_signer(&self) -> ::pina::PdaSigner<'_, 3usize> {
        ::pina::PdaSigner::from_seed_array(self.as_seed_array())
    }
}
const _: fn(Address) -> pina::Address = |value| value;
const _: fn() = || {
    fn assert_mapping<T: pina::ZcField<Pod = pina::Address>>() {}
    fn assert_storage<T: pina::ZcElem>() {}
    assert_mapping::<Address>();
    assert_storage::<pina::Address>();
};
const _: () = {
    if !(::core::mem::align_of::<pina::Address>() == 1) {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::align_of::<pina::Address>() == 1",
        )
    }
};
const _: fn(u8) -> ::core::primitive::u8 = |value| value;
const _: fn() = || {
    fn assert_mapping<T: pina::ZcField<Pod = ::core::primitive::u8>>() {}
    fn assert_storage<T: pina::ZcElem>() {}
    assert_mapping::<u8>();
    assert_storage::<::core::primitive::u8>();
};
const _: () = {
    if !(::core::mem::align_of::<::core::primitive::u8>() == 1) {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::align_of::<::core::primitive::u8>() == 1",
        )
    }
};
const _: fn() = || {
    fn assert_storage<T: pina::ZcElem>() {}
    assert_storage::<TodoStateZc>();
};
const _: () = {
    if !(::core::mem::align_of::<TodoStateZc>() == 1) {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::align_of::<TodoStateZc>() == 1",
        )
    }
    if !(::core::mem::size_of::<TodoStateZc>()
        == PdaDisc::BYTES + 0usize + ::core::mem::size_of::<pina::Address>()
            + ::core::mem::size_of::<::core::primitive::u8>())
    {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::size_of::<TodoStateZc>() ==\n    PdaDisc::BYTES + 0usize + ::core::mem::size_of::<pina::Address>() +\n        ::core::mem::size_of::<::core::primitive::u8>()",
        )
    }
};
#[allow(clippy::large_stack_frames)]
impl TodoState {
    /// The exact number of bytes required by the `PinaPod` representation.
    pub const SIZE: usize = ::core::mem::size_of::<<Self as pina::PinaPodFixed>::Zc>();
    /// Validate `data` and return `PinaPod`'s immutable zero-copy companion.
    pub fn try_from_bytes(
        data: &[u8],
    ) -> Result<&<Self as pina::PinaPodFixed>::Zc, pina::ProgramError> {
        if data.len() != Self::SIZE
            || !<Self as pina::HasDiscriminator>::matches_discriminator(data)
        {
            return Err(pina::__account_header_error(data.len() != Self::SIZE));
        }
        <Self as pina::PinaPodFixed>::read_exact(data)
            .map_err(|_| pina::ProgramError::InvalidAccountData)
    }
    /// Initialize caller-owned storage with a complete typed configuration.
    ///
    /// `PinaPod` zeros the complete slice before calling `initialize`, then
    /// validates the finished representation once. The discriminator is written
    /// before the caller configures the remaining fields. If the closure or final
    /// structural or application validation fails, the complete slice is
    /// zeroed again. Application validation returns its declared `ProgramError`.
    ///
    /// # Errors
    ///
    /// Returns the generated invalid-data error when `data` has the wrong length,
    /// the closure fails, or structural validation rejects the representation.
    /// Application validation returns its declared `ProgramError`.
    pub fn initialize<'data>(
        data: &'data mut [u8],
        initialize: impl FnOnce(
            &mut <Self as pina::PinaPodFixed>::Zc,
        ) -> Result<(), pina::PinaPodError>,
    ) -> Result<&'data mut <Self as pina::PinaPodFixed>::Zc, pina::ProgramError> {
        <Self as pina::PinaAccount>::initialize(data, initialize)
    }
}
impl pina::HasDiscriminator for TodoState {
    type Type = PdaDisc;
    const VALUE: Self::Type = PdaDisc::TodoState;
}
impl pina::__AccountDiscriminatorKey for TodoState {
    const DISCRIMINATOR_WIDTH: usize = <PdaDisc as pina::IntoDiscriminator>::BYTES;
    const DISCRIMINATOR_LE: [u8; 8] = ((PdaDisc::TodoState) as u64).to_le_bytes();
}
impl pina::ClosableAccount for TodoState {
    #[inline(always)]
    fn matches_closable_data(data: &[u8]) -> bool {
        <Self as pina::PinaAccount>::validate_account_data(data).is_ok()
    }
}
#[doc(hidden)]
#[allow(dead_code, non_upper_case_globals)]
const __PINA_ACCOUNT_DISCRIMINATOR_SLOT_PdaDisc_TodoState: () = ();
#[allow(clippy::large_stack_frames)]
impl pina::AccountValidation for TodoStateZc {
    fn assert<F>(&self, condition: F) -> Result<&Self, pina::ProgramError>
    where
        F: Fn(&Self) -> bool,
    {
        if condition(self) {
            return Ok(self);
        }
        ::pina::solana_program_log::logger::log_message("Account is invalid".as_bytes());
        pina::log_caller();
        Err(pina::ProgramError::InvalidAccountData)
    }
    fn assert_msg<F>(&self, condition: F, msg: &str) -> Result<&Self, pina::ProgramError>
    where
        F: Fn(&Self) -> bool,
    {
        match pina::assert(
            condition(self),
            pina::ProgramError::InvalidAccountData,
            msg,
        ) {
            Err(err) => Err(err),
            Ok(()) => Ok(self),
        }
    }
    fn assert_mut<F>(&mut self, condition: F) -> Result<&mut Self, pina::ProgramError>
    where
        F: Fn(&Self) -> bool,
    {
        if condition(self) {
            return Ok(self);
        }
        ::pina::solana_program_log::logger::log_message("Account is invalid".as_bytes());
        pina::log_caller();
        Err(pina::ProgramError::InvalidAccountData)
    }
    fn assert_mut_msg<F>(
        &mut self,
        condition: F,
        msg: &str,
    ) -> Result<&mut Self, pina::ProgramError>
    where
        F: Fn(&Self) -> bool,
    {
        match pina::assert(
            condition(self),
            pina::ProgramError::InvalidAccountData,
            msg,
        ) {
            Err(err) => Err(err),
            Ok(()) => Ok(self),
        }
    }
}
#[allow(clippy::large_stack_frames)]
impl pina::PinaValidate for TodoStateZc {
    #[inline]
    fn validate(&self) -> pina::ProgramResult {
        Ok(())
    }
}
#[allow(clippy::large_stack_frames)]
impl pina::PinaAccount for TodoState {
    fn write_zc_discriminator(value: &mut <Self as pina::PinaPodFixed>::Zc) {
        <Self as pina::HasDiscriminator>::write_discriminator(&mut value.discriminator);
    }
    fn __initialize_zeroed<F>(
        data: &mut [u8],
        initialize: F,
    ) -> Result<&mut <Self as pina::PinaPodFixed>::Zc, pina::ProgramError>
    where
        F: FnOnce(
            &mut <Self as pina::PinaPodFixed>::Zc,
        ) -> Result<(), pina::PinaPodError>,
    {
        pina::__initialize_derived_zeroed::<Self, F>(data, initialize)
    }
}
#[pinapod(crate = pina::pinapod, no_inherent)]
#[pinapod(compact)]
pub struct CompactState {
    #[pinapod(skip_accessor, skip_patch)]
    discriminator: [u8; PdaDisc::BYTES],
    pub authority: Address,
    pub bump: u8,
    pub values: Vec<u64, 4>,
}
#[doc(hidden)]
#[allow(dead_code, non_snake_case, unused_imports)]
#[allow(clippy::large_stack_frames)]
mod __pinapod_compact_CompactState {
    use super::*;
    use ::core::option::Option::{self, None, Some};
    use ::core::result::Result::{self, Err, Ok};
    use ::core::primitive::{bool, isize, str, u8, u16, u32, u64, usize};
    #[inline(always)]
    fn __pinapod_checked_add(
        left: usize,
        right: usize,
    ) -> Result<usize, pina::pinapod::PinaPodError> {
        left.checked_add(right).ok_or(pina::pinapod::PinaPodError::Overflow)
    }
    #[inline(always)]
    fn __pinapod_checked_mul(
        left: usize,
        right: usize,
    ) -> Result<usize, pina::pinapod::PinaPodError> {
        left.checked_mul(right).ok_or(pina::pinapod::PinaPodError::Overflow)
    }
    const fn __pinapod_gcd(mut left: usize, mut right: usize) -> usize {
        while right != 0 {
            let remainder = left % right;
            left = right;
            right = remainder;
        }
        left
    }
    #[inline(always)]
    fn __pinapod_prefix_max(width: usize) -> Option<usize> {
        match width {
            1 => Some(u8::MAX as usize),
            2 => Some(u16::MAX as usize),
            4 => usize::try_from(u32::MAX).ok(),
            8 => Some(usize::MAX),
            _ => None,
        }
    }
    #[inline(always)]
    fn __pinapod_check_prefix(
        value: usize,
        width: usize,
    ) -> Result<(), pina::pinapod::PinaPodError> {
        match __pinapod_prefix_max(width) {
            Some(max) if value <= max => Ok(()),
            _ => Err(pina::pinapod::PinaPodError::Overflow),
        }
    }
    #[inline(always)]
    fn __pinapod_decode_prefix(
        bytes: &[u8],
    ) -> Result<usize, pina::pinapod::PinaPodError> {
        let value = match bytes {
            [a] => u64::from(*a),
            [a, b] => u64::from(u16::from_le_bytes([*a, *b])),
            [a, b, c, d] => u64::from(u32::from_le_bytes([*a, *b, *c, *d])),
            [a, b, c, d, e, f, g, h] => {
                u64::from_le_bytes([*a, *b, *c, *d, *e, *f, *g, *h])
            }
            _ => return Err(pina::pinapod::PinaPodError::InvalidLength),
        };
        usize::try_from(value).map_err(|_| pina::pinapod::PinaPodError::InvalidLength)
    }
    #[inline(always)]
    fn __pinapod_read_prefix(
        data: &[u8],
        offset: usize,
        width: usize,
    ) -> Result<usize, pina::pinapod::PinaPodError> {
        let end = __pinapod_checked_add(offset, width)?;
        let bytes = data
            .get(offset..end)
            .ok_or(pina::pinapod::PinaPodError::BufferTooSmall)?;
        __pinapod_decode_prefix(bytes)
    }
    #[inline(always)]
    fn __pinapod_write_prefix(
        data: &mut [u8],
        offset: usize,
        width: usize,
        value: usize,
    ) -> Result<(), pina::pinapod::PinaPodError> {
        __pinapod_check_prefix(value, width)?;
        let end = __pinapod_checked_add(offset, width)?;
        let destination = data
            .get_mut(offset..end)
            .ok_or(pina::pinapod::PinaPodError::BufferTooSmall)?;
        let bytes = (value as u64).to_le_bytes();
        destination.copy_from_slice(&bytes[..width]);
        Ok(())
    }
    #[repr(C)]
    pub struct CompactStateHeader
    where
        [<u8 as pina::pinapod::ZcField>::Pod; PdaDisc::BYTES]: pina::pinapod::ZcElem,
        <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    {
        discriminator: [<u8 as pina::pinapod::ZcField>::Pod; PdaDisc::BYTES],
        pub authority: <Address as pina::pinapod::ZcField>::Pod,
        pub bump: <u8 as pina::pinapod::ZcField>::Pod,
        __values_len: [u8; 2usize],
    }
    const _: () = if !(core::mem::align_of::<CompactStateHeader>() == 1) {
        ::core::panicking::panic(
            "assertion failed: core::mem::align_of::<CompactStateHeader>() == 1",
        )
    };
    impl Copy for CompactStateHeader
    where
        [<u8 as pina::pinapod::ZcField>::Pod; PdaDisc::BYTES]: pina::pinapod::ZcElem,
        <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    {}
    impl Clone for CompactStateHeader
    where
        [<u8 as pina::pinapod::ZcField>::Pod; PdaDisc::BYTES]: pina::pinapod::ZcElem,
        <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    {
        fn clone(&self) -> Self {
            *self
        }
    }
    impl pina::pinapod::ZcValidate for CompactStateHeader
    where
        [<u8 as pina::pinapod::ZcField>::Pod; PdaDisc::BYTES]: pina::pinapod::ZcElem,
        <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    {
        const TRIVIALLY_VALID: ::core::primitive::bool = true
            && <[<u8 as pina::pinapod::ZcField>::Pod; PdaDisc::BYTES] as pina::pinapod::ZcValidate>::TRIVIALLY_VALID
            && <<Address as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID
            && <<u8 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID;
        #[inline(always)]
        fn validate_ref(value: &Self) -> Result<(), pina::pinapod::PinaPodError> {
            if Self::TRIVIALLY_VALID {
                return Ok(());
            }
            <[<u8 as pina::pinapod::ZcField>::Pod; PdaDisc::BYTES] as pina::pinapod::ZcValidate>::validate_ref(
                &value.discriminator,
            )?;
            <<Address as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.authority,
            )?;
            <<u8 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.bump,
            )?;
            Ok(())
        }
    }
    unsafe impl pina::pinapod::ZcElem for CompactStateHeader
    where
        [<u8 as pina::pinapod::ZcField>::Pod; PdaDisc::BYTES]: pina::pinapod::ZcElem,
        <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    {}
    impl pina::pinapod::PinaPod for CompactState
    where
        [<u8 as pina::pinapod::ZcField>::Pod; PdaDisc::BYTES]: pina::pinapod::ZcElem,
        <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    {}
    unsafe impl pina::pinapod::PinaPodCompact for CompactState
    where
        [<u8 as pina::pinapod::ZcField>::Pod; PdaDisc::BYTES]: pina::pinapod::ZcElem,
        <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    {
        type Header = CompactStateHeader;
        const MIN_SIZE: usize = core::mem::size_of::<CompactStateHeader>();
        const MAX_SIZE: usize = {
            let mut __size = core::mem::size_of::<CompactStateHeader>();
            __size = match __size
                .checked_add(
                    match (4 as usize)
                        .checked_mul(
                            core::mem::size_of::<<u64 as pina::pinapod::ZcField>::Pod>(),
                        )
                    {
                        Some(value) => value,
                        None => {
                            ::core::panicking::panic_fmt(
                                format_args!("compact schema maximum size overflows usize"),
                            );
                        }
                    },
                )
            {
                Some(value) => value,
                None => {
                    ::core::panicking::panic_fmt(
                        format_args!("compact schema maximum size overflows usize"),
                    );
                }
            };
            __size
        };
        const TAIL_ALIGNMENT: usize = {
            let mut __alignment = 0usize;
            __alignment = __pinapod_gcd(
                __alignment,
                core::mem::size_of::<<u64 as pina::pinapod::ZcField>::Pod>(),
            );
            if __alignment == 0 { 1 } else { __alignment }
        };
        const HEADER_SIZE: usize = core::mem::size_of::<CompactStateHeader>();
        #[inline]
        fn validate(data: &[u8]) -> Result<(), pina::pinapod::PinaPodError> {
            let __pinapod_type_check: fn(
                Vec<u64, 4>,
            ) -> pina::pinapod::pod::PodVecRepr<
                <u64 as pina::pinapod::ZcField>::Pod,
                4,
                2usize,
            > = |value| value;
            let _ = __pinapod_type_check;
            let _ = pina::pinapod::pod::PodVec::<u8, 4, 2usize>::VALID;
            let _ = const {
                if !(core::mem::size_of::<<u64 as pina::pinapod::ZcField>::Pod>() != 0) {
                    {
                        ::core::panicking::panic_fmt(
                            format_args!(
                                "compact vector elements must not be zero-sized",
                            ),
                        );
                    }
                }
            };
            let _ = const {
                if !(core::mem::size_of::<<u64 as pina::pinapod::ZcField>::Pod>() == 0
                    || 4 as usize
                        <= isize::MAX as usize
                            / core::mem::size_of::<
                                <u64 as pina::pinapod::ZcField>::Pod,
                            >())
                {
                    {
                        ::core::panicking::panic_fmt(
                            format_args!(
                                "compact vector maximum byte size must fit isize",
                            ),
                        );
                    }
                }
            };
            <CompactStateRef<'_> as __PinaPodRefInternal>::validate_with_len(data)
                .map(|_| ())
        }
        #[inline]
        fn validate_layout(data: &[u8]) -> Result<(), pina::pinapod::PinaPodError> {
            Self::validate_storage_len(data.len())?;
            let __hdr = unsafe { &*(data.as_ptr() as *const CompactStateHeader) };
            let mut __tail_offset = core::mem::size_of::<CompactStateHeader>();
            let __values_len = u16::from_le_bytes(__hdr.__values_len) as usize;
            if __values_len > 4 {
                return Err(pina::pinapod::PinaPodError::InvalidLength);
            }
            let __elem_size = core::mem::size_of::<
                <u64 as pina::pinapod::ZcField>::Pod,
            >();
            let __byte_len = __values_len
                * core::mem::size_of::<<u64 as pina::pinapod::ZcField>::Pod>();
            let __tail_end = __tail_offset + __byte_len;
            if __tail_end > data.len() {
                return Err(pina::pinapod::PinaPodError::BufferTooSmall);
            }
            __tail_offset = __tail_end;
            Ok(())
        }
    }
    pub struct CompactStateRef<'__pinapod_data>
    where
        [<u8 as pina::pinapod::ZcField>::Pod; PdaDisc::BYTES]: pina::pinapod::ZcElem,
        <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    {
        data: &'__pinapod_data [u8],
        encoded_len: usize,
        __pinapod_borrow_marker: core::marker::PhantomData<
            &'__pinapod_data (CompactStateHeader, <u64 as pina::pinapod::ZcField>::Pod),
        >,
    }
    impl<'__pinapod_data> core::ops::Deref for CompactStateRef<'__pinapod_data>
    where
        [<u8 as pina::pinapod::ZcField>::Pod; PdaDisc::BYTES]: pina::pinapod::ZcElem,
        <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    {
        type Target = CompactStateHeader;
        #[inline(always)]
        fn deref(&self) -> &CompactStateHeader {
            self.header()
        }
    }
    trait __PinaPodRefInternal {
        fn validate_with_len(data: &[u8]) -> Result<usize, pina::pinapod::PinaPodError>;
    }
    impl<'__pinapod_data> __PinaPodRefInternal for CompactStateRef<'__pinapod_data>
    where
        [<u8 as pina::pinapod::ZcField>::Pod; PdaDisc::BYTES]: pina::pinapod::ZcElem,
        <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    {
        #[inline]
        fn validate_with_len(data: &[u8]) -> Result<usize, pina::pinapod::PinaPodError> {
            <CompactState as pina::pinapod::PinaPodCompact>::validate_storage_len(
                data.len(),
            )?;
            let __hdr = unsafe { &*(data.as_ptr() as *const CompactStateHeader) };
            <CompactStateHeader as pina::pinapod::ZcValidate>::validate_ref(__hdr)?;
            let mut __tail_offset = core::mem::size_of::<CompactStateHeader>();
            let __tail_start = __tail_offset;
            let __values_len = u16::from_le_bytes(__hdr.__values_len) as usize;
            if __values_len > 4 {
                return Err(pina::pinapod::PinaPodError::InvalidLength);
            }
            let __elem_size = core::mem::size_of::<
                <u64 as pina::pinapod::ZcField>::Pod,
            >();
            let __byte_len = __values_len
                * core::mem::size_of::<<u64 as pina::pinapod::ZcField>::Pod>();
            let __tail_end = __tail_offset + __byte_len;
            if __tail_end > data.len() {
                return Err(pina::pinapod::PinaPodError::BufferTooSmall);
            }
            __tail_offset = __tail_end;
            if !<<u64 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID {
                let __elems = unsafe {
                    core::slice::from_raw_parts(
                        data.as_ptr().add(__tail_start)
                            as *const <u64 as pina::pinapod::ZcField>::Pod,
                        __values_len,
                    )
                };
                <<u64 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_slice(
                    __elems,
                )?;
            }
            Ok(__tail_offset)
        }
    }
    impl<'__pinapod_data> CompactStateRef<'__pinapod_data>
    where
        [<u8 as pina::pinapod::ZcField>::Pod; PdaDisc::BYTES]: pina::pinapod::ZcElem,
        <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    {
        /// Validate `data` and return a read-only view over it.
        #[inline]
        pub fn new(
            data: &'__pinapod_data [u8],
        ) -> Result<Self, pina::pinapod::PinaPodError> {
            let encoded_len = <Self as __PinaPodRefInternal>::validate_with_len(data)?;
            Ok(Self {
                data,
                encoded_len,
                __pinapod_borrow_marker: core::marker::PhantomData,
            })
        }
        #[inline(always)]
        fn header(&self) -> &'__pinapod_data CompactStateHeader {
            unsafe { &*(self.data.as_ptr() as *const CompactStateHeader) }
        }
        /// The encoded length of the active value, excluding spare capacity.
        #[inline(always)]
        pub fn encoded_len(&self) -> usize {
            self.encoded_len
        }
        /// The physical allocation length the view was built from.
        #[inline(always)]
        pub fn storage_len(&self) -> usize {
            self.data.len()
        }
        /// The bytes a compact update may still claim without a resize.
        #[inline(always)]
        pub fn spare_capacity(&self) -> usize {
            self.data.len() - self.encoded_len
        }
        /// The active elements of this tail field.
        #[inline]
        pub fn values(&self) -> &'__pinapod_data [<u64 as pina::pinapod::ZcField>::Pod] {
            let __hdr = self.header();
            let __count = u16::from_le_bytes(__hdr.__values_len) as usize;
            let mut __offset = core::mem::size_of::<CompactStateHeader>();
            unsafe {
                let __ptr = self.data.as_ptr().add(__offset)
                    as *const <u64 as pina::pinapod::ZcField>::Pod;
                core::slice::from_raw_parts(__ptr, __count)
            }
        }
    }
    impl<'__pinapod_data> CompactStateRef<'__pinapod_data>
    where
        [<u8 as pina::pinapod::ZcField>::Pod; PdaDisc::BYTES]: pina::pinapod::ZcElem,
        <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        [u8; PdaDisc::BYTES]: pina::pinapod::FromZc,
        Address: pina::pinapod::FromZc,
        u8: pina::pinapod::FromZc,
    {
        /// Materialize the declared schema type from this view.
        ///
        /// The result is a fully owned, self-contained value: snapshots,
        /// logging, tests, and off-chain decoding all want a shape a
        /// borrowed view cannot serve. The value copies the active tail
        /// content into the declared containers, so it never borrows the
        /// account bytes.
        #[inline]
        pub fn to_native(&self) -> Result<CompactState, pina::pinapod::PinaPodError> {
            Ok(CompactState {
                discriminator: <[u8; PdaDisc::BYTES] as pina::pinapod::FromZc>::from_zc(
                    &self.header().discriminator,
                )?,
                authority: <Address as pina::pinapod::FromZc>::from_zc(
                    &self.header().authority,
                )?,
                bump: <u8 as pina::pinapod::FromZc>::from_zc(&self.header().bump)?,
                values: {
                    let mut value = <Vec<u64, 4> as ::core::default::Default>::default();
                    value.try_set_from_slice(self.values())?;
                    value
                },
            })
        }
    }
    impl<'__pinapod_data> ::core::cmp::PartialEq for CompactStateRef<'__pinapod_data>
    where
        [<u8 as pina::pinapod::ZcField>::Pod; PdaDisc::BYTES]: pina::pinapod::ZcElem,
        <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        [<u8 as pina::pinapod::ZcField>::Pod; PdaDisc::BYTES]: ::core::cmp::PartialEq,
        <Address as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
        <u8 as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
        <u64 as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
    {
        fn eq(&self, other: &Self) -> bool {
            true && self.header().discriminator == other.header().discriminator
                && self.header().authority == other.header().authority
                && self.header().bump == other.header().bump
                && self.values() == other.values()
        }
    }
    impl<'__pinapod_data> ::core::cmp::Eq for CompactStateRef<'__pinapod_data>
    where
        [<u8 as pina::pinapod::ZcField>::Pod; PdaDisc::BYTES]: pina::pinapod::ZcElem,
        <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        [<u8 as pina::pinapod::ZcField>::Pod; PdaDisc::BYTES]: ::core::cmp::Eq,
        <Address as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
        <u8 as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
        <u64 as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
    {}
    impl<'__pinapod_data> ::core::hash::Hash for CompactStateRef<'__pinapod_data>
    where
        [<u8 as pina::pinapod::ZcField>::Pod; PdaDisc::BYTES]: pina::pinapod::ZcElem,
        <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        [<u8 as pina::pinapod::ZcField>::Pod; PdaDisc::BYTES]: ::core::hash::Hash,
        <Address as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
        <u8 as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
        <u64 as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
    {
        fn hash<__State: ::core::hash::Hasher>(&self, state: &mut __State) {
            self.header().discriminator.hash(state);
            self.header().authority.hash(state);
            self.header().bump.hash(state);
            self.values().hash(state);
        }
    }
    impl<'__pinapod_data> ::core::fmt::Debug for CompactStateRef<'__pinapod_data>
    where
        [<u8 as pina::pinapod::ZcField>::Pod; PdaDisc::BYTES]: pina::pinapod::ZcElem,
        <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        [<u8 as pina::pinapod::ZcField>::Pod; PdaDisc::BYTES]: ::core::fmt::Debug,
        <Address as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
        <u8 as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
        <u64 as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
    {
        fn fmt(
            &self,
            formatter: &mut ::core::fmt::Formatter<'_>,
        ) -> ::core::fmt::Result {
            formatter
                .debug_struct("CompactState")
                .field("discriminator", &self.header().discriminator)
                .field("authority", &self.header().authority)
                .field("bump", &self.header().bump)
                .field("values", &self.values())
                .finish()
        }
    }
    struct CompactStateMut<'__pinapod_data>
    where
        [<u8 as pina::pinapod::ZcField>::Pod; PdaDisc::BYTES]: pina::pinapod::ZcElem,
        <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    {
        data: &'__pinapod_data mut [u8],
        total_len: usize,
        __values_edit: Option<(*const u8, usize)>,
    }
    impl<'__pinapod_data> core::ops::Deref for CompactStateMut<'__pinapod_data>
    where
        [<u8 as pina::pinapod::ZcField>::Pod; PdaDisc::BYTES]: pina::pinapod::ZcElem,
        <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    {
        type Target = CompactStateHeader;
        #[inline(always)]
        fn deref(&self) -> &CompactStateHeader {
            self.header()
        }
    }
    impl<'__pinapod_data> CompactStateMut<'__pinapod_data>
    where
        [<u8 as pina::pinapod::ZcField>::Pod; PdaDisc::BYTES]: pina::pinapod::ZcElem,
        <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    {
        /// Validate `data` and return a staged writer over it.
        #[inline]
        pub fn new(
            data: &'__pinapod_data mut [u8],
        ) -> Result<Self, pina::pinapod::PinaPodError> {
            let total_len = <CompactStateRef<
                '_,
            > as __PinaPodRefInternal>::validate_with_len(data)?;
            Ok(Self {
                data,
                total_len,
                __values_edit: None,
            })
        }
        /// # Safety
        /// Caller must ensure `data` is at least `HEADER_SIZE` bytes,
        /// contains a valid compact header, and `total_len` equals the
        /// validated encoded length of `data` (`<= data.len()`).
        #[inline(always)]
        unsafe fn new_unchecked_with_len(
            data: &'__pinapod_data mut [u8],
            total_len: usize,
        ) -> Self {
            Self {
                data,
                total_len,
                __values_edit: None,
            }
        }
        #[inline(always)]
        fn header(&self) -> &CompactStateHeader {
            unsafe { &*(self.data.as_ptr() as *const CompactStateHeader) }
        }
        #[inline(always)]
        fn header_mut(&mut self) -> &mut CompactStateHeader {
            unsafe { &mut *(self.data.as_mut_ptr() as *mut CompactStateHeader) }
        }
        /// Mutably borrow this inline field's stored value.
        #[inline]
        pub fn discriminator_mut(
            &mut self,
        ) -> &mut [<u8 as pina::pinapod::ZcField>::Pod; PdaDisc::BYTES] {
            &mut self.header_mut().discriminator
        }
        /// Mutably borrow this inline field's stored value.
        #[inline]
        pub fn authority_mut(
            &mut self,
        ) -> &mut <Address as pina::pinapod::ZcField>::Pod {
            &mut self.header_mut().authority
        }
        /// Mutably borrow this inline field's stored value.
        #[inline]
        pub fn bump_mut(&mut self) -> &mut <u8 as pina::pinapod::ZcField>::Pod {
            &mut self.header_mut().bump
        }
        #[inline]
        pub fn set_values(
            &mut self,
            value: &'__pinapod_data [<u64 as pina::pinapod::ZcField>::Pod],
        ) -> Result<(), pina::pinapod::PinaPodError> {
            if value.len() > 4 || __pinapod_check_prefix(value.len(), 2usize).is_err() {
                return Err(pina::pinapod::PinaPodError::Overflow);
            }
            <<u64 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_slice(
                value,
            )?;
            self.__values_edit = Some((value.as_ptr() as *const u8, value.len()));
            Ok(())
        }
        #[inline]
        fn try_projected_size(&self) -> Result<usize, pina::pinapod::PinaPodError> {
            let mut __total = self.total_len;
            if let Some((_, __new_count)) = self.__values_edit {
                let __hdr = self.header();
                let __old_count = u16::from_le_bytes(__hdr.__values_len) as usize;
                let __old_len = __pinapod_checked_mul(
                    __old_count,
                    core::mem::size_of::<<u64 as pina::pinapod::ZcField>::Pod>(),
                )?;
                let __new_len = __pinapod_checked_mul(
                    __new_count,
                    core::mem::size_of::<<u64 as pina::pinapod::ZcField>::Pod>(),
                )?;
                __total = __total
                    .checked_sub(__old_len)
                    .ok_or(pina::pinapod::PinaPodError::Overflow)?;
                __total = __pinapod_checked_add(__total, __new_len)?;
            }
            Ok(__total)
        }
        /// The allocation size the staged edits need, saturating instead of
        /// reporting an error.
        #[inline]
        pub fn projected_size(&self) -> usize {
            self.try_projected_size().unwrap_or(usize::MAX)
        }
        #[inline]
        pub fn commit(&mut self) -> Result<usize, pina::pinapod::PinaPodError> {
            pina::pinapod::traits::commit_entry_validate::<CompactState>(self.data)?;
            let __old_off_values: usize = core::mem::size_of::<CompactStateHeader>();
            let __new_off_values: usize = core::mem::size_of::<CompactStateHeader>();
            let __old_len_values: usize = {
                let __hdr = self.header();
                let __count = u16::from_le_bytes(__hdr.__values_len) as usize;
                __count * core::mem::size_of::<<u64 as pina::pinapod::ZcField>::Pod>()
            };
            let __new_len_values: usize = match self.__values_edit {
                Some((_, __count)) => {
                    __count
                        * core::mem::size_of::<<u64 as pina::pinapod::ZcField>::Pod>()
                }
                None => __old_len_values,
            };
            let __old_final: usize = __pinapod_checked_add(
                __old_off_values,
                __old_len_values,
            )?;
            let __old_total = self.total_len;
            if __old_final > __old_total || __old_total > self.data.len() {
                return Err(pina::pinapod::PinaPodError::BufferTooSmall);
            }
            let __final_total: usize = __pinapod_checked_add(
                __new_off_values,
                __new_len_values,
            )?;
            if __final_total > self.data.len() {
                return Err(pina::pinapod::PinaPodError::BufferTooSmall);
            }
            let __buf_ptr = self.data.as_mut_ptr();
            if let Some((__src_ptr, _)) = self.__values_edit {
                if __new_len_values > 0 {
                    unsafe {
                        core::ptr::copy_nonoverlapping(
                            __src_ptr,
                            __buf_ptr.add(__new_off_values),
                            __new_len_values,
                        );
                    }
                }
            }
            if __final_total < __old_total {
                unsafe {
                    core::ptr::write_bytes(
                        __buf_ptr.add(__final_total),
                        0,
                        __old_total - __final_total,
                    );
                }
            }
            if let Some((_, __count)) = self.__values_edit {
                __pinapod_check_prefix(__count, 2usize)?;
                self.header_mut().__values_len = (__count as u16).to_le_bytes();
            }
            self.total_len = __final_total;
            self.__values_edit = None;
            Ok(__final_total)
        }
    }
    pub struct CompactStatePatch<'__pinapod_patch>
    where
        [<u8 as pina::pinapod::ZcField>::Pod; PdaDisc::BYTES]: pina::pinapod::ZcElem,
        <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    {
        authority: Option<<Address as pina::pinapod::ZcField>::Pod>,
        bump: Option<<u8 as pina::pinapod::ZcField>::Pod>,
        values: Option<&'__pinapod_patch [<u64 as pina::pinapod::ZcField>::Pod]>,
        __pinapod_lifetime: core::marker::PhantomData<&'__pinapod_patch ()>,
    }
    trait __PinaPodPatchInternal {
        fn preflight_lens(
            &self,
            data: &[u8],
        ) -> Result<(usize, usize), pina::pinapod::PinaPodError>;
    }
    impl<'__pinapod_patch> __PinaPodPatchInternal for CompactStatePatch<'__pinapod_patch>
    where
        [<u8 as pina::pinapod::ZcField>::Pod; PdaDisc::BYTES]: pina::pinapod::ZcElem,
        <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    {
        /// Single-pass validation and preflight returning `(old_encoded_len, updated_len)`.
        #[inline]
        fn preflight_lens(
            &self,
            data: &[u8],
        ) -> Result<(usize, usize), pina::pinapod::PinaPodError> {
            self.validate_inputs()?;
            <CompactState as pina::pinapod::PinaPodCompact>::validate_storage_len(
                data.len(),
            )?;
            let __hdr = unsafe { &*(data.as_ptr() as *const CompactStateHeader) };
            <CompactStateHeader as pina::pinapod::ZcValidate>::validate_ref(__hdr)?;
            let mut __tail_offset = core::mem::size_of::<CompactStateHeader>();
            let __tail_start = __tail_offset;
            let __values_len = u16::from_le_bytes(__hdr.__values_len) as usize;
            if __values_len > 4 {
                return Err(pina::pinapod::PinaPodError::InvalidLength);
            }
            let __elem_size = core::mem::size_of::<
                <u64 as pina::pinapod::ZcField>::Pod,
            >();
            let __byte_len = __values_len
                * core::mem::size_of::<<u64 as pina::pinapod::ZcField>::Pod>();
            let __tail_end = __tail_offset + __byte_len;
            if __tail_end > data.len() {
                return Err(pina::pinapod::PinaPodError::BufferTooSmall);
            }
            __tail_offset = __tail_end;
            if !<<u64 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID {
                let __elems = unsafe {
                    core::slice::from_raw_parts(
                        data.as_ptr().add(__tail_start)
                            as *const <u64 as pina::pinapod::ZcField>::Pod,
                        __values_len,
                    )
                };
                <<u64 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_slice(
                    __elems,
                )?;
            }
            let __old_encoded_values: usize = __byte_len;
            let mut updated_len = core::mem::size_of::<CompactStateHeader>();
            let __field_len = match self.values {
                Some(value) => {
                    value.len()
                        * core::mem::size_of::<<u64 as pina::pinapod::ZcField>::Pod>()
                }
                None => __old_encoded_values,
            };
            updated_len = __pinapod_checked_add(updated_len, __field_len)?;
            Ok((__tail_offset, updated_len))
        }
    }
    impl<'__pinapod_patch> CompactStatePatch<'__pinapod_patch>
    where
        [<u8 as pina::pinapod::ZcField>::Pod; PdaDisc::BYTES]: pina::pinapod::ZcElem,
        <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    {
        /// An empty patch; every field stays at its stored value.
        #[inline(always)]
        pub fn new() -> Self {
            Self {
                authority: None,
                bump: None,
                values: None,
                __pinapod_lifetime: core::marker::PhantomData,
            }
        }
        #[inline(always)]
        pub fn authority(
            mut self,
            value: impl Into<<Address as pina::pinapod::ZcField>::Pod>,
        ) -> Self {
            self.authority = Some(value.into());
            self
        }
        #[inline(always)]
        pub fn bump(
            mut self,
            value: impl Into<<u8 as pina::pinapod::ZcField>::Pod>,
        ) -> Self {
            self.bump = Some(value.into());
            self
        }
        #[inline(always)]
        pub fn replace_values(
            mut self,
            value: &'__pinapod_patch [<u64 as pina::pinapod::ZcField>::Pod],
        ) -> Self {
            self.values = Some(value);
            self
        }
        #[inline]
        fn validate_inputs(&self) -> Result<(), pina::pinapod::PinaPodError> {
            if let Some(value) = &self.authority {
                <<Address as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                    value,
                )?;
            }
            if let Some(value) = &self.bump {
                <<u8 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                    value,
                )?;
            }
            if let Some(value) = self.values {
                if value.len() > 4 {
                    return Err(pina::pinapod::PinaPodError::Overflow);
                }
                __pinapod_check_prefix(value.len(), 2usize)?;
                if core::mem::size_of::<<u64 as pina::pinapod::ZcField>::Pod>() == 0 {
                    return Err(pina::pinapod::PinaPodError::InvalidLength);
                }
                <<u64 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_slice(
                    value,
                )?;
            }
            Ok(())
        }
        /// The allocation size applying this patch would produce, without
        /// changing `data`.
        #[inline]
        pub fn updated_len(
            &self,
            data: &[u8],
        ) -> Result<usize, pina::pinapod::PinaPodError> {
            <Self as __PinaPodPatchInternal>::preflight_lens(self, data)
                .map(|(_, updated_len)| updated_len)
        }
        #[inline]
        fn initialized_len(&self) -> Result<usize, pina::pinapod::PinaPodError> {
            self.validate_inputs()?;
            let mut initialized_len = core::mem::size_of::<CompactStateHeader>();
            if let Some(value) = self.values {
                let new_len = value.len()
                    * core::mem::size_of::<<u64 as pina::pinapod::ZcField>::Pod>();
                initialized_len = __pinapod_checked_add(initialized_len, new_len)?;
            }
            Ok(initialized_len)
        }
        /// Apply the patch in place when `data` is large enough, or return
        /// `Ok(Err(required_len))` without mutating `data` when `data` must
        /// grow first.
        #[inline]
        #[allow(unused_mut, unused_variables)]
        pub fn try_update_or_len(
            &self,
            data: &mut [u8],
        ) -> Result<Result<usize, usize>, pina::pinapod::PinaPodError> {
            self.validate_inputs()?;
            <CompactState as pina::pinapod::PinaPodCompact>::validate_storage_len(
                data.len(),
            )?;
            let __hdr = unsafe { &*(data.as_ptr() as *const CompactStateHeader) };
            <CompactStateHeader as pina::pinapod::ZcValidate>::validate_ref(__hdr)?;
            let mut __tail_offset = core::mem::size_of::<CompactStateHeader>();
            let __tail_start = __tail_offset;
            let __values_len = u16::from_le_bytes(__hdr.__values_len) as usize;
            if __values_len > 4 {
                return Err(pina::pinapod::PinaPodError::InvalidLength);
            }
            let __elem_size = core::mem::size_of::<
                <u64 as pina::pinapod::ZcField>::Pod,
            >();
            let __byte_len = __values_len
                * core::mem::size_of::<<u64 as pina::pinapod::ZcField>::Pod>();
            let __tail_end = __tail_offset + __byte_len;
            if __tail_end > data.len() {
                return Err(pina::pinapod::PinaPodError::BufferTooSmall);
            }
            __tail_offset = __tail_end;
            if !<<u64 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID {
                let __elems = unsafe {
                    core::slice::from_raw_parts(
                        data.as_ptr().add(__tail_start)
                            as *const <u64 as pina::pinapod::ZcField>::Pod,
                        __values_len,
                    )
                };
                <<u64 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_slice(
                    __elems,
                )?;
            }
            let __old_encoded_values: usize = __byte_len;
            let old_total = __tail_offset;
            let mut expected_len = core::mem::size_of::<CompactStateHeader>();
            let __new_off_values: usize = expected_len;
            let __new_len_values: usize = match self.values {
                Some(value) => {
                    value.len()
                        * core::mem::size_of::<<u64 as pina::pinapod::ZcField>::Pod>()
                }
                None => __old_encoded_values,
            };
            expected_len = __pinapod_checked_add(expected_len, __new_len_values)?;
            if expected_len > data.len() {
                return Ok(Err(expected_len));
            }
            let __buf_ptr = data.as_mut_ptr();
            if let Some(value) = self.values {
                if __new_len_values > 0 {
                    unsafe {
                        pina::pinapod::traits::copy_nonoverlapping_fast(
                            value.as_ptr() as *const u8,
                            __buf_ptr.add(__new_off_values),
                            __new_len_values,
                        );
                    }
                }
            }
            if expected_len < old_total {
                unsafe {
                    core::ptr::write_bytes(
                        __buf_ptr.add(expected_len),
                        0,
                        old_total - expected_len,
                    );
                }
            }
            {
                let __hdr = unsafe { &mut *(__buf_ptr as *mut CompactStateHeader) };
                if let Some(value) = self.values {
                    let __count = value.len();
                    __hdr.__values_len = (__count as u16).to_le_bytes();
                }
                if let Some(value) = self.authority {
                    __hdr.authority = value;
                }
                if let Some(value) = self.bump {
                    __hdr.bump = value;
                }
            }
            let encoded_len = __new_off_values + __new_len_values;
            if encoded_len != expected_len {
                return Err(pina::pinapod::PinaPodError::InvalidLength);
            }
            Ok(Ok(encoded_len))
        }
        /// Apply the patch in place and return the new encoded length.
        #[inline]
        pub fn update(
            &self,
            data: &mut [u8],
        ) -> Result<usize, pina::pinapod::PinaPodError> {
            match self.try_update_or_len(data)? {
                Ok(encoded_len) => Ok(encoded_len),
                Err(_) => Err(pina::pinapod::PinaPodError::BufferTooSmall),
            }
        }
        #[inline]
        fn try_initialize(
            &self,
            data: &mut [u8],
        ) -> Result<usize, pina::pinapod::PinaPodError> {
            <CompactState as pina::pinapod::PinaPodCompact>::validate_storage_len(
                data.len(),
            )?;
            let expected_len = self.initialized_len()?;
            if expected_len > data.len() {
                return Err(pina::pinapod::PinaPodError::BufferTooSmall);
            }
            <CompactState as pina::pinapod::PinaPodCompact>::validate_storage_len(
                expected_len,
            )?;
            {
                let __hdr = unsafe {
                    &mut *(data.as_mut_ptr() as *mut CompactStateHeader)
                };
                if let Some(value) = self.authority {
                    __hdr.authority = value;
                }
                if let Some(value) = self.bump {
                    __hdr.bump = value;
                }
                <CompactStateHeader as pina::pinapod::ZcValidate>::validate_ref(__hdr)?;
                let __count = match self.values {
                    Some(value) => value.len(),
                    None => 0,
                };
                __hdr.__values_len = (__count as u16).to_le_bytes();
            }
            let encoded_len = {
                let mut __pinapod_write_offset = core::mem::size_of::<
                    CompactStateHeader,
                >();
                let __buf_ptr = data.as_mut_ptr();
                if let Some(value) = self.values {
                    let __byte_len = value.len()
                        * core::mem::size_of::<<u64 as pina::pinapod::ZcField>::Pod>();
                    if __byte_len > 0 {
                        unsafe {
                            pina::pinapod::traits::copy_nonoverlapping_fast(
                                value.as_ptr() as *const u8,
                                __buf_ptr.add(__pinapod_write_offset),
                                __byte_len,
                            );
                        }
                        __pinapod_write_offset += __byte_len;
                    }
                }
                __pinapod_write_offset
            };
            if encoded_len != expected_len {
                return Err(pina::pinapod::PinaPodError::InvalidLength);
            }
            Ok(encoded_len)
        }
        /// Write the patch into an already-zeroed allocation and return the
        /// encoded length. A failure leaves the destination zeroed rather
        /// than partially patched.
        #[inline]
        pub fn initialize_zeroed(
            &self,
            data: &mut [u8],
        ) -> Result<usize, pina::pinapod::PinaPodError> {
            let result = self.try_initialize(data);
            if result.is_err() {
                data.fill(0);
            }
            result
        }
        /// Write the patch into a fresh or zeroed allocation and return the
        /// encoded length. A failure leaves the destination zeroed rather
        /// than partially patched.
        #[inline]
        pub fn initialize(
            &self,
            data: &mut [u8],
        ) -> Result<usize, pina::pinapod::PinaPodError> {
            data.fill(0);
            self.initialize_zeroed(data)
        }
    }
    impl<'__pinapod_patch> pina::pinapod::PinaPodPatch<CompactState>
    for CompactStatePatch<'__pinapod_patch>
    where
        [<u8 as pina::pinapod::ZcField>::Pod; PdaDisc::BYTES]: pina::pinapod::ZcElem,
        <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    {
        #[inline]
        fn updated_len(
            &self,
            data: &[u8],
        ) -> Result<usize, pina::pinapod::PinaPodError> {
            <CompactStatePatch<'__pinapod_patch>>::updated_len(self, data)
        }
        #[inline]
        fn update(&self, data: &mut [u8]) -> Result<usize, pina::pinapod::PinaPodError> {
            <CompactStatePatch<'__pinapod_patch>>::update(self, data)
        }
        #[inline]
        fn initialize(
            &self,
            data: &mut [u8],
        ) -> Result<usize, pina::pinapod::PinaPodError> {
            <CompactStatePatch<'__pinapod_patch>>::initialize(self, data)
        }
        #[inline]
        fn try_update_or_len(
            &self,
            data: &mut [u8],
        ) -> Result<Result<usize, usize>, pina::pinapod::PinaPodError> {
            <CompactStatePatch<'__pinapod_patch>>::try_update_or_len(self, data)
        }
        #[inline]
        fn initialize_zeroed(
            &self,
            data: &mut [u8],
        ) -> Result<usize, pina::pinapod::PinaPodError> {
            <CompactStatePatch<'__pinapod_patch>>::initialize_zeroed(self, data)
        }
    }
    impl CompactState
    where
        [<u8 as pina::pinapod::ZcField>::Pod; PdaDisc::BYTES]: pina::pinapod::ZcElem,
        <Address as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
        <u64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    {
        /// Validate and attribute: names the first field a reader would
        /// reject, over the same acceptance contract as
        /// [`PinaPodCompact::validate`](pinapod::PinaPodCompact::validate).
        ///
        /// The allocation checks are attributed to this schema's own name,
        /// because no field owns them. This walk uses checked arithmetic
        /// throughout — unlike the reader accessors, it deliberately runs
        /// on bytes that may be invalid.
        pub fn diagnose(data: &[u8]) -> Result<(), pina::pinapod::Diagnostic> {
            if let Err(error) = <Self as pina::pinapod::PinaPodCompact>::validate_storage_len(
                data.len(),
            ) {
                return Err(pina::pinapod::Diagnostic::new("CompactState", error));
            }
            let __hdr: &CompactStateHeader = unsafe {
                &*(data.as_ptr() as *const CompactStateHeader)
            };
            <[<u8 as pina::pinapod::ZcField>::Pod; PdaDisc::BYTES] as pina::pinapod::ZcValidate>::validate_ref(
                    &__hdr.discriminator,
                )
                .map_err(|error| pina::pinapod::Diagnostic::new(
                    "discriminator",
                    error,
                ))?;
            <<Address as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                    &__hdr.authority,
                )
                .map_err(|error| pina::pinapod::Diagnostic::new("authority", error))?;
            <<u8 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                    &__hdr.bump,
                )
                .map_err(|error| pina::pinapod::Diagnostic::new("bump", error))?;
            let mut __tail_offset = core::mem::size_of::<CompactStateHeader>();
            let __count = __pinapod_decode_prefix(&__hdr.__values_len)
                .map_err(|error| pina::pinapod::Diagnostic::new("values", error))?;
            if __count > 4 {
                return Err(
                    pina::pinapod::Diagnostic::new(
                        "values",
                        pina::pinapod::PinaPodError::InvalidLength,
                    ),
                );
            }
            let __elem_size = core::mem::size_of::<
                <u64 as pina::pinapod::ZcField>::Pod,
            >();
            let __byte_len = __pinapod_checked_mul(__count, __elem_size)
                .map_err(|error| pina::pinapod::Diagnostic::new("values", error))?;
            let __end = __pinapod_checked_add(__tail_offset, __byte_len)
                .map_err(|error| pina::pinapod::Diagnostic::new("values", error))?;
            let __tail = data
                .get(__tail_offset..__end)
                .ok_or(
                    pina::pinapod::Diagnostic::new(
                        "values",
                        pina::pinapod::PinaPodError::BufferTooSmall,
                    ),
                )?;
            let __elems = unsafe {
                core::slice::from_raw_parts(
                    __tail.as_ptr() as *const <u64 as pina::pinapod::ZcField>::Pod,
                    __count,
                )
            };
            <<u64 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_slice(
                    __elems,
                )
                .map_err(|error| pina::pinapod::Diagnostic::new("values", error))?;
            __tail_offset = __end;
            Ok(())
        }
    }
}
#[allow(unused_imports)]
pub use __pinapod_compact_CompactState::{
    CompactStateHeader, CompactStatePatch, CompactStateRef,
};
const _: fn(Address) -> pina::Address = |value| value;
///The PDA seeds for `CompactState`.
pub struct CompactStateSeeds<'a> {
    ///The `authority` seed.
    pub authority: &'a pina::Address,
}
#[automatically_derived]
#[doc(hidden)]
unsafe impl<'a> ::core::clone::TrivialClone for CompactStateSeeds<'a> {}
#[automatically_derived]
impl<'a> ::core::clone::Clone for CompactStateSeeds<'a> {
    #[inline]
    fn clone(&self) -> CompactStateSeeds<'a> {
        let _: ::core::clone::AssertParamIsClone<&'a pina::Address>;
        *self
    }
}
#[automatically_derived]
impl<'a> ::core::marker::Copy for CompactStateSeeds<'a> {}
///The PDA seeds for `CompactState`, including the bump seed.
pub struct CompactStateSeedsWithBump<'a> {
    inner: CompactStateSeeds<'a>,
    _bump: [u8; 1],
}
#[allow(clippy::large_stack_frames)]
impl CompactState {
    /// Build the PDA seeds for this account.
    pub fn seeds<'a>(authority: &'a pina::Address) -> CompactStateSeeds<'a> {
        CompactStateSeeds { authority }
    }
    /// Find the canonical PDA for this account and its bump seed.
    pub fn try_find_pda(
        authority: &pina::Address,
        program_id: &pina::Address,
    ) -> ::core::option::Option<(pina::Address, u8)> {
        let seeds = Self::seeds(authority);
        pina::try_find_program_address(&seeds.as_slices(), program_id)
    }
    /// Find the canonical PDA for this account and its bump seed.
    ///
    /// # Panics
    ///
    /// Panics if no valid PDA exists for the given seeds.
    pub fn find_pda(
        authority: &pina::Address,
        program_id: &pina::Address,
    ) -> (pina::Address, u8) {
        Self::try_find_pda(authority, program_id)
            .unwrap_or_else(|| {
                ::core::panicking::panic_fmt(
                    format_args!("could not find program address from seeds"),
                );
            })
    }
    ///Assert that `account` is the PDA for the given seeds, using the stored `bump` field.
    pub fn assert_seeds(
        account: &pina::AccountView,
        authority: &pina::Address,
        program_id: &pina::Address,
    ) -> ::core::result::Result<(), pina::ProgramError> {
        let bump = pina::AsCompactAccount::with_compact_account::<
            Self,
            _,
        >(account, program_id, |state| Ok(state.bump))?;
        let seeds = Self::seeds(authority);
        if !pina::is_derived_address(
            account.address(),
            &seeds.as_slices(),
            bump,
            program_id,
        ) {
            return Err(pina::ProgramError::InvalidSeeds);
        }
        Ok(())
    }
    /**Assert that `account` is the PDA for the given seeds and that `stored_bump` equals its declared `bump` field.

Parses the account to validate its owner, type, and stored bump before checking the address. A mismatch returns `ProgramError::InvalidSeeds`, even if the supplied bump derives the account's address. Release any mutable account-data borrow before calling this method. Use [`Self::assert_seeds`] when no supplied bump needs comparison. This checks the stored bump, not its canonicality; canonical creation or a checked PDA loader must establish namespace uniqueness.*/
    pub fn assert_stored_bump(
        account: &pina::AccountView,
        stored_bump: u8,
        authority: &pina::Address,
        program_id: &pina::Address,
    ) -> ::core::result::Result<(), pina::ProgramError> {
        if stored_bump
            != pina::AsCompactAccount::with_compact_account::<
                Self,
                _,
            >(account, program_id, |state| Ok(state.bump))?
        {
            return Err(pina::ProgramError::InvalidSeeds);
        }
        let seeds = Self::seeds(authority);
        if !pina::is_derived_address(
            account.address(),
            &seeds.as_slices(),
            stored_bump,
            program_id,
        ) {
            return Err(pina::ProgramError::InvalidSeeds);
        }
        Ok(())
    }
    /// Load and validate `CompactState`, its stored-bump PDA address, and its compact representation for the duration of `use_account`.
    ///
    /// Derives the address once from the account's own `bump` field and rejects a mismatch, so only the address that field derives is loadable. This is a single `sha256` derivation without the curve check, not a canonical bump search; see `pina::is_derived_address`.
    ///
    /// Canonicality is the creation builder's proof. `CreateCompactProgramAccount` and `CreateCompactProgramAccountWithBump` both reject a noncanonical bump, so a compact PDA this program created stores the canonical one. That makes this method safe when the address is already established -- a per-signer namespace whose handlers require that signer.
    ///
    /// Prefer `with_checked_pda` when an untrusted caller chooses which account the handler loads. This method accepts any address the stored bump derives, including a shadow account created at a noncanonical bump, so it cannot on its own prove the namespace is unique.
    #[inline(always)]
    pub fn with_stored_bump_pda<R>(
        account: &pina::AccountView,
        authority: &pina::Address,
        program_id: &pina::Address,
        use_account: impl FnOnce(
            <Self as pina::PinaCompactAccount>::Ref<'_>,
        ) -> ::core::result::Result<R, pina::ProgramError>,
    ) -> ::core::result::Result<R, pina::ProgramError> {
        pina::__with_stored_bump_pda::<
            Self,
            _,
            _,
        >(
            account,
            &Self::seeds(authority).as_slices(),
            program_id,
            |state| state.bump,
            use_account,
        )
    }
    /// Load and validate `CompactState`, its canonical stored bump, and its PDA address for the duration of `use_account`.
    ///
    /// Searches the seeds for the canonical bump and rejects both an account at any other address and a stored `bump` that is not that canonical bump. This is the only compact loader that rejects a shadow account created at a noncanonical bump. The search costs more compute than the single derivation `with_stored_bump_pda` performs.
    ///
    /// Use this method when an untrusted caller chooses which account the handler loads, or when the program must be certain that exactly one address exists for the seeds.
    #[inline(always)]
    pub fn with_checked_pda<R>(
        account: &pina::AccountView,
        authority: &pina::Address,
        program_id: &pina::Address,
        use_account: impl FnOnce(
            <Self as pina::PinaCompactAccount>::Ref<'_>,
        ) -> ::core::result::Result<R, pina::ProgramError>,
    ) -> ::core::result::Result<R, pina::ProgramError> {
        pina::__with_checked_pda::<
            Self,
            _,
            _,
        >(
            account,
            &Self::seeds(authority).as_slices(),
            program_id,
            |state| state.bump,
            use_account,
        )
    }
}
impl<'a> CompactStateSeeds<'a> {
    /// The seeds as byte slices, without the bump seed.
    pub fn as_slices(&self) -> [&[u8]; 2usize] {
        [b"compact", self.authority.as_ref()]
    }
    /// Append the bump seed to the seeds.
    pub fn with_bump(&self, bump: u8) -> CompactStateSeedsWithBump<'a> {
        CompactStateSeedsWithBump {
            inner: *self,
            _bump: [bump],
        }
    }
}
impl<'a> CompactStateSeedsWithBump<'a> {
    /// The seeds as byte slices, including the bump seed.
    pub fn as_slices(&self) -> [&[u8]; 3usize] {
        [b"compact", self.inner.authority.as_ref(), &self._bump]
    }
    /// The seeds as Pinocchio CPI seed values, including the bump seed.
    pub fn as_seed_array(&self) -> [pina::Seed<'_>; 3usize] {
        self.as_slices().map(pina::Seed::from)
    }
    /// The seeds as an owned PDA signer helper.
    pub fn to_signer(&self) -> pina::PdaSigner<'_, 3usize> {
        pina::PdaSigner::from_seed_array(self.as_seed_array())
    }
}
impl pina::PinaCompactStoredBump for CompactState {
    fn stored_bump(data: &[u8]) -> ::core::result::Result<u8, pina::ProgramError> {
        const OFFSET: usize = 0
            + ::core::mem::size_of::<<[u8; PdaDisc::BYTES] as pina::ZcField>::Pod>()
            + ::core::mem::size_of::<<Address as pina::ZcField>::Pod>();
        data.get(OFFSET).copied().ok_or(pina::ProgramError::InvalidAccountData)
    }
}
const _: fn(Address) -> pina::Address = |value| value;
const _: fn() = || {
    fn assert_mapping<T: pina::ZcField<Pod = pina::Address>>() {}
    fn assert_storage<T: pina::ZcElem>() {}
    assert_mapping::<Address>();
    assert_storage::<pina::Address>();
};
const _: () = {
    if !(::core::mem::align_of::<pina::Address>() == 1) {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::align_of::<pina::Address>() == 1",
        )
    }
};
const _: fn(u8) -> ::core::primitive::u8 = |value| value;
const _: fn() = || {
    fn assert_mapping<T: pina::ZcField<Pod = ::core::primitive::u8>>() {}
    fn assert_storage<T: pina::ZcElem>() {}
    assert_mapping::<u8>();
    assert_storage::<::core::primitive::u8>();
};
const _: () = {
    if !(::core::mem::align_of::<::core::primitive::u8>() == 1) {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::align_of::<::core::primitive::u8>() == 1",
        )
    }
};
const _: fn(u64) -> ::core::primitive::u64 = |value| value;
const _: fn() = || {
    fn assert_mapping<T: pina::ZcField<Pod = pina::PodU64>>() {}
    fn assert_storage<T: pina::ZcElem>() {}
    assert_mapping::<u64>();
    assert_storage::<pina::PodU64>();
};
const _: () = {
    if !(::core::mem::align_of::<pina::PodU64>() == 1) {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::align_of::<pina::PodU64>() == 1",
        )
    }
};
const _: fn() = || {
    fn assert_layout<T: pina::PinaPodCompact<Header = CompactStateHeader>>() {}
    assert_layout::<CompactState>();
};
const _: () = {
    if !(::core::mem::align_of::<CompactStateHeader>() == 1) {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::align_of::<CompactStateHeader>() == 1",
        )
    }
    if !(::core::mem::size_of::<CompactStateHeader>()
        == PdaDisc::BYTES + 0usize + ::core::mem::size_of::<pina::Address>()
            + ::core::mem::size_of::<::core::primitive::u8>() + 2usize)
    {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::size_of::<CompactStateHeader>() ==\n    PdaDisc::BYTES + 0usize + ::core::mem::size_of::<pina::Address>() +\n            ::core::mem::size_of::<::core::primitive::u8>() + 2usize",
        )
    }
    if !(<CompactState as pina::PinaPodCompact>::MIN_SIZE
        == PdaDisc::BYTES + 0usize + ::core::mem::size_of::<pina::Address>()
            + ::core::mem::size_of::<::core::primitive::u8>() + 2usize)
    {
        ::core::panicking::panic(
            "assertion failed: <CompactState as pina::PinaPodCompact>::MIN_SIZE ==\n    PdaDisc::BYTES + 0usize + ::core::mem::size_of::<pina::Address>() +\n            ::core::mem::size_of::<::core::primitive::u8>() + 2usize",
        )
    }
    if !(<CompactState as pina::PinaPodCompact>::MAX_SIZE
        == PdaDisc::BYTES + 0usize + ::core::mem::size_of::<pina::Address>()
            + ::core::mem::size_of::<::core::primitive::u8>() + 2usize
            + 4 * ::core::mem::size_of::<pina::PodU64>())
    {
        ::core::panicking::panic(
            "assertion failed: <CompactState as pina::PinaPodCompact>::MAX_SIZE ==\n    PdaDisc::BYTES + 0usize + ::core::mem::size_of::<pina::Address>() +\n                ::core::mem::size_of::<::core::primitive::u8>() + 2usize +\n        4 * ::core::mem::size_of::<pina::PodU64>()",
        )
    }
    if !(<CompactState as pina::PinaPodCompact>::TAIL_ALIGNMENT
        == {
            const fn gcd(mut left: usize, mut right: usize) -> usize {
                while right != 0 {
                    let remainder = left % right;
                    left = right;
                    right = remainder;
                }
                left
            }
            let mut alignment = 0;
            alignment = gcd(alignment, ::core::mem::size_of::<pina::PodU64>());
            alignment
        })
    {
        ::core::panicking::panic(
            "assertion failed: <CompactState as pina::PinaPodCompact>::TAIL_ALIGNMENT ==\n    {\n        const fn gcd(mut left: usize, mut right: usize) -> usize {\n            while right != 0 {\n                let remainder = left % right;\n                left = right;\n                right = remainder;\n            }\n            left\n        }\n        let mut alignment = 0;\n        alignment = gcd(alignment, ::core::mem::size_of::<pina::PodU64>());\n        alignment\n    }",
        )
    }
    if !(::core::mem::size_of::<pina::PodU64>() > 0) {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::size_of::<pina::PodU64>() > 0",
        )
    }
    if !(4 <= ::core::primitive::u16::MAX as usize) {
        ::core::panicking::panic(
            "assertion failed: 4 <= ::core::primitive::u16::MAX as usize",
        )
    }
};
#[allow(clippy::large_stack_frames)]
impl CompactState {
    /// The fixed header size, including the discriminator and tail length prefix.
    pub const HEADER_SIZE: usize = <Self as pina::PinaPodCompact>::HEADER_SIZE;
    /// The minimum encoded and allocated size permitted by this compact schema.
    pub const MIN_SIZE: usize = <Self as pina::PinaPodCompact>::MIN_SIZE;
    /// The maximum encoded size permitted by this compact schema.
    pub const MAX_SIZE: usize = <Self as pina::PinaPodCompact>::MAX_SIZE;
    /// Byte granularity of valid compact account allocations.
    pub const TAIL_ALIGNMENT: usize = <Self as pina::PinaPodCompact>::TAIL_ALIGNMENT;
    ///Maximum element count for the `values` compact tail.
    pub const VALUES_CAPACITY: usize = 4;
    /// Calculate the exact encoded size for the requested compact tail counts.
    ///
    /// Count arguments follow the compact tails' declaration order.
    ///
    /// # Errors
    ///
    /// Returns `InvalidAccountData` when any count exceeds its declared capacity or the
    /// byte-size calculation overflows.
    pub fn projected_bytes(values_count: usize) -> Result<usize, pina::ProgramError> {
        if values_count > Self::VALUES_CAPACITY {
            return Err(pina::ProgramError::InvalidAccountData);
        }
        let size = Self::HEADER_SIZE;
        let tail_size = values_count
            .checked_mul(::core::mem::size_of::<pina::PodU64>())
            .ok_or(pina::ProgramError::InvalidAccountData)?;
        let size = size
            .checked_add(tail_size)
            .ok_or(pina::ProgramError::InvalidAccountData)?;
        Ok(size)
    }
    /// Validate and borrow a compact account view.
    pub fn try_from_bytes(
        data: &[u8],
    ) -> Result<CompactStateRef<'_>, pina::ProgramError> {
        <Self as pina::PinaPodCompact>::validate_storage_len(data.len())
            .map_err(|_| pina::ProgramError::InvalidAccountData)?;
        if !<Self as pina::HasDiscriminator>::matches_discriminator(data) {
            return Err(pina::ProgramError::InvalidAccountData);
        }
        CompactStateRef::new(data).map_err(|_| pina::ProgramError::InvalidAccountData)
    }
    /// Calculate the encoded length after applying `patch` without changing `data`.
    pub fn updated_len(
        data: &[u8],
        patch: &CompactStatePatch<'_>,
    ) -> Result<usize, pina::ProgramError> {
        <Self as pina::PinaPodCompact>::validate_storage_len(data.len())
            .map_err(|_| pina::ProgramError::InvalidAccountData)?;
        if !<Self as pina::HasDiscriminator>::matches_discriminator(data) {
            return Err(pina::ProgramError::InvalidAccountData);
        }
        patch.updated_len(data).map_err(|_| pina::ProgramError::InvalidAccountData)
    }
    /// Apply `patch` to initialized compact account storage.
    ///
    /// Structural patch failures are atomic. With the `validation` feature,
    /// application validation runs after the patch is written. Propagate an
    /// application-validation error so the Solana runtime rolls the instruction
    /// back instead of committing the rejected representation.
    pub fn update(
        data: &mut [u8],
        patch: &CompactStatePatch<'_>,
    ) -> Result<usize, pina::ProgramError> {
        match Self::__try_update_or_len(data, patch)? {
            Ok(encoded_len) => Ok(encoded_len),
            Err(_) => Err(pina::ProgramError::InvalidAccountData),
        }
    }
    #[doc(hidden)]
    pub fn __try_update_or_len(
        data: &mut [u8],
        patch: &CompactStatePatch<'_>,
    ) -> Result<Result<usize, usize>, pina::ProgramError> {
        <Self as pina::PinaPodCompact>::validate_storage_len(data.len())
            .map_err(|_| pina::ProgramError::InvalidAccountData)?;
        if !<Self as pina::HasDiscriminator>::matches_discriminator(data) {
            return Err(pina::ProgramError::InvalidAccountData);
        }
        match patch
            .try_update_or_len(data)
            .map_err(|_| pina::ProgramError::InvalidAccountData)?
        {
            Ok(encoded_len) => {
                <Self as pina::HasDiscriminator>::write_discriminator(data);
                Ok(Ok(encoded_len))
            }
            Err(required_len) => Ok(Err(required_len)),
        }
    }
    /// Initialize compact account storage from one complete patch.
    pub fn initialize(
        data: &mut [u8],
        patch: &CompactStatePatch<'_>,
    ) -> Result<usize, pina::ProgramError> {
        data.fill(0);
        Self::__initialize_zeroed(data, patch)
    }
    #[doc(hidden)]
    pub fn __initialize_zeroed(
        data: &mut [u8],
        patch: &CompactStatePatch<'_>,
    ) -> Result<usize, pina::ProgramError> {
        let encoded_len = patch
            .initialize_zeroed(data)
            .map_err(|_| pina::ProgramError::InvalidAccountData)?;
        <Self as pina::HasDiscriminator>::write_discriminator(data);
        Ok(encoded_len)
    }
}
impl pina::HasDiscriminator for CompactState {
    type Type = PdaDisc;
    const VALUE: Self::Type = PdaDisc::Compact;
}
impl pina::__AccountDiscriminatorKey for CompactState {
    const DISCRIMINATOR_WIDTH: usize = <PdaDisc as pina::IntoDiscriminator>::BYTES;
    const DISCRIMINATOR_LE: [u8; 8] = ((PdaDisc::Compact) as u64).to_le_bytes();
}
impl pina::ClosableAccount for CompactState {
    #[inline(always)]
    fn matches_closable_data(data: &[u8]) -> bool {
        <Self as pina::PinaCompactAccount>::validate_account_data(data).is_ok()
    }
}
#[doc(hidden)]
#[allow(dead_code, non_upper_case_globals)]
const __PINA_ACCOUNT_DISCRIMINATOR_SLOT_PdaDisc_Compact: () = ();
#[allow(clippy::large_stack_frames)]
impl pina::AccountValidation for CompactStateHeader {
    fn assert<F>(&self, condition: F) -> Result<&Self, pina::ProgramError>
    where
        F: Fn(&Self) -> bool,
    {
        if condition(self) {
            return Ok(self);
        }
        ::pina::solana_program_log::logger::log_message("Account is invalid".as_bytes());
        pina::log_caller();
        Err(pina::ProgramError::InvalidAccountData)
    }
    fn assert_msg<F>(&self, condition: F, msg: &str) -> Result<&Self, pina::ProgramError>
    where
        F: Fn(&Self) -> bool,
    {
        match pina::assert(
            condition(self),
            pina::ProgramError::InvalidAccountData,
            msg,
        ) {
            Err(err) => Err(err),
            Ok(()) => Ok(self),
        }
    }
    fn assert_mut<F>(&mut self, condition: F) -> Result<&mut Self, pina::ProgramError>
    where
        F: Fn(&Self) -> bool,
    {
        if condition(self) {
            return Ok(self);
        }
        ::pina::solana_program_log::logger::log_message("Account is invalid".as_bytes());
        pina::log_caller();
        Err(pina::ProgramError::InvalidAccountData)
    }
    fn assert_mut_msg<F>(
        &mut self,
        condition: F,
        msg: &str,
    ) -> Result<&mut Self, pina::ProgramError>
    where
        F: Fn(&Self) -> bool,
    {
        match pina::assert(
            condition(self),
            pina::ProgramError::InvalidAccountData,
            msg,
        ) {
            Err(err) => Err(err),
            Ok(()) => Ok(self),
        }
    }
}
#[allow(clippy::large_stack_frames)]
impl<'__pina_validation> pina::PinaValidate for CompactStateRef<'__pina_validation> {
    #[inline]
    fn validate(&self) -> pina::ProgramResult {
        Ok(())
    }
}
#[allow(clippy::large_stack_frames)]
impl pina::PinaCompactAccount for CompactState {
    type Ref<'data> = CompactStateRef<'data>;
    type Patch<'patch> = CompactStatePatch<'patch>;
    const __DERIVED_COMPACT_VALIDATE_SIZE: bool = true;
    fn try_from_bytes(data: &[u8]) -> Result<Self::Ref<'_>, pina::ProgramError> {
        Self::try_from_bytes(data)
    }
    fn validate_account_data(data: &[u8]) -> Result<(), pina::ProgramError> {
        Self::try_from_bytes(data).map(|_| ())
    }
    fn updated_len(
        data: &[u8],
        patch: &Self::Patch<'_>,
    ) -> Result<usize, pina::ProgramError> {
        Self::updated_len(data, patch)
    }
    fn update(
        data: &mut [u8],
        patch: &Self::Patch<'_>,
    ) -> Result<usize, pina::ProgramError> {
        Self::update(data, patch)
    }
    fn initialize(
        data: &mut [u8],
        patch: &Self::Patch<'_>,
    ) -> Result<usize, pina::ProgramError> {
        Self::initialize(data, patch)
    }
    fn __try_update_or_len(
        data: &mut [u8],
        patch: &Self::Patch<'_>,
    ) -> Result<Result<usize, usize>, pina::ProgramError> {
        Self::__try_update_or_len(data, patch)
    }
    fn __initialize_zeroed(
        data: &mut [u8],
        patch: &Self::Patch<'_>,
    ) -> Result<usize, pina::ProgramError> {
        Self::__initialize_zeroed(data, patch)
    }
}
impl<'__pina_patch> pina::PinaCompactPatch<CompactState>
for CompactStatePatch<'__pina_patch> {
    #[inline(always)]
    fn as_pina_patch(&self) -> &<CompactState as pina::PinaCompactAccount>::Patch<'_> {
        self
    }
}
pub struct AuthorityState {}
///The PDA seeds for `AuthorityState`.
pub struct AuthorityStateSeeds<'a> {
    _marker: ::core::marker::PhantomData<&'a ()>,
}
#[automatically_derived]
#[doc(hidden)]
unsafe impl<'a> ::core::clone::TrivialClone for AuthorityStateSeeds<'a> {}
#[automatically_derived]
impl<'a> ::core::clone::Clone for AuthorityStateSeeds<'a> {
    #[inline]
    fn clone(&self) -> AuthorityStateSeeds<'a> {
        let _: ::core::clone::AssertParamIsClone<::core::marker::PhantomData<&'a ()>>;
        *self
    }
}
#[automatically_derived]
impl<'a> ::core::marker::Copy for AuthorityStateSeeds<'a> {}
///The PDA seeds for `AuthorityState`, including the bump seed.
pub struct AuthorityStateSeedsWithBump<'a> {
    inner: AuthorityStateSeeds<'a>,
    _bump: [u8; 1],
}
#[allow(clippy::large_stack_frames)]
impl AuthorityState {
    /// Build the PDA seeds for this account.
    pub fn seeds<'a>() -> AuthorityStateSeeds<'a> {
        AuthorityStateSeeds {
            _marker: ::core::marker::PhantomData,
        }
    }
    /// Find the canonical PDA for this account and its bump seed.
    pub fn try_find_pda(
        program_id: &pina::Address,
    ) -> ::core::option::Option<(pina::Address, u8)> {
        let seeds = Self::seeds();
        pina::try_find_program_address(&seeds.as_slices(), program_id)
    }
    /// Find the canonical PDA for this account and its bump seed.
    ///
    /// # Panics
    ///
    /// Panics if no valid PDA exists for the given seeds.
    pub fn find_pda(program_id: &pina::Address) -> (pina::Address, u8) {
        Self::try_find_pda(program_id)
            .unwrap_or_else(|| {
                ::core::panicking::panic_fmt(
                    format_args!("could not find program address from seeds"),
                );
            })
    }
    /// Derive this singleton PDA and canonical bump at compile time.
    ///
    /// Prefer this in `const` items so programs with all-constant seeds pay
    /// 0 compute units for PDA derivation at runtime.
    pub const fn try_find_pda_const(
        program_id: &pina::Address,
    ) -> ::core::option::Option<(pina::Address, u8)> {
        pina::try_find_program_address_const(&[b"authority"], program_id)
    }
    /// Derive this singleton PDA and canonical bump at compile time,
    /// panicking during compilation if no valid PDA exists.
    pub const fn find_pda_const(program_id: &pina::Address) -> (pina::Address, u8) {
        pina::find_program_address_const(&[b"authority"], program_id)
    }
}
impl<'a> AuthorityStateSeeds<'a> {
    /// The seeds as byte slices, without the bump seed.
    pub fn as_slices(&self) -> [&[u8]; 1usize] {
        [b"authority"]
    }
    /// Append the bump seed to the seeds.
    pub fn with_bump(&self, bump: u8) -> AuthorityStateSeedsWithBump<'a> {
        AuthorityStateSeedsWithBump {
            inner: *self,
            _bump: [bump],
        }
    }
}
impl<'a> AuthorityStateSeedsWithBump<'a> {
    /// The seeds as byte slices, including the bump seed.
    pub fn as_slices(&self) -> [&[u8]; 2usize] {
        [b"authority", &self._bump]
    }
    /// The seeds as Pinocchio CPI seed values, including the bump seed.
    pub fn as_seed_array(&self) -> [pina::Seed<'_>; 2usize] {
        self.as_slices().map(pina::Seed::from)
    }
    /// The seeds as an owned PDA signer helper.
    pub fn to_signer(&self) -> pina::PdaSigner<'_, 2usize> {
        pina::PdaSigner::from_seed_array(self.as_seed_array())
    }
}
pub struct NumericState {
    pub nonce: u64,
    pub tag: [u8; 8],
}
///The PDA seeds for `NumericState`.
pub struct NumericStateSeeds<'a> {
    ///The `nonce` seed.
    ///The `tag` seed.
    pub nonce: [u8; 8],
    pub tag: [u8; 8usize],
    _marker: ::core::marker::PhantomData<&'a ()>,
}
#[automatically_derived]
#[doc(hidden)]
unsafe impl<'a> ::core::clone::TrivialClone for NumericStateSeeds<'a> {}
#[automatically_derived]
impl<'a> ::core::clone::Clone for NumericStateSeeds<'a> {
    #[inline]
    fn clone(&self) -> NumericStateSeeds<'a> {
        let _: ::core::clone::AssertParamIsClone<[u8; 8]>;
        let _: ::core::clone::AssertParamIsClone<[u8; 8usize]>;
        let _: ::core::clone::AssertParamIsClone<::core::marker::PhantomData<&'a ()>>;
        *self
    }
}
#[automatically_derived]
impl<'a> ::core::marker::Copy for NumericStateSeeds<'a> {}
///The PDA seeds for `NumericState`, including the bump seed.
pub struct NumericStateSeedsWithBump<'a> {
    inner: NumericStateSeeds<'a>,
    _bump: [u8; 1],
}
#[allow(clippy::large_stack_frames)]
impl NumericState {
    /// Build the PDA seeds for this account.
    pub fn seeds<'a>(nonce: u64, tag: [u8; 8usize]) -> NumericStateSeeds<'a> {
        NumericStateSeeds {
            nonce: nonce.to_le_bytes(),
            tag,
            _marker: ::core::marker::PhantomData,
        }
    }
    /// Find the canonical PDA for this account and its bump seed.
    pub fn try_find_pda(
        nonce: u64,
        tag: [u8; 8usize],
        program_id: &pina::Address,
    ) -> ::core::option::Option<(pina::Address, u8)> {
        let seeds = Self::seeds(nonce, tag);
        pina::try_find_program_address(&seeds.as_slices(), program_id)
    }
    /// Find the canonical PDA for this account and its bump seed.
    ///
    /// # Panics
    ///
    /// Panics if no valid PDA exists for the given seeds.
    pub fn find_pda(
        nonce: u64,
        tag: [u8; 8usize],
        program_id: &pina::Address,
    ) -> (pina::Address, u8) {
        Self::try_find_pda(nonce, tag, program_id)
            .unwrap_or_else(|| {
                ::core::panicking::panic_fmt(
                    format_args!("could not find program address from seeds"),
                );
            })
    }
}
impl<'a> NumericStateSeeds<'a> {
    /// The seeds as byte slices, without the bump seed.
    pub fn as_slices(&self) -> [&[u8]; 3usize] {
        [b"numeric", &self.nonce, &self.tag]
    }
    /// Append the bump seed to the seeds.
    pub fn with_bump(&self, bump: u8) -> NumericStateSeedsWithBump<'a> {
        NumericStateSeedsWithBump {
            inner: *self,
            _bump: [bump],
        }
    }
}
impl<'a> NumericStateSeedsWithBump<'a> {
    /// The seeds as byte slices, including the bump seed.
    pub fn as_slices(&self) -> [&[u8]; 4usize] {
        [b"numeric", &self.inner.nonce, &self.inner.tag, &self._bump]
    }
    /// The seeds as Pinocchio CPI seed values, including the bump seed.
    pub fn as_seed_array(&self) -> [pina::Seed<'_>; 4usize] {
        self.as_slices().map(pina::Seed::from)
    }
    /// The seeds as an owned PDA signer helper.
    pub fn to_signer(&self) -> pina::PdaSigner<'_, 4usize> {
        pina::PdaSigner::from_seed_array(self.as_seed_array())
    }
}
