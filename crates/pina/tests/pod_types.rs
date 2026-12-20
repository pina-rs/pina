#![forbid(unsafe_code)]
#![cfg(feature = "derive")]
#![allow(dead_code, missing_docs)]

//! End-to-end runtime coverage for `#[pod]` reusable fixed structs and unit
//! enums nested inside `#[account]`, `#[instruction]`, `#[event]`, and other
//! `#[pod]` schemas — compiled under `#![forbid(unsafe_code)]`.

use core::mem::align_of;
use core::mem::size_of;

use pina::*;

const MAX_TIERS: usize = 3;
const LABEL_LEN: usize = 8;

#[pod(crate = ::pina)]
pub enum OrderSide {
	Bid = 0,
	Ask = 1,
}

#[pod(crate = ::pina)]
#[repr(u16)]
pub enum PriorityLevel {
	Low = 1,
	Medium = 10,
	High = 1000,
}

#[pod(crate = ::pina)]
#[repr(u32)]
pub enum MarketPhase {
	Init = 0,
	Open = 1,
	Halted = 2,
}

#[pod(crate = ::pina)]
#[repr(u64)]
pub enum SettlementCode {
	Pending = 0,
	Settled = 1,
}

#[pod(crate = ::pina)]
pub struct FeeTier {
	pub min_volume: u64,
	pub maker_bps: u16,
	pub taker_bps: u16,
	pub active: bool,
	pub side: OrderSide,
}

#[pod(crate = ::pina)]
pub struct FeeSchedule {
	pub authority: Address,
	pub priority: PriorityLevel,
	pub default_tier: FeeTier,
	pub fallback: Option<FeeTier>,
	pub tiers: [FeeTier; 2],
	pub label: String<8>,
	pub dynamic_tiers: Vec<FeeTier, 3>,
}

#[discriminator(crate = ::pina, primitive = u8, final)]
pub enum PodAccountKind {
	Market = 1,
	CompactMarket = 2,
}

#[discriminator(crate = ::pina, primitive = u8, final)]
pub enum PodInstructionKind {
	UpdateFees = 1,
	CompactBatch = 2,
}

#[discriminator(crate = ::pina, primitive = u8, final)]
pub enum PodEventKind {
	FeesUpdated = 1,
}

#[account(crate = ::pina, discriminator = PodAccountKind)]
pub struct Market {
	pub schedule: FeeSchedule,
	pub phase: MarketPhase,
	pub settlement: SettlementCode,
	pub maybe_side: Option<OrderSide>,
}

#[instruction(crate = ::pina, discriminator = PodInstructionKind)]
pub struct UpdateFees {
	pub tier: FeeTier,
	pub side: OrderSide,
	pub optional_tier: Option<FeeTier>,
}

#[event(crate = ::pina, discriminator = PodEventKind)]
pub struct FeesUpdated {
	pub tier: FeeTier,
	pub priority: PriorityLevel,
}

#[test]
fn pod_enum_and_struct_layouts_are_align_one_and_exact_size() {
	assert_eq!(align_of::<OrderSideZc>(), 1);
	assert_eq!(size_of::<OrderSideZc>(), 1);
	assert_eq!(align_of::<PriorityLevelZc>(), 1);
	assert_eq!(size_of::<PriorityLevelZc>(), 2);
	assert_eq!(align_of::<MarketPhaseZc>(), 1);
	assert_eq!(size_of::<MarketPhaseZc>(), 4);
	assert_eq!(align_of::<SettlementCodeZc>(), 1);
	assert_eq!(size_of::<SettlementCodeZc>(), 8);

	// 8 + 2 + 2 + 1 + 1 = 14 bytes.
	assert_eq!(align_of::<FeeTierZc>(), 1);
	assert_eq!(size_of::<FeeTierZc>(), 14);

	// 32 (Address) + 2 (PriorityLevel) + 14 (FeeTier) + (1 + 14) (Option<FeeTier>)
	// + 2 * 14 ([FeeTier; 2]) + (1 + 8) (String<8>) + (2 + 3 * 14) (Vec<FeeTier, 3>)
	// = 32 + 2 + 14 + 15 + 28 + 9 + 44 = 144 bytes.
	assert_eq!(align_of::<FeeScheduleZc>(), 1);
	assert_eq!(size_of::<FeeScheduleZc>(), 144);

	// 1 (disc) + 144 (schedule) + 4 (phase) + 8 (settlement) + 2 (Option<OrderSide>).
	assert_eq!(Market::SIZE, 1 + 144 + 4 + 8 + 2);
}

#[test]
fn nested_pod_structs_and_enums_roundtrip_in_fixed_account_instruction_and_event() {
	let authority = Address::new_from_array([9u8; 32]);
	let primary = FeeTier {
		min_volume: 100_000,
		maker_bps: 5,
		taker_bps: 20,
		active: true,
		side: OrderSide::Bid,
	};
	let secondary = FeeTier {
		min_volume: 500_000,
		maker_bps: 2,
		taker_bps: 10,
		active: false,
		side: OrderSide::Ask,
	};

	let mut label = String::<LABEL_LEN>::default();
	label.try_set("primary").expect("fits in 8 bytes");
	let mut dynamic_tiers = Vec::<FeeTier, MAX_TIERS>::default();
	dynamic_tiers.try_push(primary).expect("first tier fits");
	dynamic_tiers.try_push(secondary).expect("second tier fits");

	let schedule = FeeSchedule {
		authority,
		priority: PriorityLevel::High,
		default_tier: primary,
		fallback: Some(secondary),
		tiers: [primary, secondary],
		label,
		dynamic_tiers,
	};

	let mut account_bytes = [0u8; Market::SIZE];
	Market::initialize(&mut account_bytes, |market| {
		market.schedule = schedule.into();
		market.phase = MarketPhase::Open.into();
		market.settlement = SettlementCode::Settled.into();
		market.maybe_side = PodOption::some(OrderSide::Ask.into());
		Ok(())
	})
	.expect("market initialization succeeds");

	let market = Market::try_from_bytes(&account_bytes).expect("market decodes");
	assert_eq!(market.schedule().authority(), &authority);
	assert_eq!(*market.schedule().priority(), PriorityLevel::High);
	assert_eq!(market.schedule().default_tier().min_volume(), 100_000);
	assert_eq!(market.schedule().default_tier().maker_bps(), 5);
	assert!(market.schedule().default_tier().active());
	assert!(market.schedule().default_tier().side().is(OrderSide::Bid));
	assert_eq!(
		market
			.schedule()
			.fallback()
			.expect("fallback is present")
			.taker_bps(),
		10
	);
	assert_eq!(market.schedule().label(), "primary");
	assert_eq!(market.schedule().dynamic_tiers().len(), 2);
	assert_eq!(
		market
			.schedule()
			.to_native()
			.expect("nested to_native succeeds"),
		schedule
	);
	assert_eq!(*market.phase(), MarketPhase::Open);
	assert_eq!(*market.settlement(), SettlementCode::Settled);
	assert_eq!(
		market.maybe_side().expect("side present").try_to_enum(),
		Ok(OrderSide::Ask)
	);

	// Instruction roundtrip.
	let mut ix_bytes = [0u8; UpdateFees::SIZE];
	UpdateFees::initialize(&mut ix_bytes, |ix| {
		ix.tier = primary.into();
		ix.side = OrderSide::Ask.into();
		ix.optional_tier = PodOption::some(secondary.into());
		Ok(())
	})
	.expect("instruction initializes");
	let ix = UpdateFees::try_from_bytes(&ix_bytes).expect("instruction decodes");
	assert_eq!(ix.tier().to_native().expect("tier native"), primary);
	assert_eq!(*ix.side(), OrderSide::Ask);
	assert_eq!(
		ix.optional_tier()
			.expect("optional tier")
			.to_native()
			.expect("optional native"),
		secondary
	);

	// Event roundtrip.
	let mut ev_bytes = [0u8; FeesUpdated::SIZE];
	FeesUpdated::initialize(&mut ev_bytes, |ev| {
		ev.tier = secondary.into();
		ev.priority = PriorityLevel::Medium.into();
		Ok(())
	})
	.expect("event initializes");
	let ev = FeesUpdated::try_from_bytes(&ev_bytes).expect("event decodes");
	assert_eq!(ev.tier().to_native().expect("event tier"), secondary);
	assert_eq!(*ev.priority(), PriorityLevel::Medium);
}

#[test]
fn nested_pod_validation_rejects_corrupted_enum_bool_utf8_and_option_bytes() {
	let tier = FeeTier {
		min_volume: 10,
		maker_bps: 1,
		taker_bps: 2,
		active: true,
		side: OrderSide::Bid,
	};

	let mut base = [0u8; Market::SIZE];
	Market::initialize(&mut base, |market| {
		market.schedule.priority = PriorityLevel::Low.into();
		market.schedule.default_tier = tier.into();
		market.schedule.fallback = PodOption::some(tier.into());
		market.schedule.tiers = [tier.into(), tier.into()];
		market.schedule.label.try_set("ok")?;
		market.schedule.dynamic_tiers.try_push(tier)?;
		market.phase = MarketPhase::Init.into();
		market.settlement = SettlementCode::Pending.into();
		Ok(())
	})
	.expect("valid market");

	// Corrupt PriorityLevel (u16 at offset 1 + 32 = 33) with invalid discriminant 0.
	let mut bad_enum = base;
	bad_enum[33] = 0;
	bad_enum[34] = 0;
	assert!(Market::try_from_bytes(&bad_enum).is_err());

	// Corrupt nested bool inside default_tier (offset 1 + 32 + 2 + 12 = 47).
	let mut bad_bool = base;
	bad_bool[47] = 2;
	assert!(Market::try_from_bytes(&bad_bool).is_err());

	// Corrupt nested OrderSide inside default_tier (offset 48).
	let mut bad_side = base;
	bad_side[48] = 9;
	assert!(Market::try_from_bytes(&bad_side).is_err());

	// Corrupt Option<FeeTier> tag (offset 1 + 32 + 2 + 14 = 49).
	let mut bad_opt_tag = base;
	bad_opt_tag[49] = 2;
	assert!(Market::try_from_bytes(&bad_opt_tag).is_err());

	// Corrupt nested String<8> UTF-8 inside FeeSchedule (offset 1 + 32 + 2 + 14 + 15 + 28 = 92; payload at 93).
	let mut bad_utf8 = base;
	bad_utf8[93] = 0xFF;
	assert!(Market::try_from_bytes(&bad_utf8).is_err());
}

#[cfg(feature = "compact")]
mod compact_tests {
	use super::*;

	#[account(crate = ::pina, discriminator = PodAccountKind, variant = CompactMarket, compact)]
	pub struct CompactMarket {
		pub default_tier: FeeTier,
		pub side: OrderSide,
		pub fallback: Option<FeeTier>,
		pub fixed_tiers: [FeeTier; 2],
		pub dynamic_tiers: Vec<FeeTier, 4>,
		pub optional_tiers: Option<Vec<FeeTier, 2>>,
	}

	#[instruction(crate = ::pina, discriminator = PodInstructionKind, variant = CompactBatch, compact)]
	pub struct CompactBatch {
		pub side: OrderSide,
		pub tiers: Vec<FeeTier, 4>,
	}

	#[test]
	fn compact_account_and_instruction_compose_with_pod_types_and_patches() {
		let bid_tier = FeeTier {
			min_volume: 1_000,
			maker_bps: 3,
			taker_bps: 8,
			active: true,
			side: OrderSide::Bid,
		};
		let ask_tier = FeeTier {
			min_volume: 5_000,
			maker_bps: 1,
			taker_bps: 5,
			active: false,
			side: OrderSide::Ask,
		};

		let tail_slice = [FeeTierZc::from(bid_tier), FeeTierZc::from(ask_tier)];
		let opt_slice = [FeeTierZc::from(ask_tier)];
		let init_patch = CompactMarketPatch::new()
			.default_tier(bid_tier)
			.side(OrderSide::Bid)
			.fallback(Some(ask_tier))
			.fixed_tiers([bid_tier, ask_tier])
			.replace_dynamic_tiers(&tail_slice)
			.replace_optional_tiers(Some(&opt_slice));

		let mut buf = [0u8; CompactMarket::MAX_SIZE];
		let written = CompactMarket::initialize(&mut buf, &init_patch).expect("compact initialize");
		assert!(written > CompactMarket::HEADER_SIZE && written <= CompactMarket::MAX_SIZE);

		let view = CompactMarket::try_from_bytes(&buf[..written]).expect("compact read");
		assert_eq!(view.default_tier.to_native().expect("native"), bid_tier);
		assert_eq!(view.side, OrderSide::Bid);
		assert_eq!(
			view.fallback
				.get_ref()
				.expect("fallback")
				.to_native()
				.expect("fb"),
			ask_tier
		);
		assert_eq!(view.fixed_tiers[0].maker_bps(), 3);
		assert_eq!(view.fixed_tiers[1].maker_bps(), 1);
		assert_eq!(view.dynamic_tiers().len(), 2);
		assert_eq!(view.optional_tiers().expect("opt tiers").len(), 1);

		// Update inline pod struct + enum + clear optional tail in place.
		let update_patch = CompactMarketPatch::new()
			.default_tier(ask_tier)
			.side(OrderSide::Ask)
			.fallback(None::<FeeTier>)
			.replace_optional_tiers(None);
		let new_len = CompactMarket::updated_len(&buf[..written], &update_patch).expect("len");
		CompactMarket::update(&mut buf[..written], &update_patch).expect("update");
		let updated = CompactMarket::try_from_bytes(&buf[..new_len]).expect("re-read");
		assert_eq!(updated.default_tier.maker_bps(), 1);
		assert_eq!(updated.side, OrderSide::Ask);
		assert!(updated.fallback.is_none());
		assert!(updated.optional_tiers().is_none());

		// Corrupt dynamic tail element's enum discriminant -> rejected.
		let mut corrupted = buf;
		corrupted[new_len - 1] = 77;
		assert!(CompactMarket::try_from_bytes(&corrupted[..new_len]).is_err());

		// Compact instruction with Vec<FeeTier, 4>.
		let ix_patch = CompactBatchPatch::new()
			.side(OrderSide::Ask)
			.replace_tiers(&tail_slice);
		let ix_len = CompactBatch::projected_bytes(tail_slice.len()).expect("ix len");
		let mut ix_buf = [0u8; CompactBatch::MAX_SIZE];
		let ix_written =
			CompactBatch::initialize(&mut ix_buf[..ix_len], &ix_patch).expect("ix init");
		assert_eq!(ix_written, ix_len);
		let ix_view = CompactBatch::try_from_bytes(&ix_buf[..ix_written]).expect("ix read");
		assert_eq!(ix_view.side, OrderSide::Ask);
		assert_eq!(ix_view.tiers().len(), 2);
	}
}

#[cfg(all(feature = "floats", feature = "fixed"))]
mod numeric_pod_tests {
	use pina::fixed::FixedU64;
	use pina::fixed::types::extra::U16;

	use super::*;

	#[pod(crate = ::pina)]
	pub struct QuoteSpec {
		pub price: FixedU64<U16>,
		pub maybe_price: Option<FixedU64<U16>>,
		pub levels: [FixedU64<U16>; 2],
		pub weight: f32,
		pub rate: f64,
	}

	#[discriminator(crate = ::pina, primitive = u8, final)]
	pub enum NumericKind {
		Oracle = 1,
	}

	#[account(crate = ::pina, discriminator = NumericKind)]
	pub struct Oracle {
		pub quote: QuoteSpec,
	}

	#[test]
	fn pod_struct_supports_floats_and_fixed_point_fields() {
		let p1 = FixedU64::<U16>::from_num(42.5);
		let p2 = FixedU64::<U16>::from_num(100.25);
		let spec = QuoteSpec {
			price: p1,
			maybe_price: Some(p2),
			levels: [p1, p2],
			weight: 0.75_f32,
			rate: 1.5_f64,
		};

		let mut bytes = [0u8; Oracle::SIZE];
		Oracle::initialize(&mut bytes, |oracle| {
			oracle.quote = spec.into();
			Ok(())
		})
		.expect("oracle init");

		let oracle = Oracle::try_from_bytes(&bytes).expect("oracle decode");
		let native = oracle.quote().to_native().expect("to_native");
		assert_eq!(native, spec);
	}
}

#[cfg(feature = "validation")]
mod validation_tests {
	use super::*;

	#[discriminator(crate = ::pina, primitive = u8, final)]
	pub enum ValidatedKind {
		GuardedMarket = 1,
	}

	fn check_market(market: &GuardedMarketZc) -> ProgramResult {
		if market.fees().maker_bps() > market.fees().taker_bps() {
			return Err(ProgramError::InvalidAccountData);
		}
		Ok(())
	}

	#[account(
		crate = ::pina,
		discriminator = ValidatedKind,
		validate(with = check_market)
	)]
	pub struct GuardedMarket {
		pub fees: FeeTier,
		#[pina(validate(len >= 1))]
		pub tiers: Vec<FeeTier, 4>,
	}

	#[test]
	fn enclosing_account_validation_works_with_pod_fields() {
		let valid_tier = FeeTier {
			min_volume: 100,
			maker_bps: 5,
			taker_bps: 10,
			active: true,
			side: OrderSide::Bid,
		};
		let invalid_tier = FeeTier {
			min_volume: 100,
			maker_bps: 50,
			taker_bps: 10,
			active: true,
			side: OrderSide::Bid,
		};

		let mut bytes = [0u8; GuardedMarket::SIZE];
		GuardedMarket::initialize(&mut bytes, |market| {
			market.fees = valid_tier.into();
			market.tiers.try_push(valid_tier)?;
			Ok(())
		})
		.expect("valid guarded market");

		// Empty tiers fails `len >= 1`.
		let mut empty_tiers = [0u8; GuardedMarket::SIZE];
		assert!(
			GuardedMarket::initialize(&mut empty_tiers, |market| {
				market.fees = valid_tier.into();
				Ok(())
			})
			.is_err()
		);

		// Maker > taker fails cross-field hook.
		let mut bad_fees = [0u8; GuardedMarket::SIZE];
		assert!(
			GuardedMarket::initialize(&mut bad_fees, |market| {
				market.fees = invalid_tier.into();
				market.tiers.try_push(valid_tier)?;
				Ok(())
			})
			.is_err()
		);
	}
}

mod edge_case_tests {
	use super::*;

	mod scoped {
		use pina::*;

		#[pod(crate = ::pina)]
		pub enum ScopedEnum {
			Zero = 0,
			One = 1,
		}

		#[pod(crate = ::pina)]
		pub struct ScopedLeaf {
			pub tag: ScopedEnum,
			pub value: u32,
		}
	}

	#[pod(crate = ::pina)]
	pub enum SingleZero {
		Only = 0,
	}

	#[pod(crate = ::pina)]
	pub enum SingleNonZero {
		Only = 7,
	}

	#[pod(crate = ::pina)]
	#[repr(u8)]
	pub enum MaxU8Enum {
		Min = 0,
		Max = 255,
	}

	#[pod(crate = ::pina)]
	#[repr(u16)]
	pub enum MaxU16Enum {
		Max = 65_535,
	}

	#[pod(crate = ::pina)]
	#[repr(u32)]
	pub enum MaxU32Enum {
		Max = 4_294_967_295,
	}

	#[pod(crate = ::pina)]
	#[repr(u64)]
	pub enum MaxU64Enum {
		Max = 18_446_744_073_709_551_615,
	}

	#[pod(crate = ::pina)]
	pub struct DeepLevel1 {
		pub leaf: scoped::ScopedLeaf,
		pub non_zero: SingleNonZero,
	}

	#[pod(crate = ::pina)]
	pub struct DeepLevel2 {
		pub inner: DeepLevel1,
		pub grid: [[scoped::ScopedLeaf; 2]; 2],
		pub empty_arr: [scoped::ScopedLeaf; 0],
		pub opt_arr: Option<[scoped::ScopedEnum; 2]>,
	}

	#[pod(crate = ::pina)]
	pub struct DeepLevel3 {
		pub level2: DeepLevel2,
		pub only_zero: SingleZero,
		pub max_u8: MaxU8Enum,
		pub max_u16: MaxU16Enum,
		pub max_u32: MaxU32Enum,
		pub max_u64: MaxU64Enum,
		pub opt_label: Option<String<8>>,
		pub opt_vec: Option<Vec<scoped::ScopedLeaf, 2>>,
		pub pfx1: PodVec<scoped::ScopedLeaf, 2, 1>,
		pub pfx4: PodVec<scoped::ScopedEnum, 2, 4>,
		pub pfx8: PodVec<SingleZero, 2, 8>,
		pub pstr2: PodString<8, 2>,
	}

	#[discriminator(crate = ::pina, primitive = u8, final)]
	pub enum EdgeAccountKind {
		Deep = 1,
		ClearCheck = 2,
		CompactNonZero = 3,
		NonZeroFees = 4,
	}

	#[account(crate = ::pina, discriminator = EdgeAccountKind, variant = Deep)]
	pub struct DeepAccount {
		pub root: DeepLevel3,
	}

	#[account(crate = ::pina, discriminator = EdgeAccountKind, variant = ClearCheck)]
	pub struct ClearCheckAccount {
		pub opt: Option<FeeTier>,
		pub list: Vec<FeeTier, 3>,
	}

	#[test]
	fn deep_nesting_module_paths_boundary_discriminants_and_containers_roundtrip() {
		let leaf_a = scoped::ScopedLeaf {
			tag: scoped::ScopedEnum::Zero,
			value: 11,
		};
		let leaf_b = scoped::ScopedLeaf {
			tag: scoped::ScopedEnum::One,
			value: 22,
		};

		let mut opt_label = String::<8>::default();
		opt_label.try_set("edge").expect("label fits");
		let mut opt_vec = Vec::<scoped::ScopedLeaf, 2>::default();
		opt_vec.try_push(leaf_a).expect("push leaf_a");
		let mut pfx1 = PodVec::<scoped::ScopedLeaf, 2, 1>::default();
		pfx1.try_push(leaf_b).expect("push pfx1");
		let mut pfx4 = PodVec::<scoped::ScopedEnum, 2, 4>::default();
		pfx4.try_push(scoped::ScopedEnum::One).expect("push pfx4");
		let mut pfx8 = PodVec::<SingleZero, 2, 8>::default();
		pfx8.try_push(SingleZero::Only).expect("push pfx8");
		let mut pstr2 = PodString::<8, 2>::default();
		pstr2.try_set("ok").expect("pstr2 fits");

		let root = DeepLevel3 {
			level2: DeepLevel2 {
				inner: DeepLevel1 {
					leaf: leaf_a,
					non_zero: SingleNonZero::Only,
				},
				grid: [[leaf_a, leaf_b], [leaf_b, leaf_a]],
				empty_arr: [],
				opt_arr: Some([scoped::ScopedEnum::Zero, scoped::ScopedEnum::One]),
			},
			only_zero: SingleZero::Only,
			max_u8: MaxU8Enum::Max,
			max_u16: MaxU16Enum::Max,
			max_u32: MaxU32Enum::Max,
			max_u64: MaxU64Enum::Max,
			opt_label: Some(opt_label),
			opt_vec: Some(opt_vec),
			pfx1,
			pfx4,
			pfx8,
			pstr2,
		};

		// Empty initialization MUST fail because `DeepLevel1` transitively contains
		// non-zero-based enums (`SingleNonZero`, `MaxU16Enum`, `MaxU32Enum`, `MaxU64Enum`),
		// AND failed initialization MUST zero the destination buffer even after partial writes.
		let mut failed_buf = [0xAAu8; DeepAccount::SIZE];
		let err = DeepAccount::initialize(&mut failed_buf, |acct| {
			acct.root.level2.inner.leaf = leaf_b.into();
			Ok(())
		});
		assert!(err.is_err());
		assert!(
			failed_buf.iter().all(|&b| b == 0),
			"failed initialize must clear destination buffer to all zeros"
		);

		let mut buf = [0u8; DeepAccount::SIZE];
		DeepAccount::initialize(&mut buf, |acct| {
			acct.root = root.into();
			Ok(())
		})
		.expect("deep initialization succeeds");

		let decoded = DeepAccount::try_from_bytes(&buf).expect("deep account decodes");
		assert_eq!(decoded.root().to_native().expect("to_native"), root);
		assert_eq!(decoded.root().level2().grid()[0][1].value(), 22);
		assert_eq!(decoded.root().level2().empty_arr().len(), 0);
		assert_eq!(*decoded.root().max_u8(), MaxU8Enum::Max);
		assert_eq!(*decoded.root().max_u16(), MaxU16Enum::Max);
		assert_eq!(*decoded.root().max_u32(), MaxU32Enum::Max);
		assert_eq!(*decoded.root().max_u64(), MaxU64Enum::Max);

		// Corrupting MaxU64Enum at its exact field offset (leaving max_u8/max_u16/max_u32
		// intact) is rejected.
		let mut bad_u64 = buf;
		let u64_pos = core::mem::offset_of!(DeepAccountZc, root)
			+ core::mem::offset_of!(DeepLevel3Zc, max_u64);
		assert_eq!(&buf[u64_pos..u64_pos + 8], &u64::MAX.to_le_bytes());
		bad_u64[u64_pos] = 0xFE;
		assert!(DeepAccount::try_from_bytes(&bad_u64).is_err());
	}

	#[pod(crate = ::pina)]
	pub struct NonZeroFees {
		pub floor_bps: u16,
	}

	#[account(crate = ::pina, discriminator = EdgeAccountKind, variant = NonZeroFees)]
	pub struct NonZeroFeesAccount {
		pub fees: NonZeroFees,
		pub opt_fees: Option<NonZeroFees>,
		pub list_fees: [NonZeroFees; 2],
	}

	#[test]
	fn user_pod_struct_starting_with_nonzero_prefix_is_accepted() {
		let fees = NonZeroFees { floor_bps: 15 };
		let mut buf = [0u8; NonZeroFeesAccount::SIZE];
		NonZeroFeesAccount::initialize(&mut buf, |acct| {
			acct.fees = fees.into();
			acct.opt_fees = PodOption::some(fees.into());
			acct.list_fees = [fees.into(), fees.into()];
			Ok(())
		})
		.expect("init NonZeroFeesAccount");
		let decoded = NonZeroFeesAccount::try_from_bytes(&buf).expect("decode NonZeroFeesAccount");
		assert_eq!(decoded.fees().floor_bps(), 15);
		assert_eq!(decoded.opt_fees().expect("some").floor_bps(), 15);
		assert_eq!(decoded.list_fees()[1].floor_bps(), 15);
	}

	#[test]
	fn clearing_option_and_shortening_vec_zeroes_inactive_pod_bytes() {
		let tier = FeeTier {
			min_volume: u64::MAX,
			maker_bps: u16::MAX,
			taker_bps: u16::MAX,
			active: true,
			side: OrderSide::Ask,
		};

		let mut buf = [0u8; ClearCheckAccount::SIZE];
		ClearCheckAccount::initialize(&mut buf, |acct| {
			acct.opt = PodOption::some(tier.into());
			acct.list.try_push(tier)?;
			acct.list.try_push(tier)?;
			Ok(())
		})
		.expect("init succeeds");

		{
			let acct = ClearCheckAccount::try_from_bytes_mut(&mut buf).expect("mut decode");
			acct.opt.clear();
			acct.list.clear();
		}

		// Discriminator is byte 0; every remaining byte in Option and Vec capacity must be zero.
		assert_eq!(buf[0], EdgeAccountKind::ClearCheck as u8);
		assert!(
			buf[1..].iter().all(|&b| b == 0),
			"cleared Option<Pod> and Vec<Pod, N> must zero inactive capacity"
		);
	}

	#[cfg(feature = "compact")]
	#[account(crate = ::pina, discriminator = EdgeAccountKind, variant = CompactNonZero, compact)]
	pub struct CompactNonZeroAccount {
		pub nested: DeepLevel1,
		pub items: Vec<FeeTier, 4>,
	}

	#[cfg(feature = "compact")]
	#[test]
	fn compact_account_rejects_zero_default_for_nested_non_zero_enum_and_zeroes_shrunk_tail() {
		// Default patch leaves nested `SingleNonZero` at 0 -> must fail validation.
		let mut buf = [0u8; CompactNonZeroAccount::MAX_SIZE];
		let empty_patch = CompactNonZeroAccountPatch::new();
		assert!(CompactNonZeroAccount::initialize(&mut buf, &empty_patch).is_err());

		let nested = DeepLevel1 {
			leaf: scoped::ScopedLeaf {
				tag: scoped::ScopedEnum::One,
				value: 42,
			},
			non_zero: SingleNonZero::Only,
		};
		let tier = FeeTier {
			min_volume: 99,
			maker_bps: 7,
			taker_bps: 14,
			active: true,
			side: OrderSide::Ask,
		};
		let two = [FeeTierZc::from(tier), FeeTierZc::from(tier)];
		let init_patch = CompactNonZeroAccountPatch::new()
			.nested(nested)
			.replace_items(&two);
		let written =
			CompactNonZeroAccount::initialize(&mut buf, &init_patch).expect("valid compact init");

		// Shrink tail to empty and confirm removed bytes inside the original slice are zeroed.
		let shrink_patch = CompactNonZeroAccountPatch::new().replace_items(&[]);
		let new_len =
			CompactNonZeroAccount::updated_len(&buf[..written], &shrink_patch).expect("new_len");
		assert_eq!(new_len, CompactNonZeroAccount::HEADER_SIZE);
		CompactNonZeroAccount::update(&mut buf[..written], &shrink_patch).expect("shrink");
		assert!(
			buf[new_len..written].iter().all(|&b| b == 0),
			"removed compact tail bytes must be zeroed on shrink"
		);

		let view = CompactNonZeroAccount::try_from_bytes(&buf[..new_len]).expect("re-read");
		assert_eq!(view.nested.to_native().expect("nested native"), nested);
		assert_eq!(view.items().len(), 0);
	}
}
