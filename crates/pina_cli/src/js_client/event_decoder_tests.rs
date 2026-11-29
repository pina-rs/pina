//! Tests the file and discriminator selection in the generated event pass.

use std::error::Error;
use std::fs;

use codama_nodes::ConstantDiscriminatorNode;
use codama_nodes::ConstantValueNode;
use codama_nodes::EventNode;
use codama_nodes::NumberFormat;
use codama_nodes::NumberTypeNode;
use codama_nodes::NumberValueNode;
use codama_nodes::ProgramNode;
use codama_nodes::SizeDiscriminatorNode;
use codama_nodes::StructFieldTypeNode;
use codama_nodes::StructTypeNode;

use super::RootNode;
use super::harden_js_event_decoders;

const KIT_IMPORT: &str = "import { containsBytes, type ReadonlyUint8Array } from \"@solana/kit\";";
const SCALAR_GUARD: &str = "containsBytes(data, EVENT_DISCRIMINATOR, 0)";

/// Models Codama's scalar guard before the generated event pass runs.
fn scalar_event_source(discriminator: u32) -> String {
	format!(
		r"{KIT_IMPORT}
export const EVENT_DISCRIMINATOR = {discriminator};
export function matchesDiscriminator(data: ReadonlyUint8Array): boolean {{
	return {SCALAR_GUARD};
}}
"
	)
}

/// Builds the IDL event metadata used to find the generated decoder and its encoder width.
fn scalar_event(name: &str, format: NumberFormat, value: u32) -> EventNode {
	let number_type = NumberTypeNode::le(format);
	let field = StructFieldTypeNode::new("discriminator", number_type.clone());
	let mut event = EventNode::new(name, StructTypeNode::new(vec![field]));
	event.discriminators = vec![
		ConstantDiscriminatorNode::new(
			ConstantValueNode::new(number_type, NumberValueNode::new(value)),
			0,
		)
		.into(),
	];
	event
}

/// A generated directory mixes scalar event decoders with files the pass must skip.
#[test]
fn selects_generated_decoders_and_encodes_each_idl_discriminator_width()
-> Result<(), Box<dyn Error>> {
	let generated = tempfile::tempdir()?;
	let events = generated.path().join("events");
	fs::create_dir(&events)?;

	let cases = [
		("byteEvent", NumberFormat::U8, 0x12, "getU8Encoder"),
		("wordEvent", NumberFormat::U16, 0x1234, "getU16Encoder"),
		("wideEvent", NumberFormat::U32, 0x1234_5678, "getU32Encoder"),
	];
	let mut size_only = EventNode::new("sizeOnly", NumberTypeNode::le(NumberFormat::U8));
	size_only.discriminators = vec![SizeDiscriminatorNode::new(1).into()];
	let mut program = ProgramNode::default();
	program.events.push(size_only);

	for (name, format, discriminator, _) in cases {
		program
			.events
			.push(scalar_event(name, format, discriminator));
		fs::write(
			events.join(format!("{name}.ts")),
			scalar_event_source(discriminator),
		)?;
	}

	let skipped = ["wordEvent.js", "wordEvent", "unlisted.ts", "sizeOnly.ts"];
	let skipped_source = scalar_event_source(0x1234);

	for name in skipped {
		fs::write(events.join(name), &skipped_source)?;
	}

	harden_js_event_decoders(generated.path(), &RootNode::new(program))?;

	for (name, _, discriminator, encoder) in cases {
		let actual = fs::read_to_string(events.join(format!("{name}.ts")))?;
		let expected = scalar_event_source(discriminator)
			.replace(
				KIT_IMPORT,
				&format!(
					"import {{ {encoder}, containsBytes, type ReadonlyUint8Array }} from \"@solana/kit\";"
				),
			)
			.replace(
				SCALAR_GUARD,
				&format!("containsBytes(data, {encoder}().encode(EVENT_DISCRIMINATOR), 0)"),
			);
		assert_eq!(actual, expected, "{name}.ts");
	}

	for name in skipped {
		let actual = fs::read_to_string(events.join(name))?;
		assert_eq!(actual, skipped_source, "{name}");
	}

	Ok(())
}
