use pina::*;
#[repr(u8)]
#[non_exhaustive]
pub enum InstructionDisc {
    Initialize = 0,
    FlipBit = 1,
    Transfer = 2,
    TransferData = 3,
    ComplexInstruction = 4,
}
#[automatically_derived]
impl ::core::fmt::Debug for InstructionDisc {
    #[inline]
    fn fmt(&self, f: &mut ::core::fmt::Formatter) -> ::core::fmt::Result {
        ::core::fmt::Formatter::write_str(
            f,
            match self {
                InstructionDisc::Initialize => "Initialize",
                InstructionDisc::FlipBit => "FlipBit",
                InstructionDisc::Transfer => "Transfer",
                InstructionDisc::TransferData => "TransferData",
                InstructionDisc::ComplexInstruction => "ComplexInstruction",
            },
        )
    }
}
#[automatically_derived]
#[doc(hidden)]
unsafe impl ::core::clone::TrivialClone for InstructionDisc {}
#[automatically_derived]
impl ::core::clone::Clone for InstructionDisc {
    #[inline]
    fn clone(&self) -> InstructionDisc {
        *self
    }
}
#[automatically_derived]
impl ::core::marker::Copy for InstructionDisc {}
#[automatically_derived]
impl ::core::marker::StructuralPartialEq for InstructionDisc {}
#[automatically_derived]
impl ::core::cmp::PartialEq for InstructionDisc {
    #[inline]
    fn eq(&self, other: &InstructionDisc) -> bool {
        let __self_discr = ::core::intrinsics::discriminant_value(self);
        let __arg1_discr = ::core::intrinsics::discriminant_value(other);
        __self_discr == __arg1_discr
    }
}
#[automatically_derived]
impl ::core::cmp::Eq for InstructionDisc {}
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
impl ::core::convert::From<InstructionDisc> for u8 {
    #[inline]
    fn from(enum_value: InstructionDisc) -> Self {
        enum_value as Self
    }
}
impl ::core::convert::TryFrom<u8> for InstructionDisc {
    type Error = ::pina::ProgramError;
    #[inline]
    fn try_from(number: u8) -> ::core::result::Result<Self, ::pina::ProgramError> {
        #![allow(non_upper_case_globals)]
        const __INITIALIZE: u8 = 0;
        const __FLIP_BIT: u8 = 1;
        const __TRANSFER: u8 = 2;
        const __TRANSFER_DATA: u8 = 3;
        const __COMPLEX_INSTRUCTION: u8 = 4;
        const _: () = {
            if !(__INITIALIZE != !0) {
                {
                    ::core::panicking::panic_fmt(
                        format_args!(
                            "discriminator value for `Initialize` is the all-ones value reserved by Pina for the framework `Migrate` instruction; choose another value",
                        ),
                    );
                }
            }
        };
        const _: () = {
            if !(__FLIP_BIT != !0) {
                {
                    ::core::panicking::panic_fmt(
                        format_args!(
                            "discriminator value for `FlipBit` is the all-ones value reserved by Pina for the framework `Migrate` instruction; choose another value",
                        ),
                    );
                }
            }
        };
        const _: () = {
            if !(__TRANSFER != !0) {
                {
                    ::core::panicking::panic_fmt(
                        format_args!(
                            "discriminator value for `Transfer` is the all-ones value reserved by Pina for the framework `Migrate` instruction; choose another value",
                        ),
                    );
                }
            }
        };
        const _: () = {
            if !(__TRANSFER_DATA != !0) {
                {
                    ::core::panicking::panic_fmt(
                        format_args!(
                            "discriminator value for `TransferData` is the all-ones value reserved by Pina for the framework `Migrate` instruction; choose another value",
                        ),
                    );
                }
            }
        };
        const _: () = {
            if !(__COMPLEX_INSTRUCTION != !0) {
                {
                    ::core::panicking::panic_fmt(
                        format_args!(
                            "discriminator value for `ComplexInstruction` is the all-ones value reserved by Pina for the framework `Migrate` instruction; choose another value",
                        ),
                    );
                }
            }
        };
        #[deny(unreachable_patterns)]
        match number {
            __INITIALIZE => ::core::result::Result::Ok(Self::Initialize),
            __FLIP_BIT => ::core::result::Result::Ok(Self::FlipBit),
            __TRANSFER => ::core::result::Result::Ok(Self::Transfer),
            __TRANSFER_DATA => ::core::result::Result::Ok(Self::TransferData),
            __COMPLEX_INSTRUCTION => ::core::result::Result::Ok(Self::ComplexInstruction),
            #[allow(unreachable_patterns)]
            _ => {
                ::core::result::Result::Err(
                    ::pina::PinaProgramError::InvalidDiscriminator.into(),
                )
            }
        }
    }
}
const _: () = if !(::core::mem::size_of::<InstructionDisc>()
    == ::core::mem::size_of::<u8>())
{
    {
        ::core::panicking::panic_fmt(
            format_args!(
                "The size of the enum `InstructionDisc` must match the size of its primitive representation `u8`.",
            ),
        );
    }
};
impl ::pina::IntoDiscriminator for InstructionDisc {
    #[inline(always)]
    fn discriminator_from_bytes(
        bytes: &[u8],
    ) -> ::core::result::Result<Self, ::pina::ProgramError> {
        <u8 as ::pina::IntoDiscriminator>::discriminator_from_bytes(bytes)
            .and_then(|primitive| Self::try_from(primitive))
    }
    #[inline(always)]
    fn __parse_for_instruction(
        bytes: &[u8],
    ) -> ::core::result::Result<Self, ::pina::ProgramError> {
        #![allow(non_upper_case_globals)]
        const __INITIALIZE: u8 = 0;
        const __FLIP_BIT: u8 = 1;
        const __TRANSFER: u8 = 2;
        const __TRANSFER_DATA: u8 = 3;
        const __COMPLEX_INSTRUCTION: u8 = 4;
        let primitive = <u8 as ::pina::IntoDiscriminator>::discriminator_from_bytes(
            bytes,
        )?;
        let parsed = match primitive {
            __INITIALIZE => ::core::option::Option::Some(Self::Initialize),
            __FLIP_BIT => ::core::option::Option::Some(Self::FlipBit),
            __TRANSFER => ::core::option::Option::Some(Self::Transfer),
            __TRANSFER_DATA => ::core::option::Option::Some(Self::TransferData),
            __COMPLEX_INSTRUCTION => {
                ::core::option::Option::Some(Self::ComplexInstruction)
            }
            #[allow(unreachable_patterns)]
            _ => ::core::option::Option::None,
        };
        match parsed {
            ::core::option::Option::Some(discriminator) => {
                ::core::result::Result::Ok(discriminator)
            }
            ::core::option::Option::None => {
                ::pina::__log_remap_custom_error(
                    ::pina::PinaProgramError::InvalidDiscriminator as u32,
                );
                ::core::result::Result::Err(::pina::ProgramError::InvalidInstructionData)
            }
        }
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
pub struct Initialize {
    #[pinapod(skip_accessor)]
    discriminator: [u8; InstructionDisc::BYTES],
}
#[repr(C)]
pub struct InitializeZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    discriminator: <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod,
}
impl ::core::marker::Copy for InitializeZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{}
impl ::core::clone::Clone for InitializeZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    fn clone(&self) -> Self {
        *self
    }
}
impl ::core::cmp::PartialEq for InitializeZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
{
    fn eq(&self, other: &Self) -> ::core::primitive::bool {
        true && self.discriminator == other.discriminator
    }
}
impl ::core::cmp::Eq for InitializeZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
{}
impl ::core::hash::Hash for InitializeZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
{
    fn hash<__State: ::core::hash::Hasher>(&self, state: &mut __State) {
        self.discriminator.hash(state);
    }
}
impl ::core::fmt::Debug for InitializeZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
{
    fn fmt(&self, formatter: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
        formatter
            .debug_struct("Initialize")
            .field("discriminator", &self.discriminator)
            .finish()
    }
}
impl InitializeZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; InstructionDisc::BYTES]: pina::pinapod::FromZc,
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
    ) -> ::core::result::Result<Initialize, pina::pinapod::PinaPodError> {
        ::core::result::Result::Ok(Initialize {
            discriminator: <[u8; InstructionDisc::BYTES] as pina::pinapod::FromZc>::from_zc(
                &self.discriminator,
            )?,
        })
    }
}
impl pina::pinapod::FromZc for Initialize
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; InstructionDisc::BYTES]: pina::pinapod::FromZc,
{
    #[inline]
    fn from_zc(
        pod: &Self::Pod,
    ) -> ::core::result::Result<Self, pina::pinapod::PinaPodError> {
        pod.to_native()
    }
}
impl Initialize
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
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
        let size = ::core::mem::size_of::<InitializeZc>();
        if data.len() < size {
            return ::core::result::Result::Err(
                pina::pinapod::Diagnostic::new(
                    "Initialize",
                    pina::pinapod::PinaPodError::BufferTooSmall,
                ),
            );
        }
        let value: &InitializeZc = unsafe { &*data.as_ptr().cast::<InitializeZc>() };
        <<[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.discriminator,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("discriminator", error))?;
        ::core::result::Result::Ok(())
    }
}
const _: () = if !(::core::mem::align_of::<InitializeZc>() == 1) {
    ::core::panicking::panic(
        "assertion failed: ::core::mem::align_of::<InitializeZc>() == 1",
    )
};
impl pina::pinapod::ZcValidate for InitializeZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    const TRIVIALLY_VALID: ::core::primitive::bool = true
        && <<[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID;
    #[inline(always)]
    fn validate_ref(
        value: &Self,
    ) -> ::core::result::Result<(), pina::pinapod::PinaPodError> {
        if Self::TRIVIALLY_VALID {
            return ::core::result::Result::Ok(());
        }
        <<[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.discriminator,
        )?;
        ::core::result::Result::Ok(())
    }
}
impl pina::pinapod::PinaPod for Initialize
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{}
unsafe impl pina::pinapod::PinaPodFixed for Initialize
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    type Zc = InitializeZc;
}
unsafe impl pina::pinapod::ZcField for Initialize
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    type Pod = InitializeZc;
}
unsafe impl pina::pinapod::ZcElem for InitializeZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{}
const _: fn() = || {
    fn assert_storage<T: pina::ZcElem>() {}
    assert_storage::<InitializeZc>();
};
const _: () = {
    if !(::core::mem::align_of::<InitializeZc>() == 1) {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::align_of::<InitializeZc>() == 1",
        )
    }
    if !(::core::mem::size_of::<InitializeZc>() == InstructionDisc::BYTES + 0usize) {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::size_of::<InitializeZc>() == InstructionDisc::BYTES + 0usize",
        )
    }
};
impl Initialize {
    /// The exact number of bytes required by the `PinaPod` representation.
    pub const SIZE: usize = ::core::mem::size_of::<<Self as pina::PinaPodFixed>::Zc>();
    /// Validate `data` and return `PinaPod`'s immutable zero-copy companion.
    pub fn try_from_bytes(
        data: &[u8],
    ) -> Result<&<Self as pina::PinaPodFixed>::Zc, pina::ProgramError> {
        if data.len() != Self::SIZE
            || !<Self as pina::HasDiscriminator>::matches_discriminator(data)
        {
            return Err(pina::ProgramError::InvalidInstructionData);
        }
        let value = <Self as pina::PinaPodFixed>::read_exact(data)
            .map_err(|_| pina::ProgramError::InvalidInstructionData)?;
        <<Self as pina::PinaPodFixed>::Zc as pina::PinaValidate>::validate(value)?;
        Ok(value)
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
        let value = <Self as pina::PinaPodFixed>::initialize(
                data,
                |value| {
                    <Self as pina::HasDiscriminator>::write_discriminator(
                        &mut value.discriminator,
                    );
                    initialize(value)
                },
            )
            .map_err(|_| pina::ProgramError::InvalidInstructionData)?;
        if let Err(error) = <<Self as pina::PinaPodFixed>::Zc as pina::PinaValidate>::validate(
            value,
        ) {
            pina::__clear_zc(value);
            return Err(error);
        }
        Ok(value)
    }
}
impl pina::HasDiscriminator for Initialize {
    type Type = InstructionDisc;
    const VALUE: Self::Type = InstructionDisc::Initialize;
}
impl pina::PinaValidate for InitializeZc {
    #[inline]
    fn validate(&self) -> pina::ProgramResult {
        Ok(())
    }
}
#[pinapod(crate = pina::pinapod, no_inherent)]
pub struct FlipBit {
    #[pinapod(skip_accessor)]
    discriminator: [u8; InstructionDisc::BYTES],
    pub section_index: u8,
    pub array_index: u8,
    pub offset: u8,
    pub value: u8,
}
#[repr(C)]
pub struct FlipBitZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    discriminator: <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod,
    pub section_index: <u8 as pina::pinapod::ZcField>::Pod,
    pub array_index: <u8 as pina::pinapod::ZcField>::Pod,
    pub offset: <u8 as pina::pinapod::ZcField>::Pod,
    pub value: <u8 as pina::pinapod::ZcField>::Pod,
}
impl ::core::marker::Copy for FlipBitZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{}
impl ::core::clone::Clone for FlipBitZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    fn clone(&self) -> Self {
        *self
    }
}
impl ::core::cmp::PartialEq for FlipBitZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
{
    fn eq(&self, other: &Self) -> ::core::primitive::bool {
        true && self.discriminator == other.discriminator
            && self.section_index == other.section_index
            && self.array_index == other.array_index && self.offset == other.offset
            && self.value == other.value
    }
}
impl ::core::cmp::Eq for FlipBitZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
{}
impl ::core::hash::Hash for FlipBitZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
{
    fn hash<__State: ::core::hash::Hasher>(&self, state: &mut __State) {
        self.discriminator.hash(state);
        self.section_index.hash(state);
        self.array_index.hash(state);
        self.offset.hash(state);
        self.value.hash(state);
    }
}
impl ::core::fmt::Debug for FlipBitZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
{
    fn fmt(&self, formatter: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
        formatter
            .debug_struct("FlipBit")
            .field("discriminator", &self.discriminator)
            .field("section_index", &self.section_index)
            .field("array_index", &self.array_index)
            .field("offset", &self.offset)
            .field("value", &self.value)
            .finish()
    }
}
impl FlipBitZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; InstructionDisc::BYTES]: pina::pinapod::FromZc,
    u8: pina::pinapod::FromZc,
    u8: pina::pinapod::FromZc,
    u8: pina::pinapod::FromZc,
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
    ) -> ::core::result::Result<FlipBit, pina::pinapod::PinaPodError> {
        ::core::result::Result::Ok(FlipBit {
            discriminator: <[u8; InstructionDisc::BYTES] as pina::pinapod::FromZc>::from_zc(
                &self.discriminator,
            )?,
            section_index: <u8 as pina::pinapod::FromZc>::from_zc(&self.section_index)?,
            array_index: <u8 as pina::pinapod::FromZc>::from_zc(&self.array_index)?,
            offset: <u8 as pina::pinapod::FromZc>::from_zc(&self.offset)?,
            value: <u8 as pina::pinapod::FromZc>::from_zc(&self.value)?,
        })
    }
}
impl pina::pinapod::FromZc for FlipBit
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; InstructionDisc::BYTES]: pina::pinapod::FromZc,
    u8: pina::pinapod::FromZc,
    u8: pina::pinapod::FromZc,
    u8: pina::pinapod::FromZc,
    u8: pina::pinapod::FromZc,
{
    #[inline]
    fn from_zc(
        pod: &Self::Pod,
    ) -> ::core::result::Result<Self, pina::pinapod::PinaPodError> {
        pod.to_native()
    }
}
impl FlipBit
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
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
        let size = ::core::mem::size_of::<FlipBitZc>();
        if data.len() < size {
            return ::core::result::Result::Err(
                pina::pinapod::Diagnostic::new(
                    "FlipBit",
                    pina::pinapod::PinaPodError::BufferTooSmall,
                ),
            );
        }
        let value: &FlipBitZc = unsafe { &*data.as_ptr().cast::<FlipBitZc>() };
        <<[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.discriminator,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("discriminator", error))?;
        <<u8 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.section_index,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("section_index", error))?;
        <<u8 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.array_index,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("array_index", error))?;
        <<u8 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.offset,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("offset", error))?;
        <<u8 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.value,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("value", error))?;
        ::core::result::Result::Ok(())
    }
}
const _: () = if !(::core::mem::align_of::<FlipBitZc>() == 1) {
    ::core::panicking::panic(
        "assertion failed: ::core::mem::align_of::<FlipBitZc>() == 1",
    )
};
impl FlipBitZc {
    #[inline(always)]
    pub fn section_index(&self) -> <u8 as pina::pinapod::ZcField>::Pod {
        self.section_index
    }
    #[inline(always)]
    pub fn array_index(&self) -> <u8 as pina::pinapod::ZcField>::Pod {
        self.array_index
    }
    #[inline(always)]
    pub fn offset(&self) -> <u8 as pina::pinapod::ZcField>::Pod {
        self.offset
    }
    #[inline(always)]
    pub fn value(&self) -> <u8 as pina::pinapod::ZcField>::Pod {
        self.value
    }
}
impl pina::pinapod::ZcValidate for FlipBitZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    const TRIVIALLY_VALID: ::core::primitive::bool = true
        && <<[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID
        && <<u8 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID
        && <<u8 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID
        && <<u8 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID
        && <<u8 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID;
    #[inline(always)]
    fn validate_ref(
        value: &Self,
    ) -> ::core::result::Result<(), pina::pinapod::PinaPodError> {
        if Self::TRIVIALLY_VALID {
            return ::core::result::Result::Ok(());
        }
        <<[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.discriminator,
        )?;
        <<u8 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.section_index,
        )?;
        <<u8 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.array_index,
        )?;
        <<u8 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.offset,
        )?;
        <<u8 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.value,
        )?;
        ::core::result::Result::Ok(())
    }
}
impl pina::pinapod::PinaPod for FlipBit
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{}
unsafe impl pina::pinapod::PinaPodFixed for FlipBit
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    type Zc = FlipBitZc;
}
unsafe impl pina::pinapod::ZcField for FlipBit
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    type Pod = FlipBitZc;
}
unsafe impl pina::pinapod::ZcElem for FlipBitZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{}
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
    assert_storage::<FlipBitZc>();
};
const _: () = {
    if !(::core::mem::align_of::<FlipBitZc>() == 1) {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::align_of::<FlipBitZc>() == 1",
        )
    }
    if !(::core::mem::size_of::<FlipBitZc>()
        == InstructionDisc::BYTES + 0usize
            + ::core::mem::size_of::<::core::primitive::u8>()
            + ::core::mem::size_of::<::core::primitive::u8>()
            + ::core::mem::size_of::<::core::primitive::u8>()
            + ::core::mem::size_of::<::core::primitive::u8>())
    {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::size_of::<FlipBitZc>() ==\n    InstructionDisc::BYTES + 0usize +\n                    ::core::mem::size_of::<::core::primitive::u8>() +\n                ::core::mem::size_of::<::core::primitive::u8>() +\n            ::core::mem::size_of::<::core::primitive::u8>() +\n        ::core::mem::size_of::<::core::primitive::u8>()",
        )
    }
};
impl FlipBit {
    /// The exact number of bytes required by the `PinaPod` representation.
    pub const SIZE: usize = ::core::mem::size_of::<<Self as pina::PinaPodFixed>::Zc>();
    /// Validate `data` and return `PinaPod`'s immutable zero-copy companion.
    pub fn try_from_bytes(
        data: &[u8],
    ) -> Result<&<Self as pina::PinaPodFixed>::Zc, pina::ProgramError> {
        if data.len() != Self::SIZE
            || !<Self as pina::HasDiscriminator>::matches_discriminator(data)
        {
            return Err(pina::ProgramError::InvalidInstructionData);
        }
        let value = <Self as pina::PinaPodFixed>::read_exact(data)
            .map_err(|_| pina::ProgramError::InvalidInstructionData)?;
        <<Self as pina::PinaPodFixed>::Zc as pina::PinaValidate>::validate(value)?;
        Ok(value)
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
        let value = <Self as pina::PinaPodFixed>::initialize(
                data,
                |value| {
                    <Self as pina::HasDiscriminator>::write_discriminator(
                        &mut value.discriminator,
                    );
                    initialize(value)
                },
            )
            .map_err(|_| pina::ProgramError::InvalidInstructionData)?;
        if let Err(error) = <<Self as pina::PinaPodFixed>::Zc as pina::PinaValidate>::validate(
            value,
        ) {
            pina::__clear_zc(value);
            return Err(error);
        }
        Ok(value)
    }
}
impl pina::HasDiscriminator for FlipBit {
    type Type = InstructionDisc;
    const VALUE: Self::Type = InstructionDisc::FlipBit;
}
impl pina::PinaValidate for FlipBitZc {
    #[inline]
    fn validate(&self) -> pina::ProgramResult {
        Ok(())
    }
}
#[pinapod(crate = pina::pinapod, no_inherent)]
pub struct Transfer {
    #[pinapod(skip_accessor)]
    discriminator: [u8; InstructionDisc::BYTES],
    pub amount: PodU64,
}
#[repr(C)]
pub struct TransferZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    discriminator: <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod,
    pub amount: <PodU64 as pina::pinapod::ZcField>::Pod,
}
impl ::core::marker::Copy for TransferZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{}
impl ::core::clone::Clone for TransferZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    fn clone(&self) -> Self {
        *self
    }
}
impl ::core::cmp::PartialEq for TransferZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
    <PodU64 as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
{
    fn eq(&self, other: &Self) -> ::core::primitive::bool {
        true && self.discriminator == other.discriminator && self.amount == other.amount
    }
}
impl ::core::cmp::Eq for TransferZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
    <PodU64 as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
{}
impl ::core::hash::Hash for TransferZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
    <PodU64 as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
{
    fn hash<__State: ::core::hash::Hasher>(&self, state: &mut __State) {
        self.discriminator.hash(state);
        self.amount.hash(state);
    }
}
impl ::core::fmt::Debug for TransferZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
    <PodU64 as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
{
    fn fmt(&self, formatter: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
        formatter
            .debug_struct("Transfer")
            .field("discriminator", &self.discriminator)
            .field("amount", &self.amount)
            .finish()
    }
}
impl TransferZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; InstructionDisc::BYTES]: pina::pinapod::FromZc,
    PodU64: pina::pinapod::FromZc,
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
    ) -> ::core::result::Result<Transfer, pina::pinapod::PinaPodError> {
        ::core::result::Result::Ok(Transfer {
            discriminator: <[u8; InstructionDisc::BYTES] as pina::pinapod::FromZc>::from_zc(
                &self.discriminator,
            )?,
            amount: <PodU64 as pina::pinapod::FromZc>::from_zc(&self.amount)?,
        })
    }
}
impl pina::pinapod::FromZc for Transfer
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; InstructionDisc::BYTES]: pina::pinapod::FromZc,
    PodU64: pina::pinapod::FromZc,
{
    #[inline]
    fn from_zc(
        pod: &Self::Pod,
    ) -> ::core::result::Result<Self, pina::pinapod::PinaPodError> {
        pod.to_native()
    }
}
impl Transfer
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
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
        let size = ::core::mem::size_of::<TransferZc>();
        if data.len() < size {
            return ::core::result::Result::Err(
                pina::pinapod::Diagnostic::new(
                    "Transfer",
                    pina::pinapod::PinaPodError::BufferTooSmall,
                ),
            );
        }
        let value: &TransferZc = unsafe { &*data.as_ptr().cast::<TransferZc>() };
        <<[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.discriminator,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("discriminator", error))?;
        <<PodU64 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.amount,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("amount", error))?;
        ::core::result::Result::Ok(())
    }
}
const _: () = if !(::core::mem::align_of::<TransferZc>() == 1) {
    ::core::panicking::panic(
        "assertion failed: ::core::mem::align_of::<TransferZc>() == 1",
    )
};
impl TransferZc {
    #[inline(always)]
    pub fn amount(&self) -> &<PodU64 as pina::pinapod::ZcField>::Pod {
        &self.amount
    }
}
impl pina::pinapod::ZcValidate for TransferZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    const TRIVIALLY_VALID: ::core::primitive::bool = true
        && <<[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID
        && <<PodU64 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID;
    #[inline(always)]
    fn validate_ref(
        value: &Self,
    ) -> ::core::result::Result<(), pina::pinapod::PinaPodError> {
        if Self::TRIVIALLY_VALID {
            return ::core::result::Result::Ok(());
        }
        <<[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.discriminator,
        )?;
        <<PodU64 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.amount,
        )?;
        ::core::result::Result::Ok(())
    }
}
impl pina::pinapod::PinaPod for Transfer
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{}
unsafe impl pina::pinapod::PinaPodFixed for Transfer
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    type Zc = TransferZc;
}
unsafe impl pina::pinapod::ZcField for Transfer
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    type Pod = TransferZc;
}
unsafe impl pina::pinapod::ZcElem for TransferZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{}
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
const _: fn() = || {
    fn assert_storage<T: pina::ZcElem>() {}
    assert_storage::<TransferZc>();
};
const _: () = {
    if !(::core::mem::align_of::<TransferZc>() == 1) {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::align_of::<TransferZc>() == 1",
        )
    }
    if !(::core::mem::size_of::<TransferZc>()
        == InstructionDisc::BYTES + 0usize + ::core::mem::size_of::<pina::PodU64>())
    {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::size_of::<TransferZc>() ==\n    InstructionDisc::BYTES + 0usize + ::core::mem::size_of::<pina::PodU64>()",
        )
    }
};
impl Transfer {
    /// The exact number of bytes required by the `PinaPod` representation.
    pub const SIZE: usize = ::core::mem::size_of::<<Self as pina::PinaPodFixed>::Zc>();
    /// Validate `data` and return `PinaPod`'s immutable zero-copy companion.
    pub fn try_from_bytes(
        data: &[u8],
    ) -> Result<&<Self as pina::PinaPodFixed>::Zc, pina::ProgramError> {
        if data.len() != Self::SIZE
            || !<Self as pina::HasDiscriminator>::matches_discriminator(data)
        {
            return Err(pina::ProgramError::InvalidInstructionData);
        }
        let value = <Self as pina::PinaPodFixed>::read_exact(data)
            .map_err(|_| pina::ProgramError::InvalidInstructionData)?;
        <<Self as pina::PinaPodFixed>::Zc as pina::PinaValidate>::validate(value)?;
        Ok(value)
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
        let value = <Self as pina::PinaPodFixed>::initialize(
                data,
                |value| {
                    <Self as pina::HasDiscriminator>::write_discriminator(
                        &mut value.discriminator,
                    );
                    initialize(value)
                },
            )
            .map_err(|_| pina::ProgramError::InvalidInstructionData)?;
        if let Err(error) = <<Self as pina::PinaPodFixed>::Zc as pina::PinaValidate>::validate(
            value,
        ) {
            pina::__clear_zc(value);
            return Err(error);
        }
        Ok(value)
    }
}
impl pina::HasDiscriminator for Transfer {
    type Type = InstructionDisc;
    const VALUE: Self::Type = InstructionDisc::Transfer;
}
impl pina::PinaValidate for TransferZc {
    #[inline]
    fn validate(&self) -> pina::ProgramResult {
        Ok(())
    }
}
#[pinapod(crate = pina::pinapod, no_inherent)]
pub struct CustomTransferData {
    #[pinapod(skip_accessor)]
    discriminator: [u8; InstructionDisc::BYTES],
    pub amount: PodU64,
    pub destination: [u8; 32],
}
#[repr(C)]
pub struct CustomTransferDataZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    discriminator: <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod,
    pub amount: <PodU64 as pina::pinapod::ZcField>::Pod,
    pub destination: <[u8; 32] as pina::pinapod::ZcField>::Pod,
}
impl ::core::marker::Copy for CustomTransferDataZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{}
impl ::core::clone::Clone for CustomTransferDataZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    fn clone(&self) -> Self {
        *self
    }
}
impl ::core::cmp::PartialEq for CustomTransferDataZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
    <PodU64 as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
{
    fn eq(&self, other: &Self) -> ::core::primitive::bool {
        true && self.discriminator == other.discriminator && self.amount == other.amount
            && self.destination == other.destination
    }
}
impl ::core::cmp::Eq for CustomTransferDataZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
    <PodU64 as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
{}
impl ::core::hash::Hash for CustomTransferDataZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
    <PodU64 as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
{
    fn hash<__State: ::core::hash::Hasher>(&self, state: &mut __State) {
        self.discriminator.hash(state);
        self.amount.hash(state);
        self.destination.hash(state);
    }
}
impl ::core::fmt::Debug for CustomTransferDataZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
    <PodU64 as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
{
    fn fmt(&self, formatter: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
        formatter
            .debug_struct("CustomTransferData")
            .field("discriminator", &self.discriminator)
            .field("amount", &self.amount)
            .field("destination", &self.destination)
            .finish()
    }
}
impl CustomTransferDataZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; InstructionDisc::BYTES]: pina::pinapod::FromZc,
    PodU64: pina::pinapod::FromZc,
    [u8; 32]: pina::pinapod::FromZc,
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
    ) -> ::core::result::Result<CustomTransferData, pina::pinapod::PinaPodError> {
        ::core::result::Result::Ok(CustomTransferData {
            discriminator: <[u8; InstructionDisc::BYTES] as pina::pinapod::FromZc>::from_zc(
                &self.discriminator,
            )?,
            amount: <PodU64 as pina::pinapod::FromZc>::from_zc(&self.amount)?,
            destination: <[u8; 32] as pina::pinapod::FromZc>::from_zc(&self.destination)?,
        })
    }
}
impl pina::pinapod::FromZc for CustomTransferData
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; InstructionDisc::BYTES]: pina::pinapod::FromZc,
    PodU64: pina::pinapod::FromZc,
    [u8; 32]: pina::pinapod::FromZc,
{
    #[inline]
    fn from_zc(
        pod: &Self::Pod,
    ) -> ::core::result::Result<Self, pina::pinapod::PinaPodError> {
        pod.to_native()
    }
}
impl CustomTransferData
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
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
        let size = ::core::mem::size_of::<CustomTransferDataZc>();
        if data.len() < size {
            return ::core::result::Result::Err(
                pina::pinapod::Diagnostic::new(
                    "CustomTransferData",
                    pina::pinapod::PinaPodError::BufferTooSmall,
                ),
            );
        }
        let value: &CustomTransferDataZc = unsafe {
            &*data.as_ptr().cast::<CustomTransferDataZc>()
        };
        <<[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.discriminator,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("discriminator", error))?;
        <<PodU64 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.amount,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("amount", error))?;
        <<[u8; 32] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.destination,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("destination", error))?;
        ::core::result::Result::Ok(())
    }
}
const _: () = if !(::core::mem::align_of::<CustomTransferDataZc>() == 1) {
    ::core::panicking::panic(
        "assertion failed: ::core::mem::align_of::<CustomTransferDataZc>() == 1",
    )
};
impl CustomTransferDataZc {
    #[inline(always)]
    pub fn amount(&self) -> &<PodU64 as pina::pinapod::ZcField>::Pod {
        &self.amount
    }
    #[inline(always)]
    pub fn destination(&self) -> &<[u8; 32] as pina::pinapod::ZcField>::Pod {
        &self.destination
    }
}
impl pina::pinapod::ZcValidate for CustomTransferDataZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    const TRIVIALLY_VALID: ::core::primitive::bool = true
        && <<[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID
        && <<PodU64 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID
        && <<[u8; 32] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID;
    #[inline(always)]
    fn validate_ref(
        value: &Self,
    ) -> ::core::result::Result<(), pina::pinapod::PinaPodError> {
        if Self::TRIVIALLY_VALID {
            return ::core::result::Result::Ok(());
        }
        <<[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.discriminator,
        )?;
        <<PodU64 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.amount,
        )?;
        <<[u8; 32] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.destination,
        )?;
        ::core::result::Result::Ok(())
    }
}
impl pina::pinapod::PinaPod for CustomTransferData
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{}
unsafe impl pina::pinapod::PinaPodFixed for CustomTransferData
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    type Zc = CustomTransferDataZc;
}
unsafe impl pina::pinapod::ZcField for CustomTransferData
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    type Pod = CustomTransferDataZc;
}
unsafe impl pina::pinapod::ZcElem for CustomTransferDataZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{}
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
const _: fn([u8; 32]) -> [::core::primitive::u8; 32] = |value| value;
const _: fn() = || {
    fn assert_mapping<T: pina::ZcField<Pod = [::core::primitive::u8; 32]>>() {}
    fn assert_storage<T: pina::ZcElem>() {}
    assert_mapping::<[u8; 32]>();
    assert_storage::<[::core::primitive::u8; 32]>();
};
const _: () = {
    if !(::core::mem::align_of::<[::core::primitive::u8; 32]>() == 1) {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::align_of::<[::core::primitive::u8; 32]>() == 1",
        )
    }
};
const _: fn() = || {
    fn assert_storage<T: pina::ZcElem>() {}
    assert_storage::<CustomTransferDataZc>();
};
const _: () = {
    if !(::core::mem::align_of::<CustomTransferDataZc>() == 1) {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::align_of::<CustomTransferDataZc>() == 1",
        )
    }
    if !(::core::mem::size_of::<CustomTransferDataZc>()
        == InstructionDisc::BYTES + 0usize + ::core::mem::size_of::<pina::PodU64>()
            + ::core::mem::size_of::<[::core::primitive::u8; 32]>())
    {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::size_of::<CustomTransferDataZc>() ==\n    InstructionDisc::BYTES + 0usize + ::core::mem::size_of::<pina::PodU64>() +\n        ::core::mem::size_of::<[::core::primitive::u8; 32]>()",
        )
    }
};
impl CustomTransferData {
    /// The exact number of bytes required by the `PinaPod` representation.
    pub const SIZE: usize = ::core::mem::size_of::<<Self as pina::PinaPodFixed>::Zc>();
    /// Validate `data` and return `PinaPod`'s immutable zero-copy companion.
    pub fn try_from_bytes(
        data: &[u8],
    ) -> Result<&<Self as pina::PinaPodFixed>::Zc, pina::ProgramError> {
        if data.len() != Self::SIZE
            || !<Self as pina::HasDiscriminator>::matches_discriminator(data)
        {
            return Err(pina::ProgramError::InvalidInstructionData);
        }
        let value = <Self as pina::PinaPodFixed>::read_exact(data)
            .map_err(|_| pina::ProgramError::InvalidInstructionData)?;
        <<Self as pina::PinaPodFixed>::Zc as pina::PinaValidate>::validate(value)?;
        Ok(value)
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
        let value = <Self as pina::PinaPodFixed>::initialize(
                data,
                |value| {
                    <Self as pina::HasDiscriminator>::write_discriminator(
                        &mut value.discriminator,
                    );
                    initialize(value)
                },
            )
            .map_err(|_| pina::ProgramError::InvalidInstructionData)?;
        if let Err(error) = <<Self as pina::PinaPodFixed>::Zc as pina::PinaValidate>::validate(
            value,
        ) {
            pina::__clear_zc(value);
            return Err(error);
        }
        Ok(value)
    }
}
impl pina::HasDiscriminator for CustomTransferData {
    type Type = InstructionDisc;
    const VALUE: Self::Type = InstructionDisc::TransferData;
}
impl pina::PinaValidate for CustomTransferDataZc {
    #[inline]
    fn validate(&self) -> pina::ProgramResult {
        Ok(())
    }
}
#[pinapod(crate = pina::pinapod, no_inherent)]
pub struct ComplexInstruction {
    #[pinapod(skip_accessor)]
    discriminator: [u8; InstructionDisc::BYTES],
    pub seed: [u8; 32],
    pub amount: PodU64,
    pub bump: u8,
    pub flags: [u8; 4],
}
#[repr(C)]
pub struct ComplexInstructionZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 4]: pina::pinapod::ZcField,
    <[u8; 4] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    discriminator: <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod,
    pub seed: <[u8; 32] as pina::pinapod::ZcField>::Pod,
    pub amount: <PodU64 as pina::pinapod::ZcField>::Pod,
    pub bump: <u8 as pina::pinapod::ZcField>::Pod,
    pub flags: <[u8; 4] as pina::pinapod::ZcField>::Pod,
}
impl ::core::marker::Copy for ComplexInstructionZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 4]: pina::pinapod::ZcField,
    <[u8; 4] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{}
impl ::core::clone::Clone for ComplexInstructionZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 4]: pina::pinapod::ZcField,
    <[u8; 4] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    fn clone(&self) -> Self {
        *self
    }
}
impl ::core::cmp::PartialEq for ComplexInstructionZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 4]: pina::pinapod::ZcField,
    <[u8; 4] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
    <PodU64 as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
    <[u8; 4] as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
{
    fn eq(&self, other: &Self) -> ::core::primitive::bool {
        true && self.discriminator == other.discriminator && self.seed == other.seed
            && self.amount == other.amount && self.bump == other.bump
            && self.flags == other.flags
    }
}
impl ::core::cmp::Eq for ComplexInstructionZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 4]: pina::pinapod::ZcField,
    <[u8; 4] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
    <PodU64 as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
    <[u8; 4] as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
{}
impl ::core::hash::Hash for ComplexInstructionZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 4]: pina::pinapod::ZcField,
    <[u8; 4] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
    <PodU64 as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
    <[u8; 4] as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
{
    fn hash<__State: ::core::hash::Hasher>(&self, state: &mut __State) {
        self.discriminator.hash(state);
        self.seed.hash(state);
        self.amount.hash(state);
        self.bump.hash(state);
        self.flags.hash(state);
    }
}
impl ::core::fmt::Debug for ComplexInstructionZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 4]: pina::pinapod::ZcField,
    <[u8; 4] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
    <PodU64 as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
    <[u8; 4] as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
{
    fn fmt(&self, formatter: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
        formatter
            .debug_struct("ComplexInstruction")
            .field("discriminator", &self.discriminator)
            .field("seed", &self.seed)
            .field("amount", &self.amount)
            .field("bump", &self.bump)
            .field("flags", &self.flags)
            .finish()
    }
}
impl ComplexInstructionZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 4]: pina::pinapod::ZcField,
    <[u8; 4] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; InstructionDisc::BYTES]: pina::pinapod::FromZc,
    [u8; 32]: pina::pinapod::FromZc,
    PodU64: pina::pinapod::FromZc,
    u8: pina::pinapod::FromZc,
    [u8; 4]: pina::pinapod::FromZc,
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
    ) -> ::core::result::Result<ComplexInstruction, pina::pinapod::PinaPodError> {
        ::core::result::Result::Ok(ComplexInstruction {
            discriminator: <[u8; InstructionDisc::BYTES] as pina::pinapod::FromZc>::from_zc(
                &self.discriminator,
            )?,
            seed: <[u8; 32] as pina::pinapod::FromZc>::from_zc(&self.seed)?,
            amount: <PodU64 as pina::pinapod::FromZc>::from_zc(&self.amount)?,
            bump: <u8 as pina::pinapod::FromZc>::from_zc(&self.bump)?,
            flags: <[u8; 4] as pina::pinapod::FromZc>::from_zc(&self.flags)?,
        })
    }
}
impl pina::pinapod::FromZc for ComplexInstruction
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 4]: pina::pinapod::ZcField,
    <[u8; 4] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; InstructionDisc::BYTES]: pina::pinapod::FromZc,
    [u8; 32]: pina::pinapod::FromZc,
    PodU64: pina::pinapod::FromZc,
    u8: pina::pinapod::FromZc,
    [u8; 4]: pina::pinapod::FromZc,
{
    #[inline]
    fn from_zc(
        pod: &Self::Pod,
    ) -> ::core::result::Result<Self, pina::pinapod::PinaPodError> {
        pod.to_native()
    }
}
impl ComplexInstruction
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 4]: pina::pinapod::ZcField,
    <[u8; 4] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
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
        let size = ::core::mem::size_of::<ComplexInstructionZc>();
        if data.len() < size {
            return ::core::result::Result::Err(
                pina::pinapod::Diagnostic::new(
                    "ComplexInstruction",
                    pina::pinapod::PinaPodError::BufferTooSmall,
                ),
            );
        }
        let value: &ComplexInstructionZc = unsafe {
            &*data.as_ptr().cast::<ComplexInstructionZc>()
        };
        <<[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.discriminator,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("discriminator", error))?;
        <<[u8; 32] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.seed,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("seed", error))?;
        <<PodU64 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.amount,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("amount", error))?;
        <<u8 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.bump,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("bump", error))?;
        <<[u8; 4] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.flags,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("flags", error))?;
        ::core::result::Result::Ok(())
    }
}
const _: () = if !(::core::mem::align_of::<ComplexInstructionZc>() == 1) {
    ::core::panicking::panic(
        "assertion failed: ::core::mem::align_of::<ComplexInstructionZc>() == 1",
    )
};
impl ComplexInstructionZc {
    #[inline(always)]
    pub fn seed(&self) -> &<[u8; 32] as pina::pinapod::ZcField>::Pod {
        &self.seed
    }
    #[inline(always)]
    pub fn amount(&self) -> &<PodU64 as pina::pinapod::ZcField>::Pod {
        &self.amount
    }
    #[inline(always)]
    pub fn bump(&self) -> <u8 as pina::pinapod::ZcField>::Pod {
        self.bump
    }
    #[inline(always)]
    pub fn flags(&self) -> &<[u8; 4] as pina::pinapod::ZcField>::Pod {
        &self.flags
    }
}
impl pina::pinapod::ZcValidate for ComplexInstructionZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 4]: pina::pinapod::ZcField,
    <[u8; 4] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    const TRIVIALLY_VALID: ::core::primitive::bool = true
        && <<[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID
        && <<[u8; 32] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID
        && <<PodU64 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID
        && <<u8 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID
        && <<[u8; 4] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID;
    #[inline(always)]
    fn validate_ref(
        value: &Self,
    ) -> ::core::result::Result<(), pina::pinapod::PinaPodError> {
        if Self::TRIVIALLY_VALID {
            return ::core::result::Result::Ok(());
        }
        <<[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.discriminator,
        )?;
        <<[u8; 32] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.seed,
        )?;
        <<PodU64 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.amount,
        )?;
        <<u8 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.bump,
        )?;
        <<[u8; 4] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.flags,
        )?;
        ::core::result::Result::Ok(())
    }
}
impl pina::pinapod::PinaPod for ComplexInstruction
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 4]: pina::pinapod::ZcField,
    <[u8; 4] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{}
unsafe impl pina::pinapod::PinaPodFixed for ComplexInstruction
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 4]: pina::pinapod::ZcField,
    <[u8; 4] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    type Zc = ComplexInstructionZc;
}
unsafe impl pina::pinapod::ZcField for ComplexInstruction
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 4]: pina::pinapod::ZcField,
    <[u8; 4] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    type Pod = ComplexInstructionZc;
}
unsafe impl pina::pinapod::ZcElem for ComplexInstructionZc
where
    [u8; InstructionDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; InstructionDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 4]: pina::pinapod::ZcField,
    <[u8; 4] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{}
const _: fn([u8; 32]) -> [::core::primitive::u8; 32] = |value| value;
const _: fn() = || {
    fn assert_mapping<T: pina::ZcField<Pod = [::core::primitive::u8; 32]>>() {}
    fn assert_storage<T: pina::ZcElem>() {}
    assert_mapping::<[u8; 32]>();
    assert_storage::<[::core::primitive::u8; 32]>();
};
const _: () = {
    if !(::core::mem::align_of::<[::core::primitive::u8; 32]>() == 1) {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::align_of::<[::core::primitive::u8; 32]>() == 1",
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
const _: fn([u8; 4]) -> [::core::primitive::u8; 4] = |value| value;
const _: fn() = || {
    fn assert_mapping<T: pina::ZcField<Pod = [::core::primitive::u8; 4]>>() {}
    fn assert_storage<T: pina::ZcElem>() {}
    assert_mapping::<[u8; 4]>();
    assert_storage::<[::core::primitive::u8; 4]>();
};
const _: () = {
    if !(::core::mem::align_of::<[::core::primitive::u8; 4]>() == 1) {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::align_of::<[::core::primitive::u8; 4]>() == 1",
        )
    }
};
const _: fn() = || {
    fn assert_storage<T: pina::ZcElem>() {}
    assert_storage::<ComplexInstructionZc>();
};
const _: () = {
    if !(::core::mem::align_of::<ComplexInstructionZc>() == 1) {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::align_of::<ComplexInstructionZc>() == 1",
        )
    }
    if !(::core::mem::size_of::<ComplexInstructionZc>()
        == InstructionDisc::BYTES + 0usize
            + ::core::mem::size_of::<[::core::primitive::u8; 32]>()
            + ::core::mem::size_of::<pina::PodU64>()
            + ::core::mem::size_of::<::core::primitive::u8>()
            + ::core::mem::size_of::<[::core::primitive::u8; 4]>())
    {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::size_of::<ComplexInstructionZc>() ==\n    InstructionDisc::BYTES + 0usize +\n                    ::core::mem::size_of::<[::core::primitive::u8; 32]>() +\n                ::core::mem::size_of::<pina::PodU64>() +\n            ::core::mem::size_of::<::core::primitive::u8>() +\n        ::core::mem::size_of::<[::core::primitive::u8; 4]>()",
        )
    }
};
impl ComplexInstruction {
    /// The exact number of bytes required by the `PinaPod` representation.
    pub const SIZE: usize = ::core::mem::size_of::<<Self as pina::PinaPodFixed>::Zc>();
    /// Validate `data` and return `PinaPod`'s immutable zero-copy companion.
    pub fn try_from_bytes(
        data: &[u8],
    ) -> Result<&<Self as pina::PinaPodFixed>::Zc, pina::ProgramError> {
        if data.len() != Self::SIZE
            || !<Self as pina::HasDiscriminator>::matches_discriminator(data)
        {
            return Err(pina::ProgramError::InvalidInstructionData);
        }
        let value = <Self as pina::PinaPodFixed>::read_exact(data)
            .map_err(|_| pina::ProgramError::InvalidInstructionData)?;
        <<Self as pina::PinaPodFixed>::Zc as pina::PinaValidate>::validate(value)?;
        Ok(value)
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
        let value = <Self as pina::PinaPodFixed>::initialize(
                data,
                |value| {
                    <Self as pina::HasDiscriminator>::write_discriminator(
                        &mut value.discriminator,
                    );
                    initialize(value)
                },
            )
            .map_err(|_| pina::ProgramError::InvalidInstructionData)?;
        if let Err(error) = <<Self as pina::PinaPodFixed>::Zc as pina::PinaValidate>::validate(
            value,
        ) {
            pina::__clear_zc(value);
            return Err(error);
        }
        Ok(value)
    }
}
impl pina::HasDiscriminator for ComplexInstruction {
    type Type = InstructionDisc;
    const VALUE: Self::Type = InstructionDisc::ComplexInstruction;
}
impl pina::PinaValidate for ComplexInstructionZc {
    #[inline]
    fn validate(&self) -> pina::ProgramResult {
        Ok(())
    }
}
