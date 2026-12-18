#![allow(unsafe_code, missing_docs)]

//! End-to-end tests for Pina's zero-cost `!Copy` capability handles,
//! safe-by-default zeroed closing, `ClosableAccount` / `NonClosableAccount`,
//! typestate Token-2022 extension policies, `TokenProgramHandle`, and
//! `#[derive(Accounts)]` capability handle parsing & validation.

use core::mem::size_of;

use pina::AccountInfoValidation;
use pina::AccountsCursor;
use pina::Address;
use pina::CloseAccountWithRecipient;
use pina::CpiProgramId;
use pina::ProgramError;
use pina::ReadonlyAccount;
use pina::ReadonlyAccounts;
use pina::SignerAccount;
use pina::WritableAccount;
use pina::WritableAccounts;
use pina::WritableSignerAccount;
use pina::address;
use pinocchio::AccountView;
use pinocchio::account::NOT_BORROWED;
use pinocchio::account::RuntimeAccount;

const PROG_ID: Address = address!("GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS");
const OTHER_OWNER: Address = address!("6UkV1fMrN1Fuf5kJCbSEkmy5Tapenny9CLYq3LRacQ9");

struct DummyProgram;

impl CpiProgramId for DummyProgram {
	const ID: Address = PROG_ID;
}

#[repr(C)]
struct TestAccount<const N: usize> {
	header: RuntimeAccount,
	data: [u8; N],
}

impl<const N: usize> TestAccount<N> {
	fn new(address: Address, owner: Address, is_signer: bool, is_writable: bool) -> Self {
		Self {
			header: RuntimeAccount {
				borrow_state: NOT_BORROWED,
				is_signer: u8::from(is_signer),
				is_writable: u8::from(is_writable),
				executable: 0,
				padding: [0; 4],
				address,
				owner,
				lamports: 1_000,
				data_len: N as u64,
			},
			data: [0u8; N],
		}
	}

	fn executable(mut self) -> Self {
		self.header.executable = 1;
		self
	}

	fn with_bytes(mut self, bytes: &[u8]) -> Self {
		assert!(bytes.len() <= N);
		self.data[..bytes.len()].copy_from_slice(bytes);
		self.header.data_len = bytes.len() as u64;
		self
	}

	fn view(&mut self) -> AccountView {
		// SAFETY: `TestAccount<N>` is `#[repr(C)]` with `data` directly
		// following `header` and `header.data_len <= N`.
		unsafe { AccountView::new_unchecked(core::ptr::addr_of_mut!(self.header)) }
	}
}

#[cfg(feature = "derive")]
mod schemas {
	use pina::*;

	#[discriminator]
	pub enum HandleAccountKind {
		ClosableState = 1,
		PermanentPqState = 2,
		CompactClosableState = 3,
		CompactPermanentState = 4,
	}

	#[account(crate = ::pina, discriminator = HandleAccountKind, variant = ClosableState)]
	pub struct ClosableState {
		pub value: PodU64,
	}

	#[account(
		crate = ::pina,
		discriminator = HandleAccountKind,
		variant = PermanentPqState,
		non_closable
	)]
	pub struct PermanentPqState {
		pub leaf_index: PodU64,
	}

	#[cfg(feature = "compact")]
	#[account(
		crate = ::pina,
		discriminator = HandleAccountKind,
		variant = CompactClosableState,
		compact
	)]
	pub struct CompactClosableState {
		pub label: String<16>,
	}

	#[cfg(feature = "compact")]
	#[account(
		crate = ::pina,
		discriminator = HandleAccountKind,
		variant = CompactPermanentState,
		compact,
		non_closable
	)]
	pub struct CompactPermanentState {
		pub label: String<16>,
	}

	#[derive(Accounts, Debug)]
	#[pina(crate = ::pina)]
	pub struct HandleInstructionAccounts<'a> {
		pub payer: WritableSignerAccount<'a>,
		pub authority: SignerAccount<'a>,
		pub state: WritableAccount<'a>,
		pub config: ReadonlyAccount<'a>,
		pub opt_writable_signer: Option<WritableSignerAccount<'a>>,
		pub opt_signer: Option<SignerAccount<'a>>,
		pub opt_writable: Option<WritableAccount<'a>>,
		pub opt_readonly: Option<ReadonlyAccount<'a>>,
		#[pina(remaining)]
		pub extra: ReadonlyAccounts<'a>,
	}

	#[derive(Accounts, Debug)]
	#[pina(crate = ::pina)]
	pub struct DistinctWritableRemainingAccounts<'a> {
		pub authority: SignerAccount<'a>,
		#[pina(remaining)]
		pub targets: WritableAccounts<'a>,
	}

	#[derive(Accounts, Debug)]
	#[pina(crate = ::pina)]
	pub struct DuplicateWritableRemainingAccounts<'a> {
		pub authority: ReadonlyAccount<'a>,
		/// Duplicate target entries intentionally represent repeated weighted
		/// distribution buckets.
		#[pina(remaining, distinct = false)]
		pub targets: WritableAccounts<'a>,
	}

	#[cfg(feature = "validation")]
	#[derive(Accounts, Debug)]
	#[pina(crate = ::pina)]
	pub struct ValidatedHandleAccounts<'a> {
		#[pina(validate(owner = super::PROG_ID))]
		pub state: WritableAccount<'a>,
		#[pina(validate(executable))]
		pub program: ReadonlyAccount<'a>,
		#[pina(validate(owner = super::PROG_ID))]
		pub signer: SignerAccount<'a>,
		#[pina(validate(owner = super::PROG_ID))]
		pub opt_state: Option<WritableAccount<'a>>,
	}
}

#[test]
fn capability_handles_are_zero_cost_transparent_wrappers() {
	assert_eq!(size_of::<ReadonlyAccount<'_>>(), size_of::<&AccountView>());
	assert_eq!(
		size_of::<WritableAccount<'_>>(),
		size_of::<&mut AccountView>()
	);
	assert_eq!(size_of::<SignerAccount<'_>>(), size_of::<&AccountView>());
	assert_eq!(
		size_of::<WritableSignerAccount<'_>>(),
		size_of::<&mut AccountView>()
	);
	assert_eq!(
		size_of::<ReadonlyAccounts<'_>>(),
		size_of::<&[AccountView]>()
	);
	assert_eq!(
		size_of::<WritableAccounts<'_>>(),
		size_of::<&mut [AccountView]>()
	);
}

#[test]
fn readonly_writable_and_signer_handles_cover_all_core_methods() {
	let addr_ro = Address::new_from_array([1u8; 32]);
	let addr_rw = Address::new_from_array([2u8; 32]);
	let addr_recip = Address::new_from_array([3u8; 32]);
	let addr_empty = Address::new_from_array([4u8; 32]);

	let mut acc_ro = TestAccount::<8>::new(addr_ro, PROG_ID, false, false).with_bytes(&[1, 2, 3]);
	let mut acc_prog = TestAccount::<0>::new(PROG_ID, OTHER_OWNER, true, false).executable();
	let mut acc_rw = TestAccount::<16>::new(addr_rw, PROG_ID, false, true).with_bytes(&[9; 16]);
	let mut acc_recip = TestAccount::<8>::new(addr_recip, PROG_ID, true, true);
	let mut acc_empty = TestAccount::<0>::new(addr_empty, PROG_ID, false, true);

	let view_ro = acc_ro.view();
	let view_prog = acc_prog.view();
	let mut view_rw = acc_rw.view();
	let mut view_recip = acc_recip.view();
	let mut view_empty = acc_empty.view();

	// ReadonlyAccount accessors and conversions.
	let ro = ReadonlyAccount::new(&view_ro);
	assert_eq!(ro.address(), &addr_ro);
	assert!(ro.owned_by(&PROG_ID));
	assert!(!ro.owned_by(&OTHER_OWNER));
	assert_eq!(ro.lamports(), 1_000);
	assert_eq!(ro.data_len(), 3);
	assert!(!ro.is_data_empty());
	assert!(!ro.is_signer());
	assert!(!ro.is_writable());
	assert!(!ro.executable());
	assert_eq!(&*ro.try_borrow().expect("borrow"), &[1, 2, 3]);
	assert_eq!(ro.as_unchecked_account_view().address(), &addr_ro);
	let cpi_ro = ro.as_cpi_readonly();
	assert!(!cpi_ro.is_writable());
	assert!(!cpi_ro.is_signer());
	let cpi_ro_sig = ro.as_cpi_readonly_signer();
	assert!(!cpi_ro_sig.is_writable());
	assert!(cpi_ro_sig.is_signer());
	assert_eq!(
		ro.try_as_program::<DummyProgram>().err(),
		Some(ProgramError::InvalidAccountData)
	);
	assert_eq!(
		ro.try_as_signer().err(),
		Some(ProgramError::MissingRequiredSignature)
	);

	// SignerAccount + executable try_as_program.
	let prog_ro = ReadonlyAccount::new(&view_prog);
	assert!(prog_ro.executable());
	assert!(prog_ro.is_signer());
	assert!(prog_ro.is_data_empty());
	let program = prog_ro
		.try_as_program::<DummyProgram>()
		.expect("executable dummy program");
	assert_eq!(program.address(), &PROG_ID);
	let signer = prog_ro.try_as_signer().expect("upgrade to signer");
	assert_eq!(signer.address(), &PROG_ID);
	assert!(signer.is_signer());
	let back_ro = signer.into_readonly();
	assert_eq!(back_ro.address(), &PROG_ID);
	assert_eq!(
		SignerAccount::try_new(&view_ro).err(),
		Some(ProgramError::MissingRequiredSignature)
	);

	// WritableAccount validation, mutation, lamports, CPI handles, downgrade.
	let mut non_writable_copy = acc_ro.view();
	assert_eq!(
		WritableAccount::try_new(&mut non_writable_copy).err(),
		Some(ProgramError::InvalidAccountData)
	);
	assert_eq!(
		WritableSignerAccount::try_new(&mut non_writable_copy).err(),
		Some(ProgramError::InvalidAccountData)
	);

	let mut rw = WritableAccount::try_new(&mut view_rw).expect("writable");
	assert_eq!(rw.address(), &addr_rw);
	assert!(rw.owned_by(&PROG_ID));
	assert!(!rw.owned_by(&OTHER_OWNER));
	assert_eq!(rw.lamports(), 1_000);
	assert_eq!(rw.data_len(), 16);
	assert!(!rw.is_data_empty());
	assert!(!rw.is_signer());
	assert_eq!(rw.as_readonly().address(), &addr_rw);
	assert!(rw.as_readonly().is_writable());
	assert_eq!(&rw.try_borrow().expect("borrow")[..2], &[9, 9]);
	{
		let mut data = rw.try_borrow_mut().expect("borrow_mut");
		data[0] = 42;
	}
	assert_eq!(rw.try_borrow().expect("borrow")[0], 42);
	rw.set_lamports(1_250);
	assert_eq!(rw.lamports(), 1_250);
	assert_eq!(rw.as_unchecked_account_view().address(), &addr_rw);
	assert!(!rw.as_cpi_readonly().is_writable());
	assert!(!rw.as_cpi_readonly().is_signer());
	assert!(!rw.as_cpi_readonly_signer().is_writable());
	assert!(rw.as_cpi_readonly_signer().is_signer());
	assert!(rw.as_cpi_writable().is_writable());
	assert!(!rw.as_cpi_writable().is_signer());
	assert!(rw.as_cpi_writable_signer().is_writable());
	assert!(rw.as_cpi_writable_signer().is_signer());

	#[cfg(feature = "account-resize")]
	{
		rw.resize(12).expect("shrink resize");
		assert_eq!(rw.data_len(), 12);
	}

	// Empty writable check + consuming into_unchecked_account_view_mut escape hatch.
	let empty_rw = WritableAccount::try_new(&mut view_empty).expect("empty writable");
	assert!(empty_rw.is_data_empty());
	assert_eq!(
		empty_rw.try_as_signer().err(),
		Some(ProgramError::MissingRequiredSignature)
	);
	let empty_rw2 = WritableAccount::try_new(&mut view_empty).expect("empty writable 2");
	assert_eq!(
		empty_rw2.into_unchecked_account_view_mut().address(),
		&addr_empty
	);

	// WritableSignerAccount + send_owned + close_with_recipient + forwarded mutating methods.
	let mut recip_ws = WritableSignerAccount::try_new(&mut view_recip).expect("writable signer");
	assert!(recip_ws.is_signer());
	assert_eq!(recip_ws.as_signer().address(), &addr_recip);
	assert_eq!(recip_ws.lamports(), 1_000);
	rw.send_owned(&PROG_ID, 250, &mut recip_ws)
		.expect("send_owned");
	assert_eq!(rw.lamports(), 1_000);
	assert_eq!(recip_ws.lamports(), 1_250);

	// Forwarded WritableSignerAccount mutating helpers + into_writable + try_as_signer round-trip.
	let mut ws_acc =
		TestAccount::<16>::new(Address::new_from_array([9u8; 32]), PROG_ID, true, true);
	let mut ws_view = ws_acc.view();
	let mut ws = WritableSignerAccount::try_new(&mut ws_view).expect("ws");
	{
		let mut bytes = ws.try_borrow_mut().expect("ws borrow_mut");
		bytes[0] = 77;
	}
	assert_eq!(ws.try_borrow().expect("ws borrow")[0], 77);
	ws.set_lamports(1_500);
	assert_eq!(ws.lamports(), 1_500);
	#[cfg(feature = "account-resize")]
	{
		ws.resize(8).expect("ws resize");
		assert_eq!(ws.data_len(), 8);
	}
	ws.send_owned(&PROG_ID, 100, &mut recip_ws)
		.expect("ws send_owned");
	assert_eq!(ws.lamports(), 1_400);
	assert_eq!(recip_ws.lamports(), 1_350);
	ws.close_with_recipient(&PROG_ID, &mut recip_ws)
		.expect("ws close_with_recipient");
	assert_eq!(ws.lamports(), 0);
	assert_eq!(recip_ws.lamports(), 2_750);
	assert_eq!(
		ws.into_unchecked_account_view_mut().address(),
		&Address::new_from_array([9u8; 32])
	);

	let recip_w = recip_ws.into_writable();
	let mut recip_ws_again = recip_w.try_as_signer().expect("re-upgrade writable signer");
	recip_ws_again.set_lamports(1_300);
	assert_eq!(recip_ws_again.lamports(), 1_300);

	// close_with_recipient zeroes data by default.
	rw.close_with_recipient(&PROG_ID, &mut recip_ws_again)
		.expect("close_with_recipient");
	assert_eq!(rw.lamports(), 0);
	assert_eq!(rw.data_len(), 0);
	assert_eq!(recip_ws_again.lamports(), 2_300);
	assert!(acc_rw.data[..12].iter().all(|b| *b == 0));

	// Non-signer writable fails WritableSignerAccount::try_new.
	let mut non_sig_w = TestAccount::<4>::new(addr_empty, PROG_ID, false, true);
	let mut non_sig_view = non_sig_w.view();
	assert_eq!(
		WritableSignerAccount::try_new(&mut non_sig_view).err(),
		Some(ProgramError::MissingRequiredSignature)
	);
}

#[test]
fn sealed_account_info_validation_works_across_all_handle_types() {
	let addr_a = Address::new_from_array([10u8; 32]);
	let addr_b = Address::new_from_array([11u8; 32]);
	let mut a = TestAccount::<8>::new(addr_a, PROG_ID, true, true);
	let mut b = TestAccount::<8>::new(addr_b, PROG_ID, true, true);
	let mut view_a = a.view();
	let mut view_b = b.view();

	// Exercise AccountInfoValidation on all 8 SealedAccountView impls.
	(&view_a).assert_owner(&PROG_ID).expect("&AccountView");
	(&mut view_a).assert_writable().expect("&mut AccountView");
	let ro = ReadonlyAccount::new(&view_a);
	(&ro).assert_address(&addr_a).expect("&ReadonlyAccount");
	let sig = SignerAccount::try_new(&view_a).expect("signer");
	(&sig).assert_signer().expect("&SignerAccount");
	drop(sig);
	drop(ro);

	let mut rw = WritableAccount::try_new(&mut view_a).expect("writable");
	(&rw).assert_owner(&PROG_ID).expect("&WritableAccount");
	(&mut rw).assert_data_len(8).expect("&mut WritableAccount");
	drop(rw);

	let mut ws = WritableSignerAccount::try_new(&mut view_b).expect("writable signer");
	(&ws).assert_signer().expect("&WritableSignerAccount");
	(&mut ws)
		.assert_not_empty()
		.expect("&mut WritableSignerAccount");
}

#[test]
fn readonly_and_writable_account_slices_work_end_to_end() {
	let addr1 = Address::new_from_array([21u8; 32]);
	let addr2 = Address::new_from_array([22u8; 32]);
	let addr3 = Address::new_from_array([23u8; 32]);

	let mut a1 = TestAccount::<4>::new(addr1, PROG_ID, false, true);
	let mut a2 = TestAccount::<4>::new(addr2, PROG_ID, false, true);
	let mut a3 = TestAccount::<4>::new(addr3, PROG_ID, false, false);

	let empty_ro = ReadonlyAccounts::new(&[]);
	assert!(empty_ro.is_empty());
	assert_eq!(empty_ro.len(), 0);
	assert!(empty_ro.get(0).is_none());

	let mut writable_views = [a1.view(), a2.view()];
	let ro_slice = ReadonlyAccounts::new(&writable_views);
	assert!(!ro_slice.is_empty());
	assert_eq!(ro_slice.len(), 2);
	assert_eq!(ro_slice.get(0).expect("idx 0").address(), &addr1);
	assert_eq!(ro_slice.get(1).expect("idx 1").address(), &addr2);
	assert!(ro_slice.get(2).is_none());
	assert_eq!(ro_slice.as_unchecked_slice().len(), 2);
	let addrs: Vec<Address> = ro_slice.iter().map(|acc| *acc.address()).collect();
	assert_eq!(addrs, vec![addr1, addr2]);

	// WritableAccounts rejects any non-writable element.
	let mut mixed_views = [a1.view(), a3.view()];
	assert_eq!(
		WritableAccounts::try_new(&mut mixed_views).err(),
		Some(ProgramError::InvalidAccountData)
	);

	// Empty WritableAccounts.
	let mut empty_slice: [AccountView; 0] = [];
	let empty_w = WritableAccounts::try_new(&mut empty_slice).expect("empty writable slice");
	assert!(empty_w.is_empty());
	assert_eq!(empty_w.len(), 0);

	// Valid WritableAccounts.
	let mut w_slice = WritableAccounts::try_new(&mut writable_views).expect("all writable");
	assert!(!w_slice.is_empty());
	assert_eq!(w_slice.len(), 2);
	assert_eq!(w_slice.as_readonly().len(), 2);
	assert_eq!(w_slice.get(1).expect("get 1").address(), &addr2);
	assert!(w_slice.get(2).is_none());
	assert_eq!(w_slice.as_unchecked_slice().len(), 2);
	let iter_addrs: Vec<Address> = w_slice.iter().map(|acc| *acc.address()).collect();
	assert_eq!(iter_addrs, vec![addr1, addr2]);

	w_slice.get_mut(0).expect("get_mut 0").set_lamports(777);
	assert!(w_slice.get_mut(2).is_none());
	for mut acc in w_slice.iter_mut() {
		let next = acc.lamports() + 1;
		acc.set_lamports(next);
	}
	assert_eq!(w_slice.get(0).expect("0").lamports(), 778);
	assert_eq!(w_slice.get(1).expect("1").lamports(), 1_001);
	assert_eq!(w_slice.into_unchecked_slice_mut().len(), 2);
}

#[cfg(feature = "derive")]
#[test]
fn typed_account_loads_and_close_account_typed_cover_fixed_and_compact() {
	use schemas::*;

	pina::assert_unique_account_discriminators!(ClosableState, PermanentPqState);

	let addr_fixed = Address::new_from_array([31u8; 32]);
	let addr_wrong = Address::new_from_array([32u8; 32]);
	let addr_recip = Address::new_from_array([33u8; 32]);
	let addr_trunc = Address::new_from_array([35u8; 32]);
	let addr_ws_fixed = Address::new_from_array([36u8; 32]);

	let mut fixed_bytes = vec![0u8; ClosableState::SIZE];
	ClosableState::initialize(&mut fixed_bytes, |state| {
		state.value = 55u64.into();
		Ok(())
	})
	.expect("init ClosableState");

	let mut wrong_bytes = vec![0u8; PermanentPqState::SIZE];
	PermanentPqState::initialize(&mut wrong_bytes, |state| {
		state.leaf_index = 9u64.into();
		Ok(())
	})
	.expect("init PermanentPqState");

	let mut acc_fixed =
		TestAccount::<32>::new(addr_fixed, PROG_ID, false, true).with_bytes(&fixed_bytes);
	let mut acc_wrong =
		TestAccount::<32>::new(addr_wrong, PROG_ID, false, true).with_bytes(&wrong_bytes);
	let mut acc_trunc =
		TestAccount::<32>::new(addr_trunc, PROG_ID, false, true).with_bytes(&fixed_bytes[..3]);
	let mut acc_ws_fixed =
		TestAccount::<32>::new(addr_ws_fixed, PROG_ID, true, true).with_bytes(&fixed_bytes);
	let mut acc_recip = TestAccount::<0>::new(addr_recip, PROG_ID, false, true);

	let mut view_fixed = acc_fixed.view();
	let mut view_wrong = acc_wrong.view();
	let mut view_trunc = acc_trunc.view();
	let mut view_ws_fixed = acc_ws_fixed.view();
	let mut view_recip = acc_recip.view();

	// ReadonlyAccount::as_account
	{
		let ro = ReadonlyAccount::new(&view_fixed);
		let state = ro.as_account::<ClosableState>(&PROG_ID).expect("ro load");
		assert_eq!(state.value.get(), 55);
	}

	// Active borrow on raw AccountView rejects close_without_zeroing safely.
	{
		let mut raw_copy = view_fixed;
		let _borrow = view_fixed.try_borrow().expect("active borrow");
		assert_eq!(
			raw_copy.close_without_zeroing(&PROG_ID, &mut view_recip),
			Err(ProgramError::AccountBorrowFailed)
		);
	}

	// WritableAccount::as_account + as_account_mut + close_account_typed
	let mut rw_fixed = WritableAccount::try_new(&mut view_fixed).expect("rw fixed");
	let mut rw_wrong = WritableAccount::try_new(&mut view_wrong).expect("rw wrong");
	let mut rw_trunc = WritableAccount::try_new(&mut view_trunc).expect("rw trunc");
	let mut ws_fixed = WritableSignerAccount::try_new(&mut view_ws_fixed).expect("ws fixed");
	let mut rw_recip = WritableAccount::try_new(&mut view_recip).expect("rw recip");

	assert_eq!(
		rw_fixed
			.as_account::<ClosableState>(&PROG_ID)
			.expect("rw read")
			.value
			.get(),
		55
	);
	{
		let mut state = rw_fixed
			.as_account_mut::<ClosableState>(&PROG_ID)
			.expect("rw mut");
		state.value = 99u64.into();
	}
	assert_eq!(
		rw_fixed
			.as_account::<ClosableState>(&PROG_ID)
			.expect("rw updated")
			.value
			.get(),
		99
	);

	// WritableSignerAccount::as_account_mut + close_account_typed.
	{
		let mut state = ws_fixed
			.as_account_mut::<ClosableState>(&PROG_ID)
			.expect("ws mut");
		state.value = 123u64.into();
	}
	assert_eq!(
		ws_fixed
			.as_account::<ClosableState>(&PROG_ID)
			.expect("ws read")
			.value
			.get(),
		123
	);
	ws_fixed
		.close_account_typed::<ClosableState>(&PROG_ID, &mut rw_recip)
		.expect("ws typed close");
	assert_eq!(ws_fixed.lamports(), 0);
	assert_eq!(rw_recip.lamports(), 2_000);

	// Closing a PermanentPqState account or a truncated account sharing the
	// leading discriminator byte as ClosableState fails schema validation and
	// leaves both data and lamports untouched.
	assert_eq!(
		rw_wrong.close_account_typed::<ClosableState>(&PROG_ID, &mut rw_recip),
		Err(ProgramError::InvalidAccountData)
	);
	assert_eq!(rw_wrong.lamports(), 1_000);
	assert_eq!(rw_wrong.data_len(), PermanentPqState::SIZE);
	assert_eq!(
		rw_trunc.close_account_typed::<ClosableState>(&PROG_ID, &mut rw_recip),
		Err(ProgramError::InvalidAccountData)
	);
	assert_eq!(rw_trunc.lamports(), 1_000);
	assert_eq!(rw_trunc.data_len(), 3);

	// Valid typed close zeroes bytes and transfers lamports.
	rw_fixed
		.close_account_typed::<ClosableState>(&PROG_ID, &mut rw_recip)
		.expect("typed close fixed");
	assert_eq!(rw_fixed.lamports(), 0);
	assert_eq!(rw_fixed.data_len(), 0);
	assert_eq!(rw_recip.lamports(), 3_000);
	assert!(
		acc_fixed.data[..ClosableState::SIZE]
			.iter()
			.all(|b| *b == 0)
	);

	#[cfg(feature = "compact")]
	{
		use pina::CompactAccountInfoValidation;

		pina::assert_unique_account_discriminators!(
			ClosableState,
			PermanentPqState,
			CompactClosableState
		);

		let addr_compact = Address::new_from_array([34u8; 32]);
		let addr_ws_compact = Address::new_from_array([37u8; 32]);
		let mut compact_buf = vec![0u8; CompactClosableState::projected_bytes(5).expect("proj")];
		let init_patch = CompactClosableStatePatch::new().label("hello");
		CompactClosableState::initialize(&mut compact_buf, &init_patch).expect("init compact");

		let mut acc_compact =
			TestAccount::<64>::new(addr_compact, PROG_ID, false, true).with_bytes(&compact_buf);
		let mut acc_ws_compact =
			TestAccount::<64>::new(addr_ws_compact, PROG_ID, true, true).with_bytes(&compact_buf);
		let mut view_compact = acc_compact.view();
		let mut view_ws_compact = acc_ws_compact.view();

		// CompactAccountInfoValidation + ReadonlyAccount::with_compact_account.
		{
			let ro = ReadonlyAccount::new(&view_compact);
			(&ro)
				.assert_compact_type::<CompactClosableState>(&PROG_ID)
				.expect("assert_compact_type");
			let label_len = ro
				.with_compact_account::<CompactClosableState, _>(&PROG_ID, |view| {
					Ok(view.label().len())
				})
				.expect("ro with_compact_account");
			assert_eq!(label_len, 5);
		}

		let mut rw_compact = WritableAccount::try_new(&mut view_compact).expect("rw compact");
		let read_label = rw_compact
			.with_compact_account::<CompactClosableState, _>(&PROG_ID, |view| {
				Ok(view.label().to_owned())
			})
			.expect("rw with_compact_account");
		assert_eq!(read_label, "hello");

		let update_patch = CompactClosableStatePatch::new().label("world");
		let updated_len = rw_compact
			.update_compact_account::<CompactClosableState>(&PROG_ID, &update_patch)
			.expect("rw update_compact_account");
		assert_eq!(updated_len, compact_buf.len());
		let after_label = rw_compact
			.with_compact_account::<CompactClosableState, _>(&PROG_ID, |view| {
				Ok(view.label().to_owned())
			})
			.expect("after compact update");
		assert_eq!(after_label, "world");

		// WritableSignerAccount::update_compact_account.
		let mut ws_compact =
			WritableSignerAccount::try_new(&mut view_ws_compact).expect("ws compact");
		let ws_len = ws_compact
			.update_compact_account::<CompactClosableState>(&PROG_ID, &update_patch)
			.expect("ws update_compact_account");
		assert_eq!(ws_len, compact_buf.len());

		// Unified ClosableAccount also works for compact accounts!
		rw_compact
			.close_account_typed::<CompactClosableState>(&PROG_ID, &mut rw_recip)
			.expect("typed close compact");
		assert_eq!(rw_compact.lamports(), 0);
		assert_eq!(rw_compact.data_len(), 0);
		assert!(acc_compact.data[..updated_len].iter().all(|b| *b == 0));
	}
}

#[cfg(feature = "derive")]
#[test]
fn accounts_derive_and_cursor_support_all_capability_handles() {
	use schemas::*;

	let a0 = Address::new_from_array([40u8; 32]);
	let a1 = Address::new_from_array([41u8; 32]);
	let a2 = Address::new_from_array([42u8; 32]);
	let a3 = Address::new_from_array([43u8; 32]);
	let a4 = Address::new_from_array([44u8; 32]);
	let a5 = Address::new_from_array([45u8; 32]);
	let a6 = Address::new_from_array([46u8; 32]);
	let a7 = Address::new_from_array([47u8; 32]);
	let a8 = Address::new_from_array([48u8; 32]);

	let mut t0 = TestAccount::<0>::new(a0, PROG_ID, true, true);
	let mut t1 = TestAccount::<0>::new(a1, PROG_ID, true, false);
	let mut t2 = TestAccount::<0>::new(a2, PROG_ID, false, true);
	let mut t3 = TestAccount::<0>::new(a3, PROG_ID, false, false);
	let mut t4 = TestAccount::<0>::new(a4, PROG_ID, true, true);
	let mut t5 = TestAccount::<0>::new(a5, PROG_ID, true, false);
	let mut t6 = TestAccount::<0>::new(a6, PROG_ID, false, true);
	let mut t7 = TestAccount::<0>::new(a7, PROG_ID, false, false);
	let mut t8 = TestAccount::<0>::new(a8, PROG_ID, false, false);
	let mut filler = TestAccount::<0>::new(PROG_ID, PROG_ID, false, false);

	// 1. All required + all Some optionals + ReadonlyAccounts remaining.
	let mut full = [
		t0.view(),
		t1.view(),
		t2.view(),
		t3.view(),
		t4.view(),
		t5.view(),
		t6.view(),
		t7.view(),
		t8.view(),
	];
	let parsed =
		HandleInstructionAccounts::try_from((&PROG_ID, full.as_mut_slice())).expect("full parse");
	assert_eq!(parsed.payer.address(), &a0);
	assert_eq!(parsed.authority.address(), &a1);
	assert_eq!(parsed.state.address(), &a2);
	assert_eq!(parsed.config.address(), &a3);
	assert_eq!(parsed.opt_writable_signer.expect("opt ws").address(), &a4);
	assert_eq!(parsed.opt_signer.expect("opt sig").address(), &a5);
	assert_eq!(parsed.opt_writable.expect("opt w").address(), &a6);
	assert_eq!(parsed.opt_readonly.expect("opt ro").address(), &a7);
	assert_eq!(parsed.extra.len(), 1);
	assert_eq!(parsed.extra.get(0).expect("extra 0").address(), &a8);

	// 2. All optional slots passed as program_id filler -> None.
	let mut with_fillers = [
		t0.view(),
		t1.view(),
		t2.view(),
		t3.view(),
		filler.view(),
		filler.view(),
		filler.view(),
		filler.view(),
	];
	let parsed_none = HandleInstructionAccounts::try_from((&PROG_ID, with_fillers.as_mut_slice()))
		.expect("filler parse");
	assert!(parsed_none.opt_writable_signer.is_none());
	assert!(parsed_none.opt_signer.is_none());
	assert!(parsed_none.opt_writable.is_none());
	assert!(parsed_none.opt_readonly.is_none());
	assert!(parsed_none.extra.is_empty());

	// 3. Alias rejection between two WritableAccount/WritableSignerAccount fields.
	let mut dup_writable = [
		t0.view(),
		t1.view(),
		t0.view(), // duplicates payer!
		t3.view(),
		filler.view(),
		filler.view(),
		filler.view(),
		filler.view(),
	];
	assert_eq!(
		HandleInstructionAccounts::try_from((&PROG_ID, dup_writable.as_mut_slice())).err(),
		Some(pina::PinaProgramError::DuplicateMutableAccount.into())
	);

	// 4. Distinct WritableAccounts remaining rejects duplicates, accepts distinct.
	let mut distinct_ok = [t1.view(), t2.view(), t6.view()];
	let d_parsed =
		DistinctWritableRemainingAccounts::try_from((&PROG_ID, distinct_ok.as_mut_slice()))
			.expect("distinct writable");
	assert_eq!(d_parsed.authority.address(), &a1);
	assert_eq!(d_parsed.targets.len(), 2);

	let mut distinct_dup = [t1.view(), t2.view(), t2.view()];
	assert_eq!(
		DistinctWritableRemainingAccounts::try_from((&PROG_ID, distinct_dup.as_mut_slice())).err(),
		Some(pina::PinaProgramError::DuplicateMutableAccount.into())
	);

	// 5. Documented `distinct = false` WritableAccounts permits duplicates.
	let mut dup_ok = [t3.view(), t2.view(), t2.view()];
	let dup_parsed =
		DuplicateWritableRemainingAccounts::try_from((&PROG_ID, dup_ok.as_mut_slice()))
			.expect("documented distinct = false");
	assert_eq!(dup_parsed.authority.address(), &a3);
	assert_eq!(dup_parsed.targets.len(), 2);

	// 6. Cursor error paths for missing/non-signer/non-writable handles.
	let mut empty_views: [AccountView; 0] = [];
	let mut cursor = AccountsCursor::new(PROG_ID, &mut empty_views);
	assert_eq!(
		cursor.next_readonly().err(),
		Some(ProgramError::NotEnoughAccountKeys)
	);
	assert_eq!(
		cursor.next_writable().err(),
		Some(ProgramError::NotEnoughAccountKeys)
	);
	assert_eq!(
		cursor.next_signer().err(),
		Some(ProgramError::NotEnoughAccountKeys)
	);
	assert_eq!(
		cursor.next_writable_signer().err(),
		Some(ProgramError::NotEnoughAccountKeys)
	);

	// Non-signer passed to next_signer_opt and next_writable_signer_opt.
	let mut bad_sig = [t3.view(), t2.view()];
	let mut cursor_sig = AccountsCursor::new(PROG_ID, &mut bad_sig);
	assert_eq!(
		cursor_sig.next_signer_opt().err(),
		Some(ProgramError::MissingRequiredSignature)
	);
	assert_eq!(
		cursor_sig.next_writable_signer_opt().err(),
		Some(ProgramError::MissingRequiredSignature)
	);

	// Non-writable passed to __remaining_mut_unchecked / __remaining_writable_unchecked.
	let mut ro_tail = [t3.view()];
	let mut cursor_ro_tail = AccountsCursor::new(PROG_ID, &mut ro_tail);
	assert_eq!(
		cursor_ro_tail.__remaining_writable_unchecked().err(),
		Some(ProgramError::InvalidAccountData)
	);

	#[cfg(feature = "validation")]
	{
		use pina::PinaValidate;

		let mut prog = TestAccount::<0>::new(PROG_ID, OTHER_OWNER, false, false).executable();
		let mut valid_views = [t2.view(), prog.view(), t1.view(), t6.view()];
		let v_accounts = ValidatedHandleAccounts::try_from((&PROG_ID, valid_views.as_mut_slice()))
			.expect("parse validated");
		v_accounts.validate().expect("validate handles");

		let mut bad_owner = TestAccount::<0>::new(a6, OTHER_OWNER, false, true);
		let mut invalid_views = [t2.view(), prog.view(), t1.view(), bad_owner.view()];
		assert_eq!(
			ValidatedHandleAccounts::try_from((&PROG_ID, invalid_views.as_mut_slice())).err(),
			Some(ProgramError::InvalidAccountOwner)
		);
	}
}

#[cfg(feature = "token")]
mod token_handle_tests {
	use pina::AsTokenAccount;
	use pina::token;
	use pina::token::ATA_DEFAULT_EXTENSIONS;
	use pina::token::TokenProgramHandle;
	use pina::token::UncheckedToken2022AccountRef;
	use pina::token::UncheckedToken2022MintRef;
	use pina::token::UncheckedTokenAccountRef;
	use pina::token::UncheckedTokenMintRef;
	use pina::token_2022;
	use pina::try_get_associated_token_address;

	use super::*;

	fn build_mint_bytes(decimals: u8, supply: u64) -> Vec<u8> {
		let mut data = vec![0u8; token::state::Mint::LEN];
		data[0] = 1;
		data[4..36].copy_from_slice(PROG_ID.as_ref());
		data[36..44].copy_from_slice(&supply.to_le_bytes());
		data[44] = decimals;
		data[45] = 1;
		data
	}

	fn build_token_account_bytes(mint: &Address, owner: &Address, amount: u64) -> Vec<u8> {
		let mut data = vec![0u8; token::state::TokenAccount::LEN];
		data[0..32].copy_from_slice(mint.as_ref());
		data[32..64].copy_from_slice(owner.as_ref());
		data[64..72].copy_from_slice(&amount.to_le_bytes());
		data[104] = 1;
		data
	}

	fn with_t22_ext(
		mut base: Vec<u8>,
		account_type: token_2022::state::AccountType,
		ext: Option<(token_2022::state::ExtensionType, &[u8])>,
	) -> Vec<u8> {
		const ACCOUNT_TYPE_INDEX: usize = token::state::TokenAccount::LEN;
		base.resize(ACCOUNT_TYPE_INDEX + 1, 0);
		base[ACCOUNT_TYPE_INDEX] = account_type as u8;
		if let Some((ext_type, payload)) = ext {
			base.extend_from_slice(&(ext_type as u16).to_le_bytes());
			base.extend_from_slice(&(payload.len() as u16).to_le_bytes());
			base.extend_from_slice(payload);
		}
		base
	}

	#[test]
	fn token_program_handle_verification_loading_and_cpis() {
		let wallet = Address::new_from_array([60u8; 32]);
		let wrong_wallet = Address::new_from_array([61u8; 32]);
		let mint_addr = Address::new_from_array([62u8; 32]);
		let wrong_mint = Address::new_from_array([63u8; 32]);

		let mut non_exec = TestAccount::<0>::new(token::ID, OTHER_OWNER, false, false);
		let mut non_token = TestAccount::<0>::new(PROG_ID, OTHER_OWNER, false, false).executable();
		let mut legacy_prog =
			TestAccount::<0>::new(token::ID, OTHER_OWNER, false, false).executable();
		let mut t22_prog =
			TestAccount::<0>::new(token_2022::ID, OTHER_OWNER, false, false).executable();

		let non_exec_view = non_exec.view();
		let non_token_view = non_token.view();
		let legacy_view = legacy_prog.view();
		let t22_view = t22_prog.view();

		// Verification error paths.
		assert_eq!(
			TokenProgramHandle::verify(&non_exec_view, &[token::ID]).err(),
			Some(ProgramError::InvalidAccountData)
		);
		assert_eq!(
			TokenProgramHandle::verify(&legacy_view, &[token_2022::ID]).err(),
			Some(ProgramError::IncorrectProgramId)
		);
		assert_eq!(
			TokenProgramHandle::verify(&non_token_view, &[PROG_ID]).err(),
			Some(ProgramError::IncorrectProgramId)
		);
		assert_eq!(
			TokenProgramHandle::verify_legacy(&t22_view).err(),
			Some(ProgramError::InvalidAccountData)
		);
		assert_eq!(
			TokenProgramHandle::verify_token_2022(&legacy_view).err(),
			Some(ProgramError::InvalidAccountData)
		);

		// Valid verification constructors.
		let h_legacy = TokenProgramHandle::verify_any(&legacy_view).expect("verify_any legacy");
		assert_eq!(h_legacy.program_id(), &token::ID);
		assert!(!h_legacy.is_token_2022());
		assert_eq!(h_legacy.account().address(), &token::ID);
		assert_eq!(
			TokenProgramHandle::verify_legacy(&legacy_view)
				.expect("verify_legacy")
				.program_id(),
			&token::ID
		);

		let ro_t22 = ReadonlyAccount::new(&t22_view);
		let h_t22 = TokenProgramHandle::verify_readonly(&ro_t22, &[token::ID, token_2022::ID])
			.expect("verify_readonly t22");
		assert_eq!(h_t22.program_id(), &token_2022::ID);
		assert!(h_t22.is_token_2022());
		assert_eq!(h_t22.account().address(), &token_2022::ID);
		assert_eq!(
			TokenProgramHandle::verify_token_2022(&t22_view)
				.expect("verify_token_2022")
				.program_id(),
			&token_2022::ID
		);

		// Build legacy and Token-2022 mints and accounts (clean, ImmutableOwner, MemoTransfer).
		let legacy_mint_bytes = build_mint_bytes(6, 1_000_000);
		let t22_mint_clean_bytes = with_t22_ext(
			build_mint_bytes(9, 2_000_000),
			token_2022::state::AccountType::Mint,
			None,
		);
		let t22_mint_ext_bytes = with_t22_ext(
			build_mint_bytes(9, 2_000_000),
			token_2022::state::AccountType::Mint,
			Some((
				token_2022::state::ExtensionType::MintCloseAuthority,
				&[0u8; 32],
			)),
		);

		let (legacy_ata_addr, _) =
			try_get_associated_token_address(&wallet, &mint_addr, &token::ID).expect("legacy ata");
		let (t22_ata_addr, _) =
			try_get_associated_token_address(&wallet, &mint_addr, &token_2022::ID)
				.expect("t22 ata");

		let legacy_ta_bytes = build_token_account_bytes(&mint_addr, &wallet, 500);
		let t22_ta_imm_bytes = with_t22_ext(
			build_token_account_bytes(&mint_addr, &wallet, 750),
			token_2022::state::AccountType::Account,
			Some((token_2022::state::ExtensionType::ImmutableOwner, &[])),
		);
		let t22_ta_memo_bytes = with_t22_ext(
			build_token_account_bytes(&mint_addr, &wallet, 900),
			token_2022::state::AccountType::Account,
			Some((token_2022::state::ExtensionType::MemoTransfer, &[1])),
		);
		let t22_ta_bad_owner_bytes = with_t22_ext(
			build_token_account_bytes(&mint_addr, &wrong_wallet, 750),
			token_2022::state::AccountType::Account,
			None,
		);
		let t22_ta_bad_mint_bytes = with_t22_ext(
			build_token_account_bytes(&wrong_mint, &wallet, 750),
			token_2022::state::AccountType::Account,
			None,
		);

		let mut leg_mint_acc = TestAccount::<256>::new(mint_addr, token::ID, false, true)
			.with_bytes(&legacy_mint_bytes);
		let mut t22_mint_clean_acc =
			TestAccount::<256>::new(mint_addr, token_2022::ID, false, true)
				.with_bytes(&t22_mint_clean_bytes);
		let mut t22_mint_ext_acc = TestAccount::<256>::new(mint_addr, token_2022::ID, false, true)
			.with_bytes(&t22_mint_ext_bytes);
		let mut leg_ata_acc = TestAccount::<256>::new(legacy_ata_addr, token::ID, false, true)
			.with_bytes(&legacy_ta_bytes);
		let mut t22_ata_imm_acc =
			TestAccount::<256>::new(t22_ata_addr, token_2022::ID, false, true)
				.with_bytes(&t22_ta_imm_bytes);
		let mut t22_ata_memo_acc =
			TestAccount::<256>::new(t22_ata_addr, token_2022::ID, false, true)
				.with_bytes(&t22_ta_memo_bytes);
		let mut t22_ata_bad_owner =
			TestAccount::<256>::new(t22_ata_addr, token_2022::ID, false, true)
				.with_bytes(&t22_ta_bad_owner_bytes);
		let mut t22_ata_bad_mint =
			TestAccount::<256>::new(t22_ata_addr, token_2022::ID, false, true)
				.with_bytes(&t22_ta_bad_mint_bytes);

		let mut leg_mint_v = leg_mint_acc.view();
		let mut t22_mint_clean_v = t22_mint_clean_acc.view();
		let t22_mint_ext_v = t22_mint_ext_acc.view();
		let mut leg_ata_v = leg_ata_acc.view();
		let mut t22_ata_imm_v = t22_ata_imm_acc.view();
		let t22_ata_memo_v = t22_ata_memo_acc.view();
		let t22_ata_bad_owner_v = t22_ata_bad_owner.view();
		let t22_ata_bad_mint_v = t22_ata_bad_mint.view();

		// TokenProgramHandle::load_mint (Legacy + Token2022) + UncheckedTokenMintRef policies.
		let lm = h_legacy.load_mint(&leg_mint_v).expect("load legacy mint");
		assert_eq!(lm.program_id(), &token::ID);
		let lm_checked = lm.assert_no_extensions().expect("legacy no ext");
		assert_eq!(lm_checked.program_id(), &token::ID);
		assert!(lm_checked.legacy().is_some());
		assert!(lm_checked.token_2022().is_none());
		assert_eq!(lm_checked.mint_authority(), Some(&PROG_ID));
		assert_eq!(lm_checked.supply(), 1_000_000);
		assert_eq!(lm_checked.decimals(), 6);
		assert!(lm_checked.is_initialized());
		assert!(lm_checked.freeze_authority().is_none());
		drop(lm_checked);

		let mut uninit_freeze_mint_bytes = build_mint_bytes(4, 555);
		uninit_freeze_mint_bytes[45] = 0; // is_initialized = false
		uninit_freeze_mint_bytes[46] = 1; // freeze_authority = Some(wallet)
		uninit_freeze_mint_bytes[50..82].copy_from_slice(wallet.as_ref());
		let mut uninit_freeze_mint_acc = TestAccount::<256>::new(mint_addr, token::ID, false, true)
			.with_bytes(&uninit_freeze_mint_bytes);
		let uninit_freeze_mint_v = uninit_freeze_mint_acc.view();
		let ufm = h_legacy
			.load_mint(&uninit_freeze_mint_v)
			.expect("load uninit mint")
			.assert_no_extensions()
			.expect("no ext");
		assert!(!ufm.is_initialized());
		assert_eq!(ufm.freeze_authority(), Some(&wallet));
		drop(ufm);

		let tm_clean = h_t22
			.load_mint(&t22_mint_clean_v)
			.expect("load t22 clean mint");
		assert_eq!(tm_clean.program_id(), &token_2022::ID);
		let tm_checked = tm_clean.assert_no_extensions().expect("t22 clean no ext");
		assert_eq!(tm_checked.program_id(), &token_2022::ID);
		assert!(tm_checked.legacy().is_none());
		assert!(tm_checked.token_2022().is_some());
		assert_eq!(tm_checked.mint_authority(), Some(&PROG_ID));
		assert_eq!(tm_checked.supply(), 2_000_000);
		assert_eq!(tm_checked.decimals(), 9);
		assert!(tm_checked.is_initialized());
		assert!(tm_checked.freeze_authority().is_none());
		drop(tm_checked);

		assert_eq!(
			h_t22
				.load_mint(&t22_mint_ext_v)
				.expect("load t22 ext mint")
				.assert_no_extensions()
				.err(),
			Some(ProgramError::InvalidAccountData)
		);
		assert_eq!(
			h_t22
				.load_mint(&t22_mint_ext_v)
				.expect("load t22 ext mint")
				.assert_extensions_allowed(&[token_2022::state::ExtensionType::MintCloseAuthority])
				.expect("allowed mint close authority")
				.decimals(),
			9
		);
		assert_eq!(
			h_t22
				.load_mint(&t22_mint_ext_v)
				.expect("load t22 ext mint")
				.allow_any_extensions()
				.supply(),
			2_000_000
		);
		assert_eq!(
			UncheckedTokenMintRef::from_account_view(&t22_mint_clean_v, &token_2022::ID)
				.expect("t22 mint via from_account_view")
				.assert_no_extensions()
				.expect("no ext")
				.decimals(),
			9
		);
		assert_eq!(
			UncheckedTokenMintRef::from_account_view(&leg_mint_v, &PROG_ID).err(),
			Some(ProgramError::IncorrectProgramId)
		);

		// TokenProgramHandle::load_account & load_associated_token_account.
		let la = h_legacy
			.load_associated_token_account(&leg_ata_v, &wallet, &mint_addr)
			.expect("legacy ata");
		assert_eq!(la.program_id(), &token::ID);
		let la_checked = la.assert_ata_default_extensions().expect("legacy ata ext");
		assert_eq!(la_checked.program_id(), &token::ID);
		assert!(la_checked.legacy().is_some());
		assert!(la_checked.token_2022().is_none());
		assert_eq!(la_checked.mint(), &mint_addr);
		assert_eq!(la_checked.owner(), &wallet);
		assert_eq!(la_checked.amount(), 500);
		assert!(la_checked.delegate().is_none());
		assert!(!la_checked.is_native());
		assert!(la_checked.native_amount().is_none());
		assert_eq!(la_checked.delegated_amount(), 0);
		assert!(la_checked.close_authority().is_none());
		assert!(!la_checked.is_initialized());
		assert!(!la_checked.is_frozen());
		drop(la_checked);

		// Exercise rich TokenAccountRef fields (initialized, frozen, delegate, native, close_authority).
		let mut rich_ta_bytes = build_token_account_bytes(&mint_addr, &wallet, 1_234);
		rich_ta_bytes[72] = 1; // delegate = Some(PROG_ID)
		rich_ta_bytes[76..108].copy_from_slice(PROG_ID.as_ref());
		rich_ta_bytes[108] = 2; // state = Frozen (also initialized!)
		rich_ta_bytes[109] = 1; // is_native = Some(2_039_280)
		rich_ta_bytes[113..121].copy_from_slice(&2_039_280u64.to_le_bytes());
		rich_ta_bytes[121..129].copy_from_slice(&77u64.to_le_bytes());
		rich_ta_bytes[129] = 1; // close_authority = Some(wrong_wallet)
		rich_ta_bytes[133..165].copy_from_slice(wrong_wallet.as_ref());
		let mut rich_leg_acc = TestAccount::<256>::new(legacy_ata_addr, token::ID, false, true)
			.with_bytes(&rich_ta_bytes);
		let rich_leg_v = rich_leg_acc.view();
		let rich_leg = h_legacy
			.load_account(&rich_leg_v)
			.expect("load rich legacy")
			.assert_no_extensions()
			.expect("no ext");
		assert_eq!(rich_leg.delegate(), Some(&PROG_ID));
		assert!(rich_leg.is_native());
		assert_eq!(rich_leg.native_amount(), Some(2_039_280));
		assert_eq!(rich_leg.delegated_amount(), 77);
		assert_eq!(rich_leg.close_authority(), Some(&wrong_wallet));
		assert!(rich_leg.is_initialized());
		assert!(rich_leg.is_frozen());
		drop(rich_leg);

		let rich_t22_bytes =
			with_t22_ext(rich_ta_bytes, token_2022::state::AccountType::Account, None);
		let mut rich_t22_acc = TestAccount::<256>::new(t22_ata_addr, token_2022::ID, false, true)
			.with_bytes(&rich_t22_bytes);
		let rich_t22_v = rich_t22_acc.view();
		let rich_t22 = h_t22
			.load_account(&rich_t22_v)
			.expect("load rich t22")
			.assert_no_extensions()
			.expect("no ext");
		assert_eq!(rich_t22.program_id(), &token_2022::ID);
		assert!(rich_t22.legacy().is_none());
		assert!(rich_t22.token_2022().is_some());
		assert_eq!(rich_t22.mint(), &mint_addr);
		assert_eq!(rich_t22.owner(), &wallet);
		assert_eq!(rich_t22.delegate(), Some(&PROG_ID));
		assert!(rich_t22.is_native());
		assert_eq!(rich_t22.native_amount(), Some(2_039_280));
		assert_eq!(rich_t22.delegated_amount(), 77);
		assert_eq!(rich_t22.close_authority(), Some(&wrong_wallet));
		assert!(rich_t22.is_initialized());
		assert!(rich_t22.is_frozen());
		drop(rich_t22);

		let ta_imm = h_t22
			.load_associated_token_account(&t22_ata_imm_v, &wallet, &mint_addr)
			.expect("t22 ata imm");
		assert_eq!(ta_imm.program_id(), &token_2022::ID);
		assert_eq!(
			ta_imm
				.assert_ata_default_extensions()
				.expect("ImmutableOwner allowed")
				.amount(),
			750
		);
		assert_eq!(
			h_t22
				.load_account(&t22_ata_imm_v)
				.expect("load t22 imm")
				.assert_no_extensions()
				.err(),
			Some(ProgramError::InvalidAccountData)
		);
		assert_eq!(
			h_t22
				.load_account(&t22_ata_memo_v)
				.expect("load t22 memo")
				.assert_ata_default_extensions()
				.err(),
			Some(ProgramError::InvalidAccountData)
		);
		assert_eq!(
			h_t22
				.load_account(&t22_ata_memo_v)
				.expect("load t22 memo")
				.assert_extensions_allowed(&[token_2022::state::ExtensionType::MemoTransfer])
				.expect("allow memo")
				.amount(),
			900
		);
		assert_eq!(
			h_t22
				.load_account(&t22_ata_memo_v)
				.expect("load t22 memo")
				.allow_any_extensions()
				.amount(),
			900
		);
		assert_eq!(
			h_t22
				.load_associated_token_account(&t22_ata_bad_owner_v, &wallet, &mint_addr)
				.err(),
			Some(ProgramError::InvalidAccountData)
		);
		assert_eq!(
			t22_ata_bad_owner_v
				.as_associated_token_account(&wallet, &mint_addr, &token_2022::ID)
				.err(),
			Some(ProgramError::InvalidAccountData)
		);
		assert_eq!(
			h_t22
				.load_associated_token_account(&t22_ata_bad_mint_v, &wallet, &mint_addr)
				.err(),
			Some(ProgramError::InvalidAccountData)
		);
		assert_eq!(
			t22_ata_bad_mint_v
				.as_associated_token_account(&wallet, &mint_addr, &token_2022::ID)
				.err(),
			Some(ProgramError::InvalidAccountData)
		);
		let (pda_addr, expected_bump) =
			pina::try_find_program_address(&[b"handle-bump"], &PROG_ID).expect("pda");
		let mut pda_acc = TestAccount::<0>::new(pda_addr, PROG_ID, false, false);
		let pda_view = pda_acc.view();
		assert_eq!(
			(&pda_view)
				.assert_canonical_bump(&[b"handle-bump"], &PROG_ID)
				.expect("canonical bump"),
			expected_bump
		);
		assert_eq!(
			h_t22
				.load_associated_token_account(&t22_ata_imm_v, &wrong_wallet, &mint_addr)
				.err(),
			Some(ProgramError::InvalidSeeds)
		);
		assert_eq!(
			UncheckedTokenAccountRef::from_account_view(&leg_ata_v, &PROG_ID).err(),
			Some(ProgramError::IncorrectProgramId)
		);

		// UncheckedToken2022MintRef & UncheckedToken2022AccountRef direct methods.
		assert_eq!(
			UncheckedToken2022MintRef::from_account_view(&t22_mint_clean_v)
				.expect("t22 mint")
				.assert_no_extensions()
				.expect("no ext")
				.base
				.decimals(),
			9
		);
		assert_eq!(
			UncheckedToken2022MintRef::from_account_view(&t22_mint_ext_v)
				.expect("t22 mint ext")
				.assert_no_extensions()
				.err(),
			Some(ProgramError::InvalidAccountData)
		);
		assert_eq!(
			UncheckedToken2022MintRef::from_account_view(&t22_mint_ext_v)
				.expect("t22 mint ext")
				.assert_extensions_allowed(&[token_2022::state::ExtensionType::MintCloseAuthority])
				.expect("allowed")
				.base
				.supply(),
			2_000_000
		);
		assert_eq!(
			UncheckedToken2022MintRef::from_account_view(&t22_mint_ext_v)
				.expect("t22 mint ext")
				.allow_any_extensions()
				.base
				.decimals(),
			9
		);

		assert_eq!(ATA_DEFAULT_EXTENSIONS.len(), 1);
		assert_eq!(
			UncheckedToken2022AccountRef::from_account_view(&t22_ata_imm_v)
				.expect("t22 acc")
				.assert_ata_default_extensions()
				.expect("ata default")
				.base
				.amount(),
			750
		);
		assert_eq!(
			UncheckedToken2022AccountRef::from_account_view(&t22_ata_imm_v)
				.expect("t22 acc")
				.assert_no_extensions()
				.err(),
			Some(ProgramError::InvalidAccountData)
		);
		assert_eq!(
			UncheckedToken2022AccountRef::from_account_view(&t22_ata_memo_v)
				.expect("t22 acc memo")
				.assert_extensions_allowed(&[token_2022::state::ExtensionType::MemoTransfer])
				.expect("allow memo")
				.base
				.amount(),
			900
		);
		assert_eq!(
			UncheckedToken2022AccountRef::from_account_view(&t22_ata_memo_v)
				.expect("t22 acc memo")
				.allow_any_extensions()
				.base
				.amount(),
			900
		);

		// AsTokenAccount on ReadonlyAccount and WritableAccount (all 7 methods each!).
		{
			let ro_leg_mint = ReadonlyAccount::new(&leg_mint_v);
			assert_eq!(ro_leg_mint.as_token_mint().expect("ro mint").decimals(), 6);
			assert_eq!(
				ro_leg_mint
					.as_token_mint_for_program(&token::ID)
					.expect("ro mint prog")
					.assert_no_extensions()
					.expect("no ext")
					.decimals(),
				6
			);
			let ro_leg_ata = ReadonlyAccount::new(&leg_ata_v);
			assert_eq!(ro_leg_ata.as_token_account().expect("ro ta").amount(), 500);
			assert_eq!(
				ro_leg_ata
					.as_token_account_for_program(&token::ID)
					.expect("ro ta prog")
					.assert_no_extensions()
					.expect("no ext")
					.amount(),
				500
			);
			assert_eq!(
				ro_leg_ata
					.as_associated_token_account(&wallet, &mint_addr, &token::ID)
					.expect("ro ata")
					.assert_no_extensions()
					.expect("no ext")
					.amount(),
				500
			);
			let ro_t22_mint = ReadonlyAccount::new(&t22_mint_clean_v);
			assert_eq!(
				ro_t22_mint
					.as_token_2022_mint()
					.expect("ro t22 mint")
					.assert_no_extensions()
					.expect("no ext")
					.base
					.decimals(),
				9
			);
			let ro_t22_ata = ReadonlyAccount::new(&t22_ata_imm_v);
			assert_eq!(
				ro_t22_ata
					.as_token_2022_account()
					.expect("ro t22 ta")
					.assert_ata_default_extensions()
					.expect("imm")
					.base
					.amount(),
				750
			);
		}
		{
			let rw_leg_mint = WritableAccount::try_new(&mut leg_mint_v).expect("rw leg mint");
			assert_eq!(rw_leg_mint.as_token_mint().expect("rw mint").decimals(), 6);
			assert_eq!(
				rw_leg_mint
					.as_token_mint_for_program(&token::ID)
					.expect("rw mint prog")
					.assert_no_extensions()
					.expect("no ext")
					.decimals(),
				6
			);
			let rw_leg_ata = WritableAccount::try_new(&mut leg_ata_v).expect("rw leg ata");
			assert_eq!(rw_leg_ata.as_token_account().expect("rw ta").amount(), 500);
			assert_eq!(
				rw_leg_ata
					.as_token_account_for_program(&token::ID)
					.expect("rw ta prog")
					.assert_no_extensions()
					.expect("no ext")
					.amount(),
				500
			);
			assert_eq!(
				rw_leg_ata
					.as_associated_token_account(&wallet, &mint_addr, &token::ID)
					.expect("rw ata")
					.assert_no_extensions()
					.expect("no ext")
					.amount(),
				500
			);
			let rw_t22_mint = WritableAccount::try_new(&mut t22_mint_clean_v).expect("rw t22 mint");
			assert_eq!(
				rw_t22_mint
					.as_token_2022_mint()
					.expect("rw t22 mint")
					.assert_no_extensions()
					.expect("no ext")
					.base
					.decimals(),
				9
			);
			let rw_t22_ata = WritableAccount::try_new(&mut t22_ata_imm_v).expect("rw t22 ata");
			assert_eq!(
				rw_t22_ata
					.as_token_2022_account()
					.expect("rw t22 ta")
					.assert_ata_default_extensions()
					.expect("imm")
					.base
					.amount(),
				750
			);
		}

		// TokenProgramHandle CPI helpers: holding an active borrow returns
		// AccountBorrowFailed from the upstream Pinocchio instruction builder
		// before reaching the SBF syscall, proving each method delegates cleanly.
		let mut auth_acc = TestAccount::<0>::new(wallet, PROG_ID, true, false);
		let auth_v = auth_acc.view();
		{
			let _borrow = leg_ata_v.try_borrow().expect("borrow leg_ata");
			assert_eq!(
				h_legacy.transfer(&leg_ata_v, &t22_ata_imm_v, &auth_v, 10, &[]),
				Err(ProgramError::AccountBorrowFailed)
			);
			assert_eq!(
				h_t22.transfer_checked(
					&leg_ata_v,
					&t22_mint_clean_v,
					&t22_ata_imm_v,
					&auth_v,
					10,
					9,
					&[]
				),
				Err(ProgramError::AccountBorrowFailed)
			);
			assert_eq!(
				h_t22.mint_to(&t22_mint_clean_v, &leg_ata_v, &auth_v, 10, &[]),
				Err(ProgramError::AccountBorrowFailed)
			);
			assert_eq!(
				h_legacy.burn(&leg_ata_v, &leg_mint_v, &auth_v, 10, &[]),
				Err(ProgramError::AccountBorrowFailed)
			);
			assert_eq!(
				h_legacy.close_account(&leg_ata_v, &auth_v, &auth_v, &[]),
				Err(ProgramError::AccountBorrowFailed)
			);
		}
	}
}
