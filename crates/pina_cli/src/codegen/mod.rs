use std::collections::BTreeMap;
use std::collections::BTreeSet;

use codama_nodes::AccountNode;
use codama_nodes::AccountValueNode;
use codama_nodes::Base16;
use codama_nodes::BytesTypeNode;
use codama_nodes::CamelCaseString;
use codama_nodes::ConstantDiscriminatorNode;
use codama_nodes::ConstantPdaSeedNode;
use codama_nodes::ConstantValueNode;
use codama_nodes::DefaultValueStrategy;
use codama_nodes::DefinedTypeNode;
use codama_nodes::DiscriminatorNode;
use codama_nodes::EnumEmptyVariantTypeNode;
use codama_nodes::EnumTypeNode;
use codama_nodes::EnumVariantTypeNode;
use codama_nodes::ErrorNode;
use codama_nodes::EventNode;
use codama_nodes::FixedSizeTypeNode;
use codama_nodes::InstructionAccountNode;
use codama_nodes::InstructionArgumentNode;
use codama_nodes::InstructionInputValueNode;
use codama_nodes::InstructionNode;
use codama_nodes::IsSigner;
use codama_nodes::NumberFormat;
use codama_nodes::NumberTypeNode;
use codama_nodes::NumberValueNode;
use codama_nodes::OptionalAccountStrategy;
use codama_nodes::PdaLinkNode;
use codama_nodes::PdaNode;
use codama_nodes::PdaSeedNode;
use codama_nodes::PdaSeedValueNode;
use codama_nodes::PdaValueNode;
use codama_nodes::ProgramNode;
use codama_nodes::PublicKeyValueNode;
use codama_nodes::RootNode;
use codama_nodes::StringTypeNode;
use codama_nodes::StringValueNode;
use codama_nodes::StructFieldTypeNode;
use codama_nodes::StructTypeNode;
use codama_nodes::VariablePdaSeedNode;
use pina_abi::ContractIdentity;
use pina_abi::ContractKind;
use pina_abi::DefinedTypeSchema;
use pina_abi::MigrationVersionType;
use pina_abi::fixed_type_size_with_defined;

use crate::compact_capacity::COMPACT_CAPACITY_MARKER_PREFIX;
use crate::compact_capacity::compact_capacity_marker_name;
use crate::compact_capacity::compact_instruction_capacity_marker_name;
use crate::error::IdlError;
use crate::ir::AccountIr;
use crate::ir::DefaultValueIr;
use crate::ir::DiscriminatorIr;
use crate::ir::ErrorIr;
use crate::ir::FieldIr;
use crate::ir::InstructionAccountIr;
use crate::ir::InstructionIr;
use crate::ir::PdaIr;
use crate::ir::PdaSeedIr;
use crate::ir::PinaPodEnumIr;
use crate::ir::PinaPodEnumVariantIr;
use crate::ir::PinaPodStructIr;
use crate::ir::ProgramIr;
use crate::ir::defined_types_map;
use crate::migrations::IdlMigrationMetadata;
use crate::parse::types::CompactTailSchema;
use crate::parse::types::compact_tail_schema;
use crate::parse::types::try_rust_type_to_codama_compact_tail_at_with_defined;
use crate::parse::types::try_rust_type_to_codama_compact_tail_with_defined;
use crate::parse::types::try_rust_type_to_codama_with_map;

/// Validate every IR type mapping and convert a `ProgramIr` into a Codama
/// `RootNode`.
pub fn try_ir_to_root_node(ir: &ProgramIr) -> Result<RootNode, IdlError> {
	try_ir_to_root_node_with_migrations(ir, None)
}

/// Lower the current source contract with checked-in migration constants.
pub(crate) fn try_ir_to_root_node_with_migrations(
	ir: &ProgramIr,
	migrations: Option<&IdlMigrationMetadata>,
) -> Result<RootNode, IdlError> {
	let mut program = ProgramNode::new(ir.name.as_str(), ir.public_key.as_str());
	if !ir.docs.is_empty() {
		program.docs = ir.docs.clone().into();
	}

	let defined_map =
		defined_types_map(&ir.pinapod_enums, &ir.pinapod_structs).map_err(IdlError::Other)?;

	for pinapod_enum in &ir.pinapod_enums {
		let normalized_name = CamelCaseString::new(&pinapod_enum.name);
		if normalized_name
			.as_ref()
			.starts_with(COMPACT_CAPACITY_MARKER_PREFIX)
		{
			return Err(IdlError::Other(format!(
				"defined type `{}` uses Pina's reserved compact-capacity namespace `{}`",
				pinapod_enum.name, COMPACT_CAPACITY_MARKER_PREFIX,
			)));
		}
		program = program.add_defined_type(build_pinapod_enum_node(pinapod_enum));
	}

	for pinapod_struct in &ir.pinapod_structs {
		let normalized_name = CamelCaseString::new(&pinapod_struct.name);
		if normalized_name
			.as_ref()
			.starts_with(COMPACT_CAPACITY_MARKER_PREFIX)
		{
			return Err(IdlError::Other(format!(
				"defined type `{}` uses Pina's reserved compact-capacity namespace `{}`",
				pinapod_struct.name, COMPACT_CAPACITY_MARKER_PREFIX,
			)));
		}
		program = program.add_defined_type(build_pinapod_struct_node(
			pinapod_struct,
			&ir.pinapod_enums,
			&ir.pinapod_structs,
			&defined_map,
		)?);
	}

	for account in &ir.accounts {
		let migration = current_migration(
			ContractKind::Account,
			&account.name,
			&account.discriminator,
			account.is_migratable(),
			migrations,
		)?;
		program = program.add_account(build_account_node(
			account,
			&ir.pinapod_enums,
			&ir.pinapod_structs,
			&defined_map,
			migration,
		)?);

		if account.is_compact() {
			for field in &account.fields {
				if let Some(schema) = compact_tail_schema(&field.rust_type).map_err(|reason| {
					IdlError::UnsupportedType {
						ty: field.rust_type.clone(),
						context: format!("account `{}.{}`", account.name, field.name),
						reason,
					}
				})? {
					program = program.add_defined_type(build_compact_capacity_marker(
						&account.name,
						&field.name,
						schema.capacity(),
					));
				}
			}
		}
	}

	for instruction in &ir.instructions {
		let migration = current_migration(
			ContractKind::Instruction,
			&instruction.name,
			&instruction.discriminator,
			instruction.is_migratable(),
			migrations,
		)?;
		program = program.add_instruction(build_instruction_node(
			instruction,
			&ir.pdas,
			&ir.pinapod_enums,
			&ir.pinapod_structs,
			&defined_map,
			migration,
		)?);

		if instruction.is_compact() {
			for argument in &instruction.arguments {
				if let Ok(Some(schema)) = compact_tail_schema(&argument.rust_type) {
					program = program.add_defined_type(build_compact_instruction_capacity_marker(
						&instruction.name,
						&argument.name,
						schema.capacity(),
					));
				}
			}
		}
	}

	let historical_registry = collect_historical_defined_types(ir, migrations, &defined_map)?;
	for pinapod_enum in &historical_registry.extra_enums {
		program = program.add_defined_type(build_pinapod_enum_node(pinapod_enum));
	}
	for pinapod_struct in &historical_registry.extra_structs {
		program = program.add_defined_type(build_pinapod_struct_node(
			pinapod_struct,
			&historical_registry.enums,
			&historical_registry.structs,
			&historical_registry.defined_map,
		)?);
	}

	for event in &ir.events {
		let migration = current_migration(
			ContractKind::Event,
			&event.name,
			&event.discriminator,
			event.is_migratable(),
			migrations,
		)?;
		program = program.add_event(build_event_node(
			event,
			&ir.pinapod_enums,
			&ir.pinapod_structs,
			&defined_map,
			migration,
		)?);
		for historical in historical_event_nodes(
			ir,
			event,
			migration,
			migrations,
			&historical_registry.enums,
			&historical_registry.structs,
			&historical_registry.defined_map,
		)? {
			program = program.add_event(historical);
		}
	}

	for pda in &ir.pdas {
		program = program.add_pda(build_pda_node(pda)?);
	}

	for error in &ir.errors {
		program = program.add_error(build_error_node(error));
	}

	Ok(RootNode::new(program))
}

#[derive(Clone, Copy)]
struct CurrentMigration {
	version_type: MigrationVersionType,
	version: u32,
}

fn current_migration(
	kind: ContractKind,
	name: &str,
	discriminator: &DiscriminatorIr,
	is_migratable: bool,
	metadata: Option<&IdlMigrationMetadata>,
) -> Result<Option<CurrentMigration>, IdlError> {
	if !is_migratable {
		return Ok(None);
	}

	let metadata = metadata.ok_or_else(|| {
		IdlError::Other(format!(
			"Migration-aware {kind} `{name}` requires checked-in migration metadata"
		))
	})?;
	let identity = ContractIdentity::try_new(kind, discriminator.repr_size, discriminator.value)
		.map_err(IdlError::Other)?;
	let version = metadata
		.current_versions
		.get(&identity.key())
		.copied()
		.ok_or_else(|| {
			IdlError::Other(format!(
				"Migration-aware {kind} `{name}` is missing current version metadata"
			))
		})?;

	Ok(Some(CurrentMigration {
		version_type: metadata.version_type,
		version,
	}))
}

fn build_compact_capacity_marker(account: &str, field: &str, capacity: usize) -> DefinedTypeNode {
	DefinedTypeNode::new(
		compact_capacity_marker_name(account, field),
		FixedSizeTypeNode::<codama_nodes::TypeNode>::new(BytesTypeNode::new(), capacity),
	)
}

fn build_compact_instruction_capacity_marker(
	instruction: &str,
	field: &str,
	capacity: usize,
) -> DefinedTypeNode {
	DefinedTypeNode::new(
		compact_instruction_capacity_marker_name(instruction, field),
		FixedSizeTypeNode::<codama_nodes::TypeNode>::new(BytesTypeNode::new(), capacity),
	)
}

/// Convert a `ProgramIr` into a Codama `RootNode` without silent type
/// substitutions.
pub fn ir_to_root_node(ir: &ProgramIr) -> Result<RootNode, IdlError> {
	try_ir_to_root_node(ir)
}

fn build_pinapod_enum_node(pinapod_enum: &PinaPodEnumIr) -> DefinedTypeNode {
	let variants = pinapod_enum
		.variants
		.iter()
		.map(|variant| {
			let mut node = EnumEmptyVariantTypeNode::new(variant.name.as_str());
			node.discriminator = Some(variant.value);
			EnumVariantTypeNode::Empty(node)
		})
		.collect();
	let format = match pinapod_enum.repr_size {
		2 => NumberFormat::U16,
		4 => NumberFormat::U32,
		8 => NumberFormat::U64,
		_ => NumberFormat::U8,
	};
	let mut node = DefinedTypeNode {
		name: pinapod_enum.name.as_str().into(),
		docs: pinapod_enum.docs.clone().into(),
		r#type: Box::new(
			EnumTypeNode {
				variants,
				size: NumberTypeNode::le(format).into(),
			}
			.into(),
		),
	};
	if node.docs.is_empty() {
		node.docs = vec![format!("PinaPod schema enum `{}`.", pinapod_enum.name)].into();
	}
	node
}

fn build_pinapod_struct_node(
	pinapod_struct: &PinaPodStructIr,
	pinapod_enums: &[PinaPodEnumIr],
	pinapod_structs: &[PinaPodStructIr],
	defined_map: &BTreeMap<String, DefinedTypeSchema>,
) -> Result<DefinedTypeNode, IdlError> {
	let fields = pinapod_struct
		.fields
		.iter()
		.map(|field| {
			let context = format!("defined type `{}.{}`", pinapod_struct.name, field.name);
			build_struct_field(field, context, pinapod_enums, pinapod_structs, defined_map)
		})
		.collect::<Result<Vec<_>, _>>()?;
	let mut node = DefinedTypeNode {
		name: pinapod_struct.name.as_str().into(),
		docs: pinapod_struct.docs.clone().into(),
		r#type: Box::new(StructTypeNode::new(fields).into()),
	};
	if node.docs.is_empty() {
		node.docs = vec![format!("PinaPod schema struct `{}`.", pinapod_struct.name)].into();
	}
	Ok(node)
}

fn build_account_node(
	account: &AccountIr,
	pinapod_enums: &[PinaPodEnumIr],
	pinapod_structs: &[PinaPodStructIr],
	defined_map: &BTreeMap<String, DefinedTypeSchema>,
	migration: Option<CurrentMigration>,
) -> Result<AccountNode, IdlError> {
	let mut fields = vec![build_account_discriminator_field(&account.discriminator)];
	if let Some(migration) = migration {
		fields.push(build_account_migration_field(migration));
	}
	let compact_schemas = if account.is_compact() {
		Some(
			account
				.fields
				.iter()
				.map(|field| {
					compact_tail_schema(&field.rust_type).map_err(|reason| {
						IdlError::UnsupportedType {
							ty: field.rust_type.clone(),
							context: format!("account `{}.{}`", account.name, field.name),
							reason,
						}
					})
				})
				.collect::<Result<Vec<_>, _>>()?,
		)
	} else {
		None
	};
	let first_tail = compact_schemas
		.as_ref()
		.and_then(|schemas| schemas.iter().position(Option::is_some));
	if account.is_compact() && first_tail.is_none() {
		return Err(IdlError::UnsupportedType {
			ty: account.name.clone(),
			context: format!("account `{}`", account.name),
			reason: "compact accounts require at least one dynamic compact field".to_string(),
		});
	}
	let mut header_offset = account.discriminator.repr_size
		+ migration.map_or(0, |migration| migration.version_type.bytes());
	let tail_prefix_sizes = first_tail
		.map(|start| {
			compact_schemas
				.as_ref()
				.expect("compact schemas exist when a tail was found")[start..]
				.iter()
				.enumerate()
				.map(|(tail_index, schema)| {
					schema
						.as_ref()
						.map(CompactTailSchema::header_size)
						.ok_or_else(|| {
							let field = &account.fields[start + tail_index];
							IdlError::UnsupportedType {
								ty: field.rust_type.clone(),
								context: format!("account `{}.{}`", account.name, field.name),
								reason: "inline fields cannot follow a compact tail".to_string(),
							}
						})
				})
				.collect::<Result<Vec<_>, _>>()
		})
		.transpose()?;
	let total_prefix_size = tail_prefix_sizes
		.as_ref()
		.map_or(0, |sizes| sizes.iter().sum());
	let uses_shared_header_offsets = tail_prefix_sizes
		.as_ref()
		.is_some_and(|sizes| sizes.len() > 1);
	let mut prefix_offset = 0;

	for (index, field) in account.fields.iter().enumerate() {
		let context = format!("account `{}.{}`", account.name, field.name);
		let mut node = if let Some(start) = first_tail.filter(|start| index >= *start) {
			if index == start {
				prefix_offset = header_offset;
			}
			let tail_index = index - start;
			let skip = if tail_index == 0 {
				total_prefix_size
			} else {
				0
			};
			let r#type = if uses_shared_header_offsets {
				try_rust_type_to_codama_compact_tail_at_with_defined(
					&field.rust_type,
					&context,
					pinapod_enums,
					pinapod_structs,
					Some(prefix_offset),
					skip,
				)?
			} else {
				try_rust_type_to_codama_compact_tail_with_defined(
					&field.rust_type,
					&context,
					pinapod_enums,
					pinapod_structs,
				)?
			};
			StructFieldTypeNode::new(field.name.as_str(), r#type)
		} else {
			let node =
				build_struct_field(field, context, pinapod_enums, pinapod_structs, defined_map)?;
			if account.is_compact() {
				header_offset = header_offset
					.checked_add(
						fixed_type_size_with_defined(&field.rust_type, defined_map).ok_or_else(
							|| {
								IdlError::UnsupportedType {
									ty: field.rust_type.clone(),
									context: format!("account `{}.{}`", account.name, field.name),
									reason: "compact inline fields must have a fixed byte size"
										.to_string(),
								}
							},
						)?,
					)
					.ok_or_else(|| IdlError::Other("compact header size overflowed".to_string()))?;
			}
			node
		};
		if uses_shared_header_offsets
			&& let Some(sizes) = &tail_prefix_sizes
			&& let Some(start) = first_tail
			&& index >= start
		{
			prefix_offset += sizes[index - start];
		}
		if !field.docs.is_empty() {
			node.docs = field.docs.clone().into();
		}
		fields.push(node);
	}

	let data = StructTypeNode::new(fields);
	let mut node = AccountNode::new(account.name.as_str(), data);
	node.discriminators = vec![build_discriminator_node(&account.discriminator)];
	if let Some(migration) = migration {
		node.discriminators.push(build_migration_discriminator_node(
			migration,
			account.discriminator.repr_size,
		));
	}
	node.pda = account
		.pda_name
		.as_ref()
		.map(|name| PdaLinkNode::new(name.as_str()));

	let docs = account.visible_docs();
	if !docs.is_empty() {
		node.docs = docs.into();
	}

	Ok(node)
}

fn build_instruction_node(
	instruction: &InstructionIr,
	pdas: &[PdaIr],
	pinapod_enums: &[PinaPodEnumIr],
	pinapod_structs: &[PinaPodStructIr],
	defined_map: &BTreeMap<String, DefinedTypeSchema>,
	migration: Option<CurrentMigration>,
) -> Result<InstructionNode, IdlError> {
	let accounts: Vec<InstructionAccountNode> = instruction
		.accounts
		.iter()
		.map(|account| build_instruction_account_node(account, instruction, pdas))
		.collect();

	let mut arguments = vec![build_instruction_discriminator_argument(
		&instruction.discriminator,
	)];
	if let Some(migration) = migration {
		arguments.push(build_instruction_migration_argument(migration));
	}
	let compact_schemas = if instruction.is_compact() {
		Some(
			instruction
				.arguments
				.iter()
				.map(|argument| {
					compact_tail_schema(&argument.rust_type).map_err(|reason| {
						IdlError::UnsupportedType {
							ty: argument.rust_type.clone(),
							context: format!(
								"instruction `{}.{}`",
								instruction.name, argument.name
							),
							reason,
						}
					})
				})
				.collect::<Result<Vec<_>, _>>()?,
		)
	} else {
		None
	};
	let first_tail = compact_schemas
		.as_ref()
		.and_then(|schemas| schemas.iter().position(Option::is_some));
	if instruction.is_compact() && first_tail.is_none() {
		return Err(IdlError::UnsupportedType {
			ty: instruction.name.clone(),
			context: format!("instruction `{}`", instruction.name),
			reason: "compact instructions require at least one dynamic compact field".to_string(),
		});
	}
	let mut header_offset = instruction.discriminator.repr_size
		+ migration.map_or(0, |migration| migration.version_type.bytes());
	let tail_prefix_sizes = first_tail
		.map(|start| {
			compact_schemas
				.as_ref()
				.expect("compact schemas exist when a tail was found")[start..]
				.iter()
				.enumerate()
				.map(|(tail_index, schema)| {
					schema
						.as_ref()
						.map(CompactTailSchema::header_size)
						.ok_or_else(|| {
							let argument = &instruction.arguments[start + tail_index];
							IdlError::UnsupportedType {
								ty: argument.rust_type.clone(),
								context: format!(
									"instruction `{}.{}`",
									instruction.name, argument.name
								),
								reason: "inline fields cannot follow a compact tail".to_string(),
							}
						})
				})
				.collect::<Result<Vec<_>, _>>()
		})
		.transpose()?;
	let total_prefix_size = tail_prefix_sizes
		.as_ref()
		.map_or(0, |sizes| sizes.iter().sum());
	let uses_shared_header_offsets = tail_prefix_sizes
		.as_ref()
		.is_some_and(|sizes| sizes.len() > 1);
	let mut prefix_offset = 0;

	for (index, argument) in instruction.arguments.iter().enumerate() {
		let context = format!("instruction `{}.{}`", instruction.name, argument.name);
		let r#type = if let Some(start) = first_tail.filter(|start| index >= *start) {
			if index == start {
				prefix_offset = header_offset;
			}
			let tail_index = index - start;
			let skip = if tail_index == 0 {
				total_prefix_size
			} else {
				0
			};
			if uses_shared_header_offsets {
				try_rust_type_to_codama_compact_tail_at_with_defined(
					&argument.rust_type,
					&context,
					pinapod_enums,
					pinapod_structs,
					Some(prefix_offset),
					skip,
				)?
			} else {
				try_rust_type_to_codama_compact_tail_with_defined(
					&argument.rust_type,
					&context,
					pinapod_enums,
					pinapod_structs,
				)?
			}
		} else {
			let mapped = map_type(
				&argument.rust_type,
				context.clone(),
				pinapod_enums,
				pinapod_structs,
				defined_map,
			)?;
			if instruction.is_compact() {
				header_offset = header_offset
					.checked_add(
						fixed_type_size_with_defined(&argument.rust_type, defined_map).ok_or_else(
							|| {
								IdlError::UnsupportedType {
									ty: argument.rust_type.clone(),
									context,
									reason: "compact inline fields must have a fixed byte size"
										.to_string(),
								}
							},
						)?,
					)
					.ok_or_else(|| IdlError::Other("compact header size overflowed".to_string()))?;
			}
			mapped
		};
		if uses_shared_header_offsets
			&& let Some(sizes) = &tail_prefix_sizes
			&& let Some(start) = first_tail
			&& index >= start
		{
			prefix_offset += sizes[index - start];
		}
		let mut node = InstructionArgumentNode::new(argument.name.as_str(), r#type);
		if !argument.docs.is_empty() {
			node.docs = argument.docs.clone().into();
		}
		arguments.push(node);
	}

	let mut discriminators = vec![build_discriminator_node(&instruction.discriminator)];
	if let Some(migration) = migration {
		discriminators.push(build_migration_discriminator_node(
			migration,
			instruction.discriminator.repr_size,
		));
	}

	let mut node = InstructionNode {
		name: instruction.name.as_str().into(),
		accounts,
		arguments,
		discriminators,
		optional_account_strategy: instruction
			.accounts
			.iter()
			.any(|account| account.is_optional)
			.then_some(OptionalAccountStrategy::ProgramId),
		..Default::default()
	};

	let docs = instruction.visible_docs();
	if !docs.is_empty() {
		node.docs = docs.into();
	}

	Ok(node)
}

fn build_instruction_account_node(
	account: &InstructionAccountIr,
	instruction: &InstructionIr,
	pdas: &[PdaIr],
) -> InstructionAccountNode {
	let is_signer = if account.is_signer {
		IsSigner::True
	} else {
		IsSigner::False
	};

	let mut node =
		InstructionAccountNode::new(account.name.as_str(), account.is_writable, is_signer);
	node.is_optional = Some(account.is_optional);

	if !account.docs.is_empty() {
		node.docs = account.docs.clone().into();
	}

	if !account.is_optional {
		if let Some(default_value) = &account.default_value {
			node.default_value = Box::new(Some(build_default_value(default_value)));
		} else if let Some(default_value) = build_pda_default_value(account, instruction, pdas) {
			node.default_value = Box::new(Some(default_value));
		}
	}

	node
}

fn build_pda_default_value(
	account: &InstructionAccountIr,
	instruction: &InstructionIr,
	pdas: &[PdaIr],
) -> Option<InstructionInputValueNode> {
	// A slot that names its PDA without `is_pda` belongs to that PDA, but its
	// processor never ties the address to seeds a client could supply.
	if !account.is_pda {
		return None;
	}

	let pda_name = account.pda_name.as_ref()?;
	let pda = pdas.iter().find(|pda| pda.name == *pda_name)?;
	let mut seed_values = Vec::new();

	for seed in &pda.seeds {
		let PdaSeedIr::Variable { name, .. } = seed else {
			continue;
		};

		let seed_account = instruction
			.accounts
			.iter()
			.find(|account| account.name == *name)?;
		if seed_account.name == account.name
			|| seed_account.is_optional
			|| seed_account.default_value.is_some()
		{
			return None;
		}

		seed_values.push(PdaSeedValueNode {
			name: name.as_str().into(),
			value: Box::new(AccountValueNode::new(name.as_str()).into()),
		});
	}

	Some(InstructionInputValueNode::PdaValue(PdaValueNode::new(
		PdaLinkNode::new(pda_name.as_str()),
		seed_values,
	)))
}

fn build_default_value(default_value: &DefaultValueIr) -> InstructionInputValueNode {
	match default_value {
		DefaultValueIr::ProgramId(addr) | DefaultValueIr::PublicKey(addr) => {
			InstructionInputValueNode::PublicKeyValue(PublicKeyValueNode::new(addr.as_str()))
		}
	}
}

fn build_struct_field(
	field: &FieldIr,
	context: String,
	pinapod_enums: &[PinaPodEnumIr],
	pinapod_structs: &[PinaPodStructIr],
	defined_map: &BTreeMap<String, DefinedTypeSchema>,
) -> Result<StructFieldTypeNode, IdlError> {
	let type_node = map_type(
		&field.rust_type,
		context,
		pinapod_enums,
		pinapod_structs,
		defined_map,
	)?;
	let mut node = StructFieldTypeNode::new(field.name.as_str(), type_node);

	if !field.docs.is_empty() {
		node.docs = field.docs.clone().into();
	}

	Ok(node)
}

fn map_type(
	ty: &str,
	context: String,
	pinapod_enums: &[PinaPodEnumIr],
	pinapod_structs: &[PinaPodStructIr],
	defined_map: &BTreeMap<String, DefinedTypeSchema>,
) -> Result<codama_nodes::TypeNode, IdlError> {
	try_rust_type_to_codama_with_map(ty, pinapod_enums, pinapod_structs, defined_map).map_err(
		|reason| {
			IdlError::UnsupportedType {
				ty: ty.to_owned(),
				context,
				reason,
			}
		},
	)
}

fn build_account_discriminator_field(disc: &DiscriminatorIr) -> StructFieldTypeNode {
	let (r#type, value) = build_discriminator_type_and_value(disc);
	let mut field = StructFieldTypeNode::new("discriminator", r#type);
	field.default_value = Box::new(Some(value.into()));
	field.default_value_strategy = Some(DefaultValueStrategy::Omitted);
	field
}

fn build_account_migration_field(migration: CurrentMigration) -> StructFieldTypeNode {
	let (r#type, value) = migration_type_and_value(migration);
	let mut field = StructFieldTypeNode::new("migrationVersion", r#type);
	field.default_value = Box::new(Some(value.into()));
	field.default_value_strategy = Some(DefaultValueStrategy::Omitted);
	field
}

fn build_instruction_discriminator_argument(disc: &DiscriminatorIr) -> InstructionArgumentNode {
	let (r#type, value) = build_discriminator_type_and_value(disc);
	let mut argument = InstructionArgumentNode::new("discriminator", r#type);
	argument.default_value = Box::new(Some(InstructionInputValueNode::NumberValue(value)));
	argument.default_value_strategy = Some(DefaultValueStrategy::Omitted);
	argument
}

fn build_instruction_migration_argument(migration: CurrentMigration) -> InstructionArgumentNode {
	let (r#type, value) = migration_type_and_value(migration);
	let mut argument = InstructionArgumentNode::new("migrationVersion", r#type);
	argument.default_value = Box::new(Some(InstructionInputValueNode::NumberValue(value)));
	argument.default_value_strategy = Some(DefaultValueStrategy::Omitted);
	argument
}

fn build_discriminator_node(disc: &DiscriminatorIr) -> DiscriminatorNode {
	let (r#type, value) = build_discriminator_type_and_value(disc);

	DiscriminatorNode::Constant(ConstantDiscriminatorNode::new(
		ConstantValueNode::new(r#type, value),
		0,
	))
}

fn build_migration_discriminator_node(
	migration: CurrentMigration,
	offset: usize,
) -> DiscriminatorNode {
	let (r#type, value) = migration_type_and_value(migration);
	DiscriminatorNode::Constant(ConstantDiscriminatorNode::new(
		ConstantValueNode::new(r#type, value),
		offset as u64,
	))
}

fn build_discriminator_type_and_value(disc: &DiscriminatorIr) -> (NumberTypeNode, NumberValueNode) {
	let format = match disc.repr_size {
		2 => NumberFormat::U16,
		4 => NumberFormat::U32,
		8 => NumberFormat::U64,
		_ => NumberFormat::U8,
	};

	(NumberTypeNode::le(format), NumberValueNode::new(disc.value))
}

fn migration_type_and_value(migration: CurrentMigration) -> (NumberTypeNode, NumberValueNode) {
	let format = match migration.version_type {
		MigrationVersionType::U8 => NumberFormat::U8,
		MigrationVersionType::U16 => NumberFormat::U16,
		MigrationVersionType::U32 => NumberFormat::U32,
	};

	(
		NumberTypeNode::le(format),
		NumberValueNode::new(u64::from(migration.version)),
	)
}

fn build_pda_node(pda: &PdaIr) -> Result<PdaNode, IdlError> {
	let seeds: Vec<PdaSeedNode> = pda
		.seeds
		.iter()
		.map(|seed| {
			Ok(match seed {
				PdaSeedIr::Constant { value } => {
					// Try to interpret as UTF-8 string first.
					if let Ok(s) = std::str::from_utf8(value) {
						PdaSeedNode::Constant(ConstantPdaSeedNode::new(
							StringTypeNode::utf8(),
							StringValueNode::new(s),
						))
					} else {
						// Fall back to hex-encoded bytes.
						use std::fmt::Write;
						let hex = value.iter().fold(String::new(), |mut acc, b| {
							let _ = write!(acc, "{b:02x}");
							acc
						});
						PdaSeedNode::Constant(ConstantPdaSeedNode::new(
							BytesTypeNode::new(),
							codama_nodes::BytesValueNode::new(Base16, hex),
						))
					}
				}
				PdaSeedIr::Variable { name, rust_type } => {
					PdaSeedNode::Variable(VariablePdaSeedNode::new(
						name.as_str(),
						map_type(
							rust_type,
							format!("PDA `{}.{name}`", pda.name),
							&[],
							&[],
							&BTreeMap::new(),
						)?,
					))
				}
			})
		})
		.collect::<Result<_, IdlError>>()?;

	Ok(PdaNode::new(pda.name.as_str(), seeds))
}

fn build_error_node(error: &ErrorIr) -> ErrorNode {
	let message = error.docs.first().cloned().unwrap_or_default();

	let mut node = ErrorNode::new(error.name.as_str(), error.code, message);

	if !error.docs.is_empty() {
		node.docs = error.docs.clone().into();
	}

	node
}

#[cfg(test)]
mod tests {
	use std::collections::BTreeMap;

	use codama_nodes::DefaultValueStrategy;
	use codama_nodes::DiscriminatorNode;
	use codama_nodes::InstructionInputValueNode;
	use codama_nodes::NestedTypeNodeTrait;
	use codama_nodes::NumberFormat;
	use codama_nodes::PdaSeedValueValue;
	use codama_nodes::PdaValuePda;
	use codama_nodes::TypeNode;
	use codama_nodes::ValueNode;

	use super::*;
	use crate::ir::PdaSeedIr;

	fn discriminator_number_format(discriminators: &[DiscriminatorNode]) -> NumberFormat {
		let Some(DiscriminatorNode::Constant(discriminator)) = discriminators.first() else {
			panic!("expected a constant discriminator");
		};
		let TypeNode::Number(number_type) = discriminator.constant.r#type.as_ref() else {
			panic!("expected a numeric discriminator");
		};

		number_type.format
	}

	#[test]
	fn compact_account_capacity_uses_machine_readable_marker_not_docs() {
		let account = AccountIr {
			name: "DynamicState".to_owned(),
			fields: vec![FieldIr {
				name: "values".to_owned(),
				rust_type: "Vec<u64, 8>".to_owned(),
				docs: vec![],
			}],
			discriminator: DiscriminatorIr {
				value: 1,
				repr_size: 1,
			},
			docs: vec![
				"Dynamic values.".to_owned(),
				crate::ir::COMPACT_ACCOUNT_DOC_MARKER.to_owned(),
			],
			pda_name: None,
		};

		let ir = ProgramIr {
			docs: Vec::new(),
			name: "capacity_program".to_owned(),
			public_key: "11111111111111111111111111111111".to_owned(),
			pinapod_enums: vec![],
			pinapod_structs: vec![],
			accounts: vec![account],
			events: Vec::new(),
			instructions: vec![],
			errors: vec![],
			pdas: vec![],
		};
		let root =
			try_ir_to_root_node(&ir).unwrap_or_else(|error| panic!("IDL codegen failed: {error}"));
		let node = &root.program.accounts[0];
		let docs = node.docs.iter().map(String::as_str).collect::<Vec<_>>();
		let field_docs = node
			.data
			.get_nested_type_node()
			.fields
			.iter()
			.find(|field| field.name.as_ref() == "values")
			.map(|field| field.docs.iter().map(String::as_str).collect::<Vec<_>>())
			.unwrap_or_else(|| panic!("compact values field missing"));

		assert_eq!(docs, vec!["Dynamic values."]);
		assert!(field_docs.is_empty());

		let marker_name = compact_capacity_marker_name("DynamicState", "values");
		let marker = root
			.program
			.defined_types
			.iter()
			.find(|defined_type| defined_type.name.as_ref() == marker_name)
			.unwrap_or_else(|| panic!("compact capacity marker missing"));
		let TypeNode::FixedSize(fixed) = marker.r#type.as_ref() else {
			panic!("compact capacity marker must be fixed-size");
		};
		assert_eq!(fixed.size, 8);
		assert!(matches!(fixed.r#type.as_ref(), TypeNode::Bytes(_)));
		assert!(marker.docs.is_empty());
	}

	#[test]
	fn lowers_program_docs_onto_the_program_node() {
		let ir = ProgramIr {
			docs: vec![
				"Escrow program.".to_owned(),
				String::new(),
				"Holds funds until both parties approve.".to_owned(),
			],
			name: "documented_program".to_owned(),
			public_key: "11111111111111111111111111111111".to_owned(),
			pinapod_enums: vec![],
			pinapod_structs: vec![],
			accounts: vec![],
			events: Vec::new(),
			instructions: vec![],
			errors: vec![],
			pdas: vec![],
		};

		let root =
			ir_to_root_node(&ir).unwrap_or_else(|error| panic!("IDL codegen failed: {error}"));
		let docs = root
			.program
			.docs
			.iter()
			.map(String::as_str)
			.collect::<Vec<_>>();
		assert_eq!(
			docs,
			vec![
				"Escrow program.",
				"",
				"Holds funds until both parties approve."
			]
		);
	}

	#[test]
	fn rejects_source_types_in_reserved_capacity_namespace() {
		let ir = ProgramIr {
			docs: Vec::new(),
			name: "reserved_program".to_owned(),
			public_key: "11111111111111111111111111111111".to_owned(),
			pinapod_enums: vec![PinaPodEnumIr {
				name: "PinaPodV1CompactCapacityPretender".to_owned(),
				repr_size: 1,
				variants: vec![],
				docs: vec![],
			}],
			pinapod_structs: vec![],
			accounts: vec![],
			events: Vec::new(),
			instructions: vec![],
			errors: vec![],
			pdas: vec![],
		};

		let error = try_ir_to_root_node(&ir)
			.expect_err("reserved capacity marker namespace must reject source types");
		assert!(
			error
				.to_string()
				.contains("reserved compact-capacity namespace")
		);

		let struct_ir = ProgramIr {
			docs: Vec::new(),
			name: "reserved_struct_program".to_owned(),
			public_key: "11111111111111111111111111111111".to_owned(),
			pinapod_enums: vec![],
			pinapod_structs: vec![PinaPodStructIr {
				name: "PinaPodV1CompactCapacityStruct".to_owned(),
				fields: vec![FieldIr {
					name: "value".to_owned(),
					rust_type: "u8".to_owned(),
					docs: vec![],
				}],
				docs: vec![],
			}],
			accounts: vec![],
			events: Vec::new(),
			instructions: vec![],
			errors: vec![],
			pdas: vec![],
		};
		let struct_error = try_ir_to_root_node(&struct_ir)
			.expect_err("reserved capacity marker namespace must reject pod structs");
		assert!(
			struct_error
				.to_string()
				.contains("reserved compact-capacity namespace")
		);
	}

	#[test]
	fn compact_account_codegen_rejects_invalid_ir_shapes() {
		fn compact_account(fields: Vec<FieldIr>) -> AccountIr {
			AccountIr {
				name: "DynamicState".to_owned(),
				fields,
				discriminator: DiscriminatorIr {
					value: 1,
					repr_size: 1,
				},
				docs: vec![crate::ir::COMPACT_ACCOUNT_DOC_MARKER.to_owned()],
				pda_name: None,
			}
		}

		fn field(name: &str, rust_type: &str) -> FieldIr {
			FieldIr {
				name: name.to_owned(),
				rust_type: rust_type.to_owned(),
				docs: vec![],
			}
		}

		let empty_defined = BTreeMap::new();
		let missing_tail =
			build_account_node(&compact_account(vec![]), &[], &[], &empty_defined, None)
				.expect_err("compact IR without a tail must be rejected");
		assert!(missing_tail.to_string().contains("at least one dynamic"));

		let inline_after_tail = build_account_node(
			&compact_account(vec![field("values", "Vec<u64, 8>"), field("count", "u64")]),
			&[],
			&[],
			&empty_defined,
			None,
		)
		.expect_err("inline fields after a tail must be rejected");
		assert!(
			inline_after_tail
				.to_string()
				.contains("cannot follow a compact tail")
		);

		let enums = [PinaPodEnumIr {
			name: "Status".to_owned(),
			repr_size: 1,
			variants: vec![],
			docs: vec![],
		}];
		let unresolved_inline_size = build_account_node(
			&compact_account(vec![
				field("status", "Status"),
				field("values", "Vec<u64, 8>"),
			]),
			&enums,
			&[],
			&empty_defined,
			None,
		)
		.expect_err("compact inline fields need a known byte size");
		assert!(
			unresolved_inline_size
				.to_string()
				.contains("fixed byte size")
		);

		let invalid_tail = build_account_node(
			&compact_account(vec![
				field("values", "Vec<u64, 8>"),
				field("unknown", "Vec<Unknown, 8>"),
			]),
			&[],
			&[],
			&empty_defined,
			None,
		)
		.expect_err("every compact tail element needs a known size");
		assert!(invalid_tail.to_string().contains("element size"));
	}

	#[test]
	fn compact_instruction_codegen_lowers_tails_and_rejects_malformed_ir() {
		let source = r#"
			declare_id!("11111111111111111111111111111111");

			#[discriminator(crate = ::pina)]
			pub enum IxKind {
				PostMemo = 1,
				SubmitBundle = 2,
			}

			/// Post a compact memo.
			#[instruction(discriminator = IxKind::PostMemo, compact)]
			pub struct PostMemoIx {
				pub nonce: u64,
				pub memo: String<64>,
			}

			#[instruction(discriminator = IxKind::SubmitBundle, compact)]
			pub struct SubmitBundleIx {
				pub scheme: u8,
				pub title: String<32>,
				pub signature: Vec<u8, 1280>,
			}
		"#;
		let file = syn::parse_file(source).unwrap_or_else(|e| panic!("parse failed: {e}"));
		let ir = crate::parse::assemble_program_ir(&file, "compact_ix")
			.unwrap_or_else(|e| panic!("IR failed: {e}"));
		assert!(ir.instructions[0].is_compact());
		assert_eq!(
			ir.instructions[0].visible_docs(),
			vec!["Post a compact memo."]
		);
		assert!(ir.instructions[1].is_compact());

		let root = try_ir_to_root_node(&ir).unwrap_or_else(|e| panic!("codegen failed: {e}"));
		let capacities = crate::compact_capacity::CompactCapacityIndex::read(&root.program)
			.unwrap_or_else(|e| panic!("compact capacity read failed: {e}"));
		let ix_caps = capacities.instruction_capacities();
		assert_eq!(
			ix_caps
				.get(&("postMemo".to_owned(), "memo".to_owned()))
				.map(|c| c.capacity),
			Some(64)
		);
		assert_eq!(
			ix_caps
				.get(&("submitBundle".to_owned(), "title".to_owned()))
				.map(|c| c.capacity),
			Some(32)
		);
		assert_eq!(
			ix_caps
				.get(&("submitBundle".to_owned(), "signature".to_owned()))
				.map(|c| c.capacity),
			Some(1280)
		);
		// Multi-tail compact instructions lower through shared-header PreOffset/PostOffset wrappers
		// with exact header offsets (discriminator=1 + scheme=1 => offset 2, total prefix = 1 + 2 = 3).
		let title_json = serde_json::to_value(&root.program.instructions[1].arguments[2].r#type)
			.unwrap_or_else(|e| panic!("serialize title: {e}"));
		assert_eq!(title_json["kind"], "preOffsetTypeNode");
		assert_eq!(
			title_json["offset"], 3,
			"first tail skips total_prefix_size"
		);
		assert_eq!(title_json["type"]["prefix"]["type"]["offset"], 2);

		let sig_json = serde_json::to_value(&root.program.instructions[1].arguments[3].r#type)
			.unwrap_or_else(|e| panic!("serialize signature: {e}"));
		assert_eq!(sig_json["kind"], "sizePrefixTypeNode");
		assert_eq!(sig_json["type"]["kind"], "bytesTypeNode");
		assert_eq!(
			sig_json["prefix"]["type"]["offset"], 3,
			"second tail reads prefix at offset 2 + 1 = 3"
		);

		let compact_ix = |arguments: Vec<FieldIr>| {
			InstructionIr {
				name: "bad".to_owned(),
				rust_name: "BadIx".to_owned(),
				accounts: vec![],
				arguments,
				discriminator: DiscriminatorIr {
					value: 9,
					repr_size: 1,
				},
				docs: vec![crate::ir::COMPACT_ACCOUNT_DOC_MARKER.to_owned()],
			}
		};
		let field = |name: &str, rust_type: &str| {
			FieldIr {
				name: name.to_owned(),
				rust_type: rust_type.to_owned(),
				docs: vec![],
			}
		};

		let empty_defined = BTreeMap::new();
		let malformed_tail = build_instruction_node(
			&compact_ix(vec![field("memo", "String")]),
			&[],
			&[],
			&[],
			&empty_defined,
			None,
		)
		.expect_err("malformed compact tail must fail");
		assert!(malformed_tail.to_string().contains("String"));

		let missing_tail =
			build_instruction_node(&compact_ix(vec![]), &[], &[], &[], &empty_defined, None)
				.expect_err("compact instruction without a tail must fail");
		assert!(missing_tail.to_string().contains("at least one dynamic"));

		let inline_after_tail = build_instruction_node(
			&compact_ix(vec![field("memo", "String<16>"), field("nonce", "u64")]),
			&[],
			&[],
			&[],
			&empty_defined,
			None,
		)
		.expect_err("inline field after compact tail must fail");
		assert!(
			inline_after_tail
				.to_string()
				.contains("cannot follow a compact tail")
		);

		let enums = [PinaPodEnumIr {
			name: "Status".to_owned(),
			repr_size: 1,
			variants: vec![],
			docs: vec![],
		}];
		let unresolved_inline = build_instruction_node(
			&compact_ix(vec![field("status", "Status"), field("memo", "String<16>")]),
			&[],
			&enums,
			&[],
			&empty_defined,
			None,
		)
		.expect_err("unresolved compact inline size must fail");
		assert!(unresolved_inline.to_string().contains("fixed byte size"));

		let invalid_tail = build_instruction_node(
			&compact_ix(vec![
				field("memo", "String<16>"),
				field("unknown", "Vec<Unknown, 8>"),
			]),
			&[],
			&[],
			&[],
			&empty_defined,
			None,
		)
		.expect_err("unknown compact tail element must fail");
		assert!(invalid_tail.to_string().contains("element size"));
	}

	#[test]
	fn preserves_source_discriminator_widths_in_codegen() {
		for (primitive, repr_size, format) in [
			("u16", 2, NumberFormat::U16),
			("u32", 4, NumberFormat::U32),
			("u64", 8, NumberFormat::U64),
		] {
			let source = format!(
				r#"
					declare_id!("11111111111111111111111111111111");

					#[discriminator(crate = ::pina, primitive = {primitive}, final)]
					pub enum WideDiscriminator {{
						State = 1,
						Update = 2,
					}}

					#[account(discriminator = WideDiscriminator::State)]
					pub struct State {{}}

					#[instruction(discriminator = WideDiscriminator::Update)]
					pub struct Update {{}}
				"#
			);
			let file = syn::parse_file(&source).unwrap_or_else(|e| panic!("parse failed: {e}"));
			let ir = crate::parse::assemble_program_ir(&file, "wide_discriminator")
				.unwrap_or_else(|e| panic!("IDL extraction failed: {e}"));

			assert_eq!(
				ir.accounts[0].discriminator.repr_size, repr_size,
				"account primitive {primitive}"
			);
			assert_eq!(
				ir.instructions[0].discriminator.repr_size, repr_size,
				"instruction primitive {primitive}"
			);

			let root =
				try_ir_to_root_node(&ir).unwrap_or_else(|e| panic!("IDL codegen failed: {e}"));
			assert_eq!(
				discriminator_number_format(&root.program.accounts[0].discriminators),
				format,
				"account primitive {primitive}"
			);
			assert_eq!(
				discriminator_number_format(&root.program.instructions[0].discriminators),
				format,
				"instruction primitive {primitive}"
			);
		}
	}

	#[test]
	fn lowers_discriminators_into_encoded_data() {
		let discriminator = DiscriminatorIr {
			value: 7,
			repr_size: 1,
		};
		let ir = ProgramIr {
			docs: Vec::new(),
			events: Vec::new(),
			name: "discriminator_program".to_string(),
			public_key: "11111111111111111111111111111111".to_string(),
			pinapod_enums: vec![],
			pinapod_structs: vec![],
			accounts: vec![AccountIr {
				name: "State".to_string(),
				pda_name: None,
				fields: vec![],
				discriminator: discriminator.clone(),
				docs: vec![],
			}],
			instructions: vec![InstructionIr {
				name: "update".to_string(),
				rust_name: "UpdateInstruction".to_string(),
				accounts: vec![],
				arguments: vec![],
				discriminator,
				docs: vec![],
			}],
			errors: vec![],
			pdas: vec![],
		};

		let root = ir_to_root_node(&ir).unwrap_or_else(|error| panic!("{error}"));
		let account_data = root.program.accounts[0].data.get_nested_type_node();
		let field = &account_data.fields[0];
		assert_eq!(field.name.as_ref(), "discriminator");
		assert_eq!(
			field.default_value_strategy,
			Some(DefaultValueStrategy::Omitted)
		);
		assert!(matches!(
			field.default_value.as_ref(),
			Some(ValueNode::Number(_))
		));

		let argument = &root.program.instructions[0].arguments[0];
		assert_eq!(argument.name.as_ref(), "discriminator");
		assert_eq!(
			argument.default_value_strategy,
			Some(DefaultValueStrategy::Omitted)
		);
		assert!(matches!(
			argument.default_value.as_ref(),
			Some(InstructionInputValueNode::NumberValue(_))
		));
	}

	#[test]
	fn lowers_only_current_migration_constants_into_encoded_data() {
		let account_discriminator = DiscriminatorIr {
			value: 1,
			repr_size: 1,
		};
		let instruction_discriminator = DiscriminatorIr {
			value: 2,
			repr_size: 1,
		};
		let ir = ProgramIr {
			docs: Vec::new(),
			events: Vec::new(),
			name: "migration_program".to_owned(),
			public_key: "11111111111111111111111111111111".to_owned(),
			pinapod_enums: vec![],
			pinapod_structs: vec![],
			accounts: vec![AccountIr {
				name: "State".to_owned(),
				fields: vec![],
				discriminator: account_discriminator.clone(),
				docs: vec![crate::ir::MIGRATABLE_DOC_MARKER.to_owned()],
				pda_name: None,
			}],
			instructions: vec![InstructionIr {
				name: "update".to_owned(),
				rust_name: "update".to_owned(),
				accounts: vec![],
				arguments: vec![],
				discriminator: instruction_discriminator.clone(),
				docs: vec![crate::ir::MIGRATABLE_DOC_MARKER.to_owned()],
			}],
			errors: vec![],
			pdas: vec![],
		};
		let account_key = ContractIdentity::try_new(
			ContractKind::Account,
			account_discriminator.repr_size,
			account_discriminator.value,
		)
		.unwrap_or_else(|error| panic!("account identity: {error}"))
		.key();
		let instruction_key = ContractIdentity::try_new(
			ContractKind::Instruction,
			instruction_discriminator.repr_size,
			instruction_discriminator.value,
		)
		.unwrap_or_else(|error| panic!("instruction identity: {error}"))
		.key();
		let metadata = IdlMigrationMetadata {
			version_type: MigrationVersionType::U16,
			current_versions: BTreeMap::from([(account_key.clone(), 7), (instruction_key, 9)]),
			historical_events: BTreeMap::new(),
			defined_types: BTreeMap::new(),
		};

		let missing = try_ir_to_root_node(&ir)
			.expect_err("migration-aware lowering without checked history must fail");
		assert!(
			missing
				.to_string()
				.contains("checked-in migration metadata")
		);
		let account_only_metadata = IdlMigrationMetadata {
			version_type: MigrationVersionType::U16,
			current_versions: BTreeMap::from([(account_key.clone(), 7)]),
			historical_events: BTreeMap::new(),
			defined_types: BTreeMap::new(),
		};
		let missing_instruction =
			try_ir_to_root_node_with_migrations(&ir, Some(&account_only_metadata))
				.expect_err("every migratable instruction needs a current version");
		assert!(
			missing_instruction
				.to_string()
				.contains("missing current version metadata")
		);

		let root = try_ir_to_root_node_with_migrations(&ir, Some(&metadata))
			.unwrap_or_else(|error| panic!("migration-aware IDL codegen failed: {error}"));
		let json = serde_json::to_value(root)
			.unwrap_or_else(|error| panic!("serialize generated IDL: {error}"));
		assert_eq!(
			json.pointer("/program/accounts/0/data/fields/1/name"),
			Some(&serde_json::json!("migrationVersion")),
		);
		assert_eq!(
			json.pointer("/program/accounts/0/data/fields/1/type/format"),
			Some(&serde_json::json!("u16")),
		);
		assert_eq!(
			json.pointer("/program/accounts/0/data/fields/1/defaultValue/number"),
			Some(&serde_json::json!(7)),
		);
		assert_eq!(
			json.pointer("/program/accounts/0/discriminators/1/offset"),
			Some(&serde_json::json!(1)),
		);
		assert_eq!(
			json.pointer("/program/instructions/0/arguments/1/name"),
			Some(&serde_json::json!("migrationVersion")),
		);
		assert_eq!(
			json.pointer("/program/instructions/0/arguments/1/defaultValue/number"),
			Some(&serde_json::json!(9)),
		);
		assert!(json.get("versions").is_none());
		assert!(!json.to_string().contains("transition"));

		let (version_type, version) = migration_type_and_value(CurrentMigration {
			version_type: MigrationVersionType::U32,
			version: 11,
		});
		assert_eq!(version_type.format, NumberFormat::U32);
		assert_eq!(version.number, codama_nodes::Number::UnsignedInteger(11));
	}

	#[test]
	fn lowers_event_version_envelopes_into_encoded_data() {
		let discriminator = DiscriminatorIr {
			value: 4,
			repr_size: 1,
		};
		let event = |docs: Vec<String>| {
			crate::ir::EventIr {
				name: "ValueChangedEvent".to_owned(),
				discriminator: discriminator.clone(),
				fields: vec![
					FieldIr {
						name: "value".to_owned(),
						rust_type: "u64".to_owned(),
						docs: Vec::new(),
					},
					FieldIr {
						name: "memo".to_owned(),
						rust_type: "u16".to_owned(),
						docs: Vec::new(),
					},
				],
				docs,
			}
		};
		let ir = ProgramIr {
			docs: Vec::new(),
			name: "migration_program".to_owned(),
			public_key: "11111111111111111111111111111111".to_owned(),
			pinapod_enums: vec![],
			pinapod_structs: vec![],
			accounts: vec![],
			instructions: vec![],
			events: vec![
				event(vec!["Tracked value changes.".to_owned()]),
				event(vec![
					"Versioned value changes.".to_owned(),
					crate::ir::MIGRATABLE_DOC_MARKER.to_owned(),
				]),
			],
			errors: vec![],
			pdas: vec![],
		};
		let event_key = ContractIdentity::try_new(ContractKind::Event, 1, 4)
			.unwrap_or_else(|error| panic!("event identity: {error}"))
			.key();
		let metadata = IdlMigrationMetadata {
			version_type: MigrationVersionType::U8,
			current_versions: BTreeMap::from([(event_key.clone(), 1)]),
			historical_events: BTreeMap::new(),
			defined_types: BTreeMap::new(),
		};

		let root = try_ir_to_root_node_with_migrations(&ir, Some(&metadata))
			.unwrap_or_else(|error| panic!("event IDL codegen failed: {error}"));
		let json = serde_json::to_value(root)
			.unwrap_or_else(|error| panic!("serialize generated IDL: {error}"));

		// Every event decodes the discriminator first, so generated decoders
		// align with the `[discriminator][payload]` log record.
		assert_eq!(
			json.pointer("/program/events/0/data/fields/0/name"),
			Some(&serde_json::json!("discriminator")),
		);
		assert_eq!(
			json.pointer("/program/events/0/data/fields/0/defaultValue/number"),
			Some(&serde_json::json!(4)),
		);
		// Only the migration-aware event carries the version envelope.
		assert_eq!(
			json.pointer("/program/events/0/data/fields/1/name"),
			Some(&serde_json::json!("value")),
		);
		assert_eq!(
			json.pointer("/program/events/1/data/fields/1/name"),
			Some(&serde_json::json!("migrationVersion")),
		);
		assert_eq!(
			json.pointer("/program/events/1/data/fields/1/defaultValue/number"),
			Some(&serde_json::json!(1)),
		);
		assert_eq!(
			json.pointer("/program/events/1/data/fields/1/type/format"),
			Some(&serde_json::json!("u8")),
		);
		assert_eq!(
			json.pointer("/program/events/1/discriminators/1/offset"),
			Some(&serde_json::json!(1)),
		);
		assert_eq!(
			json.pointer("/program/events/1/discriminators/1/constant/value/number"),
			Some(&serde_json::json!(1)),
		);
		// Event docs survive while hidden migration markers never leak.
		assert_eq!(
			json.pointer("/program/events/0/docs/0"),
			Some(&serde_json::json!("Tracked value changes.")),
		);
		assert_eq!(
			json.pointer("/program/events/1/docs/0"),
			Some(&serde_json::json!("Versioned value changes.")),
		);
		assert!(!json.to_string().contains("pina:migratable"));
		assert!(json.get("versions").is_none());
		assert!(!json.to_string().contains("transition"));
	}

	/// Each earlier event version is its own IDL event, discriminated by the
	/// event's discriminator and that version, so clients decode old logs
	/// with the layout that wrote them.
	#[test]
	fn historical_event_versions_become_their_own_events() {
		let discriminator = DiscriminatorIr {
			value: 4,
			repr_size: 1,
		};
		let field = |name: &str, rust_type: &str| {
			FieldIr {
				name: name.to_owned(),
				rust_type: rust_type.to_owned(),
				docs: Vec::new(),
			}
		};
		let event = |name: &str, docs: Vec<String>| {
			crate::ir::EventIr {
				name: name.to_owned(),
				discriminator: discriminator.clone(),
				fields: vec![field("value", "u64"), field("memo", "u16")],
				docs,
			}
		};
		let mut ir = ProgramIr {
			docs: Vec::new(),
			name: "migration_program".to_owned(),
			public_key: "11111111111111111111111111111111".to_owned(),
			pinapod_enums: vec![],
			pinapod_structs: vec![],
			accounts: vec![],
			instructions: vec![],
			events: vec![event(
				"ValueChangedEvent",
				vec![crate::ir::MIGRATABLE_DOC_MARKER.to_owned()],
			)],
			errors: vec![],
			pdas: vec![],
		};
		let event_identity = ContractIdentity::try_new(ContractKind::Event, 1, 4);
		let event_identity = event_identity.unwrap_or_else(|error| panic!("identity: {error}"));
		let event_key = event_identity.key();
		let v0 = pina_abi::DataSchema::try_new(
			pina_abi::LayoutKind::Fixed,
			vec![pina_abi::FieldSchema {
				name: "value".to_owned(),
				rust_type: "u64".to_owned(),
			}],
		);
		let v0 = v0.unwrap_or_else(|error| panic!("v0 schema: {error}"));
		let metadata = IdlMigrationMetadata {
			version_type: MigrationVersionType::U8,
			current_versions: BTreeMap::from([(event_key.clone(), 1)]),
			historical_events: BTreeMap::from([(event_key, vec![v0])]),
			defined_types: BTreeMap::new(),
		};

		let root = try_ir_to_root_node_with_migrations(&ir, Some(&metadata));
		let root = root.unwrap_or_else(|error| panic!("event IDL codegen failed: {error}"));
		let json = serde_json::to_value(root);
		let json = json.unwrap_or_else(|error| panic!("serialize generated IDL: {error}"));
		assert_eq!(
			json.pointer("/program/events/1/name"),
			Some(&serde_json::json!("valueChangedEventV0")),
		);
		assert_eq!(
			json.pointer("/program/events/1/data/fields/1/defaultValue/number"),
			Some(&serde_json::json!(0)),
		);
		assert_eq!(
			json.pointer("/program/events/1/discriminators/1/constant/value/number"),
			Some(&serde_json::json!(0)),
		);
		assert_eq!(
			json.pointer("/program/events/1/data/fields/2/name"),
			Some(&serde_json::json!("value")),
		);
		assert!(json.pointer("/program/events/1/data/fields/3").is_none());
		assert!(
			json.pointer("/program/events/1/docs/0")
				.and_then(serde_json::Value::as_str)
				.is_some_and(|doc| doc.starts_with("Version 0 of `ValueChangedEvent`")),
		);

		// A user event may not take a name reserved for a historical version.
		ir.events.push(event("ValueChangedEventV0", Vec::new()));
		let error = try_ir_to_root_node_with_migrations(&ir, Some(&metadata))
			.expect_err("a colliding event name must fail");
		assert!(
			error
				.to_string()
				.contains("collides with the name reserved")
		);
	}

	#[test]
	fn historical_events_resolve_removed_pod_types_from_frozen_registry() {
		let discriminator = DiscriminatorIr {
			value: 4,
			repr_size: 1,
		};
		let event_key = ContractIdentity::try_new(ContractKind::Event, 1, 4)
			.expect("event identity")
			.key();
		let current_ir = ProgramIr {
			docs: Vec::new(),
			name: "fees_program".to_owned(),
			public_key: "11111111111111111111111111111111".to_owned(),
			pinapod_enums: vec![PinaPodEnumIr {
				name: "SharedTier".to_owned(),
				repr_size: 1,
				variants: vec![PinaPodEnumVariantIr {
					name: "Standard".to_owned(),
					value: 0,
				}],
				docs: Vec::new(),
			}],
			pinapod_structs: vec![PinaPodStructIr {
				name: "FeeConfigV2".to_owned(),
				fields: vec![
					FieldIr {
						name: "bps".to_owned(),
						rust_type: "u32".to_owned(),
						docs: Vec::new(),
					},
					FieldIr {
						name: "tier".to_owned(),
						rust_type: "SharedTier".to_owned(),
						docs: Vec::new(),
					},
				],
				docs: Vec::new(),
			}],
			accounts: vec![],
			instructions: vec![],
			events: vec![crate::ir::EventIr {
				name: "FeesUpdated".to_owned(),
				discriminator,
				fields: vec![FieldIr {
					name: "config".to_owned(),
					rust_type: "FeeConfigV2".to_owned(),
					docs: Vec::new(),
				}],
				docs: vec![crate::ir::MIGRATABLE_DOC_MARKER.to_owned()],
			}],
			errors: vec![],
			pdas: vec![],
		};

		let mut frozen_defined = BTreeMap::new();
		frozen_defined.insert(
			"LegacyTier".to_owned(),
			DefinedTypeSchema::Enum {
				repr: pina_abi::EnumRepr::U8,
				variants: vec![pina_abi::EnumVariantSchema {
					name: "Basic".to_owned(),
					value: 0,
				}],
			},
		);
		frozen_defined.insert(
			"SharedTier".to_owned(),
			DefinedTypeSchema::Enum {
				repr: pina_abi::EnumRepr::U8,
				variants: vec![pina_abi::EnumVariantSchema {
					name: "Standard".to_owned(),
					value: 0,
				}],
			},
		);
		frozen_defined.insert(
			"FeeConfig".to_owned(),
			DefinedTypeSchema::Struct {
				fields: vec![
					pina_abi::FieldSchema {
						name: "bps".to_owned(),
						rust_type: "u16".to_owned(),
					},
					pina_abi::FieldSchema {
						name: "legacy".to_owned(),
						rust_type: "LegacyTier".to_owned(),
					},
					pina_abi::FieldSchema {
						name: "shared".to_owned(),
						rust_type: "SharedTier".to_owned(),
					},
				],
			},
		);
		frozen_defined.insert(
			"UnreferencedFrozen".to_owned(),
			DefinedTypeSchema::Struct {
				fields: vec![pina_abi::FieldSchema {
					name: "flag".to_owned(),
					rust_type: "u8".to_owned(),
				}],
			},
		);
		let v0 = pina_abi::DataSchema::try_new_with_defined(
			pina_abi::LayoutKind::Fixed,
			vec![pina_abi::FieldSchema {
				name: "config".to_owned(),
				rust_type: "FeeConfig".to_owned(),
			}],
			&frozen_defined,
		)
		.expect("v0 schema");
		let metadata = IdlMigrationMetadata {
			version_type: MigrationVersionType::U8,
			current_versions: BTreeMap::from([(event_key.clone(), 1)]),
			historical_events: BTreeMap::from([(event_key.clone(), vec![v0])]),
			defined_types: frozen_defined.clone(),
		};

		let root = try_ir_to_root_node_with_migrations(&current_ir, Some(&metadata))
			.expect("removed historical pod types must lower from frozen registry");
		let defined_names: Vec<&str> = root
			.program
			.defined_types
			.iter()
			.map(|defined| defined.name.as_ref())
			.collect();
		assert_eq!(
			defined_names,
			vec!["sharedTier", "feeConfigV2", "legacyTier", "feeConfig"]
		);
		assert_eq!(root.program.events.len(), 2);
		assert_eq!(root.program.events[0].name.as_ref(), "feesUpdated");
		assert_eq!(root.program.events[1].name.as_ref(), "feesUpdatedV0");

		// Current event fields still resolve only against current definitions (not frozen-only types).
		let mut broken_current = current_ir.clone();
		broken_current.events[0].fields[0].rust_type = "FeeConfig".to_owned();
		assert!(
			try_ir_to_root_node_with_migrations(&broken_current, Some(&metadata)).is_err(),
			"current event referencing removed type must still fail"
		);

		// Missing historical definition in frozen registry fails cleanly when lowering event v0.
		let missing_metadata = IdlMigrationMetadata {
			version_type: MigrationVersionType::U8,
			current_versions: BTreeMap::from([(event_key.clone(), 1)]),
			historical_events: metadata.historical_events.clone(),
			defined_types: BTreeMap::new(),
		};
		assert!(try_ir_to_root_node_with_migrations(&current_ir, Some(&missing_metadata)).is_err());

		// Reserved namespace and out-of-range u64 discriminants fail closed.
		let mut reserved_defined = BTreeMap::new();
		reserved_defined.insert(
			"PinaPodV1CompactCapacityBad".to_owned(),
			DefinedTypeSchema::Struct {
				fields: vec![pina_abi::FieldSchema {
					name: "v".to_owned(),
					rust_type: "u8".to_owned(),
				}],
			},
		);
		let reserved_v0 = pina_abi::DataSchema::try_new_with_defined(
			pina_abi::LayoutKind::Fixed,
			vec![pina_abi::FieldSchema {
				name: "bad".to_owned(),
				rust_type: "PinaPodV1CompactCapacityBad".to_owned(),
			}],
			&reserved_defined,
		)
		.expect("reserved v0");
		let reserved_meta = IdlMigrationMetadata {
			version_type: MigrationVersionType::U8,
			current_versions: BTreeMap::from([(event_key.clone(), 1)]),
			historical_events: BTreeMap::from([(event_key.clone(), vec![reserved_v0])]),
			defined_types: reserved_defined,
		};
		assert!(
			try_ir_to_root_node_with_migrations(&current_ir, Some(&reserved_meta))
				.unwrap_err()
				.to_string()
				.contains("reserved compact-capacity namespace")
		);

		let mut wide_defined = BTreeMap::new();
		wide_defined.insert(
			"WideEnum".to_owned(),
			DefinedTypeSchema::Enum {
				repr: pina_abi::EnumRepr::U64,
				variants: vec![pina_abi::EnumVariantSchema {
					name: "Huge".to_owned(),
					value: u64::from(u32::MAX) + 1,
				}],
			},
		);
		let wide_v0 = pina_abi::DataSchema::try_new_with_defined(
			pina_abi::LayoutKind::Fixed,
			vec![pina_abi::FieldSchema {
				name: "wide".to_owned(),
				rust_type: "WideEnum".to_owned(),
			}],
			&wide_defined,
		)
		.expect("wide v0");
		let wide_meta = IdlMigrationMetadata {
			version_type: MigrationVersionType::U8,
			current_versions: BTreeMap::from([(event_key.clone(), 1)]),
			historical_events: BTreeMap::from([(event_key.clone(), vec![wide_v0])]),
			defined_types: wide_defined,
		};
		assert!(
			try_ir_to_root_node_with_migrations(&current_ir, Some(&wide_meta))
				.unwrap_err()
				.to_string()
				.contains("exceeds Codama's u32 range")
		);

		// Conflicting overlapping current vs frozen definition fails closed instead of
		// substituting the current layout into historical event v0.
		let mut conflicting_defined = frozen_defined.clone();
		conflicting_defined.insert(
			"SharedTier".to_owned(),
			DefinedTypeSchema::Enum {
				repr: pina_abi::EnumRepr::U16,
				variants: vec![pina_abi::EnumVariantSchema {
					name: "Standard".to_owned(),
					value: 0,
				}],
			},
		);
		let conflict_meta = IdlMigrationMetadata {
			version_type: MigrationVersionType::U8,
			current_versions: BTreeMap::from([(event_key.clone(), 1)]),
			historical_events: metadata.historical_events.clone(),
			defined_types: conflicting_defined,
		};
		assert!(
			try_ir_to_root_node_with_migrations(&current_ir, Some(&conflict_meta))
				.unwrap_err()
				.to_string()
				.contains("conflicts with current definition")
		);

		// Historical defined type colliding after CamelCase normalization fails closed.
		let mut norm_defined = BTreeMap::new();
		norm_defined.insert(
			"Shared_Tier".to_owned(),
			DefinedTypeSchema::Enum {
				repr: pina_abi::EnumRepr::U8,
				variants: vec![pina_abi::EnumVariantSchema {
					name: "Standard".to_owned(),
					value: 0,
				}],
			},
		);
		let norm_v0 = pina_abi::DataSchema::try_new_with_defined(
			pina_abi::LayoutKind::Fixed,
			vec![pina_abi::FieldSchema {
				name: "tier".to_owned(),
				rust_type: "Shared_Tier".to_owned(),
			}],
			&norm_defined,
		)
		.expect("norm v0");
		let norm_meta = IdlMigrationMetadata {
			version_type: MigrationVersionType::U8,
			current_versions: BTreeMap::from([(event_key.clone(), 1)]),
			historical_events: BTreeMap::from([(event_key, vec![norm_v0])]),
			defined_types: norm_defined,
		};
		assert!(
			try_ir_to_root_node_with_migrations(&current_ir, Some(&norm_meta))
				.unwrap_err()
				.to_string()
				.contains("collides with another defined type after normalization")
		);
	}

	#[test]
	fn migratable_events_require_checked_in_metadata() {
		let ir = ProgramIr {
			docs: Vec::new(),
			name: "migration_program".to_owned(),
			public_key: "11111111111111111111111111111111".to_owned(),
			pinapod_enums: vec![],
			pinapod_structs: vec![],
			accounts: vec![],
			instructions: vec![],
			events: vec![crate::ir::EventIr {
				name: "ValueChangedEvent".to_owned(),
				discriminator: DiscriminatorIr {
					value: 4,
					repr_size: 1,
				},
				fields: vec![FieldIr {
					name: "value".to_owned(),
					rust_type: "u64".to_owned(),
					docs: Vec::new(),
				}],
				docs: vec![crate::ir::MIGRATABLE_DOC_MARKER.to_owned()],
			}],
			errors: vec![],
			pdas: vec![],
		};

		let missing = try_ir_to_root_node_with_migrations(&ir, None)
			.expect_err("migration-aware events need checked history");
		assert!(
			missing
				.to_string()
				.contains("checked-in migration metadata")
		);
	}

	#[test]
	fn optional_accounts_never_carry_default_values() {
		let ir = ProgramIr {
			docs: Vec::new(),
			name: "optional_pda_program".to_string(),
			public_key: "11111111111111111111111111111111".to_string(),
			pinapod_enums: vec![],
			pinapod_structs: vec![],
			accounts: vec![],
			events: Vec::new(),
			instructions: vec![InstructionIr {
				name: "touch".to_string(),
				rust_name: "touch".to_string(),
				accounts: vec![
					InstructionAccountIr {
						name: "authority".to_string(),
						is_writable: false,
						is_signer: true,
						is_optional: false,
						default_value: None,
						is_pda: false,
						pda_name: None,
						constraints: vec![],
						docs: vec![],
					},
					// An optional PDA must stay a plain optional slot.
					InstructionAccountIr {
						name: "store".to_string(),
						is_writable: true,
						is_signer: false,
						is_optional: true,
						default_value: None,
						is_pda: true,
						pda_name: Some("store".to_string()),
						constraints: vec![],
						docs: vec![],
					},
					InstructionAccountIr {
						name: "system_program".to_string(),
						is_writable: false,
						is_signer: false,
						is_optional: true,
						default_value: Some(DefaultValueIr::PublicKey(
							"11111111111111111111111111111111".to_owned(),
						)),
						is_pda: false,
						pda_name: None,
						constraints: vec![],
						docs: vec![],
					},
				],
				arguments: vec![],
				discriminator: DiscriminatorIr {
					value: 1,
					repr_size: 1,
				},
				docs: vec![],
			}],
			errors: vec![],
			pdas: vec![PdaIr {
				name: "store".to_string(),
				seeds: vec![crate::ir::PdaSeedIr::Constant {
					value: b"store".to_vec(),
				}],
			}],
		};

		let root = ir_to_root_node(&ir).unwrap_or_else(|error| panic!("{error}"));
		assert!(
			root.program.instructions[0].accounts[1]
				.default_value
				.is_none(),
			"optional accounts must not gain derived defaults"
		);
		assert!(
			root.program.instructions[0].accounts[2]
				.default_value
				.is_none(),
			"optional accounts must not retain explicit defaults"
		);
	}

	#[test]
	fn only_pinned_pda_slots_derive_default_addresses() {
		let account = |name: &str, is_pda: bool, pda_name: Option<&str>| {
			InstructionAccountIr {
				name: name.to_owned(),
				is_writable: false,
				is_signer: false,
				is_optional: false,
				default_value: None,
				is_pda,
				pda_name: pda_name.map(str::to_owned),
				constraints: vec![],
				docs: vec![],
			}
		};
		let ir = ProgramIr {
			docs: Vec::new(),
			name: "positions".to_owned(),
			public_key: "11111111111111111111111111111111".to_owned(),
			pinapod_enums: vec![],
			pinapod_structs: vec![],
			accounts: vec![],
			events: Vec::new(),
			instructions: vec![InstructionIr {
				name: "touch".to_owned(),
				rust_name: "TouchInstruction".to_owned(),
				accounts: vec![
					account("owner", false, None),
					// Loaded by type: the PDA is known, its seeds are not.
					account("loaded", false, Some("position")),
					// Validated against seeds: `owner` supplies the seed.
					account("validated", true, Some("position")),
				],
				arguments: vec![],
				discriminator: DiscriminatorIr {
					value: 1,
					repr_size: 1,
				},
				docs: vec![],
			}],
			errors: vec![],
			pdas: vec![PdaIr {
				name: "position".to_owned(),
				seeds: vec![
					crate::ir::PdaSeedIr::Constant {
						value: b"position".to_vec(),
					},
					crate::ir::PdaSeedIr::Variable {
						name: "owner".to_owned(),
						rust_type: "Address".to_owned(),
					},
				],
			}],
		};

		let root = ir_to_root_node(&ir).unwrap_or_else(|error| panic!("{error}"));
		let accounts = &root.program.instructions[0].accounts;

		assert!(accounts[1].default_value.is_none());
		assert!(matches!(
			accounts[2].default_value.as_ref(),
			Some(InstructionInputValueNode::PdaValue(_))
		));
	}

	#[test]
	fn sets_program_id_strategy_only_when_accounts_are_optional() {
		let discriminator = DiscriminatorIr {
			value: 1,
			repr_size: 1,
		};
		let account = |name: &str, is_optional: bool| {
			InstructionAccountIr {
				name: name.to_string(),
				is_writable: false,
				is_signer: false,
				is_optional,
				default_value: None,
				is_pda: false,
				pda_name: None,
				constraints: vec![],
				docs: vec![],
			}
		};

		let build_ir = |accounts: Vec<InstructionAccountIr>| {
			ProgramIr {
				docs: Vec::new(),
				name: "strategy_program".to_string(),
				public_key: "11111111111111111111111111111111".to_string(),
				pinapod_enums: vec![],
				pinapod_structs: vec![],
				accounts: vec![],
				events: Vec::new(),
				instructions: vec![InstructionIr {
					name: "do_it".to_string(),
					rust_name: "do_it".to_string(),
					accounts,
					arguments: vec![],
					discriminator: discriminator.clone(),
					docs: vec![],
				}],
				errors: vec![],
				pdas: vec![],
			}
		};

		let required = ir_to_root_node(&build_ir(vec![
			account("authority", false),
			account("state", false),
		]))
		.unwrap_or_else(|error| panic!("{error}"));
		assert_eq!(
			required.program.instructions[0].optional_account_strategy, None,
			"required-only instructions keep the default strategy"
		);

		let optional = ir_to_root_node(&build_ir(vec![
			account("authority", false),
			account("witness", true),
		]))
		.unwrap_or_else(|error| panic!("{error}"));
		assert_eq!(
			optional.program.instructions[0].optional_account_strategy,
			Some(OptionalAccountStrategy::ProgramId)
		);
		assert_eq!(
			optional.program.instructions[0].accounts[1].is_optional,
			Some(true),
			"optional accounts are preserved on the node"
		);
	}

	#[test]
	fn rejects_unresolved_pod_collection_layouts() {
		let ir = ProgramIr {
			docs: Vec::new(),
			events: Vec::new(),
			name: "unsupported_collection_program".to_string(),
			public_key: "11111111111111111111111111111111".to_string(),
			pinapod_enums: vec![],
			pinapod_structs: vec![],
			accounts: vec![AccountIr {
				name: "State".to_string(),
				pda_name: None,
				fields: vec![FieldIr {
					name: "values".to_string(),
					rust_type: "PodVec<MyPod, 8>".to_string(),
					docs: vec![],
				}],
				discriminator: DiscriminatorIr {
					value: 1,
					repr_size: 1,
				},
				docs: vec![],
			}],
			instructions: vec![],
			errors: vec![],
			pdas: vec![],
		};

		let error = try_ir_to_root_node(&ir)
			.expect_err("unresolved Pod collection layouts must fail generation");
		let message = error.to_string();
		assert!(message.contains("PodVec<MyPod, 8>"));
		assert!(message.contains("State.values"));
	}

	#[test]
	fn lowers_local_pinapod_enums() {
		let ir = ProgramIr {
			docs: Vec::new(),
			events: Vec::new(),
			name: "pinapod_enum_program".to_string(),
			public_key: "11111111111111111111111111111111".to_string(),
			pinapod_enums: vec![PinaPodEnumIr {
				name: "Color".to_string(),
				repr_size: 1,
				variants: vec![
					crate::ir::PinaPodEnumVariantIr {
						name: "Red".to_string(),
						value: 0,
					},
					crate::ir::PinaPodEnumVariantIr {
						name: "Blue".to_string(),
						value: 1,
					},
				],
				docs: vec![],
			}],
			pinapod_structs: vec![],
			accounts: vec![AccountIr {
				name: "Palette".to_string(),
				pda_name: None,
				fields: vec![
					FieldIr {
						name: "color".to_string(),
						rust_type: "Color".to_string(),
						docs: vec![],
					},
					FieldIr {
						name: "colors".to_string(),
						rust_type: "Vec<Color, 8>".to_string(),
						docs: vec![],
					},
				],
				discriminator: DiscriminatorIr {
					value: 1,
					repr_size: 1,
				},
				docs: vec![],
			}],
			instructions: vec![],
			errors: vec![],
			pdas: vec![],
		};

		let root = try_ir_to_root_node(&ir).unwrap_or_else(|error| panic!("{error}"));
		assert_eq!(root.program.defined_types[0].name.as_ref(), "color");
		let account = root.program.accounts[0].data.get_nested_type_node();
		assert!(matches!(
			account.fields[1].r#type.as_ref(),
			TypeNode::Link(_)
		));
		assert!(matches!(
			account.fields[2].r#type.as_ref(),
			TypeNode::FixedSize(_)
		));
	}

	#[test]
	fn lowers_local_pinapod_structs_and_compact_inline_headers() {
		let source = r#"
			declare_id!("11111111111111111111111111111111");

			#[discriminator]
			pub enum AccountKind {
				Vault = 1,
				CompactVault = 2,
			}

			#[discriminator]
			pub enum IxKind {
				UpdateFees = 1,
			}

			#[discriminator]
			pub enum EventKind {
				FeesUpdated = 1,
			}

			#[pod]
			pub enum FeeTier {
				Standard = 0,
				Discount = 1,
			}

			/// Fee parameters shared across accounts and instructions.
			#[pod]
			pub struct FeeConfig {
				pub bps: u16,
				pub tier: FeeTier,
			}

			#[pod]
			pub struct VaultLimits {
				pub fee: FeeConfig,
				pub max_amount: u64,
			}

			#[account(discriminator = AccountKind::Vault)]
			pub struct VaultState {
				pub limits: VaultLimits,
				pub schedules: [FeeConfig; 2],
				pub override_fee: Option<FeeConfig>,
			}

			#[account(discriminator = AccountKind::CompactVault, compact)]
			pub struct CompactVaultState {
				pub fee: FeeConfig,
				pub tier: FeeTier,
				pub label: String<32>,
				pub history: Vec<FeeConfig, 4>,
			}

			#[instruction(discriminator = IxKind::UpdateFees, compact)]
			pub struct UpdateFeesIx {
				pub fee: FeeConfig,
				pub reason: String<32>,
				pub overrides: Vec<FeeConfig, 4>,
			}

			#[event(discriminator = EventKind::FeesUpdated)]
			pub struct FeesUpdatedEvent {
				pub fee: FeeConfig,
			}
		"#;
		let file = syn::parse_file(source).expect("parse failed");
		let ir = crate::parse::assemble_program_ir(&file, "vault").expect("IR failed");
		let root = try_ir_to_root_node(&ir).expect("codegen failed");

		let fee_config_node = root
			.program
			.defined_types
			.iter()
			.find(|dt| dt.name.as_ref() == "feeConfig")
			.expect("feeConfig defined type missing");
		assert_eq!(
			fee_config_node
				.docs
				.iter()
				.map(String::as_str)
				.collect::<Vec<_>>(),
			vec!["Fee parameters shared across accounts and instructions."]
		);
		let vault_limits_node = root
			.program
			.defined_types
			.iter()
			.find(|dt| dt.name.as_ref() == "vaultLimits")
			.expect("vaultLimits defined type missing");
		assert_eq!(
			vault_limits_node
				.docs
				.iter()
				.map(String::as_str)
				.collect::<Vec<_>>(),
			vec!["PinaPod schema struct `VaultLimits`."]
		);

		// Compact account header: disc (1) + FeeConfig (3) + FeeTier (1) = offset 5.
		// Shared tail prefixes: label (u8=1) + history (u16=2) = total_prefix_size 3.
		let compact_account = root.program.accounts[1].data.get_nested_type_node();
		let label_json = serde_json::to_value(&compact_account.fields[3].r#type).expect("label");
		assert_eq!(label_json["kind"], "preOffsetTypeNode");
		assert_eq!(label_json["offset"], 3);
		assert_eq!(label_json["type"]["prefix"]["type"]["offset"], 5);
		let history_json =
			serde_json::to_value(&compact_account.fields[4].r#type).expect("history");
		assert_eq!(history_json["kind"], "arrayTypeNode");
		assert_eq!(history_json["count"]["prefix"]["type"]["offset"], 6);
		assert_eq!(history_json["item"]["kind"], "definedTypeLinkNode");
		assert_eq!(history_json["item"]["name"], "feeConfig");

		// Compact instruction header: disc (1) + FeeConfig (3) = offset 4.
		let reason_json = serde_json::to_value(&root.program.instructions[0].arguments[2].r#type)
			.expect("reason");
		assert_eq!(reason_json["kind"], "preOffsetTypeNode");
		assert_eq!(reason_json["offset"], 3);
		assert_eq!(reason_json["type"]["prefix"]["type"]["offset"], 4);

		// Event lowers FeeConfig as a definedTypeLinkNode.
		assert!(matches!(
			root.program.events[0].data.as_ref(),
			TypeNode::Struct(event_struct)
				if matches!(event_struct.fields[1].r#type.as_ref(), TypeNode::Link(_))
		));

		// Invalid field inside a #[pod] struct fails closed during lowering.
		let invalid_struct = PinaPodStructIr {
			name: "BrokenPod".to_owned(),
			fields: vec![FieldIr {
				name: "bad".to_owned(),
				rust_type: "UnknownType".to_owned(),
				docs: vec![],
			}],
			docs: vec![],
		};
		assert!(build_pinapod_struct_node(&invalid_struct, &[], &[], &BTreeMap::new()).is_err());

		// End-to-end render into both Rust Codama client and Rust CPI client crates.
		let temp = tempfile::tempdir().expect("tempdir");
		let rust_dir = temp.path().join("rust_client");
		pina_codama_renderer::render_root_node(
			&root,
			&rust_dir,
			&pina_codama_renderer::RenderConfig::default(),
		)
		.expect("Rust Codama client must render nested #[pod] structs");
		let rendered_fee =
			std::fs::read_to_string(rust_dir.join("src/generated/types/fee_config.rs"))
				.expect("fee_config.rs");
		assert!(rendered_fee.contains("pub struct FeeConfig"));
		assert!(rendered_fee.contains("pub tier: crate::generated::types::FeeTier"));
		let rendered_account =
			std::fs::read_to_string(rust_dir.join("src/generated/accounts/vault_state.rs"))
				.expect("vault_state.rs");
		assert!(rendered_account.contains("pub limits: crate::generated::types::VaultLimits"));
		assert!(
			rendered_account.contains("pub schedules: [crate::generated::types::FeeConfig; 2]")
		);
		assert!(
			rendered_account
				.contains("pub override_fee: Option<crate::generated::types::FeeConfig>")
		);

		let mut cpi_root = root.clone();
		cpi_root.program.instructions = vec![InstructionNode {
			name: "setFee".into(),
			arguments: vec![
				build_instruction_discriminator_argument(&DiscriminatorIr {
					value: 2,
					repr_size: 1,
				}),
				InstructionArgumentNode::new(
					"fee",
					codama_nodes::DefinedTypeLinkNode::new("feeConfig"),
				),
			],
			discriminators: vec![build_discriminator_node(&DiscriminatorIr {
				value: 2,
				repr_size: 1,
			})],
			..Default::default()
		}];
		cpi_root.program.accounts.truncate(1);
		let cpi_dir = temp.path().join("cpi_client");
		pina_cpi_renderer::render_root_node(
			&cpi_root,
			&cpi_dir,
			&pina_cpi_renderer::RenderConfig::default(),
		)
		.expect("Rust CPI client must render nested #[pod] structs");
		let rendered_cpi_fee =
			std::fs::read_to_string(cpi_dir.join("src/generated/types/fee_config.rs"))
				.expect("cpi fee");
		assert!(rendered_cpi_fee.contains("pub struct FeeConfig"));
		let rendered_cpi_account =
			std::fs::read_to_string(cpi_dir.join("src/generated/accounts/vault_state.rs"))
				.expect("cpi vault_state");
		assert!(rendered_cpi_account.contains("pub schedules: [FeeConfig; 2],"));
		assert!(rendered_cpi_account.contains("pub override_fee: Option<FeeConfig>,"));
	}

	#[test]
	fn lowers_pda_instruction_account_default_from_account_seed() {
		let ir = ProgramIr {
			docs: Vec::new(),
			name: "default_program".to_string(),
			public_key: "11111111111111111111111111111111".to_string(),
			pinapod_enums: vec![],
			pinapod_structs: vec![],
			accounts: vec![],
			events: Vec::new(),
			instructions: vec![InstructionIr {
				name: "initialize".to_string(),
				rust_name: "initialize".to_string(),
				accounts: vec![
					InstructionAccountIr {
						name: "authority".to_string(),
						is_writable: false,
						is_signer: true,
						is_optional: false,
						default_value: None,
						is_pda: false,
						pda_name: None,
						constraints: vec![],
						docs: vec![],
					},
					InstructionAccountIr {
						name: "state".to_string(),
						is_writable: true,
						is_signer: false,
						is_optional: false,
						default_value: None,
						is_pda: true,
						pda_name: Some("state".to_string()),
						constraints: vec![],
						docs: vec![],
					},
				],
				arguments: vec![],
				discriminator: DiscriminatorIr {
					value: 1,
					repr_size: 1,
				},
				docs: vec![],
			}],
			errors: vec![],
			pdas: vec![PdaIr {
				name: "state".to_string(),
				seeds: vec![
					PdaSeedIr::Constant {
						value: b"state".to_vec(),
					},
					PdaSeedIr::Variable {
						name: "authority".to_string(),
						rust_type: "Pubkey".to_string(),
					},
				],
			}],
		};

		let root = ir_to_root_node(&ir).unwrap_or_else(|error| panic!("{error}"));
		let account = &root.program.instructions[0].accounts[1];
		let Some(InstructionInputValueNode::PdaValue(default_value)) =
			account.default_value.as_ref()
		else {
			panic!("expected PDA account default");
		};

		assert!(
			matches!(default_value.pda.as_ref(), PdaValuePda::PdaLink(link) if link.name.as_ref() == "state")
		);
		assert_eq!(default_value.seeds.len(), 1);
		assert!(matches!(
			default_value.seeds[0].value.as_ref(),
			PdaSeedValueValue::Account(account) if account.name.as_ref() == "authority"
		));
	}
}

struct HistoricalDefinedTypes {
	enums: Vec<PinaPodEnumIr>,
	structs: Vec<PinaPodStructIr>,
	defined_map: BTreeMap<String, DefinedTypeSchema>,
	extra_enums: Vec<PinaPodEnumIr>,
	extra_structs: Vec<PinaPodStructIr>,
}

fn collect_historical_defined_types(
	ir: &ProgramIr,
	metadata: Option<&IdlMigrationMetadata>,
	current_defined: &BTreeMap<String, DefinedTypeSchema>,
) -> Result<HistoricalDefinedTypes, IdlError> {
	let mut enums = ir.pinapod_enums.clone();
	let mut structs = ir.pinapod_structs.clone();
	let mut defined_map = current_defined.clone();
	let mut extra_enums = Vec::new();
	let mut extra_structs = Vec::new();

	let Some(metadata) = metadata else {
		return Ok(HistoricalDefinedTypes {
			enums,
			structs,
			defined_map,
			extra_enums,
			extra_structs,
		});
	};

	let mut referenced = BTreeSet::new();
	for wire in metadata
		.historical_events
		.values()
		.flatten()
		.flat_map(|schema| &schema.fields)
		.filter_map(|field| pina_abi::WireType::parse(&field.rust_type).ok())
	{
		wire.collect_defined_type_refs_transitive(&metadata.defined_types, &mut referenced);
	}

	for (name, schema) in &metadata.defined_types {
		if !referenced.contains(name.as_str()) {
			continue;
		}
		if let Some(current_schema) = defined_map.get(name.as_str()) {
			if !crate::migrations::defined_type_same_wire(schema, current_schema) {
				return Err(IdlError::Other(format!(
					"historical defined type `{name}` conflicts with current definition `{name}`; \
					 keep `{name}` unchanged or remove it from current source"
				)));
			}
			continue;
		}
		let normalized_name = CamelCaseString::new(name);
		if normalized_name
			.as_ref()
			.starts_with(COMPACT_CAPACITY_MARKER_PREFIX)
		{
			return Err(IdlError::Other(format!(
				"defined type `{name}` uses Pina's reserved compact-capacity namespace \
				 `{COMPACT_CAPACITY_MARKER_PREFIX}`"
			)));
		}
		if defined_map
			.keys()
			.any(|existing| CamelCaseString::new(existing) == normalized_name)
		{
			return Err(IdlError::Other(format!(
				"historical defined type `{name}` collides with another defined type after \
				 normalization; rename or remove one of them"
			)));
		}
		defined_map.insert(name.clone(), schema.clone());
		match schema {
			DefinedTypeSchema::Enum { repr, variants } => {
				let ir_variants = variants
					.iter()
					.map(|variant| {
						let value = u32::try_from(variant.value).map_err(|_| {
							IdlError::Other(format!(
								"historical defined enum `{name}` variant `{}` discriminant {} \
								 exceeds Codama's u32 range",
								variant.name, variant.value
							))
						})?;
						Ok(PinaPodEnumVariantIr {
							name: variant.name.clone(),
							value,
						})
					})
					.collect::<Result<Vec<_>, IdlError>>()?;
				let enum_ir = PinaPodEnumIr {
					name: name.clone(),
					repr_size: repr.bytes(),
					variants: ir_variants,
					docs: Vec::new(),
				};
				enums.push(enum_ir.clone());
				extra_enums.push(enum_ir);
			}
			DefinedTypeSchema::Struct { fields } => {
				let struct_ir = PinaPodStructIr {
					name: name.clone(),
					fields: fields
						.iter()
						.map(|field| {
							FieldIr {
								name: field.name.clone(),
								rust_type: field.rust_type.clone(),
								docs: Vec::new(),
							}
						})
						.collect(),
					docs: Vec::new(),
				};
				structs.push(struct_ir.clone());
				extra_structs.push(struct_ir);
			}
		}
	}

	Ok(HistoricalDefinedTypes {
		enums,
		structs,
		defined_map,
		extra_enums,
		extra_structs,
	})
}

/// Build one event node per earlier version of a migration-aware event.
///
/// Events are versioned, not migrated: a log record keeps the layout of the
/// version that emitted it, so an older record is decoded with that version's
/// own schema instead of being converted. Each historical version is listed as
/// its own event, `<Event>V<n>`, whose discriminators are the event's
/// discriminator and its version, so every generated client decodes the full
/// history with the codecs it already renders.
#[allow(clippy::too_many_arguments)]
fn historical_event_nodes(
	ir: &ProgramIr,
	event: &crate::ir::EventIr,
	migration: Option<CurrentMigration>,
	metadata: Option<&IdlMigrationMetadata>,
	pinapod_enums: &[PinaPodEnumIr],
	pinapod_structs: &[PinaPodStructIr],
	defined_map: &BTreeMap<String, DefinedTypeSchema>,
) -> Result<Vec<EventNode>, IdlError> {
	let (Some(migration), Some(metadata)) = (migration, metadata) else {
		return Ok(Vec::new());
	};
	let identity = ContractIdentity::try_new(
		ContractKind::Event,
		event.discriminator.repr_size,
		event.discriminator.value,
	)
	.map_err(IdlError::Other)?;
	let Some(schemas) = metadata.historical_events.get(&identity.key()) else {
		return Ok(Vec::new());
	};

	schemas
		.iter()
		.enumerate()
		.map(|(version, schema)| {
			let name = format!("{}V{version}", event.name);
			if ir
				.events
				.iter()
				.any(|other| CamelCaseString::new(&other.name) == CamelCaseString::new(&name))
			{
				return Err(IdlError::Other(format!(
					"event `{name}` collides with the name reserved for version {version} of \
					 migration-aware event `{}`; rename it",
					event.name
				)));
			}
			let historical = crate::ir::EventIr {
				name,
				discriminator: event.discriminator.clone(),
				fields: schema
					.fields
					.iter()
					.map(|field| {
						FieldIr {
							name: field.name.clone(),
							rust_type: field.rust_type.clone(),
							docs: Vec::new(),
						}
					})
					.collect(),
				docs: vec![format!(
					"Version {version} of `{}`, as emitted before its current layout. Log records \
					 carrying this version decode with this event.",
					event.name
				)],
			};
			build_event_node(
				&historical,
				pinapod_enums,
				pinapod_structs,
				defined_map,
				Some(CurrentMigration {
					version_type: migration.version_type,
					version: version as u32,
				}),
			)
		})
		.collect()
}

/// Build a Codama event node: camel-cased name, constant discriminator at
/// offset 0, and the event's field schema as its data struct.
fn build_event_node(
	event: &crate::ir::EventIr,
	pinapod_enums: &[PinaPodEnumIr],
	pinapod_structs: &[PinaPodStructIr],
	defined_map: &BTreeMap<String, DefinedTypeSchema>,
	migration: Option<CurrentMigration>,
) -> Result<EventNode, IdlError> {
	// Events are emitted as `[discriminator][migrationVersion?][payload]`
	// records, so the IDL mirrors the account envelope: the discriminator and
	// version are decoded fields rather than hidden offsets. Generated
	// decoders can then align with the log bytes and enforce the version.
	let mut fields = vec![build_account_discriminator_field(&event.discriminator)];
	if let Some(migration) = migration {
		fields.push(build_account_migration_field(migration));
	}
	for field in &event.fields {
		let context = format!("event `{}.{}`", event.name, field.name);
		fields.push(build_struct_field(
			field,
			context,
			pinapod_enums,
			pinapod_structs,
			defined_map,
		)?);
	}

	let mut node = EventNode::new(event.name.as_str(), StructTypeNode::new(fields));
	node.discriminators = vec![build_discriminator_node(&event.discriminator)];
	if let Some(migration) = migration {
		node.discriminators.push(build_migration_discriminator_node(
			migration,
			event.discriminator.repr_size,
		));
	}
	let docs = event.visible_docs();
	if !docs.is_empty() {
		node.docs = docs.into();
	}

	Ok(node)
}
