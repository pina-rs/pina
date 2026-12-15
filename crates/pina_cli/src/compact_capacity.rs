//! Machine-readable compact collection limits for Codama 0.13.2.
//!
//! Codama 0.13.2 cannot attach extension metadata or a maximum count to a
//! prefixed collection. Pina carries the bound in a reserved defined type
//! whose supported `fixedSizeTypeNode(bytes)` size is the collection
//! capacity. The account field retains its real variable wire type.

use std::collections::BTreeMap;
use std::collections::BTreeSet;

use codama_nodes::CamelCaseString;
use codama_nodes::CountNode;
use codama_nodes::NestedTypeNode;
use codama_nodes::NestedTypeNodeTrait;
use codama_nodes::NumberFormat;
use codama_nodes::NumberTypeNode;
use codama_nodes::PostOffsetStrategy;
use codama_nodes::PreOffsetStrategy;
use codama_nodes::ProgramNode;
use codama_nodes::TypeNode;

pub(crate) const COMPACT_CAPACITY_MARKER_PREFIX: &str = "pinaPodV1CompactCapacity";

#[derive(Debug, Default)]
pub(crate) struct CompactCapacityIndex {
	capacities: BTreeMap<(String, String), CompactCapacity>,
	instruction_capacities: BTreeMap<(String, String), CompactCapacity>,
	marker_names: BTreeSet<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CompactTargetKind {
	Account,
	Instruction,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CompactCapacityKind {
	String,
	Bytes,
	Vec,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct CompactCapacity {
	pub(crate) capacity: usize,
	pub(crate) kind: CompactCapacityKind,
	pub(crate) option_tag_offset: Option<usize>,
}

impl CompactCapacityIndex {
	pub(crate) fn read(program: &ProgramNode) -> Result<Self, String> {
		let mut expected = BTreeMap::new();

		for account in &program.accounts {
			for field in &account.data.get_nested_type_node().fields {
				let Some((kind, option_tag_offset)) = compact_tail_metadata(&field.r#type)? else {
					continue;
				};

				let account_name = account.name.as_ref().to_owned();
				let field_name = field.name.as_ref().to_owned();
				let marker_name = compact_capacity_marker_name(&account_name, &field_name);
				let previous = expected.insert(
					marker_name.clone(),
					(
						CompactTargetKind::Account,
						account_name,
						field_name,
						kind,
						option_tag_offset,
					),
				);

				if previous.is_some() {
					return Err(format!(
						"capacity marker `{marker_name}` resolves to more than one compact field"
					));
				}
			}
		}

		for instruction in &program.instructions {
			for argument in &instruction.arguments {
				let Some((kind, option_tag_offset)) = compact_tail_metadata(&argument.r#type)?
				else {
					continue;
				};

				let instruction_name = instruction.name.as_ref().to_owned();
				let field_name = argument.name.as_ref().to_owned();
				let marker_name =
					compact_instruction_capacity_marker_name(&instruction_name, &field_name);
				let previous = expected.insert(
					marker_name.clone(),
					(
						CompactTargetKind::Instruction,
						instruction_name,
						field_name,
						kind,
						option_tag_offset,
					),
				);

				if previous.is_some() {
					return Err(format!(
						"capacity marker `{marker_name}` resolves to more than one compact field"
					));
				}
			}
		}

		let mut capacities = BTreeMap::new();
		let mut instruction_capacities = BTreeMap::new();
		let mut marker_names = BTreeSet::new();

		for marker in program
			.defined_types
			.iter()
			.filter(|node| is_compact_capacity_marker(node.name.as_ref()))
		{
			let marker_name = marker.name.as_ref().to_owned();
			let Some((target_kind, owner_name, field_name, kind, option_tag_offset)) =
				expected.remove(&marker_name)
			else {
				return Err(format!(
					"capacity marker `{marker_name}` does not resolve to one compact field"
				));
			};

			if !marker_names.insert(marker_name.clone()) {
				return Err(format!("duplicate capacity marker `{marker_name}`"));
			}

			if !marker.docs.is_empty() {
				return Err(format!(
					"capacity marker `{marker_name}` cannot contain documentation"
				));
			}

			let TypeNode::FixedSize(fixed) = marker.r#type.as_ref() else {
				return Err(format!(
					"capacity marker `{marker_name}` must be a fixedSizeTypeNode"
				));
			};
			if !matches!(fixed.r#type.as_ref(), TypeNode::Bytes(_)) {
				return Err(format!(
					"capacity marker `{marker_name}` must wrap a bytesTypeNode"
				));
			}

			let entry = CompactCapacity {
				capacity: fixed.size,
				kind,
				option_tag_offset,
			};
			match target_kind {
				CompactTargetKind::Account => {
					capacities.insert((owner_name, field_name), entry);
				}
				CompactTargetKind::Instruction => {
					instruction_capacities.insert((owner_name, field_name), entry);
				}
			}
		}

		if let Some((marker_name, _)) = expected.into_iter().next() {
			return Err(format!(
				"compact field is missing capacity marker `{marker_name}`"
			));
		}

		Ok(Self {
			capacities,
			instruction_capacities,
			marker_names,
		})
	}

	pub(crate) fn capacities(&self) -> &BTreeMap<(String, String), CompactCapacity> {
		&self.capacities
	}

	#[cfg(test)]
	pub(crate) fn instruction_capacities(&self) -> &BTreeMap<(String, String), CompactCapacity> {
		&self.instruction_capacities
	}

	pub(crate) fn capacities_for(&self, account: &str) -> Vec<(String, CompactCapacity)> {
		filter_by_owner(&self.capacities, account)
	}

	pub(crate) fn instruction_capacities_for(
		&self,
		instruction: &str,
	) -> Vec<(String, CompactCapacity)> {
		filter_by_owner(&self.instruction_capacities, instruction)
	}

	pub(crate) fn marker_names(&self) -> &BTreeSet<String> {
		&self.marker_names
	}
}

#[inline(never)]
fn filter_by_owner(
	map: &BTreeMap<(String, String), CompactCapacity>,
	owner: &str,
) -> Vec<(String, CompactCapacity)> {
	let mut result = Vec::new();
	for ((key, field), &capacity) in map {
		if key == owner {
			result.push((field.clone(), capacity));
		}
	}
	result
}

pub(crate) fn compact_capacity_marker_name(account: &str, field: &str) -> String {
	let account = CamelCaseString::new(account);
	let field = CamelCaseString::new(field);
	let source = format!(
		"{COMPACT_CAPACITY_MARKER_PREFIX}_a{}_{}_f{}_{}",
		account.len(),
		account.as_ref(),
		field.len(),
		field.as_ref(),
	);
	CamelCaseString::new(source).as_ref().to_owned()
}

pub(crate) fn compact_instruction_capacity_marker_name(instruction: &str, field: &str) -> String {
	let instruction = CamelCaseString::new(instruction);
	let field = CamelCaseString::new(field);
	let source = format!(
		"{COMPACT_CAPACITY_MARKER_PREFIX}_i{}_{}_f{}_{}",
		instruction.len(),
		instruction.as_ref(),
		field.len(),
		field.as_ref(),
	);
	CamelCaseString::new(source).as_ref().to_owned()
}

pub(crate) fn is_compact_capacity_marker(name: &str) -> bool {
	name.starts_with(COMPACT_CAPACITY_MARKER_PREFIX)
}

fn compact_tail_metadata(
	r#type: &TypeNode,
) -> Result<Option<(CompactCapacityKind, Option<usize>)>, String> {
	match r#type {
		TypeNode::Array(array) if matches!(array.count.as_ref(), CountNode::Prefixed(_)) => {
			Ok(Some((CompactCapacityKind::Vec, None)))
		}
		TypeNode::SizePrefix(prefix) if matches!(prefix.r#type.as_ref(), TypeNode::String(_)) => {
			Ok(Some((CompactCapacityKind::String, None)))
		}
		TypeNode::SizePrefix(prefix) if matches!(prefix.r#type.as_ref(), TypeNode::Bytes(_)) => {
			Ok(Some((CompactCapacityKind::Bytes, None)))
		}
		TypeNode::Option(option) if option.fixed != Some(true) => {
			if option.prefix.get_nested_type_node().format != NumberFormat::U8 {
				return Err("compact option tags must use a one-byte u8 prefix".to_owned());
			}
			let Some((kind, _)) = compact_tail_metadata(&option.item)? else {
				return Ok(None);
			};
			let option_tag_offset = compact_option_tag_offset(&option.prefix)?;
			Ok(Some((kind, option_tag_offset)))
		}
		TypeNode::PreOffset(offset) => compact_tail_metadata(&offset.r#type),
		TypeNode::PostOffset(offset) => compact_tail_metadata(&offset.r#type),
		_ => Ok(None),
	}
}

fn compact_option_tag_offset(
	prefix: &NestedTypeNode<NumberTypeNode>,
) -> Result<Option<usize>, String> {
	match prefix {
		NestedTypeNode::Value(_) => Ok(None),
		NestedTypeNode::PostOffset(post)
			if post.strategy == PostOffsetStrategy::PreOffset && post.offset == 0 =>
		{
			let NestedTypeNode::PreOffset(pre) = post.r#type.as_ref() else {
				return Err(
					"compact option prefix must restore its payload cursor after reading the \
					 header tag"
						.to_owned(),
				);
			};
			if pre.strategy != PreOffsetStrategy::Absolute || pre.offset < 0 {
				return Err(
					"compact option prefix must use a non-negative absolute header offset"
						.to_owned(),
				);
			}
			usize::try_from(pre.offset)
				.map(Some)
				.map_err(|_| "compact option header offset does not fit usize".to_owned())
		}
		_ => {
			Err(
				"compact option prefix must be a u8 tag or a canonical shared-header offset"
					.to_owned(),
			)
		}
	}
}

#[cfg(test)]
mod tests {
	use codama_nodes::BytesTypeNode;
	use codama_nodes::DefinedTypeNode;
	use codama_nodes::FixedSizeTypeNode;
	use codama_nodes::InstructionArgumentNode;
	use codama_nodes::InstructionNode;
	use codama_nodes::NumberFormat;
	use codama_nodes::NumberTypeNode;
	use codama_nodes::ProgramNode;
	use codama_nodes::SizePrefixTypeNode;
	use codama_nodes::StringTypeNode;

	use super::*;

	#[test]
	fn reads_compact_instruction_capacities_and_rejects_duplicates_and_missing_markers() {
		let memo_ty =
			SizePrefixTypeNode::new(StringTypeNode::utf8(), NumberTypeNode::le(NumberFormat::U8));
		let sig_ty =
			SizePrefixTypeNode::new(BytesTypeNode::new(), NumberTypeNode::le(NumberFormat::U16));
		let marker_name = compact_instruction_capacity_marker_name("postMemo", "memo");
		let sig_marker_name = compact_instruction_capacity_marker_name("postMemo", "signature");
		let mut program = ProgramNode::new("demo", "11111111111111111111111111111111");
		program.instructions.push(InstructionNode {
			name: "postMemo".into(),
			arguments: vec![
				InstructionArgumentNode::new("memo", memo_ty.clone()),
				InstructionArgumentNode::new("signature", sig_ty),
			],
			..InstructionNode::default()
		});

		let missing = CompactCapacityIndex::read(&program)
			.expect_err("missing compact instruction capacity marker must fail");
		assert!(missing.contains("missing capacity marker"));

		program.defined_types.push(DefinedTypeNode::new(
			marker_name.as_str(),
			FixedSizeTypeNode::new(BytesTypeNode::new(), 64),
		));
		program.defined_types.push(DefinedTypeNode::new(
			sig_marker_name.as_str(),
			FixedSizeTypeNode::new(BytesTypeNode::new(), 2420),
		));
		let index = CompactCapacityIndex::read(&program)
			.unwrap_or_else(|e| panic!("valid compact instruction marker: {e}"));
		assert!(index.capacities().is_empty());
		assert_eq!(
			index
				.instruction_capacities()
				.get(&("postMemo".to_owned(), "memo".to_owned())),
			Some(&CompactCapacity {
				capacity: 64,
				kind: CompactCapacityKind::String,
				option_tag_offset: None,
			})
		);
		assert_eq!(
			index
				.instruction_capacities()
				.get(&("postMemo".to_owned(), "signature".to_owned())),
			Some(&CompactCapacity {
				capacity: 2420,
				kind: CompactCapacityKind::Bytes,
				option_tag_offset: None,
			})
		);
		assert!(index.marker_names().contains(&marker_name));
		assert!(index.marker_names().contains(&sig_marker_name));

		// Duplicate compact instruction field resolves to the same marker name.
		program.instructions[0]
			.arguments
			.push(InstructionArgumentNode::new("memo", memo_ty));
		let duplicate = CompactCapacityIndex::read(&program)
			.expect_err("duplicate compact instruction marker must fail");
		assert!(duplicate.contains("more than one compact field"));
	}

	#[test]
	fn filters_account_and_instruction_capacities_by_owner() {
		use codama_nodes::AccountNode;
		use codama_nodes::StructFieldTypeNode;
		use codama_nodes::StructTypeNode;

		let str_ty = SizePrefixTypeNode::new(
			StringTypeNode::utf8(),
			NumberTypeNode::le(NumberFormat::U16),
		);
		let account_marker = compact_capacity_marker_name("profile", "name");
		let ix_marker = compact_instruction_capacity_marker_name("postMemo", "memo");
		let mut program = ProgramNode::new("demo", "11111111111111111111111111111111");
		program.accounts.push(AccountNode::new(
			"profile",
			StructTypeNode::new(vec![StructFieldTypeNode::new("name", str_ty.clone())]),
		));
		program.instructions.push(InstructionNode {
			name: "postMemo".into(),
			arguments: vec![InstructionArgumentNode::new("memo", str_ty)],
			..InstructionNode::default()
		});
		program.defined_types.push(DefinedTypeNode::new(
			account_marker.as_str(),
			FixedSizeTypeNode::new(BytesTypeNode::new(), 32),
		));
		program.defined_types.push(DefinedTypeNode::new(
			ix_marker.as_str(),
			FixedSizeTypeNode::new(BytesTypeNode::new(), 64),
		));

		let index = CompactCapacityIndex::read(&program)
			.unwrap_or_else(|e| panic!("valid compact markers: {e}"));
		assert_eq!(
			index.capacities_for("profile"),
			vec![(
				"name".to_owned(),
				CompactCapacity {
					capacity: 32,
					kind: CompactCapacityKind::String,
					option_tag_offset: None,
				}
			)]
		);
		assert!(index.capacities_for("other").is_empty());
		assert_eq!(
			index.instruction_capacities_for("postMemo"),
			vec![(
				"memo".to_owned(),
				CompactCapacity {
					capacity: 64,
					kind: CompactCapacityKind::String,
					option_tag_offset: None,
				}
			)]
		);
		assert!(index.instruction_capacities_for("other").is_empty());
	}
}
