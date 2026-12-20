use pina::*;
#[repr(u8)]
#[non_exhaustive]
pub enum CounterInstruction {
    Initialize = 0,
    Increment = 1,
}
#[automatically_derived]
#[doc(hidden)]
unsafe impl ::core::clone::TrivialClone for CounterInstruction {}
#[automatically_derived]
impl ::core::clone::Clone for CounterInstruction {
    #[inline]
    fn clone(&self) -> CounterInstruction {
        *self
    }
}
#[automatically_derived]
impl ::core::marker::Copy for CounterInstruction {}
#[automatically_derived]
impl ::core::marker::StructuralPartialEq for CounterInstruction {}
#[automatically_derived]
impl ::core::cmp::PartialEq for CounterInstruction {
    #[inline]
    fn eq(&self, other: &CounterInstruction) -> bool {
        let __self_discr = ::core::intrinsics::discriminant_value(self);
        let __arg1_discr = ::core::intrinsics::discriminant_value(other);
        __self_discr == __arg1_discr
    }
}
#[automatically_derived]
impl ::core::cmp::Eq for CounterInstruction {}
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
impl ::core::convert::From<CounterInstruction> for u8 {
    #[inline]
    fn from(enum_value: CounterInstruction) -> Self {
        enum_value as Self
    }
}
impl ::core::convert::TryFrom<u8> for CounterInstruction {
    type Error = ::pina::ProgramError;
    #[inline]
    fn try_from(number: u8) -> ::core::result::Result<Self, ::pina::ProgramError> {
        #![allow(non_upper_case_globals)]
        const __INITIALIZE: u8 = 0;
        const __INCREMENT: u8 = 1;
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
            if !(__INCREMENT != !0) {
                {
                    ::core::panicking::panic_fmt(
                        format_args!(
                            "discriminator value for `Increment` is the all-ones value reserved by Pina for the framework `Migrate` instruction; choose another value",
                        ),
                    );
                }
            }
        };
        #[deny(unreachable_patterns)]
        match number {
            __INITIALIZE => ::core::result::Result::Ok(Self::Initialize),
            __INCREMENT => ::core::result::Result::Ok(Self::Increment),
            #[allow(unreachable_patterns)]
            _ => {
                ::core::result::Result::Err(
                    ::pina::PinaProgramError::InvalidDiscriminator.into(),
                )
            }
        }
    }
}
const _: () = if !(::core::mem::size_of::<CounterInstruction>()
    == ::core::mem::size_of::<u8>())
{
    {
        ::core::panicking::panic_fmt(
            format_args!(
                "The size of the enum `CounterInstruction` must match the size of its primitive representation\n\t\t\t\t`u8`.",
            ),
        );
    }
};
impl ::pina::IntoDiscriminator for CounterInstruction {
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
#[allow(clippy::large_stack_frames)]
impl CounterInstruction {
    /// Upper bound on the accounts this program reads in one instruction.
    ///
    /// Derived from every instruction's declared `ACCOUNT_BOUND` and
    /// saturated at the entrypoint's account array, so a variant that
    /// declares an unbounded trailing slice cannot inflate the cap.
    ///
    /// This is the count a program declares, not a security boundary. Passing
    /// it to `nostd_entrypoint_legacy!` would size the runtime's account array to
    /// exactly the widest instruction, and the loader *skips* any account
    /// beyond that array instead of failing, so `finish_exact` would no longer
    /// see — or reject — an extra trailing account. Pass
    /// [`Self::ENTRYPOINT_ACCOUNT_CAPACITY`] to bound the legacy array safely.
    pub const MAX_INSTRUCTION_ACCOUNTS: usize = {
        const fn maximum(values: [usize; 2]) -> usize {
            let mut index = 0;
            let mut highest = 0;
            while index < values.len() {
                if values[index] > highest {
                    highest = values[index];
                }
                index += 1;
            }
            highest
        }
        const fn clamp(value: usize, limit: usize) -> usize {
            if value > limit { limit } else { value }
        }
        clamp(
            maximum([
                {
                    const fn __pina_account_bound<'a, T>() -> usize
                    where
                        T: ::pina::ParseAccounts<'a>,
                    {
                        <T as ::pina::ParseAccounts<'a>>::ACCOUNT_BOUND
                    }
                    __pina_account_bound::<'static, InitializeAccounts>()
                },
                {
                    const fn __pina_account_bound<'a, T>() -> usize
                    where
                        T: ::pina::ParseAccounts<'a>,
                    {
                        <T as ::pina::ParseAccounts<'a>>::ACCOUNT_BOUND
                    }
                    __pina_account_bound::<'static, IncrementAccounts>()
                },
            ]),
            ::pina::pinocchio::MAX_TX_ACCOUNTS,
        )
    };
    /// The account-array size to pass to `nostd_entrypoint_legacy!` as its
    /// second argument: one slot more than any route can accept, or the
    /// transaction maximum when a route accepts any number of accounts.
    ///
    /// Each route contributes its accounts struct's `ACCOUNT_LIMIT`, not its
    /// declared `ACCOUNT_BOUND`: a `#[pina(remaining)]` slice, directly or in
    /// a nested account group, and a hand-written parser that declares no
    /// limit all make it the transaction maximum, so such a route sees every
    /// account it is sent.
    ///
    /// Pinocchio's legacy deserializer walks accounts five at a time, so an
    /// array of five or fewer slots drops that loop and shrinks the deployed
    /// program. A larger bounded array keeps the loop and adds one that
    /// skips accounts past the array, so it grows the program; measure
    /// before passing a capacity above five.
    ///
    /// The loader skips accounts beyond the legacy entrypoint's array rather
    /// than rejecting them, and the spare slot is what keeps a smaller array
    /// safe: every instruction whose accounts struct ends with
    /// `finish_exact` still sees the first extra account and rejects it
    /// with `TooManyAccountKeys`, exactly as it would with the full array.
    /// Accounts past the spare slot are never
    /// materialized, so the one observable difference is precedence: a
    /// writable account whose duplicate sits past the spare slot fails with
    /// `TooManyAccountKeys` instead of `DuplicateMutableAccount`.
    ///
    /// A program with a hand-written router, or one that reads accounts
    /// outside its routed accounts structs, must size its array itself.
    pub const ENTRYPOINT_ACCOUNT_CAPACITY: usize = {
        const fn maximum(values: [usize; 2]) -> usize {
            let mut index = 0;
            let mut highest = 0;
            while index < values.len() {
                if values[index] > highest {
                    highest = values[index];
                }
                index += 1;
            }
            highest
        }
        let highest = maximum([
            {
                const fn __pina_account_limit<'a, T>() -> usize
                where
                    T: ::pina::ParseAccounts<'a>,
                {
                    <T as ::pina::ParseAccounts<'a>>::ACCOUNT_LIMIT
                }
                __pina_account_limit::<'static, InitializeAccounts>()
            },
            {
                const fn __pina_account_limit<'a, T>() -> usize
                where
                    T: ::pina::ParseAccounts<'a>,
                {
                    <T as ::pina::ParseAccounts<'a>>::ACCOUNT_LIMIT
                }
                __pina_account_limit::<'static, IncrementAccounts>()
            },
        ]);
        if highest >= ::pina::pinocchio::MAX_TX_ACCOUNTS {
            ::pina::pinocchio::MAX_TX_ACCOUNTS
        } else {
            highest + 1
        }
    };
    /**Dispatches one instruction to its accounts struct.

Pass this to `nostd_entrypoint!` as `nostd_entrypoint!(CounterInstruction::process_instruction, CounterInstruction::ENTRYPOINT_ACCOUNT_CAPACITY)`. Program-specific behavior beyond routing belongs in each accounts struct's `ProcessAccountInfos::process`.*/
    #[inline(always)]
    pub fn process_instruction(
        program_id: &::pina::Address,
        accounts: &mut [::pina::AccountView],
        data: &[u8],
    ) -> ::pina::ProgramResult {
        if ::pina::pinocchio::hint::unlikely(program_id.ne(&ID)) {
            return ::core::result::Result::Err(::pina::ProgramError::IncorrectProgramId);
        }
        let __pina_disc = <u8 as ::pina::IntoDiscriminator>::discriminator_from_bytes(
            data,
        )?;
        const __PINA_DISC_0: u8 = CounterInstruction::Initialize as u8;
        const __PINA_DISC_1: u8 = CounterInstruction::Increment as u8;
        match __pina_disc {
            __PINA_DISC_0 => {
                let __pina_accounts = <InitializeAccounts as ::core::convert::TryFrom<
                    (&::pina::Address, &mut [::pina::AccountView]),
                >>::try_from((program_id, accounts))?;
                <InitializeAccounts as ::pina::ProcessAccountInfos>::process(
                    __pina_accounts,
                    data,
                )
            }
            __PINA_DISC_1 => {
                let __pina_accounts = <IncrementAccounts as ::core::convert::TryFrom<
                    (&::pina::Address, &mut [::pina::AccountView]),
                >>::try_from((program_id, accounts))?;
                <IncrementAccounts as ::pina::ProcessAccountInfos>::process(
                    __pina_accounts,
                    data,
                )
            }
            _ => {
                ::pina::__log_remap_custom_error(
                    ::pina::PinaProgramError::InvalidDiscriminator as u32,
                );
                ::core::result::Result::Err(::pina::ProgramError::InvalidInstructionData)
            }
        }
    }
    /// The legacy dispatch-first router behind
    /// `dispatch_entrypoint_legacy!`: validates the configured program
    /// ID policy and discriminator, then parses only the routed
    /// struct's accounts from the loader's input.
    #[doc(hidden)]
    #[inline(always)]
    pub fn __dispatch(
        input: ::pina::EntrypointInput,
        program_id: &::pina::Address,
        data: &[u8],
    ) -> u64 {
        const SHARED_WALK: bool = false;
        const SHARED_ERROR: bool = false;
        if ::pina::pinocchio::hint::unlikely(program_id.ne(&ID)) {
            return ::pina::__error_to_u64(::pina::ProgramError::IncorrectProgramId);
        }
        let __pina_disc = match <u8 as ::pina::IntoDiscriminator>::discriminator_from_bytes(
            data,
        ) {
            ::core::result::Result::Ok(disc) => disc,
            ::core::result::Result::Err(err) => return ::pina::__error_to_u64(err),
        };
        const __PINA_DISC_0: u8 = CounterInstruction::Initialize as u8;
        const __PINA_DISC_1: u8 = CounterInstruction::Increment as u8;
        match __pina_disc {
            __PINA_DISC_0 => {
                const LIMIT: usize = {
                    const fn __pina_account_limit<'a, T>() -> usize
                    where
                        T: ::pina::ParseAccounts<'a>,
                    {
                        <T as ::pina::ParseAccounts<'a>>::ACCOUNT_LIMIT
                    }
                    __pina_account_limit::<'static, InitializeAccounts>()
                };
                const MINIMUM: usize = {
                    const fn __pina_account_minimum<'a, T>() -> usize
                    where
                        T: ::pina::ParseAccounts<'a>,
                    {
                        <T as ::pina::ParseAccounts<'a>>::ACCOUNT_MINIMUM
                    }
                    __pina_account_minimum::<'static, InitializeAccounts>()
                };
                const SLOTS: usize = if LIMIT <= ::pina::pinocchio::MAX_TX_ACCOUNTS {
                    LIMIT
                } else {
                    CounterInstruction::ENTRYPOINT_ACCOUNT_CAPACITY
                };
                const MODE: u8 = if LIMIT > ::pina::pinocchio::MAX_TX_ACCOUNTS {
                    ::pina::ROUTE_UNBOUNDED
                } else if MINIMUM == LIMIT {
                    ::pina::ROUTE_EXACT
                } else {
                    ::pina::ROUTE_BOUNDED
                };
                const USE_PRECHECKED: bool = SHARED_WALK && MODE == ::pina::ROUTE_EXACT
                    && SLOTS <= 64
                    && <InitializeAccounts as ::pina::TryFromAccountInfos>::__USES_DERIVED_ROUTE
                    && {
                        const fn __pina_simple_mut_64<'a, T>() -> bool
                        where
                            T: ::pina::ParseAccounts<'a>,
                        {
                            let layout = <T as ::pina::ParseAccounts<'a>>::ALIAS_LAYOUT;
                            layout.static_layout && layout.is_simple_mut_64()
                        }
                        __pina_simple_mut_64::<'static, InitializeAccounts>()
                    };
                const MUT_MASK: u64 = if USE_PRECHECKED {
                    const fn __pina_mut_mask<'a, T>() -> u64
                    where
                        T: ::pina::ParseAccounts<'a>,
                    {
                        <T as ::pina::ParseAccounts<'a>>::ALIAS_LAYOUT.mut_mask[0]
                    }
                    __pina_mut_mask::<'static, InitializeAccounts>()
                } else {
                    0
                };
                let mut slots = [const {
                    ::core::mem::MaybeUninit::<::pina::AccountView>::uninit()
                }; SLOTS];
                let __pina_accounts = if const { USE_PRECHECKED } {
                    let route = match input
                        .parse_exact_route_with_mut::<
                            SLOTS,
                            SHARED_WALK,
                            MUT_MASK,
                        >(&mut slots)
                    {
                        ::core::result::Result::Ok(route) => route,
                        ::core::result::Result::Err(status) => return status,
                    };
                    match <InitializeAccounts as ::pina::TryFromAccountInfos>::__try_from_prechecked_route(
                        program_id,
                        route,
                    ) {
                        ::core::result::Result::Ok(accounts) => accounts,
                        ::core::result::Result::Err(err) => {
                            return ::pina::__error_to_u64(err);
                        }
                    }
                } else {
                    let route = match input
                        .parse_route::<SLOTS, MODE, SHARED_WALK>(&mut slots)
                    {
                        ::core::result::Result::Ok(route) => route,
                        ::core::result::Result::Err(err) => {
                            return ::pina::__error_to_u64(err);
                        }
                    };
                    let parsed = if const {
                        <InitializeAccounts as ::pina::TryFromAccountInfos>::__USES_DERIVED_ROUTE
                    } {
                        <InitializeAccounts as ::pina::TryFromAccountInfos>::try_from_route(
                            program_id,
                            route,
                        )
                    } else {
                        <InitializeAccounts as ::core::convert::TryFrom<
                            (&::pina::Address, &mut [::pina::AccountView]),
                        >>::try_from((program_id, route.into_accounts()))
                    };
                    match parsed {
                        ::core::result::Result::Ok(accounts) => accounts,
                        ::core::result::Result::Err(err) => {
                            return ::pina::__error_to_u64(err);
                        }
                    }
                };
                ::pina::__result_to_u64::<
                    SHARED_ERROR,
                >(
                    <InitializeAccounts as ::pina::ProcessAccountInfos>::process(
                        __pina_accounts,
                        data,
                    ),
                )
            }
            __PINA_DISC_1 => {
                const LIMIT: usize = {
                    const fn __pina_account_limit<'a, T>() -> usize
                    where
                        T: ::pina::ParseAccounts<'a>,
                    {
                        <T as ::pina::ParseAccounts<'a>>::ACCOUNT_LIMIT
                    }
                    __pina_account_limit::<'static, IncrementAccounts>()
                };
                const MINIMUM: usize = {
                    const fn __pina_account_minimum<'a, T>() -> usize
                    where
                        T: ::pina::ParseAccounts<'a>,
                    {
                        <T as ::pina::ParseAccounts<'a>>::ACCOUNT_MINIMUM
                    }
                    __pina_account_minimum::<'static, IncrementAccounts>()
                };
                const SLOTS: usize = if LIMIT <= ::pina::pinocchio::MAX_TX_ACCOUNTS {
                    LIMIT
                } else {
                    CounterInstruction::ENTRYPOINT_ACCOUNT_CAPACITY
                };
                const MODE: u8 = if LIMIT > ::pina::pinocchio::MAX_TX_ACCOUNTS {
                    ::pina::ROUTE_UNBOUNDED
                } else if MINIMUM == LIMIT {
                    ::pina::ROUTE_EXACT
                } else {
                    ::pina::ROUTE_BOUNDED
                };
                const USE_PRECHECKED: bool = SHARED_WALK && MODE == ::pina::ROUTE_EXACT
                    && SLOTS <= 64
                    && <IncrementAccounts as ::pina::TryFromAccountInfos>::__USES_DERIVED_ROUTE
                    && {
                        const fn __pina_simple_mut_64<'a, T>() -> bool
                        where
                            T: ::pina::ParseAccounts<'a>,
                        {
                            let layout = <T as ::pina::ParseAccounts<'a>>::ALIAS_LAYOUT;
                            layout.static_layout && layout.is_simple_mut_64()
                        }
                        __pina_simple_mut_64::<'static, IncrementAccounts>()
                    };
                const MUT_MASK: u64 = if USE_PRECHECKED {
                    const fn __pina_mut_mask<'a, T>() -> u64
                    where
                        T: ::pina::ParseAccounts<'a>,
                    {
                        <T as ::pina::ParseAccounts<'a>>::ALIAS_LAYOUT.mut_mask[0]
                    }
                    __pina_mut_mask::<'static, IncrementAccounts>()
                } else {
                    0
                };
                let mut slots = [const {
                    ::core::mem::MaybeUninit::<::pina::AccountView>::uninit()
                }; SLOTS];
                let __pina_accounts = if const { USE_PRECHECKED } {
                    let route = match input
                        .parse_exact_route_with_mut::<
                            SLOTS,
                            SHARED_WALK,
                            MUT_MASK,
                        >(&mut slots)
                    {
                        ::core::result::Result::Ok(route) => route,
                        ::core::result::Result::Err(status) => return status,
                    };
                    match <IncrementAccounts as ::pina::TryFromAccountInfos>::__try_from_prechecked_route(
                        program_id,
                        route,
                    ) {
                        ::core::result::Result::Ok(accounts) => accounts,
                        ::core::result::Result::Err(err) => {
                            return ::pina::__error_to_u64(err);
                        }
                    }
                } else {
                    let route = match input
                        .parse_route::<SLOTS, MODE, SHARED_WALK>(&mut slots)
                    {
                        ::core::result::Result::Ok(route) => route,
                        ::core::result::Result::Err(err) => {
                            return ::pina::__error_to_u64(err);
                        }
                    };
                    let parsed = if const {
                        <IncrementAccounts as ::pina::TryFromAccountInfos>::__USES_DERIVED_ROUTE
                    } {
                        <IncrementAccounts as ::pina::TryFromAccountInfos>::try_from_route(
                            program_id,
                            route,
                        )
                    } else {
                        <IncrementAccounts as ::core::convert::TryFrom<
                            (&::pina::Address, &mut [::pina::AccountView]),
                        >>::try_from((program_id, route.into_accounts()))
                    };
                    match parsed {
                        ::core::result::Result::Ok(accounts) => accounts,
                        ::core::result::Result::Err(err) => {
                            return ::pina::__error_to_u64(err);
                        }
                    }
                };
                ::pina::__result_to_u64::<
                    SHARED_ERROR,
                >(
                    <IncrementAccounts as ::pina::ProcessAccountInfos>::process(
                        __pina_accounts,
                        data,
                    ),
                )
            }
            _ => {
                ::pina::__log_remap_custom_error(
                    ::pina::PinaProgramError::InvalidDiscriminator as u32,
                );
                ::pina::__error_to_u64(::pina::ProgramError::InvalidInstructionData)
            }
        }
    }
    /// The SIMD-0449 dispatch-first router behind
    /// `dispatch_entrypoint!`: validates the configured program ID
    /// policy and discriminator, then slices the routed struct's
    /// accounts directly from the loader's account-pointer table.
    #[doc(hidden)]
    #[inline(always)]
    pub fn __dispatch_direct<'a>(
        input: ::pina::DirectEntrypointInput<'a>,
        program_id: &'a ::pina::Address,
        data: &'a [u8],
    ) -> u64 {
        const SHARED_WALK: bool = false;
        const SHARED_ERROR: bool = false;
        if ::pina::pinocchio::hint::unlikely(program_id.ne(&ID)) {
            return ::pina::__error_to_u64(::pina::ProgramError::IncorrectProgramId);
        }
        let __pina_disc = match <u8 as ::pina::IntoDiscriminator>::discriminator_from_bytes(
            data,
        ) {
            ::core::result::Result::Ok(disc) => disc,
            ::core::result::Result::Err(err) => return ::pina::__error_to_u64(err),
        };
        const __PINA_DISC_0: u8 = CounterInstruction::Initialize as u8;
        const __PINA_DISC_1: u8 = CounterInstruction::Increment as u8;
        match __pina_disc {
            __PINA_DISC_0 => {
                const LIMIT: usize = {
                    const fn __pina_account_limit<'a, T>() -> usize
                    where
                        T: ::pina::ParseAccounts<'a>,
                    {
                        <T as ::pina::ParseAccounts<'a>>::ACCOUNT_LIMIT
                    }
                    __pina_account_limit::<'static, InitializeAccounts>()
                };
                const MINIMUM: usize = {
                    const fn __pina_account_minimum<'a, T>() -> usize
                    where
                        T: ::pina::ParseAccounts<'a>,
                    {
                        <T as ::pina::ParseAccounts<'a>>::ACCOUNT_MINIMUM
                    }
                    __pina_account_minimum::<'static, InitializeAccounts>()
                };
                const SLOTS: usize = if LIMIT <= ::pina::pinocchio::MAX_TX_ACCOUNTS {
                    LIMIT
                } else {
                    CounterInstruction::ENTRYPOINT_ACCOUNT_CAPACITY
                };
                const MODE: u8 = if LIMIT > ::pina::pinocchio::MAX_TX_ACCOUNTS {
                    ::pina::ROUTE_UNBOUNDED
                } else if MINIMUM == LIMIT {
                    ::pina::ROUTE_EXACT
                } else {
                    ::pina::ROUTE_BOUNDED
                };
                const USE_PRECHECKED: bool = MODE == ::pina::ROUTE_EXACT && SLOTS <= 64
                    && <InitializeAccounts as ::pina::TryFromAccountInfos>::__USES_DERIVED_ROUTE
                    && {
                        const fn __pina_simple_mut_64<'a, T>() -> bool
                        where
                            T: ::pina::ParseAccounts<'a>,
                        {
                            let layout = <T as ::pina::ParseAccounts<'a>>::ALIAS_LAYOUT;
                            layout.static_layout && layout.is_simple_mut_64()
                        }
                        __pina_simple_mut_64::<'static, InitializeAccounts>()
                    };
                const MUT_MASK: u64 = if USE_PRECHECKED {
                    const fn __pina_mut_mask<'a, T>() -> u64
                    where
                        T: ::pina::ParseAccounts<'a>,
                    {
                        <T as ::pina::ParseAccounts<'a>>::ALIAS_LAYOUT.mut_mask[0]
                    }
                    __pina_mut_mask::<'static, InitializeAccounts>()
                } else {
                    0
                };
                const NEEDS_DUP_CHECK: bool = <InitializeAccounts as ::pina::TryFromAccountInfos>::__USES_DERIVED_ROUTE
                    && {
                        const fn __pina_needs_dup_check<'a, T>() -> bool
                        where
                            T: ::pina::ParseAccounts<'a>,
                        {
                            let layout = <T as ::pina::ParseAccounts<'a>>::ALIAS_LAYOUT;
                            !layout.static_layout || layout.needs_alias_check()
                        }
                        __pina_needs_dup_check::<'static, InitializeAccounts>()
                    };
                let mut __pina_single = ::core::mem::MaybeUninit::<
                    ::pina::AccountView,
                >::uninit();
                let __pina_accounts = if const { USE_PRECHECKED } {
                    let route = match input
                        .parse_exact_route_with_mut::<
                            SLOTS,
                            SHARED_WALK,
                            MUT_MASK,
                        >(&mut __pina_single)
                    {
                        ::core::result::Result::Ok(route) => route,
                        ::core::result::Result::Err(status) => return status,
                    };
                    match <InitializeAccounts as ::pina::TryFromAccountInfos>::__try_from_prechecked_route(
                        program_id,
                        route,
                    ) {
                        ::core::result::Result::Ok(accounts) => accounts,
                        ::core::result::Result::Err(err) => {
                            return ::pina::__error_to_u64(err);
                        }
                    }
                } else {
                    let route = match input
                        .parse_route::<SLOTS, MODE, NEEDS_DUP_CHECK, SHARED_WALK>()
                    {
                        ::core::result::Result::Ok(route) => route,
                        ::core::result::Result::Err(err) => {
                            return ::pina::__error_to_u64(err);
                        }
                    };
                    let parsed = if const {
                        <InitializeAccounts as ::pina::TryFromAccountInfos>::__USES_DERIVED_ROUTE
                    } {
                        <InitializeAccounts as ::pina::TryFromAccountInfos>::try_from_route(
                            program_id,
                            route,
                        )
                    } else {
                        <InitializeAccounts as ::core::convert::TryFrom<
                            (&::pina::Address, &mut [::pina::AccountView]),
                        >>::try_from((program_id, route.into_accounts()))
                    };
                    match parsed {
                        ::core::result::Result::Ok(accounts) => accounts,
                        ::core::result::Result::Err(err) => {
                            return ::pina::__error_to_u64(err);
                        }
                    }
                };
                ::pina::__result_to_u64::<
                    SHARED_ERROR,
                >(
                    <InitializeAccounts as ::pina::ProcessAccountInfos>::process(
                        __pina_accounts,
                        data,
                    ),
                )
            }
            __PINA_DISC_1 => {
                const LIMIT: usize = {
                    const fn __pina_account_limit<'a, T>() -> usize
                    where
                        T: ::pina::ParseAccounts<'a>,
                    {
                        <T as ::pina::ParseAccounts<'a>>::ACCOUNT_LIMIT
                    }
                    __pina_account_limit::<'static, IncrementAccounts>()
                };
                const MINIMUM: usize = {
                    const fn __pina_account_minimum<'a, T>() -> usize
                    where
                        T: ::pina::ParseAccounts<'a>,
                    {
                        <T as ::pina::ParseAccounts<'a>>::ACCOUNT_MINIMUM
                    }
                    __pina_account_minimum::<'static, IncrementAccounts>()
                };
                const SLOTS: usize = if LIMIT <= ::pina::pinocchio::MAX_TX_ACCOUNTS {
                    LIMIT
                } else {
                    CounterInstruction::ENTRYPOINT_ACCOUNT_CAPACITY
                };
                const MODE: u8 = if LIMIT > ::pina::pinocchio::MAX_TX_ACCOUNTS {
                    ::pina::ROUTE_UNBOUNDED
                } else if MINIMUM == LIMIT {
                    ::pina::ROUTE_EXACT
                } else {
                    ::pina::ROUTE_BOUNDED
                };
                const USE_PRECHECKED: bool = MODE == ::pina::ROUTE_EXACT && SLOTS <= 64
                    && <IncrementAccounts as ::pina::TryFromAccountInfos>::__USES_DERIVED_ROUTE
                    && {
                        const fn __pina_simple_mut_64<'a, T>() -> bool
                        where
                            T: ::pina::ParseAccounts<'a>,
                        {
                            let layout = <T as ::pina::ParseAccounts<'a>>::ALIAS_LAYOUT;
                            layout.static_layout && layout.is_simple_mut_64()
                        }
                        __pina_simple_mut_64::<'static, IncrementAccounts>()
                    };
                const MUT_MASK: u64 = if USE_PRECHECKED {
                    const fn __pina_mut_mask<'a, T>() -> u64
                    where
                        T: ::pina::ParseAccounts<'a>,
                    {
                        <T as ::pina::ParseAccounts<'a>>::ALIAS_LAYOUT.mut_mask[0]
                    }
                    __pina_mut_mask::<'static, IncrementAccounts>()
                } else {
                    0
                };
                const NEEDS_DUP_CHECK: bool = <IncrementAccounts as ::pina::TryFromAccountInfos>::__USES_DERIVED_ROUTE
                    && {
                        const fn __pina_needs_dup_check<'a, T>() -> bool
                        where
                            T: ::pina::ParseAccounts<'a>,
                        {
                            let layout = <T as ::pina::ParseAccounts<'a>>::ALIAS_LAYOUT;
                            !layout.static_layout || layout.needs_alias_check()
                        }
                        __pina_needs_dup_check::<'static, IncrementAccounts>()
                    };
                let mut __pina_single = ::core::mem::MaybeUninit::<
                    ::pina::AccountView,
                >::uninit();
                let __pina_accounts = if const { USE_PRECHECKED } {
                    let route = match input
                        .parse_exact_route_with_mut::<
                            SLOTS,
                            SHARED_WALK,
                            MUT_MASK,
                        >(&mut __pina_single)
                    {
                        ::core::result::Result::Ok(route) => route,
                        ::core::result::Result::Err(status) => return status,
                    };
                    match <IncrementAccounts as ::pina::TryFromAccountInfos>::__try_from_prechecked_route(
                        program_id,
                        route,
                    ) {
                        ::core::result::Result::Ok(accounts) => accounts,
                        ::core::result::Result::Err(err) => {
                            return ::pina::__error_to_u64(err);
                        }
                    }
                } else {
                    let route = match input
                        .parse_route::<SLOTS, MODE, NEEDS_DUP_CHECK, SHARED_WALK>()
                    {
                        ::core::result::Result::Ok(route) => route,
                        ::core::result::Result::Err(err) => {
                            return ::pina::__error_to_u64(err);
                        }
                    };
                    let parsed = if const {
                        <IncrementAccounts as ::pina::TryFromAccountInfos>::__USES_DERIVED_ROUTE
                    } {
                        <IncrementAccounts as ::pina::TryFromAccountInfos>::try_from_route(
                            program_id,
                            route,
                        )
                    } else {
                        <IncrementAccounts as ::core::convert::TryFrom<
                            (&::pina::Address, &mut [::pina::AccountView]),
                        >>::try_from((program_id, route.into_accounts()))
                    };
                    match parsed {
                        ::core::result::Result::Ok(accounts) => accounts,
                        ::core::result::Result::Err(err) => {
                            return ::pina::__error_to_u64(err);
                        }
                    }
                };
                ::pina::__result_to_u64::<
                    SHARED_ERROR,
                >(
                    <IncrementAccounts as ::pina::ProcessAccountInfos>::process(
                        __pina_accounts,
                        data,
                    ),
                )
            }
            _ => {
                ::pina::__log_remap_custom_error(
                    ::pina::PinaProgramError::InvalidDiscriminator as u32,
                );
                ::pina::__error_to_u64(::pina::ProgramError::InvalidInstructionData)
            }
        }
    }
}
#[repr(u8)]
#[non_exhaustive]
pub enum OverrideInstruction {
    Routed = 0,
    Untouched = 1,
}
#[automatically_derived]
#[doc(hidden)]
unsafe impl ::core::clone::TrivialClone for OverrideInstruction {}
#[automatically_derived]
impl ::core::clone::Clone for OverrideInstruction {
    #[inline]
    fn clone(&self) -> OverrideInstruction {
        *self
    }
}
#[automatically_derived]
impl ::core::marker::Copy for OverrideInstruction {}
#[automatically_derived]
impl ::core::marker::StructuralPartialEq for OverrideInstruction {}
#[automatically_derived]
impl ::core::cmp::PartialEq for OverrideInstruction {
    #[inline]
    fn eq(&self, other: &OverrideInstruction) -> bool {
        let __self_discr = ::core::intrinsics::discriminant_value(self);
        let __arg1_discr = ::core::intrinsics::discriminant_value(other);
        __self_discr == __arg1_discr
    }
}
#[automatically_derived]
impl ::core::cmp::Eq for OverrideInstruction {}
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
impl ::core::convert::From<OverrideInstruction> for u8 {
    #[inline]
    fn from(enum_value: OverrideInstruction) -> Self {
        enum_value as Self
    }
}
impl ::core::convert::TryFrom<u8> for OverrideInstruction {
    type Error = ::pina::ProgramError;
    #[inline]
    fn try_from(number: u8) -> ::core::result::Result<Self, ::pina::ProgramError> {
        #![allow(non_upper_case_globals)]
        const __ROUTED: u8 = 0;
        const __UNTOUCHED: u8 = 1;
        const _: () = {
            if !(__ROUTED != !0) {
                {
                    ::core::panicking::panic_fmt(
                        format_args!(
                            "discriminator value for `Routed` is the all-ones value reserved by Pina for the framework `Migrate` instruction; choose another value",
                        ),
                    );
                }
            }
        };
        const _: () = {
            if !(__UNTOUCHED != !0) {
                {
                    ::core::panicking::panic_fmt(
                        format_args!(
                            "discriminator value for `Untouched` is the all-ones value reserved by Pina for the framework `Migrate` instruction; choose another value",
                        ),
                    );
                }
            }
        };
        #[deny(unreachable_patterns)]
        match number {
            __ROUTED => ::core::result::Result::Ok(Self::Routed),
            __UNTOUCHED => ::core::result::Result::Ok(Self::Untouched),
            #[allow(unreachable_patterns)]
            _ => {
                ::core::result::Result::Err(
                    ::pina::PinaProgramError::InvalidDiscriminator.into(),
                )
            }
        }
    }
}
const _: () = if !(::core::mem::size_of::<OverrideInstruction>()
    == ::core::mem::size_of::<u8>())
{
    {
        ::core::panicking::panic_fmt(
            format_args!(
                "The size of the enum `OverrideInstruction` must match the size of its primitive representation\n\t\t\t\t`u8`.",
            ),
        );
    }
};
impl ::pina::IntoDiscriminator for OverrideInstruction {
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
#[allow(clippy::large_stack_frames)]
impl OverrideInstruction {
    /// Upper bound on the accounts this program reads in one instruction.
    ///
    /// Derived from every instruction's declared `ACCOUNT_BOUND` and
    /// saturated at the entrypoint's account array, so a variant that
    /// declares an unbounded trailing slice cannot inflate the cap.
    ///
    /// This is the count a program declares, not a security boundary. Passing
    /// it to `nostd_entrypoint_legacy!` would size the runtime's account array to
    /// exactly the widest instruction, and the loader *skips* any account
    /// beyond that array instead of failing, so `finish_exact` would no longer
    /// see — or reject — an extra trailing account. Pass
    /// [`Self::ENTRYPOINT_ACCOUNT_CAPACITY`] to bound the legacy array safely.
    pub const MAX_INSTRUCTION_ACCOUNTS: usize = {
        const fn maximum(values: [usize; 2]) -> usize {
            let mut index = 0;
            let mut highest = 0;
            while index < values.len() {
                if values[index] > highest {
                    highest = values[index];
                }
                index += 1;
            }
            highest
        }
        const fn clamp(value: usize, limit: usize) -> usize {
            if value > limit { limit } else { value }
        }
        clamp(
            maximum([
                {
                    const fn __pina_account_bound<'a, T>() -> usize
                    where
                        T: ::pina::ParseAccounts<'a>,
                    {
                        <T as ::pina::ParseAccounts<'a>>::ACCOUNT_BOUND
                    }
                    __pina_account_bound::<'static, IncrementAccounts>()
                },
                {
                    const fn __pina_account_bound<'a, T>() -> usize
                    where
                        T: ::pina::ParseAccounts<'a>,
                    {
                        <T as ::pina::ParseAccounts<'a>>::ACCOUNT_BOUND
                    }
                    __pina_account_bound::<'static, UntouchedAccounts>()
                },
            ]),
            ::pina::pinocchio::MAX_TX_ACCOUNTS,
        )
    };
    /// The account-array size to pass to `nostd_entrypoint_legacy!` as its
    /// second argument: one slot more than any route can accept, or the
    /// transaction maximum when a route accepts any number of accounts.
    ///
    /// Each route contributes its accounts struct's `ACCOUNT_LIMIT`, not its
    /// declared `ACCOUNT_BOUND`: a `#[pina(remaining)]` slice, directly or in
    /// a nested account group, and a hand-written parser that declares no
    /// limit all make it the transaction maximum, so such a route sees every
    /// account it is sent.
    ///
    /// Pinocchio's legacy deserializer walks accounts five at a time, so an
    /// array of five or fewer slots drops that loop and shrinks the deployed
    /// program. A larger bounded array keeps the loop and adds one that
    /// skips accounts past the array, so it grows the program; measure
    /// before passing a capacity above five.
    ///
    /// The loader skips accounts beyond the legacy entrypoint's array rather
    /// than rejecting them, and the spare slot is what keeps a smaller array
    /// safe: every instruction whose accounts struct ends with
    /// `finish_exact` still sees the first extra account and rejects it
    /// with `TooManyAccountKeys`, exactly as it would with the full array.
    /// Accounts past the spare slot are never
    /// materialized, so the one observable difference is precedence: a
    /// writable account whose duplicate sits past the spare slot fails with
    /// `TooManyAccountKeys` instead of `DuplicateMutableAccount`.
    ///
    /// A program with a hand-written router, or one that reads accounts
    /// outside its routed accounts structs, must size its array itself.
    pub const ENTRYPOINT_ACCOUNT_CAPACITY: usize = {
        const fn maximum(values: [usize; 2]) -> usize {
            let mut index = 0;
            let mut highest = 0;
            while index < values.len() {
                if values[index] > highest {
                    highest = values[index];
                }
                index += 1;
            }
            highest
        }
        let highest = maximum([
            {
                const fn __pina_account_limit<'a, T>() -> usize
                where
                    T: ::pina::ParseAccounts<'a>,
                {
                    <T as ::pina::ParseAccounts<'a>>::ACCOUNT_LIMIT
                }
                __pina_account_limit::<'static, IncrementAccounts>()
            },
            {
                const fn __pina_account_limit<'a, T>() -> usize
                where
                    T: ::pina::ParseAccounts<'a>,
                {
                    <T as ::pina::ParseAccounts<'a>>::ACCOUNT_LIMIT
                }
                __pina_account_limit::<'static, UntouchedAccounts>()
            },
        ]);
        if highest >= ::pina::pinocchio::MAX_TX_ACCOUNTS {
            ::pina::pinocchio::MAX_TX_ACCOUNTS
        } else {
            highest + 1
        }
    };
    /**Dispatches one instruction to its accounts struct.

Pass this to `nostd_entrypoint!` as `nostd_entrypoint!(OverrideInstruction::process_instruction, OverrideInstruction::ENTRYPOINT_ACCOUNT_CAPACITY)`. Program-specific behavior beyond routing belongs in each accounts struct's `ProcessAccountInfos::process`.*/
    #[inline(always)]
    pub fn process_instruction(
        program_id: &::pina::Address,
        accounts: &mut [::pina::AccountView],
        data: &[u8],
    ) -> ::pina::ProgramResult {
        if ::pina::pinocchio::hint::unlikely(program_id.ne(&ID)) {
            return ::core::result::Result::Err(::pina::ProgramError::IncorrectProgramId);
        }
        let __pina_disc = <u8 as ::pina::IntoDiscriminator>::discriminator_from_bytes(
            data,
        )?;
        const __PINA_DISC_0: u8 = OverrideInstruction::Routed as u8;
        const __PINA_DISC_1: u8 = OverrideInstruction::Untouched as u8;
        match __pina_disc {
            __PINA_DISC_0 => {
                let __pina_accounts = <IncrementAccounts as ::core::convert::TryFrom<
                    (&::pina::Address, &mut [::pina::AccountView]),
                >>::try_from((program_id, accounts))?;
                <IncrementAccounts as ::pina::ProcessAccountInfos>::process(
                    __pina_accounts,
                    data,
                )
            }
            __PINA_DISC_1 => {
                let __pina_accounts = <UntouchedAccounts as ::core::convert::TryFrom<
                    (&::pina::Address, &mut [::pina::AccountView]),
                >>::try_from((program_id, accounts))?;
                <UntouchedAccounts as ::pina::ProcessAccountInfos>::process(
                    __pina_accounts,
                    data,
                )
            }
            _ => {
                ::pina::__log_remap_custom_error(
                    ::pina::PinaProgramError::InvalidDiscriminator as u32,
                );
                ::core::result::Result::Err(::pina::ProgramError::InvalidInstructionData)
            }
        }
    }
    /// The legacy dispatch-first router behind
    /// `dispatch_entrypoint_legacy!`: validates the configured program
    /// ID policy and discriminator, then parses only the routed
    /// struct's accounts from the loader's input.
    #[doc(hidden)]
    #[inline(always)]
    pub fn __dispatch(
        input: ::pina::EntrypointInput,
        program_id: &::pina::Address,
        data: &[u8],
    ) -> u64 {
        const SHARED_WALK: bool = false;
        const SHARED_ERROR: bool = false;
        if ::pina::pinocchio::hint::unlikely(program_id.ne(&ID)) {
            return ::pina::__error_to_u64(::pina::ProgramError::IncorrectProgramId);
        }
        let __pina_disc = match <u8 as ::pina::IntoDiscriminator>::discriminator_from_bytes(
            data,
        ) {
            ::core::result::Result::Ok(disc) => disc,
            ::core::result::Result::Err(err) => return ::pina::__error_to_u64(err),
        };
        const __PINA_DISC_0: u8 = OverrideInstruction::Routed as u8;
        const __PINA_DISC_1: u8 = OverrideInstruction::Untouched as u8;
        match __pina_disc {
            __PINA_DISC_0 => {
                const LIMIT: usize = {
                    const fn __pina_account_limit<'a, T>() -> usize
                    where
                        T: ::pina::ParseAccounts<'a>,
                    {
                        <T as ::pina::ParseAccounts<'a>>::ACCOUNT_LIMIT
                    }
                    __pina_account_limit::<'static, IncrementAccounts>()
                };
                const MINIMUM: usize = {
                    const fn __pina_account_minimum<'a, T>() -> usize
                    where
                        T: ::pina::ParseAccounts<'a>,
                    {
                        <T as ::pina::ParseAccounts<'a>>::ACCOUNT_MINIMUM
                    }
                    __pina_account_minimum::<'static, IncrementAccounts>()
                };
                const SLOTS: usize = if LIMIT <= ::pina::pinocchio::MAX_TX_ACCOUNTS {
                    LIMIT
                } else {
                    OverrideInstruction::ENTRYPOINT_ACCOUNT_CAPACITY
                };
                const MODE: u8 = if LIMIT > ::pina::pinocchio::MAX_TX_ACCOUNTS {
                    ::pina::ROUTE_UNBOUNDED
                } else if MINIMUM == LIMIT {
                    ::pina::ROUTE_EXACT
                } else {
                    ::pina::ROUTE_BOUNDED
                };
                const USE_PRECHECKED: bool = SHARED_WALK && MODE == ::pina::ROUTE_EXACT
                    && SLOTS <= 64
                    && <IncrementAccounts as ::pina::TryFromAccountInfos>::__USES_DERIVED_ROUTE
                    && {
                        const fn __pina_simple_mut_64<'a, T>() -> bool
                        where
                            T: ::pina::ParseAccounts<'a>,
                        {
                            let layout = <T as ::pina::ParseAccounts<'a>>::ALIAS_LAYOUT;
                            layout.static_layout && layout.is_simple_mut_64()
                        }
                        __pina_simple_mut_64::<'static, IncrementAccounts>()
                    };
                const MUT_MASK: u64 = if USE_PRECHECKED {
                    const fn __pina_mut_mask<'a, T>() -> u64
                    where
                        T: ::pina::ParseAccounts<'a>,
                    {
                        <T as ::pina::ParseAccounts<'a>>::ALIAS_LAYOUT.mut_mask[0]
                    }
                    __pina_mut_mask::<'static, IncrementAccounts>()
                } else {
                    0
                };
                let mut slots = [const {
                    ::core::mem::MaybeUninit::<::pina::AccountView>::uninit()
                }; SLOTS];
                let __pina_accounts = if const { USE_PRECHECKED } {
                    let route = match input
                        .parse_exact_route_with_mut::<
                            SLOTS,
                            SHARED_WALK,
                            MUT_MASK,
                        >(&mut slots)
                    {
                        ::core::result::Result::Ok(route) => route,
                        ::core::result::Result::Err(status) => return status,
                    };
                    match <IncrementAccounts as ::pina::TryFromAccountInfos>::__try_from_prechecked_route(
                        program_id,
                        route,
                    ) {
                        ::core::result::Result::Ok(accounts) => accounts,
                        ::core::result::Result::Err(err) => {
                            return ::pina::__error_to_u64(err);
                        }
                    }
                } else {
                    let route = match input
                        .parse_route::<SLOTS, MODE, SHARED_WALK>(&mut slots)
                    {
                        ::core::result::Result::Ok(route) => route,
                        ::core::result::Result::Err(err) => {
                            return ::pina::__error_to_u64(err);
                        }
                    };
                    let parsed = if const {
                        <IncrementAccounts as ::pina::TryFromAccountInfos>::__USES_DERIVED_ROUTE
                    } {
                        <IncrementAccounts as ::pina::TryFromAccountInfos>::try_from_route(
                            program_id,
                            route,
                        )
                    } else {
                        <IncrementAccounts as ::core::convert::TryFrom<
                            (&::pina::Address, &mut [::pina::AccountView]),
                        >>::try_from((program_id, route.into_accounts()))
                    };
                    match parsed {
                        ::core::result::Result::Ok(accounts) => accounts,
                        ::core::result::Result::Err(err) => {
                            return ::pina::__error_to_u64(err);
                        }
                    }
                };
                ::pina::__result_to_u64::<
                    SHARED_ERROR,
                >(
                    <IncrementAccounts as ::pina::ProcessAccountInfos>::process(
                        __pina_accounts,
                        data,
                    ),
                )
            }
            __PINA_DISC_1 => {
                const LIMIT: usize = {
                    const fn __pina_account_limit<'a, T>() -> usize
                    where
                        T: ::pina::ParseAccounts<'a>,
                    {
                        <T as ::pina::ParseAccounts<'a>>::ACCOUNT_LIMIT
                    }
                    __pina_account_limit::<'static, UntouchedAccounts>()
                };
                const MINIMUM: usize = {
                    const fn __pina_account_minimum<'a, T>() -> usize
                    where
                        T: ::pina::ParseAccounts<'a>,
                    {
                        <T as ::pina::ParseAccounts<'a>>::ACCOUNT_MINIMUM
                    }
                    __pina_account_minimum::<'static, UntouchedAccounts>()
                };
                const SLOTS: usize = if LIMIT <= ::pina::pinocchio::MAX_TX_ACCOUNTS {
                    LIMIT
                } else {
                    OverrideInstruction::ENTRYPOINT_ACCOUNT_CAPACITY
                };
                const MODE: u8 = if LIMIT > ::pina::pinocchio::MAX_TX_ACCOUNTS {
                    ::pina::ROUTE_UNBOUNDED
                } else if MINIMUM == LIMIT {
                    ::pina::ROUTE_EXACT
                } else {
                    ::pina::ROUTE_BOUNDED
                };
                const USE_PRECHECKED: bool = SHARED_WALK && MODE == ::pina::ROUTE_EXACT
                    && SLOTS <= 64
                    && <UntouchedAccounts as ::pina::TryFromAccountInfos>::__USES_DERIVED_ROUTE
                    && {
                        const fn __pina_simple_mut_64<'a, T>() -> bool
                        where
                            T: ::pina::ParseAccounts<'a>,
                        {
                            let layout = <T as ::pina::ParseAccounts<'a>>::ALIAS_LAYOUT;
                            layout.static_layout && layout.is_simple_mut_64()
                        }
                        __pina_simple_mut_64::<'static, UntouchedAccounts>()
                    };
                const MUT_MASK: u64 = if USE_PRECHECKED {
                    const fn __pina_mut_mask<'a, T>() -> u64
                    where
                        T: ::pina::ParseAccounts<'a>,
                    {
                        <T as ::pina::ParseAccounts<'a>>::ALIAS_LAYOUT.mut_mask[0]
                    }
                    __pina_mut_mask::<'static, UntouchedAccounts>()
                } else {
                    0
                };
                let mut slots = [const {
                    ::core::mem::MaybeUninit::<::pina::AccountView>::uninit()
                }; SLOTS];
                let __pina_accounts = if const { USE_PRECHECKED } {
                    let route = match input
                        .parse_exact_route_with_mut::<
                            SLOTS,
                            SHARED_WALK,
                            MUT_MASK,
                        >(&mut slots)
                    {
                        ::core::result::Result::Ok(route) => route,
                        ::core::result::Result::Err(status) => return status,
                    };
                    match <UntouchedAccounts as ::pina::TryFromAccountInfos>::__try_from_prechecked_route(
                        program_id,
                        route,
                    ) {
                        ::core::result::Result::Ok(accounts) => accounts,
                        ::core::result::Result::Err(err) => {
                            return ::pina::__error_to_u64(err);
                        }
                    }
                } else {
                    let route = match input
                        .parse_route::<SLOTS, MODE, SHARED_WALK>(&mut slots)
                    {
                        ::core::result::Result::Ok(route) => route,
                        ::core::result::Result::Err(err) => {
                            return ::pina::__error_to_u64(err);
                        }
                    };
                    let parsed = if const {
                        <UntouchedAccounts as ::pina::TryFromAccountInfos>::__USES_DERIVED_ROUTE
                    } {
                        <UntouchedAccounts as ::pina::TryFromAccountInfos>::try_from_route(
                            program_id,
                            route,
                        )
                    } else {
                        <UntouchedAccounts as ::core::convert::TryFrom<
                            (&::pina::Address, &mut [::pina::AccountView]),
                        >>::try_from((program_id, route.into_accounts()))
                    };
                    match parsed {
                        ::core::result::Result::Ok(accounts) => accounts,
                        ::core::result::Result::Err(err) => {
                            return ::pina::__error_to_u64(err);
                        }
                    }
                };
                ::pina::__result_to_u64::<
                    SHARED_ERROR,
                >(
                    <UntouchedAccounts as ::pina::ProcessAccountInfos>::process(
                        __pina_accounts,
                        data,
                    ),
                )
            }
            _ => {
                ::pina::__log_remap_custom_error(
                    ::pina::PinaProgramError::InvalidDiscriminator as u32,
                );
                ::pina::__error_to_u64(::pina::ProgramError::InvalidInstructionData)
            }
        }
    }
    /// The SIMD-0449 dispatch-first router behind
    /// `dispatch_entrypoint!`: validates the configured program ID
    /// policy and discriminator, then slices the routed struct's
    /// accounts directly from the loader's account-pointer table.
    #[doc(hidden)]
    #[inline(always)]
    pub fn __dispatch_direct<'a>(
        input: ::pina::DirectEntrypointInput<'a>,
        program_id: &'a ::pina::Address,
        data: &'a [u8],
    ) -> u64 {
        const SHARED_WALK: bool = false;
        const SHARED_ERROR: bool = false;
        if ::pina::pinocchio::hint::unlikely(program_id.ne(&ID)) {
            return ::pina::__error_to_u64(::pina::ProgramError::IncorrectProgramId);
        }
        let __pina_disc = match <u8 as ::pina::IntoDiscriminator>::discriminator_from_bytes(
            data,
        ) {
            ::core::result::Result::Ok(disc) => disc,
            ::core::result::Result::Err(err) => return ::pina::__error_to_u64(err),
        };
        const __PINA_DISC_0: u8 = OverrideInstruction::Routed as u8;
        const __PINA_DISC_1: u8 = OverrideInstruction::Untouched as u8;
        match __pina_disc {
            __PINA_DISC_0 => {
                const LIMIT: usize = {
                    const fn __pina_account_limit<'a, T>() -> usize
                    where
                        T: ::pina::ParseAccounts<'a>,
                    {
                        <T as ::pina::ParseAccounts<'a>>::ACCOUNT_LIMIT
                    }
                    __pina_account_limit::<'static, IncrementAccounts>()
                };
                const MINIMUM: usize = {
                    const fn __pina_account_minimum<'a, T>() -> usize
                    where
                        T: ::pina::ParseAccounts<'a>,
                    {
                        <T as ::pina::ParseAccounts<'a>>::ACCOUNT_MINIMUM
                    }
                    __pina_account_minimum::<'static, IncrementAccounts>()
                };
                const SLOTS: usize = if LIMIT <= ::pina::pinocchio::MAX_TX_ACCOUNTS {
                    LIMIT
                } else {
                    OverrideInstruction::ENTRYPOINT_ACCOUNT_CAPACITY
                };
                const MODE: u8 = if LIMIT > ::pina::pinocchio::MAX_TX_ACCOUNTS {
                    ::pina::ROUTE_UNBOUNDED
                } else if MINIMUM == LIMIT {
                    ::pina::ROUTE_EXACT
                } else {
                    ::pina::ROUTE_BOUNDED
                };
                const USE_PRECHECKED: bool = MODE == ::pina::ROUTE_EXACT && SLOTS <= 64
                    && <IncrementAccounts as ::pina::TryFromAccountInfos>::__USES_DERIVED_ROUTE
                    && {
                        const fn __pina_simple_mut_64<'a, T>() -> bool
                        where
                            T: ::pina::ParseAccounts<'a>,
                        {
                            let layout = <T as ::pina::ParseAccounts<'a>>::ALIAS_LAYOUT;
                            layout.static_layout && layout.is_simple_mut_64()
                        }
                        __pina_simple_mut_64::<'static, IncrementAccounts>()
                    };
                const MUT_MASK: u64 = if USE_PRECHECKED {
                    const fn __pina_mut_mask<'a, T>() -> u64
                    where
                        T: ::pina::ParseAccounts<'a>,
                    {
                        <T as ::pina::ParseAccounts<'a>>::ALIAS_LAYOUT.mut_mask[0]
                    }
                    __pina_mut_mask::<'static, IncrementAccounts>()
                } else {
                    0
                };
                const NEEDS_DUP_CHECK: bool = <IncrementAccounts as ::pina::TryFromAccountInfos>::__USES_DERIVED_ROUTE
                    && {
                        const fn __pina_needs_dup_check<'a, T>() -> bool
                        where
                            T: ::pina::ParseAccounts<'a>,
                        {
                            let layout = <T as ::pina::ParseAccounts<'a>>::ALIAS_LAYOUT;
                            !layout.static_layout || layout.needs_alias_check()
                        }
                        __pina_needs_dup_check::<'static, IncrementAccounts>()
                    };
                let mut __pina_single = ::core::mem::MaybeUninit::<
                    ::pina::AccountView,
                >::uninit();
                let __pina_accounts = if const { USE_PRECHECKED } {
                    let route = match input
                        .parse_exact_route_with_mut::<
                            SLOTS,
                            SHARED_WALK,
                            MUT_MASK,
                        >(&mut __pina_single)
                    {
                        ::core::result::Result::Ok(route) => route,
                        ::core::result::Result::Err(status) => return status,
                    };
                    match <IncrementAccounts as ::pina::TryFromAccountInfos>::__try_from_prechecked_route(
                        program_id,
                        route,
                    ) {
                        ::core::result::Result::Ok(accounts) => accounts,
                        ::core::result::Result::Err(err) => {
                            return ::pina::__error_to_u64(err);
                        }
                    }
                } else {
                    let route = match input
                        .parse_route::<SLOTS, MODE, NEEDS_DUP_CHECK, SHARED_WALK>()
                    {
                        ::core::result::Result::Ok(route) => route,
                        ::core::result::Result::Err(err) => {
                            return ::pina::__error_to_u64(err);
                        }
                    };
                    let parsed = if const {
                        <IncrementAccounts as ::pina::TryFromAccountInfos>::__USES_DERIVED_ROUTE
                    } {
                        <IncrementAccounts as ::pina::TryFromAccountInfos>::try_from_route(
                            program_id,
                            route,
                        )
                    } else {
                        <IncrementAccounts as ::core::convert::TryFrom<
                            (&::pina::Address, &mut [::pina::AccountView]),
                        >>::try_from((program_id, route.into_accounts()))
                    };
                    match parsed {
                        ::core::result::Result::Ok(accounts) => accounts,
                        ::core::result::Result::Err(err) => {
                            return ::pina::__error_to_u64(err);
                        }
                    }
                };
                ::pina::__result_to_u64::<
                    SHARED_ERROR,
                >(
                    <IncrementAccounts as ::pina::ProcessAccountInfos>::process(
                        __pina_accounts,
                        data,
                    ),
                )
            }
            __PINA_DISC_1 => {
                const LIMIT: usize = {
                    const fn __pina_account_limit<'a, T>() -> usize
                    where
                        T: ::pina::ParseAccounts<'a>,
                    {
                        <T as ::pina::ParseAccounts<'a>>::ACCOUNT_LIMIT
                    }
                    __pina_account_limit::<'static, UntouchedAccounts>()
                };
                const MINIMUM: usize = {
                    const fn __pina_account_minimum<'a, T>() -> usize
                    where
                        T: ::pina::ParseAccounts<'a>,
                    {
                        <T as ::pina::ParseAccounts<'a>>::ACCOUNT_MINIMUM
                    }
                    __pina_account_minimum::<'static, UntouchedAccounts>()
                };
                const SLOTS: usize = if LIMIT <= ::pina::pinocchio::MAX_TX_ACCOUNTS {
                    LIMIT
                } else {
                    OverrideInstruction::ENTRYPOINT_ACCOUNT_CAPACITY
                };
                const MODE: u8 = if LIMIT > ::pina::pinocchio::MAX_TX_ACCOUNTS {
                    ::pina::ROUTE_UNBOUNDED
                } else if MINIMUM == LIMIT {
                    ::pina::ROUTE_EXACT
                } else {
                    ::pina::ROUTE_BOUNDED
                };
                const USE_PRECHECKED: bool = MODE == ::pina::ROUTE_EXACT && SLOTS <= 64
                    && <UntouchedAccounts as ::pina::TryFromAccountInfos>::__USES_DERIVED_ROUTE
                    && {
                        const fn __pina_simple_mut_64<'a, T>() -> bool
                        where
                            T: ::pina::ParseAccounts<'a>,
                        {
                            let layout = <T as ::pina::ParseAccounts<'a>>::ALIAS_LAYOUT;
                            layout.static_layout && layout.is_simple_mut_64()
                        }
                        __pina_simple_mut_64::<'static, UntouchedAccounts>()
                    };
                const MUT_MASK: u64 = if USE_PRECHECKED {
                    const fn __pina_mut_mask<'a, T>() -> u64
                    where
                        T: ::pina::ParseAccounts<'a>,
                    {
                        <T as ::pina::ParseAccounts<'a>>::ALIAS_LAYOUT.mut_mask[0]
                    }
                    __pina_mut_mask::<'static, UntouchedAccounts>()
                } else {
                    0
                };
                const NEEDS_DUP_CHECK: bool = <UntouchedAccounts as ::pina::TryFromAccountInfos>::__USES_DERIVED_ROUTE
                    && {
                        const fn __pina_needs_dup_check<'a, T>() -> bool
                        where
                            T: ::pina::ParseAccounts<'a>,
                        {
                            let layout = <T as ::pina::ParseAccounts<'a>>::ALIAS_LAYOUT;
                            !layout.static_layout || layout.needs_alias_check()
                        }
                        __pina_needs_dup_check::<'static, UntouchedAccounts>()
                    };
                let mut __pina_single = ::core::mem::MaybeUninit::<
                    ::pina::AccountView,
                >::uninit();
                let __pina_accounts = if const { USE_PRECHECKED } {
                    let route = match input
                        .parse_exact_route_with_mut::<
                            SLOTS,
                            SHARED_WALK,
                            MUT_MASK,
                        >(&mut __pina_single)
                    {
                        ::core::result::Result::Ok(route) => route,
                        ::core::result::Result::Err(status) => return status,
                    };
                    match <UntouchedAccounts as ::pina::TryFromAccountInfos>::__try_from_prechecked_route(
                        program_id,
                        route,
                    ) {
                        ::core::result::Result::Ok(accounts) => accounts,
                        ::core::result::Result::Err(err) => {
                            return ::pina::__error_to_u64(err);
                        }
                    }
                } else {
                    let route = match input
                        .parse_route::<SLOTS, MODE, NEEDS_DUP_CHECK, SHARED_WALK>()
                    {
                        ::core::result::Result::Ok(route) => route,
                        ::core::result::Result::Err(err) => {
                            return ::pina::__error_to_u64(err);
                        }
                    };
                    let parsed = if const {
                        <UntouchedAccounts as ::pina::TryFromAccountInfos>::__USES_DERIVED_ROUTE
                    } {
                        <UntouchedAccounts as ::pina::TryFromAccountInfos>::try_from_route(
                            program_id,
                            route,
                        )
                    } else {
                        <UntouchedAccounts as ::core::convert::TryFrom<
                            (&::pina::Address, &mut [::pina::AccountView]),
                        >>::try_from((program_id, route.into_accounts()))
                    };
                    match parsed {
                        ::core::result::Result::Ok(accounts) => accounts,
                        ::core::result::Result::Err(err) => {
                            return ::pina::__error_to_u64(err);
                        }
                    }
                };
                ::pina::__result_to_u64::<
                    SHARED_ERROR,
                >(
                    <UntouchedAccounts as ::pina::ProcessAccountInfos>::process(
                        __pina_accounts,
                        data,
                    ),
                )
            }
            _ => {
                ::pina::__log_remap_custom_error(
                    ::pina::PinaProgramError::InvalidDiscriminator as u32,
                );
                ::pina::__error_to_u64(::pina::ProgramError::InvalidInstructionData)
            }
        }
    }
}
#[pina(crate = pina)]
pub struct InitializeAccounts<'a> {
    pub authority: &'a AccountView,
    pub counter: &'a mut AccountView,
    pub system_program: &'a AccountView,
}
#[allow(clippy::large_stack_frames)]
impl<'a> pina::ParseAccounts<'a> for InitializeAccounts<'a> {
    const ACCOUNT_BOUND: usize = 3usize;
    const ACCOUNT_LIMIT: usize = 3usize;
    const ACCOUNT_MINIMUM: usize = 3usize;
    #[allow(unused_assignments, unused_mut)]
    const ALIAS_LAYOUT: pina::__AliasLayout = {
        let mut static_layout = true;
        let mut mut_mask = [0_u64; 4];
        let mut signer_mask = [0_u64; 4];
        let mut optional_mask = [0_u64; 4];
        let mut unique_mask = [0_u64; 4];
        let mut remaining_mut_start = usize::MAX;
        let mut remaining_mut_distinct = true;
        let mut offset = 0_usize;
        let mut any_unique = false;
        if offset >= 256 {
            static_layout = false;
        }
        offset += 1;
        if offset >= 256 {
            static_layout = false;
        }
        mut_mask = pina::__mask256_with_bit(mut_mask, offset);
        offset += 1;
        if offset >= 256 {
            static_layout = false;
        }
        offset += 1;
        if !(!any_unique || static_layout) {
            {
                ::core::panicking::panic_fmt(
                    format_args!(
                        "`#[pina(unique)]` requires a statically known account layout; avoid placing `#[pina(unique)]` alongside hand-written or variable-length nested `ParseAccounts` fields before other fields",
                    ),
                );
            }
        }
        pina::__AliasLayout {
            static_layout,
            mut_mask,
            signer_mask,
            optional_mask,
            unique_mask,
            remaining_mut_start,
            remaining_mut_distinct,
        }
    };
    fn parse_accounts(
        cursor: &mut pina::AccountsCursor<'a>,
    ) -> ::core::result::Result<Self, pina::ProgramError> {
        Self::__parse_accounts_inlined(cursor)
    }
    #[inline(always)]
    fn __parse_accounts_inlined(
        cursor: &mut pina::AccountsCursor<'a>,
    ) -> ::core::result::Result<Self, pina::ProgramError> {
        let authority = cursor.next()?;
        let counter = cursor.next_mut()?;
        let system_program = cursor.next()?;
        Ok(Self {
            authority,
            counter,
            system_program,
        })
    }
    #[inline]
    fn validate_accounts(&self) -> pina::ProgramResult {
        <Self as pina::PinaValidate>::validate(self)
    }
}
#[allow(clippy::large_stack_frames)]
impl<'a> pina::TryFromAccountInfos<'a> for InitializeAccounts<'a> {
    const __USES_DERIVED_ROUTE: bool = true;
    fn try_from_account_infos(
        program_id: &pina::Address,
        accounts: &'a mut [pina::AccountView],
    ) -> ::core::result::Result<Self, pina::ProgramError> {
        let parsed = pina::__parse_derived_accounts::<Self, true>(program_id, accounts)?;
        <InitializeAccounts<'a> as pina::PinaValidate>::validate(&parsed)?;
        Ok(parsed)
    }
    #[inline(always)]
    fn try_from_route(
        program_id: &pina::Address,
        route: pina::RouteAccounts<'a>,
    ) -> ::core::result::Result<Self, pina::ProgramError> {
        let parsed = pina::__parse_derived_route::<Self, true>(program_id, route)?;
        <InitializeAccounts<'a> as pina::PinaValidate>::validate(&parsed)?;
        Ok(parsed)
    }
    #[inline(always)]
    fn __try_from_prechecked_route<const MUT_MASK: u64>(
        program_id: &pina::Address,
        route: pina::PrecheckedRouteAccounts<'a, MUT_MASK>,
    ) -> ::core::result::Result<Self, pina::ProgramError> {
        let parsed = pina::__parse_derived_route_prechecked::<
            Self,
            true,
            MUT_MASK,
        >(program_id, route)?;
        <InitializeAccounts<'a> as pina::PinaValidate>::validate(&parsed)?;
        Ok(parsed)
    }
}
#[allow(clippy::large_stack_frames)]
impl<'a> ::core::convert::TryFrom<(&'a pina::Address, &'a mut [pina::AccountView])>
for InitializeAccounts<'a> {
    type Error = pina::ProgramError;
    fn try_from(
        (program_id, accounts): (&'a pina::Address, &'a mut [pina::AccountView]),
    ) -> ::core::result::Result<Self, Self::Error> {
        <Self as pina::TryFromAccountInfos>::try_from_account_infos(program_id, accounts)
    }
}
#[allow(clippy::large_stack_frames)]
impl<'a> pina::PinaValidate for InitializeAccounts<'a> {
    #[inline(always)]
    fn validate(&self) -> pina::ProgramResult {
        Ok(())
    }
}
#[automatically_derived]
impl<'a> ::core::fmt::Debug for InitializeAccounts<'a> {
    #[inline]
    fn fmt(&self, f: &mut ::core::fmt::Formatter) -> ::core::fmt::Result {
        ::core::fmt::Formatter::debug_struct_field3_finish(
            f,
            "InitializeAccounts",
            "authority",
            &self.authority,
            "counter",
            &self.counter,
            "system_program",
            &&self.system_program,
        )
    }
}
#[pina(crate = pina)]
pub struct IncrementAccounts<'a> {
    pub authority: &'a AccountView,
    pub counter: &'a mut AccountView,
}
#[allow(clippy::large_stack_frames)]
impl<'a> pina::ParseAccounts<'a> for IncrementAccounts<'a> {
    const ACCOUNT_BOUND: usize = 2usize;
    const ACCOUNT_LIMIT: usize = 2usize;
    const ACCOUNT_MINIMUM: usize = 2usize;
    #[allow(unused_assignments, unused_mut)]
    const ALIAS_LAYOUT: pina::__AliasLayout = {
        let mut static_layout = true;
        let mut mut_mask = [0_u64; 4];
        let mut signer_mask = [0_u64; 4];
        let mut optional_mask = [0_u64; 4];
        let mut unique_mask = [0_u64; 4];
        let mut remaining_mut_start = usize::MAX;
        let mut remaining_mut_distinct = true;
        let mut offset = 0_usize;
        let mut any_unique = false;
        if offset >= 256 {
            static_layout = false;
        }
        offset += 1;
        if offset >= 256 {
            static_layout = false;
        }
        mut_mask = pina::__mask256_with_bit(mut_mask, offset);
        offset += 1;
        if !(!any_unique || static_layout) {
            {
                ::core::panicking::panic_fmt(
                    format_args!(
                        "`#[pina(unique)]` requires a statically known account layout; avoid placing `#[pina(unique)]` alongside hand-written or variable-length nested `ParseAccounts` fields before other fields",
                    ),
                );
            }
        }
        pina::__AliasLayout {
            static_layout,
            mut_mask,
            signer_mask,
            optional_mask,
            unique_mask,
            remaining_mut_start,
            remaining_mut_distinct,
        }
    };
    fn parse_accounts(
        cursor: &mut pina::AccountsCursor<'a>,
    ) -> ::core::result::Result<Self, pina::ProgramError> {
        Self::__parse_accounts_inlined(cursor)
    }
    #[inline(always)]
    fn __parse_accounts_inlined(
        cursor: &mut pina::AccountsCursor<'a>,
    ) -> ::core::result::Result<Self, pina::ProgramError> {
        cursor.__require_len(2usize)?;
        let authority = cursor.next()?;
        let counter = cursor.next_mut()?;
        Ok(Self { authority, counter })
    }
    #[inline]
    fn validate_accounts(&self) -> pina::ProgramResult {
        <Self as pina::PinaValidate>::validate(self)
    }
}
#[allow(clippy::large_stack_frames)]
impl<'a> pina::TryFromAccountInfos<'a> for IncrementAccounts<'a> {
    const __USES_DERIVED_ROUTE: bool = true;
    fn try_from_account_infos(
        program_id: &pina::Address,
        accounts: &'a mut [pina::AccountView],
    ) -> ::core::result::Result<Self, pina::ProgramError> {
        let parsed = pina::__parse_derived_accounts::<Self, true>(program_id, accounts)?;
        <IncrementAccounts<'a> as pina::PinaValidate>::validate(&parsed)?;
        Ok(parsed)
    }
    #[inline(always)]
    fn try_from_route(
        program_id: &pina::Address,
        route: pina::RouteAccounts<'a>,
    ) -> ::core::result::Result<Self, pina::ProgramError> {
        let parsed = pina::__parse_derived_route::<Self, true>(program_id, route)?;
        <IncrementAccounts<'a> as pina::PinaValidate>::validate(&parsed)?;
        Ok(parsed)
    }
    #[inline(always)]
    fn __try_from_prechecked_route<const MUT_MASK: u64>(
        program_id: &pina::Address,
        route: pina::PrecheckedRouteAccounts<'a, MUT_MASK>,
    ) -> ::core::result::Result<Self, pina::ProgramError> {
        let parsed = pina::__parse_derived_route_prechecked::<
            Self,
            true,
            MUT_MASK,
        >(program_id, route)?;
        <IncrementAccounts<'a> as pina::PinaValidate>::validate(&parsed)?;
        Ok(parsed)
    }
}
#[allow(clippy::large_stack_frames)]
impl<'a> ::core::convert::TryFrom<(&'a pina::Address, &'a mut [pina::AccountView])>
for IncrementAccounts<'a> {
    type Error = pina::ProgramError;
    fn try_from(
        (program_id, accounts): (&'a pina::Address, &'a mut [pina::AccountView]),
    ) -> ::core::result::Result<Self, Self::Error> {
        <Self as pina::TryFromAccountInfos>::try_from_account_infos(program_id, accounts)
    }
}
#[allow(clippy::large_stack_frames)]
impl<'a> pina::PinaValidate for IncrementAccounts<'a> {
    #[inline(always)]
    fn validate(&self) -> pina::ProgramResult {
        Ok(())
    }
}
#[automatically_derived]
impl<'a> ::core::fmt::Debug for IncrementAccounts<'a> {
    #[inline]
    fn fmt(&self, f: &mut ::core::fmt::Formatter) -> ::core::fmt::Result {
        ::core::fmt::Formatter::debug_struct_field2_finish(
            f,
            "IncrementAccounts",
            "authority",
            &self.authority,
            "counter",
            &&self.counter,
        )
    }
}
