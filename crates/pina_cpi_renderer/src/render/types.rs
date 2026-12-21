//! Generated Rust types for `definedTypes` arguments.
//!
//! Real-world Anchor IDLs route most non-primitive arguments through
//! `definedTypes`, so a CPI builder cannot describe its arguments without
//! declaring those shapes. Each referenced struct or enum becomes a Rust type
//! with an `encode_into` that writes its own ABI bytes, matching the
//! `offset`-advancing model in [`super::wire`].
//!
//! A type borrows only when one of its fields does, so the common fixed-layout
//! case stays `Copy`.

use std::fmt::Write;

use codama_nodes::DefinedTypeNode;
use codama_nodes::EnumTypeNode;
use codama_nodes::EnumVariantTypeNode;
use codama_nodes::HasKind;
use codama_nodes::NestedTypeNodeTrait;
use codama_nodes::NumberFormat;
use codama_nodes::TypeNode;

use super::helpers::pascal;
use super::helpers::render_docs;
use super::helpers::snake;
use super::wire::Encoded;
use super::wire::TypeIndex;
use super::wire::plan_variant_payload;
use super::wire::unsupported;
use crate::error::Result;

fn push_lines(out: &mut String, lines: impl IntoIterator<Item = String>) {
	for line in lines {
		out.push_str(&line);
		out.push('\n');
	}
}

/// Renders the `types` module index for the registered types.
pub(crate) fn render_types_mod(names: &[String]) -> String {
	let mut out = String::new();

	for name in names {
		let _ = writeln!(out, "pub(crate) mod r#{};", snake(name));
	}

	out.push('\n');

	for name in names {
		let _ = writeln!(out, "pub use self::r#{}::*;", snake(name));
	}

	out.pop();
	out
}

/// Renders one generated type page.
///
/// # Errors
///
/// Returns an error when the type has no instruction-data layout.
pub(crate) fn render_type_page(
	defined_type: &DefinedTypeNode,
	types: &mut TypeIndex,
) -> Result<String> {
	let name = pascal(defined_type.name.as_ref());
	let context = format!("defined type `{name}`");

	match defined_type.r#type.as_ref() {
		TypeNode::Struct(structure) => {
			// Omitted fields are constants baked into the program, not values a
			// caller supplies, so they carry no argument bytes to render.
			let mut planned: Vec<(String, Vec<String>, Encoded)> = Vec::new();
			for field in structure.fields.iter().filter(|field| {
				!matches!(
					field.default_value_strategy,
					Some(codama_nodes::DefaultValueStrategy::Omitted)
				)
			}) {
				planned.push((
					snake(field.name.as_ref()),
					field.docs.to_vec(),
					super::wire::plan(
						&field.r#type,
						types,
						&format!("{context} field `{}`", field.name.as_ref()),
					)?,
				));
			}

			Ok(render_struct(&name, &defined_type.docs, &planned))
		}
		TypeNode::Enum(enumeration) => {
			let mut variants = Vec::new();
			for (index, variant) in enumeration.variants.iter().enumerate() {
				variants.push(RenderedVariant {
					name: super::wire::enum_variant_name(&super::wire::variant_name(variant)),
					docs: variant_docs(variant),
					discriminator: variant_discriminator(variant, index),
					payload: plan_variant_payload(variant, types, &context)?,
				});
			}

			render_enum(&name, enumeration, &defined_type.docs, &variants)
		}
		other => {
			Err(unsupported(
				&context,
				other.kind(),
				"only struct and enum defined types become Rust types; every other shape resolves \
				 to its underlying type at the argument site",
			))
		}
	}
}

/// One enum variant with its planned payload.
struct RenderedVariant {
	name: String,
	docs: Vec<String>,
	discriminator: usize,
	payload: Vec<Encoded>,
}

fn render_struct(name: &str, docs: &[String], fields: &[(String, Vec<String>, Encoded)]) -> String {
	let borrows = fields.iter().any(|(_, _, encoded)| encoded.borrows);
	let uses_address = fields
		.iter()
		.any(|(_, _, encoded)| encoded.rust_type.contains("Address"));
	let generics = if borrows { "<'a>" } else { "" };

	let mut out = String::from(type_prelude(uses_address));
	push_lines(&mut out, render_docs(docs, 0));
	let _ = writeln!(
		out,
		"#[derive(Clone, Copy, Debug, PartialEq, Eq)]\npub struct {name}{generics} {{"
	);
	for (field_name, field_docs, encoded) in fields {
		push_lines(&mut out, render_docs(field_docs, 1));
		let _ = writeln!(
			out,
			"\tpub {field_name}: {},",
			lifetime_type(&encoded.rust_type)
		);
	}
	let fixed = fields.iter().try_fold(0usize, |total, (_, _, encoded)| {
		encoded.fixed_size.map(|size| total.saturating_add(size))
	});
	let maximum = fields.iter().fold(0usize, |total, (_, _, encoded)| {
		total.saturating_add(encoded.max_size)
	});

	let _ = writeln!(out, "}}\n\nimpl{generics} {name}{generics} {{");
	write_size_constants(&mut out, fixed, maximum);
	out.push('\n');
	write_encoder(
		&mut out,
		fields
			.iter()
			.map(|(field_name, _, encoded)| encoded.clone().with_field(field_name)),
	);
	out.push('}');

	out
}

fn render_enum(
	name: &str,
	enumeration: &EnumTypeNode,
	docs: &[String],
	variants: &[RenderedVariant],
) -> Result<String> {
	let size = enumeration.size.get_nested_type_node();
	let (tag_type, tag_width) = match size.format {
		NumberFormat::U8 => ("u8", 1),
		NumberFormat::U16 => ("u16", 2),
		NumberFormat::U32 => ("u32", 4),
		NumberFormat::U64 => ("u64", 8),
		_ => {
			return Err(unsupported(
				&format!("defined type `{name}`"),
				"enumTypeNode",
				"enum discriminants must be a little-endian u8, u16, u32, or u64",
			));
		}
	};

	// A variant with a variable-length payload keeps `fixed_size` unset; the
	// enum is uniform only when every variant carries the same fixed width.
	let payload_widths = variants
		.iter()
		.map(|variant| {
			variant.payload.iter().try_fold(0usize, |total, item| {
				item.fixed_size.map(|size| total.saturating_add(size))
			})
		})
		.collect::<Vec<_>>();
	// A uniform enum encodes one tag plus ONE variant payload, so its fixed
	// length is the tag width plus the shared payload width, not their sum.
	let uniform_width = (!payload_widths.is_empty()
		&& payload_widths.iter().all(Option::is_some)
		&& payload_widths.windows(2).all(|pair| pair[0] == pair[1]))
	.then(|| payload_widths[0])
	.flatten();
	let maximum = variants
		.iter()
		.map(|variant| {
			variant
				.payload
				.iter()
				.fold(tag_width, |total: usize, item| {
					total.saturating_add(item.max_size)
				})
		})
		.max()
		.unwrap_or(tag_width);
	let borrows = variants
		.iter()
		.any(|variant| variant.payload.iter().any(|item| item.borrows));
	let uses_address = variants.iter().any(|variant| {
		variant
			.payload
			.iter()
			.any(|item| item.rust_type.contains("Address"))
	});
	let generics = if borrows { "<'a>" } else { "" };

	let mut out = String::from(type_prelude(uses_address));
	push_lines(&mut out, render_docs(docs, 0));
	let _ = writeln!(
		out,
		"#[derive(Clone, Copy, Debug, PartialEq, Eq)]\npub enum {name}{generics} {{"
	);
	for variant in variants {
		push_lines(&mut out, render_docs(&variant.docs, 1));
		match variant.payload.len() {
			0 => {
				let _ = writeln!(out, "\t{},", variant.name);
			}
			1 => {
				let _ = writeln!(
					out,
					"\t{}({}),",
					variant.name,
					lifetime_type(&variant.payload[0].rust_type)
				);
			}
			_ => {
				let _ = writeln!(out, "\t{} {{", variant.name);
				for (index, item) in variant.payload.iter().enumerate() {
					let _ = writeln!(
						out,
						"\t\tfield_{index}: {},",
						lifetime_type(&item.rust_type)
					);
				}
				out.push_str("\t},\n");
			}
		}
	}

	let _ = writeln!(out, "}}\n\nimpl{generics} {name}{generics} {{");
	write_size_constants(
		&mut out,
		uniform_width.map(|width| tag_width.saturating_add(width)),
		maximum,
	);
	out.push_str(
		"\n\t/// Writes this value into `data` and advances `offset`.\n\tpub fn encode_into(&self, \
		 data: &mut [u8], __offset: &mut usize) -> Result<(), ProgramError> {\n\t\tlet mut offset \
		 = *__offset;\n\t\tmatch self {\n",
	);

	for variant in variants {
		let fields = (0..variant.payload.len())
			.map(|index| format!("field_{index}"))
			.collect::<Vec<_>>();
		let pattern = match variant.payload.len() {
			0 => format!("Self::{}", variant.name),
			1 => format!("Self::{}(value)", variant.name),
			_ => format!("Self::{} {{ {} }}", variant.name, fields.join(", ")),
		};
		let mut body = format!(
			"let tag: {tag_type} = {};\nif offset + {tag_width} > data.len() {{\n\treturn \
			 Err(ProgramError::InvalidInstructionData);\n}}\ndata[offset..offset + \
			 {tag_width}].copy_from_slice(&tag.to_le_bytes());\noffset += {tag_width};",
			variant.discriminator
		);
		for (index, item) in variant.payload.iter().enumerate() {
			let value = if variant.payload.len() == 1 {
				"value".to_string()
			} else {
				format!("field_{index}")
			};
			body.push('\n');
			body.push_str(&item.clone().with_value(&value).encode);
		}

		// The arm body is indented one level past the `match` block that
		// encloses it.
		let _ = writeln!(out, "\t\t\t{pattern} => {{\n{}\n\t\t}}", indent(&body, 3));
	}

	out.push_str("\t\t}\n\n\t\t*__offset = offset;\n\t\tOk(())\n\t}\n}");

	Ok(out)
}

fn write_size_constants(out: &mut String, fixed: Option<usize>, maximum: usize) {
	out.push_str("\t/// Encoded length of this type.\n");
	match fixed {
		Some(size) => {
			let _ = writeln!(out, "\tpub const LEN: usize = {size};");
		}
		None => {
			let _ = writeln!(out, "\tpub const MAX_LEN: usize = {maximum};");
		}
	}
}

fn write_encoder(out: &mut String, fields: impl Iterator<Item = Encoded>) {
	out.push_str(
		"\t/// Writes this value into `data` and advances `offset`.\n\tpub fn encode_into(&self, \
		 data: &mut [u8], __offset: &mut usize) -> Result<(), ProgramError> {\n\t\tlet mut offset \
		 = *__offset;\n",
	);
	for encoded in fields {
		let _ = writeln!(out, "{}", indent(&encoded.encode, 2));
	}
	out.push_str("\n\t\t*__offset = offset;\n\t\tOk(())\n\t}\n");
}

/// Enum variants carry display metadata, not doc comments.
fn variant_docs(_variant: &EnumVariantTypeNode) -> Vec<String> {
	Vec::new()
}

fn variant_discriminator(variant: &EnumVariantTypeNode, index: usize) -> usize {
	let explicit = match variant {
		EnumVariantTypeNode::Empty(variant) => variant.discriminator,
		EnumVariantTypeNode::Struct(variant) => variant.discriminator,
		EnumVariantTypeNode::Tuple(variant) => variant.discriminator,
	};

	// Codama records an explicit discriminant only when the IDL sets one, so
	// an absent value means the variant's position in the enum.
	explicit.map_or(index, |value| value as usize)
}

/// Imports and lint allowances shared by every generated type page.
///
/// A generated type encodes through `ProgramError` and may reference sibling
/// types from the same module, so both are always in scope; `Address` is only
/// imported when a field or variant payload actually mentions it.
fn type_prelude(uses_address: bool) -> &'static str {
	if uses_address {
		"#![allow(rustdoc::broken_intra_doc_links)]\n\nuse pina::Address;\nuse \
		 pina::ProgramError;\n\n#[allow(unused_imports)]\nuse super::*;\n\n"
	} else {
		"#![allow(rustdoc::broken_intra_doc_links)]\n\nuse \
		 pina::ProgramError;\n\n#[allow(unused_imports)]\nuse super::*;\n\n"
	}
}

/// Rewrites an argument type into the lifetime the generated struct declares.
fn lifetime_type(rust_type: &str) -> String {
	rust_type.replace("'argument", "'a")
}

fn indent(body: &str, levels: usize) -> String {
	let tab = "\t".repeat(levels);

	body.lines()
		.map(|line| format!("{tab}{line}"))
		.collect::<Vec<_>>()
		.join("\n")
}
