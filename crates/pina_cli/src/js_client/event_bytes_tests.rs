//! Regression tests for the discriminator guards emitted in event clients.

use super::harden_event_contains_bytes;
use super::run_typescript_test;

#[test]
fn preserves_source_without_a_complete_scalar_guard() {
	for source in [
		"export const label = 'café';",
		"containsBytes(data, getDiscriminatorBytes(), 0)",
		"containsBytes(data, \"literal\", 0)",
		"containsBytes(data, kit.getU16Encoder().encode(TAG), 0)",
		"containsBytes(data, TAG",
		"containsBytes(data, TAG, 0",
	] {
		let source = format!("import {{ containsBytes }} from \"@solana/kit\";\n{source}");
		assert_eq!(
			harden_event_contains_bytes(&source, "getU16Encoder"),
			source
		);
	}
}

#[test]
fn preserves_unrelated_text_and_the_existing_encoder_import() {
	let source = r#"import { getU32Encoder, containsBytes } from "@solana/kit";
// café: incomplete guard containsBytes(data, TAG
// incomplete offset containsBytes(data, TAG, 3
const matches = containsBytes(data, TAG, Math.max(2, offset));
const encoded = containsBytes(data, getU32Encoder().encode(TAG), 2);
"#;
	let expected = r#"import { getU32Encoder, containsBytes } from "@solana/kit";
// café: incomplete guard containsBytes(data, TAG
// incomplete offset containsBytes(data, TAG, 3
const matches = containsBytes(data, getU32Encoder().encode(TAG), Math.max(2, offset));
const encoded = containsBytes(data, getU32Encoder().encode(TAG), 2);
"#;

	let hardened = harden_event_contains_bytes(source, "getU32Encoder");
	assert_eq!(hardened, expected);
	assert_eq!(
		harden_event_contains_bytes(&hardened, "getU32Encoder"),
		expected
	);
}

#[test]
fn rewritten_typescript_guard_decodes_only_matching_event_bytes() -> std::io::Result<()> {
	let source = r#"
import { containsBytes, getU16Decoder, type ReadonlyUint8Array } from "@solana/kit";
import assert from "node:assert/strict";

const EVENT_TAG = 0x1234;

function parseEvent(data: ReadonlyUint8Array): number {
	if (containsBytes(data, EVENT_TAG, 1) && containsBytes(data, 0x5678, 3)) {
		return getU16Decoder().read(data, 5)[0];
	}
	throw new Error("event discriminator mismatch");
}
"#;
	let hardened = harden_event_contains_bytes(source, "getU16Encoder");
	let expected = source
		.replace(
			"import { containsBytes",
			"import { getU16Encoder, containsBytes",
		)
		.replace(
			"containsBytes(data, EVENT_TAG, 1)",
			"containsBytes(data, getU16Encoder().encode(EVENT_TAG), 1)",
		)
		.replace(
			"containsBytes(data, 0x5678, 3)",
			"containsBytes(data, getU16Encoder().encode(0x5678), 3)",
		);
	assert_eq!(hardened, expected);

	let checks = r"

const data = Uint8Array.of(0x00, 0x34, 0x12, 0x78, 0x56, 0xad, 0xde);
assert.equal(parseEvent(data), 0xdead);
for (const wrongTag of [
	Uint8Array.of(0x00, 0x12, 0x34, 0x78, 0x56, 0xad, 0xde),
	Uint8Array.of(0x00, 0x34, 0x12, 0x78, 0xff, 0xad, 0xde),
	data.subarray(0, 2),
	data.subarray(0, 4),
]) {
	assert.throws(() => parseEvent(wrongTag), /^Error: event discriminator mismatch$/);
}
assert.throws(() => parseEvent(data.subarray(0, 6)));
";
	run_typescript_test(&(hardened + checks))
}
