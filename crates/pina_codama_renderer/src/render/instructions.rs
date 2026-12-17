use std::fmt::Write as _;

use codama_nodes::DefaultValueStrategy;
use codama_nodes::DiscriminatorNode;
use codama_nodes::HasKind;
use codama_nodes::InstructionAccountNode;
use codama_nodes::InstructionInputValueNode;
use codama_nodes::InstructionNode;
use codama_nodes::IsSigner;
use codama_nodes::NumberFormat;
use codama_nodes::OptionalAccountStrategy;
use codama_nodes::PdaNode;
use codama_nodes::PdaSeedNode;
use codama_nodes::PdaSeedValueValue;
use codama_nodes::PdaValueNode;
use codama_nodes::PdaValuePda;
use codama_nodes::ProgramNode;
use codama_nodes::TypeNode;

use super::capacity::CompactCapacityIndex;
use super::discriminator::render_constant_discriminator;
use super::discriminator::render_omitted_instruction_constant;
use super::helpers::canonical_pubkey;
use super::helpers::pascal;
use super::helpers::program_id_const_name;
use super::helpers::render_docs;
use super::helpers::shouty;
use super::helpers::snake;
use super::seeds::render_constant_seed_expression;
use super::types::is_compact_tail;
use super::types::render_type_for_compact_tail;
use super::types::render_type_for_pod;
use crate::compute_units::ComputeUnitBudget;
use crate::error::RenderError;
use crate::error::Result;

pub(crate) fn is_compact_instruction(instruction: &InstructionNode) -> bool {
	instruction
		.arguments
		.iter()
		.any(|argument| is_compact_tail(&argument.r#type))
}

pub(crate) fn render_instructions_mod(
	instructions: &[InstructionNode],
	extra_modules: &[&str],
) -> String {
	let mut lines = Vec::new();

	for instruction in instructions {
		lines.push(format!(
			"pub(crate) mod r#{};",
			snake(instruction.name.as_ref())
		));
	}
	for module in extra_modules {
		lines.push(format!("pub(crate) mod r#{module};"));
	}

	lines.push(String::new());

	for instruction in instructions {
		lines.push(format!(
			"pub use self::r#{}::*;",
			snake(instruction.name.as_ref())
		));
	}
	for module in extra_modules {
		lines.push(format!("pub use self::r#{module}::*;"));
	}

	lines.join("\n")
}

/// The recorded measurement and the limit to request for one instruction.
///
/// Both numbers are copied from the IDL's `pinaComputeUnits` plugin, which
/// `pina_cli` computed; the renderer adds no margin of its own.
fn render_compute_unit_constants(instruction_name: &str, budget: ComputeUnitBudget) -> Vec<String> {
	let prefix = shouty(instruction_name);

	vec![
		format!("/// Compute units `{instruction_name}` consumed in its most expensive recorded"),
		"/// Surfpool simulation.".to_string(),
		format!(
			"pub const {prefix}_MEASURED_COMPUTE_UNITS: u32 = {};",
			budget.measured
		),
		format!(
			"/// Compute unit limit to request for a transaction carrying `{instruction_name}`:"
		),
		"/// the measurement plus the project's margin and the cost of the compute budget"
			.to_string(),
		"/// instructions. Pass it, or the sum for several instructions, to".to_string(),
		"/// `set_compute_unit_limit_instruction`.".to_string(),
		format!(
			"pub const {prefix}_COMPUTE_UNIT_LIMIT: u32 = {};",
			budget.limit
		),
	]
}

pub(crate) fn render_instruction_page(
	instruction: &InstructionNode,
	program: &ProgramNode,
	primary_program_const: &str,
	compact_capacities: &CompactCapacityIndex,
) -> Result<String> {
	let instruction_name = pascal(instruction.name.as_ref());
	let wire_name = format!("{instruction_name}InstructionWire");
	let wire_zc_name = format!("{wire_name}Zc");
	let wire_patch_name = format!("{wire_name}Patch");
	let wire_ref_name = format!("{wire_name}Ref");
	let data_name = format!("{instruction_name}InstructionData");
	let context = format!("instruction `{instruction_name}`");
	let compact_instruction = is_compact_instruction(instruction);
	let first_compact_tail = instruction
		.arguments
		.iter()
		.position(|argument| is_compact_tail(&argument.r#type));
	let discriminator = render_constant_discriminator(
		instruction.name.as_ref(),
		&instruction.discriminators,
		&context,
	)?
	.ok_or_else(|| {
		RenderError::MissingDiscriminator {
			context: context.clone(),
		}
	})?;
	let omitted_constants = instruction
		.arguments
		.iter()
		.filter(|argument| {
			argument.name.as_ref() != "discriminator"
				&& matches!(
					argument.default_value_strategy,
					Some(DefaultValueStrategy::Omitted)
				)
		})
		.map(|argument| {
			render_omitted_instruction_constant(
				instruction.name.as_ref(),
				argument.name.as_ref(),
				&argument.r#type,
				argument.default_value.as_ref().as_ref(),
				&context,
			)
		})
		.collect::<Result<Vec<_>>>()?;

	let mut lines = Vec::new();
	for doc_line in render_docs(&instruction.docs, 0) {
		lines.push(doc_line);
	}
	lines.push(format!(
		"pub const {}: {} = {};",
		discriminator.name, discriminator.ty, discriminator.value
	));
	for constant in &omitted_constants {
		lines.push(format!(
			"pub const {}: {} = {};",
			constant.name, constant.ty, constant.value
		));
	}
	if let Some(budget) = ComputeUnitBudget::from_instruction(instruction)? {
		lines.extend(render_compute_unit_constants(&instruction_name, budget));
	}
	lines.push(String::new());
	lines.push("/// Accounts.".to_string());
	lines.push("#[derive(Clone, Debug)]".to_string());
	lines.push(format!("pub struct {instruction_name} {{"));
	for account in &instruction.accounts {
		let (field_type, _) = render_instruction_account_field_type(account);
		for doc_line in render_docs(&account.docs, 1) {
			lines.push(doc_line);
		}
		lines.push(format!(
			"\tpub {}: {},",
			snake(account.name.as_ref()),
			field_type
		));
	}
	lines.push("}".to_string());
	lines.push(String::new());

	let mut new_params = Vec::new();
	let mut new_inits = Vec::new();
	for account in &instruction.accounts {
		let field_name = snake(account.name.as_ref());
		let (field_type, base_type) = render_instruction_account_field_type(account);
		let default_value = render_instruction_account_default_value(
			account,
			instruction,
			&base_type,
			primary_program_const,
			program,
		)?;
		if let Some(default_expr) = default_value {
			new_inits.push(format!("\t\t\t{field_name}: {default_expr},"));
		} else {
			new_params.push(format!("{field_name}: {field_type}"));
			new_inits.push(format!("\t\t\t{field_name},"));
		}
	}

	lines.push(format!("impl {instruction_name} {{"));
	lines.push(format!(
		"\tpub fn new({}) -> Self {{",
		new_params.join(", ")
	));
	lines.push("\t\tSelf {".to_string());
	lines.extend(new_inits);
	lines.push("\t\t}".to_string());
	lines.push("\t}".to_string());
	lines.push(String::new());
	lines.push(format!(
		"\tpub fn instruction(&self, data: {data_name}) -> solana_instruction::Instruction {{"
	));
	lines.push("\t\tself.instruction_with_remaining_accounts(data, &[])".to_string());
	lines.push("\t}".to_string());
	lines.push(String::new());
	lines.push("\t#[allow(clippy::arithmetic_side_effects)]".to_string());
	lines.push("\tpub fn instruction_with_remaining_accounts(".to_string());
	lines.push("\t\t&self,".to_string());
	lines.push(format!("\t\tdata: {data_name},"));
	lines.push("\t\tremaining_accounts: &[solana_instruction::AccountMeta],".to_string());
	lines.push("\t) -> solana_instruction::Instruction {".to_string());
	let capacity = match instruction.accounts.len() {
		0 => "remaining_accounts.len()".to_string(),
		count => format!("{count} + remaining_accounts.len()"),
	};
	lines.push(format!(
		"\t\tlet mut accounts = Vec::with_capacity({capacity});"
	));
	lines.extend(render_instruction_account_metas(
		instruction,
		primary_program_const,
	));
	lines.push("\t\taccounts.extend_from_slice(remaining_accounts);".to_string());
	lines.push("\t\tsolana_instruction::Instruction {".to_string());
	lines.push(format!("\t\t\tprogram_id: crate::{primary_program_const},"));
	lines.push("\t\t\taccounts,".to_string());
	lines.push("\t\t\tdata: data.bytes,".to_string());
	lines.push("\t\t}".to_string());
	lines.push("\t}".to_string());
	lines.push("}".to_string());
	lines.push(String::new());

	lines.push("/// Opaque, fully initialized instruction storage.".to_string());
	lines.push(format!("pub struct {data_name} {{"));
	lines.push("\tbytes: Vec<u8>,".to_string());
	lines.push("}".to_string());
	lines.push(String::new());
	if compact_instruction {
		lines.push(format!(
			"/// Patch builder for compact `{instruction_name}` instruction data."
		));
		lines.push(format!(
			"pub type {instruction_name}InstructionPatch<'patch> = {wire_patch_name}<'patch>;"
		));
		lines.push(format!(
			"/// Zero-copy reader for compact `{instruction_name}` instruction data."
		));
		lines.push(format!(
			"pub type {instruction_name}InstructionRef<'data> = {wire_ref_name}<'data>;"
		));
		lines.push(String::new());
		lines.push(format!("impl {data_name} {{"));
		lines.push(format!(
			"\tpub const HEADER_SIZE: usize = <{wire_name} as pina::PinaPodCompact>::HEADER_SIZE;"
		));
		lines.push(format!(
			"\tpub const MIN_SIZE: usize = <{wire_name} as pina::PinaPodCompact>::MIN_SIZE;"
		));
		lines.push(format!(
			"\tpub const MAX_SIZE: usize = <{wire_name} as pina::PinaPodCompact>::MAX_SIZE;"
		));
		lines.push(String::new());
		lines.push(format!(
			"\tpub fn new(patch: {wire_patch_name}<'_>) -> Result<Self, \
			 solana_program_error::ProgramError> {{"
		));
		let mut patch_chain = format!(
			"\t\tlet patch = patch.discriminator({})",
			discriminator.name
		);
		for constant in &omitted_constants {
			let _ = write!(patch_chain, ".{}({})", constant.field, constant.name);
		}
		patch_chain.push(';');
		lines.push(patch_chain);
		lines.push("\t\tlet mut bytes = vec![0u8; Self::MAX_SIZE];".to_string());
		lines.push("\t\tlet written = patch.initialize(&mut bytes)".to_string());
		lines.push(
			"\t\t\t.map_err(|_| solana_program_error::ProgramError::InvalidInstructionData)?;"
				.to_string(),
		);
		lines.push("\t\tbytes.truncate(written);".to_string());
		lines.push("\t\tOk(Self { bytes })".to_string());
		lines.push("\t}".to_string());
		lines.push(String::new());
		lines.push("\t#[must_use]".to_string());
		lines.push("\tpub fn as_bytes(&self) -> &[u8] {".to_string());
		lines.push("\t\t&self.bytes".to_string());
		lines.push("\t}".to_string());
		lines.push(String::new());
		lines.push(format!(
			"\tpub fn from_bytes(data: &[u8]) -> Result<{wire_ref_name}<'_>, \
			 solana_program_error::ProgramError> {{"
		));
		lines.push(format!("\t\tlet instruction = {wire_ref_name}::new(data)"));
		lines.push(
			"\t\t\t.map_err(|_| solana_program_error::ProgramError::InvalidInstructionData)?;"
				.to_string(),
		);
		lines.push("\t\tif instruction.encoded_len() != data.len() {".to_string());
		lines.push(
			"\t\t\treturn Err(solana_program_error::ProgramError::InvalidInstructionData);"
				.to_string(),
		);
		lines.push("\t\t}".to_string());
		lines.push(format!(
			"\t\tif instruction.discriminator != {} {{",
			discriminator.name
		));
		lines.push(
			"\t\t\treturn Err(solana_program_error::ProgramError::InvalidInstructionData);"
				.to_string(),
		);
		lines.push("\t\t}".to_string());
		for constant in &omitted_constants {
			lines.push(format!(
				"\t\tif instruction.{} != {} {{",
				constant.field, constant.name
			));
			lines.push(
				"\t\t\treturn Err(solana_program_error::ProgramError::InvalidInstructionData);"
					.to_string(),
			);
			lines.push("\t\t}".to_string());
		}
		lines.push("\t\tOk(instruction)".to_string());
		lines.push("\t}".to_string());
		lines.push("}".to_string());
	} else {
		lines.push(format!("impl {data_name} {{"));
		lines.push(format!(
			"\tpub fn new(configure: impl FnOnce(&mut {wire_zc_name})) -> Result<Self, \
			 solana_program_error::ProgramError> {{"
		));
		lines.push(format!(
			"\t\tlet mut bytes = vec![0u8; core::mem::size_of::<{wire_zc_name}>()];"
		));
		lines.push(format!(
			"\t\t<{wire_name} as pina::PinaPodFixed>::initialize(&mut bytes, |data| {{"
		));
		lines.push("\t\t\tconfigure(data);".to_string());
		// Security: Discriminators and omitted constants are framework-owned
		// metadata. Writing them after the callback prevents otherwise valid user
		// configuration from changing instruction identity or ABI version.
		lines.push(format!(
			"\t\t\tdata.discriminator = {};",
			discriminator.name
		));
		for constant in &omitted_constants {
			lines.push(format!(
				"\t\t\tdata.{} = {};",
				constant.field, constant.name
			));
		}
		lines.push("\t\t\tOk(())".to_string());
		lines.push("\t\t})".to_string());
		lines.push(
			"\t\t\t.map_err(|_| solana_program_error::ProgramError::InvalidInstructionData)?;"
				.to_string(),
		);
		lines.push("\t\tOk(Self { bytes })".to_string());
		lines.push("\t}".to_string());
		lines.push("}".to_string());
	}
	lines.push(String::new());

	let mut wire_fields = vec![format!("\tpub discriminator: {},", discriminator.ty)];
	for (index, argument) in instruction.arguments.iter().enumerate() {
		if argument.name.as_ref() == "discriminator" {
			continue;
		}
		let argument_name = snake(argument.name.as_ref());
		let field_context = format!("{instruction_name}.{argument_name}");
		let argument_type = if first_compact_tail.is_some_and(|start| index >= start) {
			let capacity = compact_capacities
				.instruction_capacity(instruction.name.as_ref(), argument.name.as_ref())?;
			render_type_for_compact_tail(&argument.r#type, capacity, &field_context)?
		} else {
			render_type_for_pod(&argument.r#type, &field_context)?
		};
		for doc_line in render_docs(&argument.docs, 1) {
			wire_fields.push(doc_line);
		}
		wire_fields.push(format!("\tpub {argument_name}: {argument_type},"));
	}
	if !compact_instruction {
		lines.push("#[doc(hidden)]".to_string());
	}
	lines.push("#[allow(clippy::len_without_is_empty)]".to_string());
	lines.push("#[derive(pina::PinaPod)]".to_string());
	lines.push("#[pinapod(crate = pina::pinapod, no_inherent)]".to_string());
	if compact_instruction {
		lines.push("#[pinapod(compact)]".to_string());
	}
	lines.push(format!("pub struct {wire_name} {{"));
	// Clippy's `len_without_is_empty` fires only when a wire field is
	// literally named `len` (the derive turns it into a `pub fn len`
	// accessor); give those views an `is_empty()` companion.
	let has_len_field = wire_fields
		.iter()
		.any(|field| field.starts_with("\tpub len: "));
	lines.extend(wire_fields);
	lines.push("}".to_string());

	if has_len_field && !compact_instruction {
		lines.push(String::new());
		lines.push(format!(
			"impl {wire_name}Zc {{\n\t#[must_use]\n\tpub fn is_empty(&self) -> bool \
			 {{\n\t\tself.len() == 0\n\t}}\n}}"
		));
	}

	Ok(lines.join("\n"))
}

fn render_instruction_account_metas(
	instruction: &InstructionNode,
	primary_program_const: &str,
) -> Vec<String> {
	let mut lines = Vec::new();

	for account in &instruction.accounts {
		let field_name = snake(account.name.as_ref());
		let meta_ctor = if account.is_writable {
			"solana_instruction::AccountMeta::new"
		} else {
			"solana_instruction::AccountMeta::new_readonly"
		};

		let signer_expr = match account.is_signer {
			IsSigner::False => "false".to_string(),
			IsSigner::True => "true".to_string(),
			IsSigner::Either => format!("self.{field_name}.1"),
		};
		let key_expr = match account.is_signer {
			IsSigner::Either => format!("self.{field_name}.0"),
			_ => format!("self.{field_name}"),
		};

		if account.is_optional == Some(true) {
			if account.is_signer == IsSigner::Either {
				lines.push(format!(
					"\t\tif let Some(({field_name}, signer)) = self.{field_name} {{"
				));
				lines.push(format!(
					"\t\t\taccounts.push({meta_ctor}({field_name}, signer));"
				));
				lines.push("\t\t}".to_string());
			} else {
				lines.push(format!(
					"\t\tif let Some({field_name}) = self.{field_name} {{"
				));
				lines.push(format!(
					"\t\t\taccounts.push({meta_ctor}({field_name}, {signer_expr}));"
				));
				lines.push("\t\t}".to_string());
			}

			if instruction.optional_account_strategy.unwrap_or_default()
				== OptionalAccountStrategy::ProgramId
			{
				lines.push("\t\telse {".to_string());
				lines.push(format!(
					"\t\t\taccounts.\
					 push(solana_instruction::AccountMeta::new_readonly(crate::{primary_program_const}, \
					 false));"
				));
				lines.push("\t\t}".to_string());
			}

			continue;
		}

		lines.push(format!(
			"\t\taccounts.push({meta_ctor}({key_expr}, {signer_expr}));"
		));
	}

	lines
}

fn render_instruction_account_field_type(account: &InstructionAccountNode) -> (String, String) {
	let base_type = match account.is_signer {
		IsSigner::Either => "(solana_pubkey::Pubkey, bool)".to_string(),
		IsSigner::False | IsSigner::True => "solana_pubkey::Pubkey".to_string(),
	};
	if account.is_optional == Some(true) {
		(format!("Option<{base_type}>"), base_type)
	} else {
		(base_type.clone(), base_type)
	}
}

fn render_pda_default_value(
	pda_value: &PdaValueNode,
	instruction: &InstructionNode,
	primary_program_const: &str,
	program: &ProgramNode,
	account: &InstructionAccountNode,
) -> Result<String> {
	let pda = match pda_value.pda.as_ref() {
		PdaValuePda::PdaLink(link) => {
			program
				.pdas
				.iter()
				.find(|pda| pda.name == link.name)
				.ok_or_else(|| {
					RenderError::UnsupportedValue {
						context: format!(
							"instruction `{}` account `{}` default PDA",
							pascal(instruction.name.as_ref()),
							snake(account.name.as_ref())
						),
						kind: pda_value.kind(),
						reason: format!("linked PDA `{}` was not found", link.name.as_ref()),
					}
				})?
		}
		PdaValuePda::Pda(pda) => pda,
	};

	let seed_expressions = render_pda_default_seed_expressions(
		pda,
		pda_value,
		instruction,
		primary_program_const,
		account,
	)?;

	Ok(format!(
		"solana_pubkey::Pubkey::find_program_address(\n\t\t\t\t&[{}],\n\t\t\t\t&\
		 crate::{primary_program_const},\n\t\t\t).0",
		seed_expressions.join(", ")
	))
}

fn render_pda_default_seed_expressions(
	pda: &PdaNode,
	pda_value: &PdaValueNode,
	instruction: &InstructionNode,
	primary_program_const: &str,
	account: &InstructionAccountNode,
) -> Result<Vec<String>> {
	let mut seed_expressions = Vec::new();

	for seed in &pda.seeds {
		match seed {
			PdaSeedNode::Constant(constant) => {
				seed_expressions.push(render_constant_seed_expression(
					&constant.r#type,
					&constant.value,
					&pda_default_context(instruction, account),
					primary_program_const,
				)?);
			}
			PdaSeedNode::Variable(variable) => {
				let Some(value) = pda_value
					.seeds
					.iter()
					.find(|value| value.name == variable.name)
				else {
					return Err(RenderError::UnsupportedValue {
						context: pda_default_context(instruction, account),
						kind: pda_value.kind(),
						reason: format!("missing value for PDA seed `{}`", variable.name.as_ref()),
					});
				};

				seed_expressions.push(render_pda_default_seed_value(
					value,
					instruction,
					account,
					&pda_default_context(instruction, account),
				)?);
			}
		}
	}

	Ok(seed_expressions)
}

fn render_pda_default_seed_value(
	value: &codama_nodes::PdaSeedValueNode,
	instruction: &InstructionNode,
	default_account: &InstructionAccountNode,
	context: &str,
) -> Result<String> {
	match value.value.as_ref() {
		PdaSeedValueValue::Account(account) => {
			let name = account.name.as_ref();
			let referenced_account = instruction
				.accounts
				.iter()
				.find(|instruction_account| instruction_account.name.as_ref() == name)
				.ok_or_else(|| {
					RenderError::UnsupportedValue {
						context: context.to_string(),
						kind: value.value.kind(),
						reason: format!("account PDA seed `{name}` was not found"),
					}
				})?;

			if referenced_account.name == default_account.name
				|| referenced_account.is_optional == Some(true)
				|| referenced_account.default_value.is_some()
			{
				return Err(RenderError::UnsupportedValue {
					context: context.to_string(),
					kind: value.value.kind(),
					reason: format!(
						"account PDA seed `{name}` is not an explicit builder parameter"
					),
				});
			}

			let seed_name = snake(name);
			if matches!(referenced_account.is_signer, IsSigner::Either) {
				Ok(format!("{seed_name}.0.as_ref()"))
			} else {
				Ok(format!("{seed_name}.as_ref()"))
			}
		}
		PdaSeedValueValue::Argument(_) => {
			Err(RenderError::UnsupportedValue {
				context: context.to_string(),
				kind: value.value.kind(),
				reason: "instruction argument PDA seed defaults are not supported by account \
				         builders"
					.to_string(),
			})
		}
		other => {
			Err(RenderError::UnsupportedValue {
				context: context.to_string(),
				kind: other.kind(),
				reason: "only account and argument PDA seed values are supported".to_string(),
			})
		}
	}
}

fn pda_default_context(instruction: &InstructionNode, account: &InstructionAccountNode) -> String {
	format!(
		"instruction `{}` account `{}` default PDA",
		pascal(instruction.name.as_ref()),
		snake(account.name.as_ref())
	)
}

fn render_instruction_account_default_value(
	account: &InstructionAccountNode,
	instruction: &InstructionNode,
	_base_type: &str,
	primary_program_const: &str,
	program: &ProgramNode,
) -> Result<Option<String>> {
	if account.is_optional == Some(true) {
		return Ok(Some("None".to_string()));
	}

	let Some(default_value) = account.default_value.as_ref() else {
		return Ok(None);
	};

	let value = match default_value {
		InstructionInputValueNode::PublicKeyValue(public_key) => {
			let context = format!(
				"instruction `{}` account `{}` public key default",
				pascal(instruction.name.as_ref()),
				snake(account.name.as_ref())
			);
			let public_key = canonical_pubkey(&public_key.public_key, &context)?;
			format!("solana_pubkey::pubkey!(\"{public_key}\")")
		}
		InstructionInputValueNode::ProgramIdValue(_) => {
			format!("crate::{primary_program_const}")
		}
		InstructionInputValueNode::ProgramLink(program_link) => {
			format!(
				"crate::{}",
				program_id_const_name(program_link.name.as_ref())
			)
		}
		InstructionInputValueNode::PdaValue(pda) => {
			render_pda_default_value(pda, instruction, primary_program_const, program, account)?
		}
		_ => {
			return Err(RenderError::UnsupportedValue {
				context: format!(
					"instruction `{}` account `{}` default value",
					pascal(program.name.as_ref()),
					snake(account.name.as_ref())
				),
				kind: default_value.kind(),
				reason: "only public key/program defaults are supported".to_string(),
			});
		}
	};

	if matches!(account.is_signer, IsSigner::Either) {
		return Ok(Some(format!("({value}, false)")));
	}

	Ok(Some(value))
}

/// Render the framework-owned `Migrate` instruction module for a program
/// with migratable accounts.
///
/// Accounts are `[payer, system_program, ...accounts]`: any mix and count of
/// stale program-owned accounts in arbitrary order under one shared lamport
/// budget. An omitted `payer` becomes the program-address placeholder; an
/// omitted `system_program` defaults to the system program; an optional
/// `max_steps` byte (`1..=255`) caps how many adjacent versions each account
/// advances in one transaction.
pub fn render_migrate_instruction_page(
	program: &ProgramNode,
	primary_program_const: &str,
) -> String {
	let reserved = reserved_discriminator_bytes(program);
	let discriminator_bytes = reserved
		.iter()
		.map(u8::to_string)
		.collect::<Vec<_>>()
		.join(", ");
	let reserved_value = reserved.first().copied().unwrap_or(u8::MAX);

	let mut lines = Vec::new();
	lines.push(String::from(
		"/// Discriminator reserved by Pina for the framework `Migrate` instruction.",
	));
	lines.push(format!(
		"pub const MIGRATE_DISCRIMINATOR: u8 = {reserved_value}u8;"
	));
	lines.push(String::new());
	lines.push(String::from(
		"/// The reserved discriminator bytes carried as the instruction payload.",
	));
	lines.push(String::from(
		"pub fn get_migrate_discriminator_bytes() -> Vec<u8> {",
	));
	lines.push(format!("\tvec![{discriminator_bytes}]"));
	lines.push(String::from("}"));
	lines.push(String::new());
	lines.push(String::from(
		"/// Accounts and optional step cap for the self-describing, chunkable",
	));
	lines.push(String::from("/// reserved `Migrate` instruction."));
	lines.push(String::from("#[derive(Clone, Debug)]"));
	lines.push(String::from("pub struct Migrate {"));
	lines.push(String::from("\tpub payer: Option<solana_pubkey::Pubkey>,"));
	lines.push(String::from(
		"\tpub system_program: Option<solana_pubkey::Pubkey>,",
	));
	lines.push(String::from("\tpub accounts: Vec<solana_pubkey::Pubkey>,"));
	lines.push(String::from(
		"\tpub max_steps: Option<core::num::NonZeroU8>,",
	));
	lines.push(String::from("}"));
	lines.push(String::new());
	lines.push(String::from("impl Migrate {"));
	lines.push(String::from("\tpub fn new() -> Self {"));
	lines.push(String::from("\t\tSelf {"));
	lines.push(String::from("\t\t\tpayer: None,"));
	lines.push(String::from("\t\t\tsystem_program: None,"));
	lines.push(String::from("\t\t\taccounts: Vec::new(),"));
	lines.push(String::from("\t\t\tmax_steps: None,"));
	lines.push(String::from("\t\t}"));
	lines.push(String::from("\t}"));
	lines.push(String::new());
	lines.push(String::from(
		"\t/// Composes the self-describing, chunkable reserved `Migrate` instruction.",
	));
	lines.push(String::from("\t///"));
	lines.push(String::from(
		"\t/// Pass any mix and count of stale program accounts in `self.accounts`",
	));
	lines.push(String::from(
		"\t/// (in any order). An omitted `payer` becomes the program-address",
	));
	lines.push(String::from(
		"\t/// placeholder (valid when no account grows). `system_program` defaults",
	));
	lines.push(String::from(
		"\t/// to the system program. Set `max_steps` to cap how many adjacent",
	));
	lines.push(String::from(
		"\t/// versions each account advances in this transaction.",
	));
	lines.push(String::from(
		"\tpub fn instruction(&self) -> solana_instruction::Instruction {",
	));
	lines.push(String::from(
		"\t\tself.instruction_with_remaining_accounts(&[])",
	));
	lines.push(String::from("\t}"));
	lines.push(String::new());
	lines.push(String::from(
		"\tpub fn instruction_with_remaining_accounts(",
	));
	lines.push(String::from("\t\t&self,"));
	lines.push(String::from(
		"\t\tremaining_accounts: &[solana_instruction::AccountMeta],",
	));
	lines.push(String::from("\t) -> solana_instruction::Instruction {"));
	lines.push(String::from(
		"\t\tlet mut accounts = Vec::with_capacity(2 + self.accounts.len() + remaining_accounts.len());",
	));
	lines.push(String::from("\t\tif let Some(payer) = self.payer {"));
	lines.push(String::from(
		"\t\t\taccounts.push(solana_instruction::AccountMeta::new(payer, true));",
	));
	lines.push(String::from("\t\t} else {"));
	lines.push(String::from(
		"\t\t\taccounts.push(solana_instruction::AccountMeta::new_readonly(",
	));
	lines.push(format!("\t\t\t\tcrate::{primary_program_const},"));
	lines.push(String::from("\t\t\t\tfalse,"));
	lines.push(String::from("\t\t\t));"));
	lines.push(String::from("\t\t}"));
	lines.push(String::from(
		"\t\taccounts.push(solana_instruction::AccountMeta::new_readonly(",
	));
	lines.push(String::from(
		"\t\t\tself.system_program.unwrap_or(solana_pubkey::Pubkey::new_from_array([0; 32])),",
	));
	lines.push(String::from("\t\t\tfalse,"));
	lines.push(String::from("\t\t));"));
	lines.push(String::from("\t\tfor account in &self.accounts {"));
	lines.push(String::from(
		"\t\t\taccounts.push(solana_instruction::AccountMeta::new(*account, false));",
	));
	lines.push(String::from("\t\t}"));
	lines.push(String::from(
		"\t\taccounts.extend_from_slice(remaining_accounts);",
	));
	lines.push(String::from(
		"\t\tlet mut data = get_migrate_discriminator_bytes();",
	));
	lines.push(String::from(
		"\t\tif let Some(max_steps) = self.max_steps {",
	));
	lines.push(String::from("\t\t\tdata.push(max_steps.get());"));
	lines.push(String::from("\t\t}"));
	lines.push(String::from("\t\tsolana_instruction::Instruction {"));
	lines.push(format!("\t\t\tprogram_id: crate::{primary_program_const},"));
	lines.push(String::from("\t\t\taccounts,"));
	lines.push(String::from("\t\t\tdata,"));
	lines.push(String::from("\t\t}"));
	lines.push(String::from("\t}"));
	lines.push(String::from("}"));
	lines.join("\n")
}

/// The program's instruction discriminator width in bytes, defaulting to one.
fn instruction_discriminator_width(program: &ProgramNode) -> usize {
	program
		.instructions
		.iter()
		.find_map(|instruction| {
			instruction.discriminators.iter().find_map(|discriminator| {
				let DiscriminatorNode::Constant(constant) = discriminator else {
					return None;
				};
				let TypeNode::Number(number_type) = constant.constant.r#type.as_ref() else {
					return None;
				};
				match number_type.format {
					NumberFormat::U16 => Some(2),
					NumberFormat::U32 => Some(4),
					NumberFormat::U64 => Some(8),
					NumberFormat::U8 => Some(1),
					_ => None,
				}
			})
		})
		.unwrap_or(1)
}

/// The reserved all-ones discriminator bytes at the instruction width.
fn reserved_discriminator_bytes(program: &ProgramNode) -> Vec<u8> {
	vec![u8::MAX; instruction_discriminator_width(program)]
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn render_migrate_instruction_emits_self_describing_chunkable_builder() {
		let program = ProgramNode::new("demo_program", "11111111111111111111111111111111");
		let rendered = render_migrate_instruction_page(&program, "DEMO_PROGRAM_ID");

		assert!(rendered.contains("pub const MIGRATE_DISCRIMINATOR: u8 = 255u8;"));
		assert!(rendered.contains("pub accounts: Vec<solana_pubkey::Pubkey>,"));
		assert!(rendered.contains("pub max_steps: Option<core::num::NonZeroU8>,"));
		assert!(rendered.contains("for account in &self.accounts {"));
		assert!(rendered.contains("if let Some(max_steps) = self.max_steps {"));
		assert!(rendered.contains("data.push(max_steps.get());"));
	}
}
