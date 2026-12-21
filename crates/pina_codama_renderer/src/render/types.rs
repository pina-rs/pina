use codama_nodes::BooleanTypeNode;
use codama_nodes::BytesEncoding;
use codama_nodes::CountNode;
use codama_nodes::DefinedTypeNode;
use codama_nodes::Docs;
use codama_nodes::Endianness;
use codama_nodes::EnumTypeNode;
use codama_nodes::EnumVariantTypeNode;
use codama_nodes::HasKind;
use codama_nodes::NestedTypeNodeTrait;
use codama_nodes::NumberFormat;
use codama_nodes::NumberTypeNode;
use codama_nodes::OptionTypeNode;
use codama_nodes::StructTypeNode;
use codama_nodes::TypeNode;

use super::helpers::pascal;
use super::helpers::render_docs;
use super::helpers::snake;
use crate::error::RenderError;
use crate::error::Result;

pub(crate) fn render_type_for_pod(r#type: &TypeNode, context: &str) -> Result<String> {
	match r#type {
		TypeNode::Number(number_type) => render_number_type_for_pod(number_type, context),
		TypeNode::Boolean(boolean_type) => render_boolean_type(boolean_type, context),
		TypeNode::PublicKey(_) => Ok("solana_pubkey::Pubkey".to_string()),
		TypeNode::Bytes(_) => {
			Err(RenderError::UnsupportedType {
				context: context.to_string(),
				kind: r#type.kind(),
				reason: "bytes must be wrapped in fixedSizeTypeNode".to_string(),
			})
		}
		TypeNode::String(_) => {
			Err(RenderError::UnsupportedType {
				context: context.to_string(),
				kind: r#type.kind(),
				reason: "variable-size strings are not POD".to_string(),
			})
		}
		TypeNode::FixedSize(fixed_size) => {
			if matches!(fixed_size.r#type.as_ref(), TypeNode::Bytes(_)) {
				Ok(format!("[u8; {}]", fixed_size.size))
			} else if matches!(fixed_size.r#type.as_ref(), TypeNode::Link(_)) {
				render_type_for_pod(&fixed_size.r#type, context)
			} else if let Some(collection) =
				render_pod_collection_type(fixed_size.size, &fixed_size.r#type, context)?
			{
				Ok(collection)
			} else {
				Err(RenderError::UnsupportedType {
					context: context.to_string(),
					kind: r#type.kind(),
					reason: "unsupported fixed-size wrapper; its size is a total byte size, not \
					         an element count"
						.to_string(),
				})
			}
		}
		TypeNode::Array(array_type) => {
			let item_type = render_type_for_pod(&array_type.item, context)?;
			match array_type.count.as_ref() {
				CountNode::Fixed(count) => Ok(format!("[{item_type}; {}]", count.value)),
				CountNode::Prefixed(_) | CountNode::Remainder(_) => {
					Err(RenderError::UnsupportedType {
						context: context.to_string(),
						kind: r#type.kind(),
						reason: "only fixed-size arrays are POD".to_string(),
					})
				}
			}
		}
		TypeNode::Option(option_type) => render_pod_option_type(option_type, context),
		TypeNode::Link(link) => {
			Ok(format!(
				"crate::generated::types::{}",
				pascal(link.name.as_ref())
			))
		}
		unsupported => {
			Err(RenderError::UnsupportedType {
				context: context.to_string(),
				kind: unsupported.kind(),
				reason: "node kind is not supported by pina_codama_renderer yet".to_string(),
			})
		}
	}
}

pub(crate) fn is_compact_tail(r#type: &TypeNode) -> bool {
	match compact_tail_core(r#type) {
		TypeNode::Array(array) => matches!(array.count.as_ref(), CountNode::Prefixed(_)),
		TypeNode::SizePrefix(prefix) => {
			matches!(
				prefix.r#type.as_ref(),
				TypeNode::String(_) | TypeNode::Bytes(_)
			)
		}
		TypeNode::Option(option) if option.fixed != Some(true) => {
			matches!(option.item.as_ref(), TypeNode::Array(array) if matches!(array.count.as_ref(), CountNode::Prefixed(_)))
				|| matches!(option.item.as_ref(), TypeNode::SizePrefix(prefix) if matches!(prefix.r#type.as_ref(), TypeNode::String(_) | TypeNode::Bytes(_)))
		}
		_ => false,
	}
}

pub(crate) fn render_type_for_compact_tail(
	r#type: &TypeNode,
	capacity: usize,
	context: &str,
) -> Result<String> {
	let core = compact_tail_core(r#type);
	if let TypeNode::Option(option) = core
		&& option.fixed != Some(true)
	{
		let tag_size = render_option_prefix_size(option.prefix.get_nested_type_node(), context)?;
		if tag_size != 1 {
			return Err(RenderError::UnsupportedType {
				context: context.to_string(),
				kind: r#type.kind(),
				reason: "dynamic compact options require PinaPod's one-byte presence tag"
					.to_string(),
			});
		}
		let payload = render_compact_payload(&option.item, capacity, context)?;
		return Ok(format!("Option<{payload}>"));
	}

	render_compact_payload(core, capacity, context)
}

fn render_compact_payload(r#type: &TypeNode, capacity: usize, context: &str) -> Result<String> {
	let (prefix_size, item_type) = match r#type {
		TypeNode::SizePrefix(prefix) if matches!(prefix.r#type.as_ref(), TypeNode::String(string) if matches!(string.encoding, BytesEncoding::Utf8)) =>
		{
			let prefix_size = render_prefix_size(prefix.prefix.get_nested_type_node(), context)?;
			let value = if prefix_size == 1 {
				format!("pina::String<{capacity}>")
			} else {
				format!("pina::PodString<{capacity}, {prefix_size}>")
			};
			(prefix_size, value)
		}
		TypeNode::SizePrefix(prefix) if matches!(prefix.r#type.as_ref(), TypeNode::Bytes(_)) => {
			let prefix_size = render_prefix_size(prefix.prefix.get_nested_type_node(), context)?;
			let value = if prefix_size == 2 {
				format!("pina::Vec<u8, {capacity}>")
			} else {
				format!("pina::PodVec<u8, {capacity}, {prefix_size}>")
			};
			(prefix_size, value)
		}
		TypeNode::Array(array) => {
			let CountNode::Prefixed(count) = array.count.as_ref() else {
				return Err(compact_tail_error(r#type, context));
			};
			let prefix_size = render_prefix_size(count.prefix.get_nested_type_node(), context)?;
			let item_type = render_type_for_pod(&array.item, context)?;
			let value = if prefix_size == 2 {
				format!("pina::Vec<{item_type}, {capacity}>")
			} else {
				format!("pina::PodVec<{item_type}, {capacity}, {prefix_size}>")
			};
			(prefix_size, value)
		}
		_ => return Err(compact_tail_error(r#type, context)),
	};
	let prefix_max = if prefix_size == 1 {
		u8::MAX as usize
	} else if prefix_size == 2 {
		u16::MAX as usize
	} else if prefix_size == 4 {
		u32::MAX as usize
	} else {
		usize::MAX
	};
	if capacity > prefix_max {
		return Err(RenderError::UnsupportedType {
			context: context.to_string(),
			kind: r#type.kind(),
			reason: format!(
				"compact capacity {capacity} exceeds the {prefix_size}-byte prefix maximum"
			),
		});
	}
	Ok(item_type)
}

fn compact_tail_core(r#type: &TypeNode) -> &TypeNode {
	match r#type {
		TypeNode::PreOffset(offset) => compact_tail_core(&offset.r#type),
		TypeNode::PostOffset(offset) => compact_tail_core(&offset.r#type),
		_ => r#type,
	}
}

fn compact_tail_error(r#type: &TypeNode, context: &str) -> RenderError {
	RenderError::UnsupportedType {
		context: context.to_string(),
		kind: r#type.kind(),
		reason: "compact accounts support String, Vec with fixed elements, and Option around \
		         either"
			.to_string(),
	}
}

fn render_pod_option_type(option: &OptionTypeNode, context: &str) -> Result<String> {
	if option.fixed != Some(true) {
		return Err(RenderError::UnsupportedType {
			context: context.to_string(),
			kind: "optionTypeNode",
			reason: "PinaPod options must use a fixed-size value slot".to_string(),
		});
	}

	let prefix_size = render_option_prefix_size(option.prefix.get_nested_type_node(), context)?;
	if fixed_type_node_size(&option.item).is_none() {
		return Err(RenderError::UnsupportedType {
			context: context.to_string(),
			kind: option.item.kind(),
			reason: "cannot determine the fixed byte size of the PodOption value".to_string(),
		});
	}
	let item_type = render_type_for_pod(&option.item, context)?;

	if prefix_size == 1 {
		Ok(format!("Option<{item_type}>"))
	} else {
		Ok(format!(
			"pina::PodOption<<{item_type} as pina::ZcField>::Pod, {prefix_size}>"
		))
	}
}

fn render_pod_collection_type(
	fixed_size: usize,
	inner: &TypeNode,
	context: &str,
) -> Result<Option<String>> {
	if let TypeNode::SizePrefix(size_prefix) = inner
		&& let TypeNode::String(string) = size_prefix.r#type.as_ref()
		&& matches!(string.encoding, BytesEncoding::Utf8)
	{
		let prefix_size = render_prefix_size(size_prefix.prefix.get_nested_type_node(), context)?;
		let capacity = fixed_size.checked_sub(prefix_size).ok_or_else(|| {
			RenderError::UnsupportedType {
				context: context.to_string(),
				kind: inner.kind(),
				reason: "PodString fixed size is smaller than its length prefix".to_string(),
			}
		})?;

		let string_type = if prefix_size == 1 {
			format!("pina::String<{capacity}>")
		} else {
			format!("pina::PodString<{capacity}, {prefix_size}>")
		};
		return Ok(Some(string_type));
	}

	if let TypeNode::SizePrefix(size_prefix) = inner
		&& matches!(size_prefix.r#type.as_ref(), TypeNode::Bytes(_))
	{
		let prefix_size = render_prefix_size(size_prefix.prefix.get_nested_type_node(), context)?;
		let capacity = fixed_size.checked_sub(prefix_size).ok_or_else(|| {
			RenderError::UnsupportedType {
				context: context.to_string(),
				kind: inner.kind(),
				reason: "PodVec fixed size is smaller than its length prefix".to_string(),
			}
		})?;

		let vector_type = if prefix_size == 2 {
			format!("pina::Vec<u8, {capacity}>")
		} else {
			format!("pina::PodVec<u8, {capacity}, {prefix_size}>")
		};
		return Ok(Some(vector_type));
	}

	let TypeNode::Array(array) = inner else {
		return Ok(None);
	};
	let CountNode::Prefixed(count) = array.count.as_ref() else {
		return Ok(None);
	};

	let prefix_size = render_prefix_size(count.prefix.get_nested_type_node(), context)?;
	let payload_size = fixed_size.checked_sub(prefix_size).ok_or_else(|| {
		RenderError::UnsupportedType {
			context: context.to_string(),
			kind: inner.kind(),
			reason: "PodVec fixed size is smaller than its length prefix".to_string(),
		}
	})?;
	let item_size = fixed_type_node_size(&array.item).ok_or_else(|| {
		RenderError::UnsupportedType {
			context: context.to_string(),
			kind: array.item.kind(),
			reason: "cannot determine the fixed byte size of the PodVec element".to_string(),
		}
	})?;

	if item_size == 0 || payload_size % item_size != 0 {
		return Err(RenderError::UnsupportedType {
			context: context.to_string(),
			kind: inner.kind(),
			reason: "PodVec fixed size is not an exact number of elements".to_string(),
		});
	}

	let capacity = payload_size / item_size;
	let item_type = render_type_for_pod(&array.item, context)?;

	let vector_type = if prefix_size == 2 {
		format!("pina::Vec<{item_type}, {capacity}>")
	} else {
		format!("pina::PodVec<{item_type}, {capacity}, {prefix_size}>")
	};
	Ok(Some(vector_type))
}

fn render_prefix_size(number_type: &NumberTypeNode, context: &str) -> Result<usize> {
	if !matches!(number_type.endian, Endianness::Le) {
		return Err(RenderError::UnsupportedType {
			context: context.to_string(),
			kind: "numberTypeNode",
			reason: "collection length prefixes must be little-endian".to_string(),
		});
	}

	match number_type.format {
		NumberFormat::U8 => Ok(1),
		NumberFormat::U16 => Ok(2),
		NumberFormat::U32 => Ok(4),
		NumberFormat::U64 => Ok(8),
		_ => {
			Err(RenderError::UnsupportedType {
				context: context.to_string(),
				kind: "numberTypeNode",
				reason: "collection length prefixes must be u8, u16, u32, or u64".to_string(),
			})
		}
	}
}

fn render_option_prefix_size(number_type: &NumberTypeNode, context: &str) -> Result<usize> {
	if !matches!(number_type.endian, Endianness::Le) {
		return Err(RenderError::UnsupportedType {
			context: context.to_string(),
			kind: "numberTypeNode",
			reason: "PodOption tags must be little-endian".to_string(),
		});
	}

	match number_type.format {
		NumberFormat::U8 => Ok(1),
		NumberFormat::U16 => Ok(2),
		NumberFormat::U32 => Ok(4),
		_ => {
			Err(RenderError::UnsupportedType {
				context: context.to_string(),
				kind: "numberTypeNode",
				reason: "PodOption tags must be u8, u16, or u32".to_string(),
			})
		}
	}
}

fn fixed_type_node_size(node: &TypeNode) -> Option<usize> {
	match node {
		TypeNode::Number(number) => {
			match number.format {
				NumberFormat::U8 | NumberFormat::I8 => Some(1),
				NumberFormat::U16 | NumberFormat::I16 => Some(2),
				NumberFormat::U32 | NumberFormat::I32 => Some(4),
				NumberFormat::U64 | NumberFormat::I64 => Some(8),
				NumberFormat::U128 | NumberFormat::I128 => Some(16),
				NumberFormat::F32 | NumberFormat::F64 | NumberFormat::ShortU16 => None,
			}
		}
		TypeNode::Boolean(_) => Some(1),
		TypeNode::PublicKey(_) => Some(32),
		TypeNode::FixedSize(fixed) => Some(fixed.size),
		TypeNode::Option(option) if option.fixed == Some(true) => {
			let prefix_size = match option.prefix.get_nested_type_node().format {
				NumberFormat::U8 => 1usize,
				NumberFormat::U16 => 2,
				NumberFormat::U32 => 4,
				_ => return None,
			};
			fixed_type_node_size(&option.item)
				.and_then(|item_size| prefix_size.checked_add(item_size))
		}
		TypeNode::Array(array) => {
			match array.count.as_ref() {
				CountNode::Fixed(count) => {
					fixed_type_node_size(&array.item)
						.and_then(|size| size.checked_mul(count.value as usize))
				}
				CountNode::Prefixed(_) | CountNode::Remainder(_) => None,
			}
		}
		_ => None,
	}
}

fn render_number_type_for_pod(number_type: &NumberTypeNode, context: &str) -> Result<String> {
	if !matches!(number_type.endian, Endianness::Le) {
		return Err(RenderError::UnsupportedType {
			context: context.to_string(),
			kind: "numberTypeNode",
			reason: "only little-endian number types are supported".to_string(),
		});
	}

	match number_type.format {
		NumberFormat::U8 => Ok("u8".to_string()),
		NumberFormat::I8 => Ok("i8".to_string()),
		NumberFormat::U16 => Ok("u16".to_string()),
		NumberFormat::I16 => Ok("i16".to_string()),
		NumberFormat::U32 => Ok("u32".to_string()),
		NumberFormat::I32 => Ok("i32".to_string()),
		NumberFormat::U64 => Ok("u64".to_string()),
		NumberFormat::I64 => Ok("i64".to_string()),
		NumberFormat::U128 => Ok("u128".to_string()),
		NumberFormat::I128 => Ok("i128".to_string()),
		NumberFormat::F32 | NumberFormat::F64 | NumberFormat::ShortU16 => {
			Err(RenderError::UnsupportedType {
				context: context.to_string(),
				kind: "numberTypeNode",
				reason: format!("format `{:?}` is not POD-compatible", number_type.format),
			})
		}
	}
}

fn render_boolean_type(boolean_type: &BooleanTypeNode, context: &str) -> Result<String> {
	let number_type = boolean_type.size.get_nested_type_node();
	if !matches!(number_type.format, NumberFormat::U8)
		|| !matches!(number_type.endian, Endianness::Le)
	{
		return Err(RenderError::UnsupportedType {
			context: context.to_string(),
			kind: "booleanTypeNode",
			reason: "booleans must be encoded as little-endian u8".to_string(),
		});
	}
	Ok("bool".to_string())
}

pub(crate) fn render_defined_type_page(
	defined_type: &DefinedTypeNode,
	defined_types: &[DefinedTypeNode],
) -> Result<String> {
	let name = pascal(defined_type.name.as_ref());
	let context = format!("defined type `{name}`");
	match defined_type.r#type.as_ref() {
		TypeNode::Struct(struct_type) => {
			render_defined_struct(
				name.as_str(),
				struct_type,
				&defined_type.docs,
				defined_types,
			)
		}
		TypeNode::Enum(enum_type) => {
			render_defined_pinapod_enum(name.as_str(), enum_type, &defined_type.docs)
		}
		TypeNode::Link(link) => {
			Ok(format!(
				"pub type {name} = crate::generated::types::{};",
				pascal(link.name.as_ref())
			))
		}
		other => {
			let ty = render_type_for_pod(other, &context)?;
			Ok(format!("pub type {name} = {ty};"))
		}
	}
}

fn render_defined_pinapod_enum(
	name: &str,
	enum_type: &EnumTypeNode,
	docs: &Docs,
) -> Result<String> {
	let number = enum_type.size.get_nested_type_node();
	if !matches!(number.endian, Endianness::Le) {
		return Err(RenderError::UnsupportedType {
			context: format!("defined type `{name}`"),
			kind: "enumTypeNode",
			reason: "PinaPod enums must use little-endian unsigned discriminants".to_string(),
		});
	}
	let repr = match number.format {
		NumberFormat::U8 => "u8",
		NumberFormat::U16 => "u16",
		NumberFormat::U32 => "u32",
		NumberFormat::U64 => "u64",
		_ => {
			return Err(RenderError::UnsupportedType {
				context: format!("defined type `{name}`"),
				kind: "enumTypeNode",
				reason: "PinaPod enums require u8, u16, u32, or u64 discriminants".to_string(),
			});
		}
	};

	let mut lines = render_docs(docs, 0);
	lines.push("#[derive(Clone, Copy, Debug, PartialEq, Eq, pina::PinaPod)]".to_string());
	lines.push("#[pinapod(crate = pina::pinapod)]".to_string());
	lines.push(format!("#[repr({repr})]"));
	lines.push(format!("pub enum {name} {{"));
	for (index, variant) in enum_type.variants.iter().enumerate() {
		let EnumVariantTypeNode::Empty(variant) = variant else {
			return Err(RenderError::UnsupportedType {
				context: format!("defined type `{name}`"),
				kind: "enumTypeNode",
				reason: "PinaPod enums support unit variants only".to_string(),
			});
		};
		let variant_name = pascal(variant.name.as_ref());
		let value = variant.discriminator.unwrap_or(index as u32);
		lines.push(format!("\t{variant_name} = {value},"));
	}
	lines.push("}".to_string());
	Ok(lines.join("\n"))
}

fn render_defined_struct(
	name: &str,
	struct_type: &StructTypeNode,
	docs: &Docs,
	defined_types: &[DefinedTypeNode],
) -> Result<String> {
	let mut lines = Vec::new();
	for doc_line in render_docs(docs, 0) {
		lines.push(doc_line);
	}
	lines.push("#[derive(Clone, Copy, Debug, PartialEq, pina::PinaPod)]".to_string());
	lines.push("#[pinapod(crate = pina::pinapod, no_inherent)]".to_string());
	lines.push(format!("pub struct {name} {{"));
	let mut conversions = Vec::with_capacity(struct_type.fields.len());
	for field in &struct_type.fields {
		let field_name = snake(field.name.as_ref());
		let field_context = format!("{name}.{field_name}");
		let field_type = render_type_for_pod(&field.r#type, &field_context)?;
		for doc_line in render_docs(&field.docs, 1) {
			lines.push(doc_line);
		}
		lines.push(format!("\tpub {field_name}: {field_type},"));
		let mut seen = Vec::new();
		let converted = render_zc_field_conversion(
			&field.r#type,
			&format!("value.{field_name}"),
			defined_types,
			&mut seen,
			&field_context,
		)?;
		conversions.push(format!("\t\t\t{field_name}: {converted},"));
	}
	lines.push("}".to_string());
	lines.push(String::new());
	let param = if struct_type.fields.is_empty() {
		"_value"
	} else {
		"value"
	};
	lines.push(format!(
		"impl ::core::convert::From<{name}> for {name}Zc {{"
	));
	lines.push(format!("\tfn from({param}: {name}) -> Self {{"));
	lines.push("\t\tSelf {".to_string());
	lines.extend(conversions);
	lines.push("\t\t}".to_string());
	lines.push("\t}".to_string());
	lines.push("}".to_string());
	Ok(lines.join("\n"))
}

fn resolve_alias_target<'a>(
	mut r#type: &'a TypeNode,
	defined_types: &'a [DefinedTypeNode],
	seen: &mut Vec<&'a str>,
	context: &str,
) -> Result<&'a TypeNode> {
	loop {
		let link_target = match r#type {
			TypeNode::FixedSize(fixed) => fixed.r#type.as_ref(),
			other => other,
		};
		let TypeNode::Link(link) = link_target else {
			return Ok(r#type);
		};
		let target_name = link.name.as_ref();
		if seen.contains(&target_name) {
			return Err(RenderError::UnsupportedType {
				context: context.to_string(),
				kind: "definedTypeLinkNode",
				reason: format!("cyclic defined type alias `{target_name}`"),
			});
		}
		let Some(defined) = defined_types
			.iter()
			.find(|candidate| candidate.name.as_ref() == target_name)
		else {
			return Ok(r#type);
		};
		seen.push(target_name);
		r#type = defined.r#type.as_ref();
	}
}

fn render_zc_field_conversion<'a>(
	r#type: &'a TypeNode,
	expr: &str,
	defined_types: &'a [DefinedTypeNode],
	seen: &mut Vec<&'a str>,
	context: &str,
) -> Result<String> {
	match resolve_alias_target(r#type, defined_types, seen, context)? {
		TypeNode::Option(option)
			if matches!(
				option.prefix.get_nested_type_node().format,
				NumberFormat::U8
			) =>
		{
			let inner =
				render_zc_field_conversion(&option.item, "item", defined_types, seen, context)?;
			Ok(format!(
				"match {expr} {{ Some(item) => pina::PodOption::some({inner}), None => \
				 pina::PodOption::none() }}"
			))
		}
		TypeNode::Array(array) => {
			let inner =
				render_zc_field_conversion(&array.item, "item", defined_types, seen, context)?;
			if inner == "::core::convert::Into::into(item)" {
				Ok(format!("{expr}.map(::core::convert::Into::into)"))
			} else {
				Ok(format!("{expr}.map(|item| {inner})"))
			}
		}
		_ => Ok(format!("::core::convert::Into::into({expr})")),
	}
}

pub(crate) fn render_defined_types_mod(defined_types: &[DefinedTypeNode]) -> String {
	let mut lines = Vec::new();
	lines.push("#[doc(hidden)]".to_string());
	lines.push("pub use ::pina as __pina;".to_string());
	lines.push(String::new());
	for defined_type in defined_types {
		lines.push(format!(
			"pub(crate) mod r#{};",
			snake(defined_type.name.as_ref())
		));
	}
	lines.push(String::new());
	for defined_type in defined_types {
		lines.push(format!(
			"pub use self::r#{}::*;",
			snake(defined_type.name.as_ref())
		));
	}
	lines.join("\n")
}

#[cfg(test)]
mod tests {
	use codama_nodes::ArrayTypeNode;
	use codama_nodes::BytesTypeNode;
	use codama_nodes::DefinedTypeLinkNode;
	use codama_nodes::FixedSizeTypeNode;
	use codama_nodes::NumberFormat;
	use codama_nodes::NumberTypeNode;
	use codama_nodes::OptionTypeNode;
	use codama_nodes::SizePrefixTypeNode;
	use codama_nodes::StructFieldTypeNode;

	use super::*;

	#[test]
	fn renders_defined_struct_with_pod_derives_and_nested_links() {
		let fee_link = TypeNode::Link(DefinedTypeLinkNode::new("feeTier"));
		let fixed_fee_link: TypeNode =
			FixedSizeTypeNode::<TypeNode>::new(fee_link.clone(), 4).into();
		let defined = DefinedTypeNode {
			name: "marketPolicy".into(),
			docs: vec!["Market fee policy.".to_string()].into(),
			r#type: Box::new(
				StructTypeNode::new(vec![
					StructFieldTypeNode::new("bps", NumberTypeNode::le(NumberFormat::U16)),
					StructFieldTypeNode::new("defaultTier", fee_link),
					StructFieldTypeNode::new(
						"fallbackTier",
						OptionTypeNode {
							fixed: Some(true),
							item: Box::new(fixed_fee_link.clone()),
							prefix: NumberTypeNode::le(NumberFormat::U8).into(),
						},
					),
					StructFieldTypeNode::new(
						"tiers",
						ArrayTypeNode::fixed(fixed_fee_link.clone(), 2),
					),
					StructFieldTypeNode::new(
						"recent",
						FixedSizeTypeNode::<TypeNode>::new(
							ArrayTypeNode::prefixed(
								fixed_fee_link,
								NumberTypeNode::le(NumberFormat::U16),
							),
							2 + 4 * 3,
						),
					),
				])
				.into(),
			),
		};

		let rendered = render_defined_type_page(&defined, &[]).expect("render defined struct");
		assert!(rendered.contains("/// Market fee policy."));
		assert!(rendered.contains("#[derive(Clone, Copy, Debug, PartialEq, pina::PinaPod)]"));
		assert!(rendered.contains("#[pinapod(crate = pina::pinapod, no_inherent)]"));
		assert!(rendered.contains("pub struct MarketPolicy {"));
		assert!(rendered.contains("pub bps: u16,"));
		assert!(rendered.contains("pub default_tier: crate::generated::types::FeeTier,"));
		assert!(rendered.contains("pub fallback_tier: Option<crate::generated::types::FeeTier>,"));
		assert!(rendered.contains("pub tiers: [crate::generated::types::FeeTier; 2],"));
		assert!(rendered.contains("pub recent: pina::Vec<crate::generated::types::FeeTier, 3>,"));
	}

	#[test]
	fn renders_size_prefixed_bytes_for_compact_and_fixed_pod_vecs() {
		let compact_u16: TypeNode = SizePrefixTypeNode::<TypeNode>::new(
			BytesTypeNode::new(),
			NumberTypeNode::le(NumberFormat::U16),
		)
		.into();
		assert!(is_compact_tail(&compact_u16));
		assert_eq!(
			render_type_for_compact_tail(&compact_u16, 2420, "test").expect("u16 bytes"),
			"pina::Vec<u8, 2420>"
		);

		let compact_u8: TypeNode = SizePrefixTypeNode::<TypeNode>::new(
			BytesTypeNode::new(),
			NumberTypeNode::le(NumberFormat::U8),
		)
		.into();
		assert_eq!(
			render_type_for_compact_tail(&compact_u8, 16, "test").expect("u8 bytes"),
			"pina::PodVec<u8, 16, 1>"
		);

		let opt_bytes: TypeNode = OptionTypeNode {
			fixed: None,
			item: Box::new(compact_u16.clone()),
			prefix: NumberTypeNode::le(NumberFormat::U8).into(),
		}
		.into();
		assert!(is_compact_tail(&opt_bytes));
		assert_eq!(
			render_type_for_compact_tail(&opt_bytes, 64, "test").expect("opt bytes"),
			"Option<pina::Vec<u8, 64>>"
		);

		let fixed_u16: TypeNode = FixedSizeTypeNode::<TypeNode>::new(compact_u16, 66).into();
		assert_eq!(
			render_type_for_pod(&fixed_u16, "test").expect("fixed u16 bytes"),
			"pina::Vec<u8, 64>"
		);

		let fixed_u8: TypeNode = FixedSizeTypeNode::<TypeNode>::new(compact_u8.clone(), 17).into();
		assert_eq!(
			render_type_for_pod(&fixed_u8, "test").expect("fixed u8 bytes"),
			"pina::PodVec<u8, 16, 1>"
		);

		let too_small: TypeNode = FixedSizeTypeNode::<TypeNode>::new(compact_u8, 0).into();
		assert!(render_type_for_pod(&too_small, "test").is_err());
	}
}
