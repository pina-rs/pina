//! Discovery of the migratable contracts declared by a project.

use std::collections::BTreeMap;

use pina_abi::ContractIdentity;
use pina_abi::ContractKind;
use pina_abi::DataSchema;
use pina_abi::FieldSchema;
use pina_abi::LayoutKind;
use pina_abi::MigrationAuto;
use pina_abi::MigrationManifest;
use pina_abi::MigrationVersionType;
use pina_abi::ProcessAccount;
use pina_abi::ProcessContract;
use pina_abi::SchemaVersion;

use super::MigrationError;
use crate::ir::DefaultValueIr;
use crate::ir::DiscriminatorIr;
use crate::ir::InstructionIr;
use crate::parse;
use crate::project::Project;

/// One source contract discovered during migration inspection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CurrentContract {
	pub(super) identity: ContractIdentity,
	pub(super) rust_name: String,
	/// Whether the source puts the version envelope after the discriminator.
	/// Only an instruction recorded by an auto policy without the
	/// `migrations` token omits it.
	pub(super) envelope: bool,
	pub(super) schema: DataSchema,
	pub(super) process: Option<ProcessContract>,
}

impl CurrentContract {
	/// Whether `version` already records this contract's wire format: the same
	/// payload layout and, for an instruction, the same account slots.
	///
	/// Process client hints (`defaultValue`, `pda`) are not compared, so a
	/// hint-only change neither drifts nor rewrites the recorded snapshot; the
	/// hints a snapshot recorded are carried forward until a wire change
	/// replaces it.
	pub(super) fn matches_wire(&self, version: &SchemaVersion) -> bool {
		let recorded = version.process.as_ref();
		let current = self.process.as_ref();

		version.schema.same_wire(&self.schema)
			&& recorded.zip(current).map_or(
				recorded.is_none() && current.is_none(),
				|(recorded, current)| recorded.same_wire(current),
			)
	}

	/// Like [`Self::matches_wire`], also verifying that any referenced
	/// `definedTypes` entries have identical wire definitions.
	pub(super) fn matches_wire_with_defined(
		&self,
		version: &SchemaVersion,
		current_defined: &BTreeMap<String, pina_abi::DefinedTypeSchema>,
		recorded_defined: &BTreeMap<String, pina_abi::DefinedTypeSchema>,
	) -> bool {
		self.matches_wire(version)
			&& version.schema.sha256_with_defined(recorded_defined)
				== self.schema.sha256_with_defined(current_defined)
	}
}

/// One source declaration that explicitly disabled migrations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CurrentOptOut {
	pub(super) kind: ContractKind,
	pub(super) rust_name: String,
}

pub(super) fn next_migration_version(
	identity: &str,
	current: u32,
	version_type: MigrationVersionType,
) -> Result<u32, MigrationError> {
	if current == version_type.max_version() {
		return Err(MigrationError::VersionExhausted {
			version_type: version_type.to_string(),
			identity: identity.to_owned(),
		});
	}

	// The configured maximum is at most `u32::MAX`, and equality returned above.
	Ok(current + 1)
}

pub(super) struct CurrentProgram {
	pub(super) program_id: String,
	pub(super) defined_types: BTreeMap<String, pina_abi::DefinedTypeSchema>,
	pub(super) all_defined_types: BTreeMap<String, pina_abi::DefinedTypeSchema>,
	pub(super) contracts: Vec<CurrentContract>,
	/// Declarations that set `migrations = false` explicitly.
	pub(super) opt_outs: Vec<CurrentOptOut>,
}

fn collect_defined_types(
	pinapod_enums: &[crate::ir::PinaPodEnumIr],
	pinapod_structs: &[crate::ir::PinaPodStructIr],
) -> Result<BTreeMap<String, pina_abi::DefinedTypeSchema>, MigrationError> {
	crate::ir::defined_types_map(pinapod_enums, pinapod_structs)
		.map_err(MigrationError::InvalidHistory)
}

pub(super) fn scan_current_contracts(
	project: &Project,
	auto: &MigrationAuto,
) -> Result<CurrentProgram, MigrationError> {
	let (ir, files) =
		parse::parse_program_with_sources(&project.program_dir, Some(&project.library_name), auto)?;
	scan_current_contracts_from_parsed(&ir, &files, auto)
}

pub(super) fn scan_current_contracts_from_parsed(
	ir: &crate::ir::ProgramIr,
	files: &[parse::module_resolver::ResolvedFile],
	auto: &MigrationAuto,
) -> Result<CurrentProgram, MigrationError> {
	let defined_types = collect_defined_types(&ir.pinapod_enums, &ir.pinapod_structs)?;
	let mut discriminators = Vec::new();
	let mut events = Vec::new();
	let mut opt_outs = Vec::new();
	for resolved in files {
		// The shared parser has already validated discriminator declarations in
		// these exact syntax trees while assembling `ir`: the same pure
		// extractor ran over the same files inside `parse_program_with_sources`
		// and any error surfaced there, so this pass cannot fail.
		discriminators.extend(
			parse::discriminator::extract_discriminator_enums(&resolved.file).unwrap_or_else(
				|error| panic!("the program parser validated every discriminator enum: {error:?}"),
			),
		);
		events.extend(parse::event_data::extract_migratable_events_with_defined(
			&resolved.file,
			auto.contains(ContractKind::Event),
			&defined_types,
		)?);
		collect_opt_outs(&resolved.file, &mut opt_outs)?;
	}
	let discriminator_map = parse::build_discriminator_map(&discriminators);
	let mut contracts = BTreeMap::new();

	for account in ir.accounts.iter().filter(|account| account.is_migratable()) {
		let discriminator = &account.discriminator;
		let identity = ContractIdentity::try_new(
			ContractKind::Account,
			discriminator.repr_size,
			discriminator.value,
		)
		.map_err(MigrationError::InvalidHistory)?;
		let layout = if account.is_compact() {
			LayoutKind::Compact
		} else {
			LayoutKind::Fixed
		};
		let fields = account
			.fields
			.iter()
			.map(|field| {
				FieldSchema {
					name: field.name.clone(),
					rust_type: field.rust_type.clone(),
				}
			})
			.collect();
		let schema = DataSchema::try_new_with_defined(layout, fields, &defined_types)
			.map_err(MigrationError::InvalidHistory)?;
		insert_current(
			&mut contracts,
			CurrentContract {
				identity,
				rust_name: account.name.clone(),
				envelope: true,
				schema,
				process: None,
			},
		)
		.unwrap_or_else(|error| {
			panic!("the program parser rejected colliding account identities: {error:?}")
		});
	}

	for instruction in ir
		.instructions
		.iter()
		.filter(|instruction| instruction.is_recorded())
	{
		let discriminator = &instruction.discriminator;
		let identity = ContractIdentity::try_new(
			ContractKind::Instruction,
			discriminator.repr_size,
			discriminator.value,
		)
		.map_err(MigrationError::InvalidHistory)?;
		let fields = instruction
			.arguments
			.iter()
			.map(|field| {
				FieldSchema {
					name: field.name.clone(),
					rust_type: field.rust_type.clone(),
				}
			})
			.collect();
		let layout = if instruction.is_compact() {
			LayoutKind::Compact
		} else {
			LayoutKind::Fixed
		};
		let schema = DataSchema::try_new_with_defined(layout, fields, &defined_types)
			.map_err(MigrationError::InvalidHistory)?;
		insert_current(
			&mut contracts,
			CurrentContract {
				identity,
				rust_name: instruction.rust_name.clone(),
				envelope: instruction.is_migratable(),
				schema,
				process: Some(process_contract(instruction)),
			},
		)
		.unwrap_or_else(|error| {
			panic!("the program parser rejected colliding instruction identities: {error:?}")
		});
	}

	for event in events {
		let discriminator = resolve_discriminator(
			&discriminator_map,
			&event.discriminator_enum,
			&event.variant,
			"event",
		)?;
		let identity = ContractIdentity::try_new(
			ContractKind::Event,
			discriminator.repr_size,
			discriminator.value,
		)
		.map_err(MigrationError::InvalidHistory)?;
		insert_current(
			&mut contracts,
			CurrentContract {
				identity,
				rust_name: event.name,
				envelope: true,
				schema: event.schema,
				process: None,
			},
		)?;
	}

	let mut referenced = std::collections::BTreeSet::new();
	for wire in contracts
		.values()
		.flat_map(|contract| &contract.schema.fields)
		.filter_map(|field| pina_abi::WireType::parse(&field.rust_type).ok())
	{
		let mut names = std::collections::BTreeSet::new();
		wire.collect_defined_type_refs_transitive(&defined_types, &mut names);
		referenced.extend(names.into_iter().map(str::to_owned));
	}
	let all_defined_types = defined_types;
	let defined_types = all_defined_types
		.iter()
		.filter(|(name, _)| referenced.contains(*name))
		.map(|(name, schema)| (name.clone(), schema.clone()))
		.collect();

	Ok(CurrentProgram {
		program_id: ir.public_key.clone(),
		defined_types,
		all_defined_types,
		contracts: contracts.into_values().collect(),
		opt_outs,
	})
}

/// Collect every `migrations = false` declaration in one parsed file.
fn collect_opt_outs(
	file: &syn::File,
	opt_outs: &mut Vec<CurrentOptOut>,
) -> Result<(), MigrationError> {
	for account in parse::account_state::extract_account_structs(file)? {
		if account.migrations.is_disabled() {
			opt_outs.push(CurrentOptOut {
				kind: ContractKind::Account,
				rust_name: account.name,
			});
		}
	}
	for instruction in parse::instruction_data::extract_instruction_structs(file)? {
		if instruction.migrations.is_disabled() {
			opt_outs.push(CurrentOptOut {
				kind: ContractKind::Instruction,
				rust_name: instruction.name,
			});
		}
	}
	for event in parse::event_data::extract_event_declarations(file)? {
		if event.migrations.is_disabled() {
			opt_outs.push(CurrentOptOut {
				kind: ContractKind::Event,
				rust_name: event.name,
			});
		}
	}
	Ok(())
}

pub(super) fn resolve_discriminator<'a>(
	map: &'a std::collections::HashMap<(String, String), DiscriminatorIr>,
	enum_name: &str,
	variant: &str,
	kind: &str,
) -> Result<&'a DiscriminatorIr, MigrationError> {
	map.get(&(enum_name.to_owned(), variant.to_owned()))
		.ok_or_else(|| {
			MigrationError::InvalidHistory(format!(
				"could not resolve {kind} discriminator `{enum_name}::{variant}`"
			))
		})
}

pub(super) fn insert_current(
	contracts: &mut BTreeMap<String, CurrentContract>,
	contract: CurrentContract,
) -> Result<(), MigrationError> {
	let key = contract.identity.key();
	if contracts.insert(key.clone(), contract).is_some() {
		return Err(MigrationError::DuplicateIdentity { identity: key });
	}
	Ok(())
}

pub(super) fn process_contract(instruction: &InstructionIr) -> ProcessContract {
	ProcessContract {
		accounts: instruction
			.accounts
			.iter()
			.map(|account| {
				ProcessAccount {
					name: account.name.clone(),
					writable: account.is_writable,
					signer: account.is_signer,
					optional: account.is_optional,
					default_value: account.default_value.as_ref().map(|value| {
						match value {
							DefaultValueIr::ProgramId(value) => format!("program:{value}"),
							DefaultValueIr::PublicKey(value) => format!("publicKey:{value}"),
						}
					}),
					pda: account.pda_name.clone(),
				}
			})
			.collect(),
	}
}

pub(super) fn validate_program_configuration(
	program_id: &str,
	manifest: &MigrationManifest,
) -> Result<(), MigrationError> {
	if manifest.program_id != program_id {
		return Err(MigrationError::ProgramIdentityChanged {
			expected: program_id.to_owned(),
			found: manifest.program_id.clone(),
		});
	}
	Ok(())
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::ir::FieldIr;
	use crate::ir::PinaPodEnumIr;
	use crate::ir::PinaPodEnumVariantIr;
	use crate::ir::PinaPodStructIr;

	#[test]
	fn collect_defined_types_maps_valid_widths_and_rejects_unsupported_width() {
		let valid = collect_defined_types(
			&[PinaPodEnumIr {
				name: "Status".to_owned(),
				repr_size: 2,
				variants: vec![PinaPodEnumVariantIr {
					name: "Active".to_owned(),
					value: 1,
				}],
				docs: Vec::new(),
			}],
			&[PinaPodStructIr {
				name: "FeeConfig".to_owned(),
				fields: vec![FieldIr {
					name: "bps".to_owned(),
					rust_type: "u16".to_owned(),
					docs: Vec::new(),
				}],
				docs: Vec::new(),
			}],
		)
		.expect("valid u16 enum and struct");
		assert!(matches!(
			valid.get("Status"),
			Some(pina_abi::DefinedTypeSchema::Enum {
				repr: pina_abi::EnumRepr::U16,
				..
			})
		));
		assert!(matches!(
			valid.get("FeeConfig"),
			Some(pina_abi::DefinedTypeSchema::Struct { fields }) if fields.len() == 1
		));

		let err = collect_defined_types(
			&[PinaPodEnumIr {
				name: "Broken".to_owned(),
				repr_size: 3,
				variants: Vec::new(),
				docs: Vec::new(),
			}],
			&[],
		)
		.expect_err("3-byte repr must be rejected");
		assert!(
			err.to_string()
				.contains("unsupported PinaPod enum repr width 3")
		);
	}
}
