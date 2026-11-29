use pina::*;
#[repr(u8)]
#[non_exhaustive]
pub enum EventDisc {
    TransferEvent = 1,
    InitializeEvent = 2,
    EmptyEvent = 3,
    AuditEvent = 4,
}
#[automatically_derived]
impl ::core::fmt::Debug for EventDisc {
    #[inline]
    fn fmt(&self, f: &mut ::core::fmt::Formatter) -> ::core::fmt::Result {
        ::core::fmt::Formatter::write_str(
            f,
            match self {
                EventDisc::TransferEvent => "TransferEvent",
                EventDisc::InitializeEvent => "InitializeEvent",
                EventDisc::EmptyEvent => "EmptyEvent",
                EventDisc::AuditEvent => "AuditEvent",
            },
        )
    }
}
#[automatically_derived]
#[doc(hidden)]
unsafe impl ::core::clone::TrivialClone for EventDisc {}
#[automatically_derived]
impl ::core::clone::Clone for EventDisc {
    #[inline]
    fn clone(&self) -> EventDisc {
        *self
    }
}
#[automatically_derived]
impl ::core::marker::Copy for EventDisc {}
#[automatically_derived]
impl ::core::marker::StructuralPartialEq for EventDisc {}
#[automatically_derived]
impl ::core::cmp::PartialEq for EventDisc {
    #[inline]
    fn eq(&self, other: &EventDisc) -> bool {
        let __self_discr = ::core::intrinsics::discriminant_value(self);
        let __arg1_discr = ::core::intrinsics::discriminant_value(other);
        __self_discr == __arg1_discr
    }
}
#[automatically_derived]
impl ::core::cmp::Eq for EventDisc {}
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
impl ::core::convert::From<EventDisc> for u8 {
    #[inline]
    fn from(enum_value: EventDisc) -> Self {
        enum_value as Self
    }
}
impl ::core::convert::TryFrom<u8> for EventDisc {
    type Error = ::pina::ProgramError;
    #[inline]
    fn try_from(number: u8) -> ::core::result::Result<Self, ::pina::ProgramError> {
        #![allow(non_upper_case_globals)]
        const __TRANSFER_EVENT: u8 = 1;
        const __INITIALIZE_EVENT: u8 = 2;
        const __EMPTY_EVENT: u8 = 3;
        const __AUDIT_EVENT: u8 = 4;
        const _: () = {
            if !(__TRANSFER_EVENT != !0) {
                {
                    ::core::panicking::panic_fmt(
                        format_args!(
                            "discriminator value for `TransferEvent` is the all-ones value reserved by Pina for the framework `Migrate` instruction; choose another value",
                        ),
                    );
                }
            }
        };
        const _: () = {
            if !(__INITIALIZE_EVENT != !0) {
                {
                    ::core::panicking::panic_fmt(
                        format_args!(
                            "discriminator value for `InitializeEvent` is the all-ones value reserved by Pina for the framework `Migrate` instruction; choose another value",
                        ),
                    );
                }
            }
        };
        const _: () = {
            if !(__EMPTY_EVENT != !0) {
                {
                    ::core::panicking::panic_fmt(
                        format_args!(
                            "discriminator value for `EmptyEvent` is the all-ones value reserved by Pina for the framework `Migrate` instruction; choose another value",
                        ),
                    );
                }
            }
        };
        const _: () = {
            if !(__AUDIT_EVENT != !0) {
                {
                    ::core::panicking::panic_fmt(
                        format_args!(
                            "discriminator value for `AuditEvent` is the all-ones value reserved by Pina for the framework `Migrate` instruction; choose another value",
                        ),
                    );
                }
            }
        };
        #[deny(unreachable_patterns)]
        match number {
            __TRANSFER_EVENT => ::core::result::Result::Ok(Self::TransferEvent),
            __INITIALIZE_EVENT => ::core::result::Result::Ok(Self::InitializeEvent),
            __EMPTY_EVENT => ::core::result::Result::Ok(Self::EmptyEvent),
            __AUDIT_EVENT => ::core::result::Result::Ok(Self::AuditEvent),
            #[allow(unreachable_patterns)]
            _ => {
                ::core::result::Result::Err(
                    ::pina::PinaProgramError::InvalidDiscriminator.into(),
                )
            }
        }
    }
}
const _: () = if !(::core::mem::size_of::<EventDisc>() == ::core::mem::size_of::<u8>()) {
    {
        ::core::panicking::panic_fmt(
            format_args!(
                "The size of the enum `EventDisc` must match the size of its primitive representation `u8`.",
            ),
        );
    }
};
impl ::pina::IntoDiscriminator for EventDisc {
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
        const __TRANSFER_EVENT: u8 = 1;
        const __INITIALIZE_EVENT: u8 = 2;
        const __EMPTY_EVENT: u8 = 3;
        const __AUDIT_EVENT: u8 = 4;
        let primitive = <u8 as ::pina::IntoDiscriminator>::discriminator_from_bytes(
            bytes,
        )?;
        let parsed = match primitive {
            __TRANSFER_EVENT => ::core::option::Option::Some(Self::TransferEvent),
            __INITIALIZE_EVENT => ::core::option::Option::Some(Self::InitializeEvent),
            __EMPTY_EVENT => ::core::option::Option::Some(Self::EmptyEvent),
            __AUDIT_EVENT => ::core::option::Option::Some(Self::AuditEvent),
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
pub struct TransferEvent {
    #[pinapod(skip_accessor)]
    discriminator: [u8; EventDisc::BYTES],
    pub from: [u8; 32],
    pub to: [u8; 32],
    pub amount: PodU64,
}
#[repr(C)]
pub struct TransferEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    discriminator: <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod,
    pub from: <[u8; 32] as pina::pinapod::ZcField>::Pod,
    pub to: <[u8; 32] as pina::pinapod::ZcField>::Pod,
    pub amount: <PodU64 as pina::pinapod::ZcField>::Pod,
}
impl ::core::marker::Copy for TransferEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{}
impl ::core::clone::Clone for TransferEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    fn clone(&self) -> Self {
        *self
    }
}
impl ::core::cmp::PartialEq for TransferEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
    <PodU64 as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
{
    fn eq(&self, other: &Self) -> ::core::primitive::bool {
        true && self.discriminator == other.discriminator && self.from == other.from
            && self.to == other.to && self.amount == other.amount
    }
}
impl ::core::cmp::Eq for TransferEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
    <PodU64 as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
{}
impl ::core::hash::Hash for TransferEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
    <PodU64 as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
{
    fn hash<__State: ::core::hash::Hasher>(&self, state: &mut __State) {
        self.discriminator.hash(state);
        self.from.hash(state);
        self.to.hash(state);
        self.amount.hash(state);
    }
}
impl ::core::fmt::Debug for TransferEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
    <PodU64 as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
{
    fn fmt(&self, formatter: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
        formatter
            .debug_struct("TransferEvent")
            .field("discriminator", &self.discriminator)
            .field("from", &self.from)
            .field("to", &self.to)
            .field("amount", &self.amount)
            .finish()
    }
}
impl TransferEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; EventDisc::BYTES]: pina::pinapod::FromZc,
    [u8; 32]: pina::pinapod::FromZc,
    [u8; 32]: pina::pinapod::FromZc,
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
    ) -> ::core::result::Result<TransferEvent, pina::pinapod::PinaPodError> {
        ::core::result::Result::Ok(TransferEvent {
            discriminator: <[u8; EventDisc::BYTES] as pina::pinapod::FromZc>::from_zc(
                &self.discriminator,
            )?,
            from: <[u8; 32] as pina::pinapod::FromZc>::from_zc(&self.from)?,
            to: <[u8; 32] as pina::pinapod::FromZc>::from_zc(&self.to)?,
            amount: <PodU64 as pina::pinapod::FromZc>::from_zc(&self.amount)?,
        })
    }
}
impl pina::pinapod::FromZc for TransferEvent
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; EventDisc::BYTES]: pina::pinapod::FromZc,
    [u8; 32]: pina::pinapod::FromZc,
    [u8; 32]: pina::pinapod::FromZc,
    PodU64: pina::pinapod::FromZc,
{
    #[inline]
    fn from_zc(
        pod: &Self::Pod,
    ) -> ::core::result::Result<Self, pina::pinapod::PinaPodError> {
        pod.to_native()
    }
}
impl TransferEvent
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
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
        let size = ::core::mem::size_of::<TransferEventZc>();
        if data.len() < size {
            return ::core::result::Result::Err(
                pina::pinapod::Diagnostic::new(
                    "TransferEvent",
                    pina::pinapod::PinaPodError::BufferTooSmall,
                ),
            );
        }
        let value: &TransferEventZc = unsafe {
            &*data.as_ptr().cast::<TransferEventZc>()
        };
        <<[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.discriminator,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("discriminator", error))?;
        <<[u8; 32] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.from,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("from", error))?;
        <<[u8; 32] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.to,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("to", error))?;
        <<PodU64 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.amount,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("amount", error))?;
        ::core::result::Result::Ok(())
    }
}
const _: () = if !(::core::mem::align_of::<TransferEventZc>() == 1) {
    ::core::panicking::panic(
        "assertion failed: ::core::mem::align_of::<TransferEventZc>() == 1",
    )
};
impl TransferEventZc {
    #[inline(always)]
    pub fn from(&self) -> &<[u8; 32] as pina::pinapod::ZcField>::Pod {
        &self.from
    }
    #[inline(always)]
    pub fn to(&self) -> &<[u8; 32] as pina::pinapod::ZcField>::Pod {
        &self.to
    }
    #[inline(always)]
    pub fn amount(&self) -> &<PodU64 as pina::pinapod::ZcField>::Pod {
        &self.amount
    }
}
impl pina::pinapod::ZcValidate for TransferEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    const TRIVIALLY_VALID: ::core::primitive::bool = true
        && <<[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID
        && <<[u8; 32] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID
        && <<[u8; 32] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID
        && <<PodU64 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID;
    #[inline(always)]
    fn validate_ref(
        value: &Self,
    ) -> ::core::result::Result<(), pina::pinapod::PinaPodError> {
        if Self::TRIVIALLY_VALID {
            return ::core::result::Result::Ok(());
        }
        <<[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.discriminator,
        )?;
        <<[u8; 32] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.from,
        )?;
        <<[u8; 32] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.to,
        )?;
        <<PodU64 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.amount,
        )?;
        ::core::result::Result::Ok(())
    }
}
impl pina::pinapod::PinaPod for TransferEvent
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{}
unsafe impl pina::pinapod::PinaPodFixed for TransferEvent
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    type Zc = TransferEventZc;
}
unsafe impl pina::pinapod::ZcField for TransferEvent
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    type Pod = TransferEventZc;
}
unsafe impl pina::pinapod::ZcElem for TransferEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; 32]: pina::pinapod::ZcField,
    <[u8; 32] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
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
const _: fn() = || {
    fn assert_storage<T: pina::ZcElem>() {}
    assert_storage::<TransferEventZc>();
};
const _: () = {
    if !(::core::mem::align_of::<TransferEventZc>() == 1) {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::align_of::<TransferEventZc>() == 1",
        )
    }
    if !(::core::mem::size_of::<TransferEventZc>()
        == EventDisc::BYTES + 0usize
            + ::core::mem::size_of::<[::core::primitive::u8; 32]>()
            + ::core::mem::size_of::<[::core::primitive::u8; 32]>()
            + ::core::mem::size_of::<pina::PodU64>())
    {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::size_of::<TransferEventZc>() ==\n    EventDisc::BYTES + 0usize +\n                ::core::mem::size_of::<[::core::primitive::u8; 32]>() +\n            ::core::mem::size_of::<[::core::primitive::u8; 32]>() +\n        ::core::mem::size_of::<pina::PodU64>()",
        )
    }
};
const _: () = if !(TransferEvent::SIZE <= pina::MAX_EVENT_RECORD_BYTES) {
    {
        ::core::panicking::panic_fmt(
            format_args!(
                "event record for TransferEvent exceeds the SBF stack budget; reduce the payload or field count",
            ),
        );
    }
};
impl TransferEvent {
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
    /// Build this event's complete record and emit it to the transaction log.
    ///
    /// This is the on-chain producer for the `Program data:` records that
    /// generated Rust, TypeScript, and Dart clients decode. The record is
    /// built through the same validated initialization contract as
    /// [`Self::initialize`], so it carries the discriminator and any schema
    /// version envelope and passes the same structural and application
    /// validation that [`Self::try_from_bytes`] enforces.
    ///
    /// Emission is a log write, so an emitted event is observable to
    /// clients but does not affect program state. Propagate the returned
    /// error with `?`: a program built without the `logs` feature cannot
    /// emit, and silently discarding the record hides that.
    ///
    /// # Errors
    ///
    /// Returns the generated invalid-data error when the record has the
    /// wrong length, the closure fails, or validation rejects the
    /// completed representation. Returns `UnsupportedSysvar` when the
    /// `logs` feature is disabled.
    pub fn emit(
        initialize: impl FnOnce(
            &mut <Self as pina::PinaPodFixed>::Zc,
        ) -> Result<(), pina::PinaPodError>,
    ) -> Result<(), pina::ProgramError> {
        let mut record = [0u8; Self::SIZE];
        let value = <Self as pina::PinaPodFixed>::initialize_zeroed(
                &mut record,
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
        let _ = value;
        pina::emit_event(&record)
    }
}
impl pina::HasDiscriminator for TransferEvent {
    type Type = EventDisc;
    const VALUE: Self::Type = EventDisc::TransferEvent;
}
impl pina::PinaValidate for TransferEventZc {
    #[inline]
    fn validate(&self) -> pina::ProgramResult {
        Ok(())
    }
}
#[pinapod(crate = pina::pinapod, no_inherent)]
pub struct InitEvent {
    #[pinapod(skip_accessor)]
    discriminator: [u8; EventDisc::BYTES],
    pub choice: u8,
}
#[repr(C)]
pub struct InitEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    discriminator: <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod,
    pub choice: <u8 as pina::pinapod::ZcField>::Pod,
}
impl ::core::marker::Copy for InitEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{}
impl ::core::clone::Clone for InitEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    fn clone(&self) -> Self {
        *self
    }
}
impl ::core::cmp::PartialEq for InitEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
{
    fn eq(&self, other: &Self) -> ::core::primitive::bool {
        true && self.discriminator == other.discriminator && self.choice == other.choice
    }
}
impl ::core::cmp::Eq for InitEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
{}
impl ::core::hash::Hash for InitEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
{
    fn hash<__State: ::core::hash::Hasher>(&self, state: &mut __State) {
        self.discriminator.hash(state);
        self.choice.hash(state);
    }
}
impl ::core::fmt::Debug for InitEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
{
    fn fmt(&self, formatter: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
        formatter
            .debug_struct("InitEvent")
            .field("discriminator", &self.discriminator)
            .field("choice", &self.choice)
            .finish()
    }
}
impl InitEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; EventDisc::BYTES]: pina::pinapod::FromZc,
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
    ) -> ::core::result::Result<InitEvent, pina::pinapod::PinaPodError> {
        ::core::result::Result::Ok(InitEvent {
            discriminator: <[u8; EventDisc::BYTES] as pina::pinapod::FromZc>::from_zc(
                &self.discriminator,
            )?,
            choice: <u8 as pina::pinapod::FromZc>::from_zc(&self.choice)?,
        })
    }
}
impl pina::pinapod::FromZc for InitEvent
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; EventDisc::BYTES]: pina::pinapod::FromZc,
    u8: pina::pinapod::FromZc,
{
    #[inline]
    fn from_zc(
        pod: &Self::Pod,
    ) -> ::core::result::Result<Self, pina::pinapod::PinaPodError> {
        pod.to_native()
    }
}
impl InitEvent
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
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
        let size = ::core::mem::size_of::<InitEventZc>();
        if data.len() < size {
            return ::core::result::Result::Err(
                pina::pinapod::Diagnostic::new(
                    "InitEvent",
                    pina::pinapod::PinaPodError::BufferTooSmall,
                ),
            );
        }
        let value: &InitEventZc = unsafe { &*data.as_ptr().cast::<InitEventZc>() };
        <<[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.discriminator,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("discriminator", error))?;
        <<u8 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.choice,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("choice", error))?;
        ::core::result::Result::Ok(())
    }
}
const _: () = if !(::core::mem::align_of::<InitEventZc>() == 1) {
    ::core::panicking::panic(
        "assertion failed: ::core::mem::align_of::<InitEventZc>() == 1",
    )
};
impl InitEventZc {
    #[inline(always)]
    pub fn choice(&self) -> <u8 as pina::pinapod::ZcField>::Pod {
        self.choice
    }
}
impl pina::pinapod::ZcValidate for InitEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    const TRIVIALLY_VALID: ::core::primitive::bool = true
        && <<[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID
        && <<u8 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID;
    #[inline(always)]
    fn validate_ref(
        value: &Self,
    ) -> ::core::result::Result<(), pina::pinapod::PinaPodError> {
        if Self::TRIVIALLY_VALID {
            return ::core::result::Result::Ok(());
        }
        <<[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.discriminator,
        )?;
        <<u8 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.choice,
        )?;
        ::core::result::Result::Ok(())
    }
}
impl pina::pinapod::PinaPod for InitEvent
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{}
unsafe impl pina::pinapod::PinaPodFixed for InitEvent
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    type Zc = InitEventZc;
}
unsafe impl pina::pinapod::ZcField for InitEvent
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    type Pod = InitEventZc;
}
unsafe impl pina::pinapod::ZcElem for InitEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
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
const _: fn() = || {
    fn assert_storage<T: pina::ZcElem>() {}
    assert_storage::<InitEventZc>();
};
const _: () = {
    if !(::core::mem::align_of::<InitEventZc>() == 1) {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::align_of::<InitEventZc>() == 1",
        )
    }
    if !(::core::mem::size_of::<InitEventZc>()
        == EventDisc::BYTES + 0usize + ::core::mem::size_of::<::core::primitive::u8>())
    {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::size_of::<InitEventZc>() ==\n    EventDisc::BYTES + 0usize +\n        ::core::mem::size_of::<::core::primitive::u8>()",
        )
    }
};
const _: () = if !(InitEvent::SIZE <= pina::MAX_EVENT_RECORD_BYTES) {
    {
        ::core::panicking::panic_fmt(
            format_args!(
                "event record for InitEvent exceeds the SBF stack budget; reduce the payload or field count",
            ),
        );
    }
};
impl InitEvent {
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
    /// Build this event's complete record and emit it to the transaction log.
    ///
    /// This is the on-chain producer for the `Program data:` records that
    /// generated Rust, TypeScript, and Dart clients decode. The record is
    /// built through the same validated initialization contract as
    /// [`Self::initialize`], so it carries the discriminator and any schema
    /// version envelope and passes the same structural and application
    /// validation that [`Self::try_from_bytes`] enforces.
    ///
    /// Emission is a log write, so an emitted event is observable to
    /// clients but does not affect program state. Propagate the returned
    /// error with `?`: a program built without the `logs` feature cannot
    /// emit, and silently discarding the record hides that.
    ///
    /// # Errors
    ///
    /// Returns the generated invalid-data error when the record has the
    /// wrong length, the closure fails, or validation rejects the
    /// completed representation. Returns `UnsupportedSysvar` when the
    /// `logs` feature is disabled.
    pub fn emit(
        initialize: impl FnOnce(
            &mut <Self as pina::PinaPodFixed>::Zc,
        ) -> Result<(), pina::PinaPodError>,
    ) -> Result<(), pina::ProgramError> {
        let mut record = [0u8; Self::SIZE];
        let value = <Self as pina::PinaPodFixed>::initialize_zeroed(
                &mut record,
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
        let _ = value;
        pina::emit_event(&record)
    }
}
impl pina::HasDiscriminator for InitEvent {
    type Type = EventDisc;
    const VALUE: Self::Type = EventDisc::InitializeEvent;
}
impl pina::PinaValidate for InitEventZc {
    #[inline]
    fn validate(&self) -> pina::ProgramResult {
        Ok(())
    }
}
#[pinapod(crate = pina::pinapod, no_inherent)]
pub struct EmptyEvent {
    #[pinapod(skip_accessor)]
    discriminator: [u8; EventDisc::BYTES],
}
#[repr(C)]
pub struct EmptyEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    discriminator: <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod,
}
impl ::core::marker::Copy for EmptyEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{}
impl ::core::clone::Clone for EmptyEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    fn clone(&self) -> Self {
        *self
    }
}
impl ::core::cmp::PartialEq for EmptyEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
{
    fn eq(&self, other: &Self) -> ::core::primitive::bool {
        true && self.discriminator == other.discriminator
    }
}
impl ::core::cmp::Eq for EmptyEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
{}
impl ::core::hash::Hash for EmptyEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
{
    fn hash<__State: ::core::hash::Hasher>(&self, state: &mut __State) {
        self.discriminator.hash(state);
    }
}
impl ::core::fmt::Debug for EmptyEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
{
    fn fmt(&self, formatter: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
        formatter
            .debug_struct("EmptyEvent")
            .field("discriminator", &self.discriminator)
            .finish()
    }
}
impl EmptyEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; EventDisc::BYTES]: pina::pinapod::FromZc,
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
    ) -> ::core::result::Result<EmptyEvent, pina::pinapod::PinaPodError> {
        ::core::result::Result::Ok(EmptyEvent {
            discriminator: <[u8; EventDisc::BYTES] as pina::pinapod::FromZc>::from_zc(
                &self.discriminator,
            )?,
        })
    }
}
impl pina::pinapod::FromZc for EmptyEvent
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; EventDisc::BYTES]: pina::pinapod::FromZc,
{
    #[inline]
    fn from_zc(
        pod: &Self::Pod,
    ) -> ::core::result::Result<Self, pina::pinapod::PinaPodError> {
        pod.to_native()
    }
}
impl EmptyEvent
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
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
        let size = ::core::mem::size_of::<EmptyEventZc>();
        if data.len() < size {
            return ::core::result::Result::Err(
                pina::pinapod::Diagnostic::new(
                    "EmptyEvent",
                    pina::pinapod::PinaPodError::BufferTooSmall,
                ),
            );
        }
        let value: &EmptyEventZc = unsafe { &*data.as_ptr().cast::<EmptyEventZc>() };
        <<[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.discriminator,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("discriminator", error))?;
        ::core::result::Result::Ok(())
    }
}
const _: () = if !(::core::mem::align_of::<EmptyEventZc>() == 1) {
    ::core::panicking::panic(
        "assertion failed: ::core::mem::align_of::<EmptyEventZc>() == 1",
    )
};
impl pina::pinapod::ZcValidate for EmptyEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    const TRIVIALLY_VALID: ::core::primitive::bool = true
        && <<[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID;
    #[inline(always)]
    fn validate_ref(
        value: &Self,
    ) -> ::core::result::Result<(), pina::pinapod::PinaPodError> {
        if Self::TRIVIALLY_VALID {
            return ::core::result::Result::Ok(());
        }
        <<[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.discriminator,
        )?;
        ::core::result::Result::Ok(())
    }
}
impl pina::pinapod::PinaPod for EmptyEvent
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{}
unsafe impl pina::pinapod::PinaPodFixed for EmptyEvent
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    type Zc = EmptyEventZc;
}
unsafe impl pina::pinapod::ZcField for EmptyEvent
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    type Pod = EmptyEventZc;
}
unsafe impl pina::pinapod::ZcElem for EmptyEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{}
const _: fn() = || {
    fn assert_storage<T: pina::ZcElem>() {}
    assert_storage::<EmptyEventZc>();
};
const _: () = {
    if !(::core::mem::align_of::<EmptyEventZc>() == 1) {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::align_of::<EmptyEventZc>() == 1",
        )
    }
    if !(::core::mem::size_of::<EmptyEventZc>() == EventDisc::BYTES + 0usize) {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::size_of::<EmptyEventZc>() == EventDisc::BYTES + 0usize",
        )
    }
};
const _: () = if !(EmptyEvent::SIZE <= pina::MAX_EVENT_RECORD_BYTES) {
    {
        ::core::panicking::panic_fmt(
            format_args!(
                "event record for EmptyEvent exceeds the SBF stack budget; reduce the payload or field count",
            ),
        );
    }
};
impl EmptyEvent {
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
    /// Build this event's complete record and emit it to the transaction log.
    ///
    /// This is the on-chain producer for the `Program data:` records that
    /// generated Rust, TypeScript, and Dart clients decode. The record is
    /// built through the same validated initialization contract as
    /// [`Self::initialize`], so it carries the discriminator and any schema
    /// version envelope and passes the same structural and application
    /// validation that [`Self::try_from_bytes`] enforces.
    ///
    /// Emission is a log write, so an emitted event is observable to
    /// clients but does not affect program state. Propagate the returned
    /// error with `?`: a program built without the `logs` feature cannot
    /// emit, and silently discarding the record hides that.
    ///
    /// # Errors
    ///
    /// Returns the generated invalid-data error when the record has the
    /// wrong length, the closure fails, or validation rejects the
    /// completed representation. Returns `UnsupportedSysvar` when the
    /// `logs` feature is disabled.
    pub fn emit(
        initialize: impl FnOnce(
            &mut <Self as pina::PinaPodFixed>::Zc,
        ) -> Result<(), pina::PinaPodError>,
    ) -> Result<(), pina::ProgramError> {
        let mut record = [0u8; Self::SIZE];
        let value = <Self as pina::PinaPodFixed>::initialize_zeroed(
                &mut record,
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
        let _ = value;
        pina::emit_event(&record)
    }
}
impl pina::HasDiscriminator for EmptyEvent {
    type Type = EventDisc;
    const VALUE: Self::Type = EventDisc::EmptyEvent;
}
impl pina::PinaValidate for EmptyEventZc {
    #[inline]
    fn validate(&self) -> pina::ProgramResult {
        Ok(())
    }
}
#[pinapod(crate = pina::pinapod, no_inherent)]
pub struct AuditEvent {
    #[pinapod(skip_accessor)]
    discriminator: [u8; EventDisc::BYTES],
    pub action: u8,
    pub timestamp: PodU64,
}
#[automatically_derived]
impl ::core::fmt::Debug for AuditEvent {
    #[inline]
    fn fmt(&self, f: &mut ::core::fmt::Formatter) -> ::core::fmt::Result {
        ::core::fmt::Formatter::debug_struct_field3_finish(
            f,
            "AuditEvent",
            "discriminator",
            &self.discriminator,
            "action",
            &self.action,
            "timestamp",
            &&self.timestamp,
        )
    }
}
#[repr(C)]
pub struct AuditEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    discriminator: <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod,
    pub action: <u8 as pina::pinapod::ZcField>::Pod,
    pub timestamp: <PodU64 as pina::pinapod::ZcField>::Pod,
}
impl ::core::marker::Copy for AuditEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{}
impl ::core::clone::Clone for AuditEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    fn clone(&self) -> Self {
        *self
    }
}
impl ::core::cmp::PartialEq for AuditEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
    <PodU64 as pina::pinapod::ZcField>::Pod: ::core::cmp::PartialEq,
{
    fn eq(&self, other: &Self) -> ::core::primitive::bool {
        true && self.discriminator == other.discriminator && self.action == other.action
            && self.timestamp == other.timestamp
    }
}
impl ::core::cmp::Eq for AuditEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
    <PodU64 as pina::pinapod::ZcField>::Pod: ::core::cmp::Eq,
{}
impl ::core::hash::Hash for AuditEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
    <PodU64 as pina::pinapod::ZcField>::Pod: ::core::hash::Hash,
{
    fn hash<__State: ::core::hash::Hasher>(&self, state: &mut __State) {
        self.discriminator.hash(state);
        self.action.hash(state);
        self.timestamp.hash(state);
    }
}
impl ::core::fmt::Debug for AuditEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
    <u8 as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
    <PodU64 as pina::pinapod::ZcField>::Pod: ::core::fmt::Debug,
{
    fn fmt(&self, formatter: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
        formatter
            .debug_struct("AuditEvent")
            .field("discriminator", &self.discriminator)
            .field("action", &self.action)
            .field("timestamp", &self.timestamp)
            .finish()
    }
}
impl AuditEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; EventDisc::BYTES]: pina::pinapod::FromZc,
    u8: pina::pinapod::FromZc,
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
    ) -> ::core::result::Result<AuditEvent, pina::pinapod::PinaPodError> {
        ::core::result::Result::Ok(AuditEvent {
            discriminator: <[u8; EventDisc::BYTES] as pina::pinapod::FromZc>::from_zc(
                &self.discriminator,
            )?,
            action: <u8 as pina::pinapod::FromZc>::from_zc(&self.action)?,
            timestamp: <PodU64 as pina::pinapod::FromZc>::from_zc(&self.timestamp)?,
        })
    }
}
impl pina::pinapod::FromZc for AuditEvent
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    [u8; EventDisc::BYTES]: pina::pinapod::FromZc,
    u8: pina::pinapod::FromZc,
    PodU64: pina::pinapod::FromZc,
{
    #[inline]
    fn from_zc(
        pod: &Self::Pod,
    ) -> ::core::result::Result<Self, pina::pinapod::PinaPodError> {
        pod.to_native()
    }
}
impl AuditEvent
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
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
        let size = ::core::mem::size_of::<AuditEventZc>();
        if data.len() < size {
            return ::core::result::Result::Err(
                pina::pinapod::Diagnostic::new(
                    "AuditEvent",
                    pina::pinapod::PinaPodError::BufferTooSmall,
                ),
            );
        }
        let value: &AuditEventZc = unsafe { &*data.as_ptr().cast::<AuditEventZc>() };
        <<[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.discriminator,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("discriminator", error))?;
        <<u8 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.action,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("action", error))?;
        <<PodU64 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
                &value.timestamp,
            )
            .map_err(|error| pina::pinapod::Diagnostic::new("timestamp", error))?;
        ::core::result::Result::Ok(())
    }
}
const _: () = if !(::core::mem::align_of::<AuditEventZc>() == 1) {
    ::core::panicking::panic(
        "assertion failed: ::core::mem::align_of::<AuditEventZc>() == 1",
    )
};
impl AuditEventZc {
    #[inline(always)]
    pub fn action(&self) -> <u8 as pina::pinapod::ZcField>::Pod {
        self.action
    }
    #[inline(always)]
    pub fn timestamp(&self) -> &<PodU64 as pina::pinapod::ZcField>::Pod {
        &self.timestamp
    }
}
impl pina::pinapod::ZcValidate for AuditEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    const TRIVIALLY_VALID: ::core::primitive::bool = true
        && <<[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID
        && <<u8 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID
        && <<PodU64 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::TRIVIALLY_VALID;
    #[inline(always)]
    fn validate_ref(
        value: &Self,
    ) -> ::core::result::Result<(), pina::pinapod::PinaPodError> {
        if Self::TRIVIALLY_VALID {
            return ::core::result::Result::Ok(());
        }
        <<[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.discriminator,
        )?;
        <<u8 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.action,
        )?;
        <<PodU64 as pina::pinapod::ZcField>::Pod as pina::pinapod::ZcValidate>::validate_ref(
            &value.timestamp,
        )?;
        ::core::result::Result::Ok(())
    }
}
impl pina::pinapod::PinaPod for AuditEvent
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{}
unsafe impl pina::pinapod::PinaPodFixed for AuditEvent
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    type Zc = AuditEventZc;
}
unsafe impl pina::pinapod::ZcField for AuditEvent
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
{
    type Pod = AuditEventZc;
}
unsafe impl pina::pinapod::ZcElem for AuditEventZc
where
    [u8; EventDisc::BYTES]: pina::pinapod::ZcField,
    <[u8; EventDisc::BYTES] as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    u8: pina::pinapod::ZcField,
    <u8 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
    PodU64: pina::pinapod::ZcField,
    <PodU64 as pina::pinapod::ZcField>::Pod: pina::pinapod::ZcElem,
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
    assert_storage::<AuditEventZc>();
};
const _: () = {
    if !(::core::mem::align_of::<AuditEventZc>() == 1) {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::align_of::<AuditEventZc>() == 1",
        )
    }
    if !(::core::mem::size_of::<AuditEventZc>()
        == EventDisc::BYTES + 0usize + ::core::mem::size_of::<::core::primitive::u8>()
            + ::core::mem::size_of::<pina::PodU64>())
    {
        ::core::panicking::panic(
            "assertion failed: ::core::mem::size_of::<AuditEventZc>() ==\n    EventDisc::BYTES + 0usize +\n            ::core::mem::size_of::<::core::primitive::u8>() +\n        ::core::mem::size_of::<pina::PodU64>()",
        )
    }
};
const _: () = if !(AuditEvent::SIZE <= pina::MAX_EVENT_RECORD_BYTES) {
    {
        ::core::panicking::panic_fmt(
            format_args!(
                "event record for AuditEvent exceeds the SBF stack budget; reduce the payload or field count",
            ),
        );
    }
};
impl AuditEvent {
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
    /// Build this event's complete record and emit it to the transaction log.
    ///
    /// This is the on-chain producer for the `Program data:` records that
    /// generated Rust, TypeScript, and Dart clients decode. The record is
    /// built through the same validated initialization contract as
    /// [`Self::initialize`], so it carries the discriminator and any schema
    /// version envelope and passes the same structural and application
    /// validation that [`Self::try_from_bytes`] enforces.
    ///
    /// Emission is a log write, so an emitted event is observable to
    /// clients but does not affect program state. Propagate the returned
    /// error with `?`: a program built without the `logs` feature cannot
    /// emit, and silently discarding the record hides that.
    ///
    /// # Errors
    ///
    /// Returns the generated invalid-data error when the record has the
    /// wrong length, the closure fails, or validation rejects the
    /// completed representation. Returns `UnsupportedSysvar` when the
    /// `logs` feature is disabled.
    pub fn emit(
        initialize: impl FnOnce(
            &mut <Self as pina::PinaPodFixed>::Zc,
        ) -> Result<(), pina::PinaPodError>,
    ) -> Result<(), pina::ProgramError> {
        let mut record = [0u8; Self::SIZE];
        let value = <Self as pina::PinaPodFixed>::initialize_zeroed(
                &mut record,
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
        let _ = value;
        pina::emit_event(&record)
    }
}
impl pina::HasDiscriminator for AuditEvent {
    type Type = EventDisc;
    const VALUE: Self::Type = EventDisc::AuditEvent;
}
impl pina::PinaValidate for AuditEventZc {
    #[inline]
    fn validate(&self) -> pina::ProgramResult {
        Ok(())
    }
}
