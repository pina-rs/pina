#![cfg(feature = "compact")]
#![allow(missing_docs)]

use pina::*;

#[discriminator(crate = ::pina)]
enum CompactIxKind {
	PostMemo = 1,
	VerifyPayload = 2,
	MultiTail = 3,
	ValidatedMemo = 4,
}

#[instruction(crate = ::pina, discriminator = CompactIxKind::PostMemo, compact)]
struct PostMemoIx {
	pub nonce: u64,
	pub memo: String<64>,
}

#[instruction(crate = ::pina, discriminator = CompactIxKind::VerifyPayload, compact)]
struct VerifyPayloadIx {
	pub scheme: u8,
	pub author: Address,
	pub digest: [u8; 32],
	pub signature: Vec<u8, 1280>,
}

#[instruction(crate = ::pina, discriminator = CompactIxKind::MultiTail, compact)]
struct MultiTailIx {
	pub urgent: bool,
	pub seq: u32,
	pub title: String<32>,
	pub payload: PodVec<u8, 256, 2>,
	pub note: Option<String<48>>,
}

#[cfg(feature = "validation")]
#[instruction(
	crate = ::pina,
	discriminator = CompactIxKind::ValidatedMemo,
	compact,
	validate(with = validate_memo_ix)
)]
struct ValidatedMemoIx {
	#[pina(validate(value >= 1 && value <= 10))]
	pub priority: u8,
	#[pina(validate(len >= 2 && len <= 16))]
	pub memo: String<16>,
}

#[cfg(feature = "validation")]
fn validate_memo_ix(value: &ValidatedMemoIxRef<'_>) -> ProgramResult {
	if value.priority == 10 && value.memo().len() < 4 {
		return Err(ProgramError::Custom(77));
	}

	Ok(())
}

fn assert_compact_instruction<T: PinaCompactInstruction>() {}

#[test]
fn single_tail_compact_instruction_round_trips_and_saves_wire_bytes() {
	assert_compact_instruction::<PostMemoIx>();
	assert_eq!(PostMemoIx::MEMO_CAPACITY, 64);
	assert_eq!(PostMemoIx::TAIL_ALIGNMENT, 1);
	assert!(PostMemoIx::HEADER_SIZE < PostMemoIx::MAX_SIZE);
	assert_eq!(
		<PostMemoIx as PinaPodCompact>::MAX_SIZE,
		PostMemoIx::MAX_SIZE
	);

	let patch = PostMemoIxPatch::new().nonce(42).memo("hello pq");
	let projected = PostMemoIx::projected_bytes("hello pq".len())
		.unwrap_or_else(|error| panic!("projected_bytes failed: {error:?}"));
	assert_eq!(projected, PostMemoIx::HEADER_SIZE + "hello pq".len());
	assert!(projected < PostMemoIx::MAX_SIZE);
	assert_eq!(
		PostMemoIx::projected_bytes(PostMemoIx::MEMO_CAPACITY + 1),
		Err(ProgramError::InvalidInstructionData)
	);

	let mut buffer = [0u8; PostMemoIx::MAX_SIZE];
	let written = PostMemoIx::initialize(&mut buffer[..projected], &patch)
		.unwrap_or_else(|error| panic!("initialize failed: {error:?}"));
	assert_eq!(written, projected);
	assert!(PostMemoIx::matches_discriminator(&buffer[..written]));
	assert_eq!(
		PostMemoIx::validate_instruction_data(&buffer[..written]),
		Ok(())
	);

	let decoded = PostMemoIx::try_from_bytes(&buffer[..written])
		.unwrap_or_else(|error| panic!("try_from_bytes failed: {error:?}"));
	assert_eq!(decoded.nonce.get(), 42);
	assert_eq!(decoded.memo(), "hello pq");
}

#[test]
fn compact_instruction_rejects_bad_discriminator_truncation_and_overflow() {
	let author = Address::new_from_array([0xAA; 32]);
	let digest = [0x55; 32];
	let sig = [0x7Fu8; 666];
	let patch = VerifyPayloadIxPatch::new()
		.scheme(3)
		.author(author)
		.digest(digest)
		.replace_signature(&sig);
	let projected = VerifyPayloadIx::projected_bytes(sig.len())
		.unwrap_or_else(|error| panic!("projected_bytes failed: {error:?}"));

	let mut buffer = [0u8; VerifyPayloadIx::MAX_SIZE];
	let written = VerifyPayloadIx::initialize(&mut buffer[..projected], &patch)
		.unwrap_or_else(|error| panic!("initialize failed: {error:?}"));
	assert_eq!(written, projected);
	assert_eq!(
		VerifyPayloadIx::validate_instruction_data(&buffer[..written]),
		Ok(())
	);

	let decoded = VerifyPayloadIx::try_from_bytes(&buffer[..written])
		.unwrap_or_else(|error| panic!("try_from_bytes failed: {error:?}"));
	assert_eq!(decoded.scheme, 3);
	assert_eq!(decoded.author, author);
	assert_eq!(decoded.digest, digest);
	assert_eq!(decoded.signature(), &sig[..]);

	// Flipping the discriminator byte must fail decoding.
	let mut wrong_disc = buffer[..written].to_vec();
	wrong_disc[0] = 99;
	assert!(!VerifyPayloadIx::matches_discriminator(&wrong_disc));
	assert_eq!(
		VerifyPayloadIx::validate_instruction_data(&wrong_disc),
		Err(ProgramError::InvalidInstructionData)
	);
	assert_eq!(
		VerifyPayloadIx::try_from_bytes(&wrong_disc).err(),
		Some(ProgramError::InvalidInstructionData)
	);

	// Truncated payload must fail decoding.
	assert_eq!(
		VerifyPayloadIx::try_from_bytes(&buffer[..written - 1]).err(),
		Some(ProgramError::InvalidInstructionData)
	);

	// Trailing unreferenced bytes must fail decoding.
	let mut trailing = buffer[..written].to_vec();
	trailing.push(0);
	assert_eq!(
		VerifyPayloadIx::try_from_bytes(&trailing).err(),
		Some(ProgramError::InvalidInstructionData)
	);

	// Oversized signature exceeding capacity must fail initialization.
	let oversized = [0x11u8; 1281];
	let bad_patch = VerifyPayloadIxPatch::new()
		.scheme(3)
		.author(author)
		.digest(digest)
		.replace_signature(&oversized);
	assert_eq!(
		VerifyPayloadIx::initialize(&mut buffer, &bad_patch),
		Err(ProgramError::InvalidInstructionData)
	);
}

#[test]
fn multi_tail_compact_instruction_handles_optional_tail_presence_and_absence() {
	assert_eq!(MultiTailIx::TITLE_CAPACITY, 32);
	assert_eq!(MultiTailIx::PAYLOAD_CAPACITY, 256);
	assert_eq!(MultiTailIx::NOTE_CAPACITY, 48);

	// With optional note present.
	let patch_with_note = MultiTailIxPatch::new()
		.urgent(true)
		.seq(7)
		.title("upgrade")
		.replace_payload(&[1, 2, 3, 4])
		.note(Some("ready"));
	let mut buf = [0u8; MultiTailIx::MAX_SIZE];
	let len_with_note = MultiTailIx::initialize(&mut buf, &patch_with_note)
		.unwrap_or_else(|error| panic!("initialize with note failed: {error:?}"));
	let view = MultiTailIx::try_from_bytes(&buf[..len_with_note])
		.unwrap_or_else(|error| panic!("decode with note failed: {error:?}"));
	assert!(view.urgent.get());
	assert_eq!(view.seq.get(), 7);
	assert_eq!(view.title(), "upgrade");
	assert_eq!(view.payload(), &[1, 2, 3, 4]);
	assert_eq!(view.note(), Some("ready"));

	// With optional note absent — consumes fewer bytes on the wire.
	let patch_without_note = MultiTailIxPatch::new()
		.urgent(false)
		.seq(8)
		.title("upgrade")
		.replace_payload(&[1, 2, 3, 4])
		.note(None);
	let mut buf_no_note = [0u8; MultiTailIx::MAX_SIZE];
	let len_without_note = MultiTailIx::initialize(&mut buf_no_note, &patch_without_note)
		.unwrap_or_else(|error| panic!("initialize without note failed: {error:?}"));
	assert!(len_without_note < len_with_note);

	let view = MultiTailIx::try_from_bytes(&buf_no_note[..len_without_note])
		.unwrap_or_else(|error| panic!("decode without note failed: {error:?}"));
	assert!(!view.urgent.get());
	assert_eq!(view.seq.get(), 8);
	assert_eq!(view.title(), "upgrade");
	assert_eq!(view.payload(), &[1, 2, 3, 4]);
	assert_eq!(view.note(), None);
}

#[cfg(feature = "validation")]
#[test]
fn compact_instruction_validation_runs_field_rules_and_hooks() {
	let mut buf = [0u8; ValidatedMemoIx::MAX_SIZE];

	let ok_patch = ValidatedMemoIxPatch::new().priority(5).memo("valid");
	let len = ValidatedMemoIx::initialize(&mut buf, &ok_patch)
		.unwrap_or_else(|error| panic!("valid init failed: {error:?}"));
	let view = ValidatedMemoIx::try_from_bytes(&buf[..len])
		.unwrap_or_else(|error| panic!("valid decode failed: {error:?}"));
	assert!(view.validate().is_ok());

	// Inline rule failure: priority 0 < 1 fails both initialize and raw decode.
	let bad_priority = ValidatedMemoIxPatch::new().priority(0).memo("valid");
	assert_eq!(
		ValidatedMemoIx::initialize(&mut buf, &bad_priority),
		Err(ProgramError::InvalidInstructionData)
	);
	let len = ValidatedMemoIx::initialize(&mut buf, &ok_patch)
		.unwrap_or_else(|error| panic!("re-init failed: {error:?}"));
	buf[1] = 0;
	assert_eq!(
		ValidatedMemoIx::try_from_bytes(&buf[..len]).err(),
		Some(ProgramError::InvalidInstructionData)
	);

	// Tail rule failure: memo len 1 < 2 fails initialize.
	let short_memo = ValidatedMemoIxPatch::new().priority(5).memo("x");
	assert_eq!(
		ValidatedMemoIx::initialize(&mut buf, &short_memo),
		Err(ProgramError::InvalidInstructionData)
	);

	// Custom hook failure: priority == 10 with memo len < 4 fails initialize and raw decode.
	let hook_fail = ValidatedMemoIxPatch::new().priority(10).memo("abc");
	assert_eq!(
		ValidatedMemoIx::initialize(&mut buf, &hook_fail),
		Err(ProgramError::Custom(77))
	);
	let ok_hook_patch = ValidatedMemoIxPatch::new().priority(9).memo("abc");
	let len = ValidatedMemoIx::initialize(&mut buf, &ok_hook_patch)
		.unwrap_or_else(|error| panic!("ok_hook init failed: {error:?}"));
	buf[1] = 10;
	assert_eq!(
		ValidatedMemoIx::try_from_bytes(&buf[..len]).err(),
		Some(ProgramError::Custom(77))
	);
}
