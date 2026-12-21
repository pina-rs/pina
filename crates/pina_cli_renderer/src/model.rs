//! Language-neutral CLI model extracted from a Codama [`RootNode`].
//!
//! The model captures everything the CLI emitters need: one command per
//! instruction with typed argument flags, account resolution rules (constant,
//! PDA-derived, payer, or required), fetch commands per state account, and the
//! program error table.

use std::collections::BTreeMap;

use codama_nodes::AccountNode;
use codama_nodes::ConstantPdaSeedNode;
use codama_nodes::CountNode;
use codama_nodes::DefaultValueStrategy;
use codama_nodes::DefinedTypeLinkNode;
use codama_nodes::DefinedTypeNode;
use codama_nodes::Endianness;
use codama_nodes::EnumTypeNode;
use codama_nodes::EnumVariantTypeNode;
use codama_nodes::ErrorNode;
use codama_nodes::HasKind;
use codama_nodes::InstructionAccountNode;
use codama_nodes::InstructionArgumentNode;
use codama_nodes::InstructionInputValueNode;
use codama_nodes::InstructionNode;
use codama_nodes::IsSigner;
use codama_nodes::NestedTypeNodeTrait;
use codama_nodes::Number;
use codama_nodes::NumberFormat;
use codama_nodes::NumberTypeNode;
use codama_nodes::NumberValueNode;
use codama_nodes::PdaLinkNode;
use codama_nodes::PdaNode;
use codama_nodes::PdaSeedNode;
use codama_nodes::PdaSeedValueNode;
use codama_nodes::PdaSeedValueValue;
use codama_nodes::PdaValueNode;
use codama_nodes::ProgramNode;
use codama_nodes::PublicKeyValueNode;
use codama_nodes::RootNode;
use codama_nodes::SizePrefixTypeNode;
use codama_nodes::StringTypeNode;
use codama_nodes::StringValueNode;
use codama_nodes::StructFieldTypeNode;
use codama_nodes::StructTypeNode;
use codama_nodes::TypeNode;
use codama_nodes::VariablePdaSeedNode;
use heck::ToKebabCase;
use heck::ToLowerCamelCase;
use heck::ToSnakeCase;
use heck::ToUpperCamelCase;

use crate::error::RenderError;
use crate::error::Result;

/// The instruction plugin carrying Pina's recorded compute unit budget.
///
/// The CLI never reads the numbers: it requests the limit the generated Rust
/// client exports, which `pina_codama_renderer` validated and copied from the
/// same plugin.
const COMPUTE_UNITS_PLUGIN: &str = "pinaComputeUnits";

/// Maximum nesting depth when resolving `definedTypeLinkNode` graphs, matching
/// `pina_abi::MAX_DEFINED_TYPE_DEPTH`.
const MAX_DEFINED_TYPE_DEPTH: usize = 8;

/// A rendered CLI application model for one program.
#[derive(Debug, Clone)]
pub struct CliModel {
	/// Program name in camelCase, e.g. `counterProgram`.
	pub program_camel: String,
	/// Program name in `snake_case`, e.g. `counter_program`.
	pub program_snake: String,
	/// Binary name in kebab-case with a `-cli` suffix, e.g. `counter-program-cli`.
	pub bin_name: String,
	/// Cargo package name, e.g. `counter_program_cli`.
	pub package_name: String,
	/// On-chain program address from the IDL.
	pub program_address: String,
	/// Program version from the IDL.
	pub program_version: String,
	/// Full program documentation from the IDL, one line per entry.
	pub docs: Vec<String>,
	/// Single-line description built from the program docs or name.
	pub about: String,
	pub instructions: Vec<InstructionModel>,
	pub accounts: Vec<AccountModel>,
	pub errors: Vec<ErrorModel>,
	/// Referenced `definedTypes` (unit enums and fixed structs) used by
	/// instructions or accounts.
	pub defined_types: Vec<DefinedTypeModel>,
}

/// A defined `#[pod]` enum or struct referenced by the program's instructions
/// or accounts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DefinedTypeModel {
	Enum(DefinedEnumModel),
	Struct(DefinedStructModel),
}

/// One defined unit enum referenced by the CLI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefinedEnumModel {
	pub snake: String,
	pub pascal: String,
	pub variants: Vec<DefinedEnumVariantModel>,
}

/// One variant of a defined unit enum.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefinedEnumVariantModel {
	pub pascal: String,
	pub snake: String,
	pub kebab: String,
	pub value: u64,
}

/// One defined fixed struct referenced by the CLI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefinedStructModel {
	pub snake: String,
	pub pascal: String,
	/// Populated when this struct is parsed from instruction flags.
	pub arg_fields: Option<Vec<DefinedStructArgField>>,
	/// Populated when this struct is formatted by `fetch`.
	pub fetch_fields: Option<Vec<FieldModel>>,
}

/// One field of a defined struct when parsed from JSON instruction input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefinedStructArgField {
	pub snake: String,
	pub camel: String,
	pub kind: ArgKind,
}

/// One instruction subcommand.
#[derive(Debug, Clone)]
pub struct InstructionModel {
	/// Instruction name in `snake_case`, e.g. `initialize`.
	pub snake: String,
	/// Instruction name in `PascalCase`, e.g. `Initialize`.
	pub pascal: String,
	pub docs: Vec<String>,
	/// Client accounts-struct identifier, e.g. `Initialize`.
	pub accounts_struct: String,
	/// Client instruction-data identifier, e.g. `InitializeInstructionData`.
	pub data_ident: String,
	pub args: Vec<ArgModel>,
	pub accounts: Vec<AccountRefModel>,
	/// The client's compute unit limit constant, e.g.
	/// `INITIALIZE_COMPUTE_UNIT_LIMIT`, when the IDL records a measurement.
	pub compute_unit_limit: Option<String>,
	/// Compact instructions build data via `<Pascal>InstructionPatch` instead of
	/// mutating a fixed `<Pascal>InstructionWireZc` struct in place.
	pub compact: bool,
}

impl InstructionModel {
	/// Whether any argument survives discriminator omission.
	#[must_use]
	pub fn has_data_args(&self) -> bool {
		!self.args.is_empty()
	}
}

/// A typed instruction-argument flag.
#[derive(Debug, Clone)]
pub struct ArgModel {
	/// Argument name in `snake_case`; clap derives the kebab-case flag from it.
	pub snake: String,
	pub docs: Vec<String>,
	pub kind: ArgKind,
}

/// The argument shapes a generated CLI can express as flags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArgKind {
	/// Fixed-width number with its Rust type.
	Number {
		rust_ty: &'static str,
	},
	Bool,
	/// A base58 public key carried in instruction data.
	Pubkey,
	/// A fixed-size byte array rendered from a base58 flag.
	FixedBytes {
		size: usize,
	},
	/// A capacity-bound byte vector rendered from a base58 flag.
	ByteVec {
		capacity: usize,
		prefix_bytes: usize,
	},
	/// A capacity-bound string (`pina::String<capacity>`).
	FixedString {
		capacity: usize,
		prefix_bytes: usize,
	},
	/// A defined unit enum parsed from variant name or integer discriminant.
	Enum {
		snake: String,
		pascal: String,
	},
	/// A defined fixed struct parsed from a JSON object flag.
	Struct {
		snake: String,
		pascal: String,
	},
	/// A fixed-size optional value (`Option<T>`) parsed from JSON (`null` or value).
	Option {
		item: Box<Self>,
		prefix_bytes: usize,
	},
	/// A fixed-size array (`[T; N]`) of non-`u8` items parsed from a JSON array.
	FixedArray {
		item: Box<Self>,
		size: usize,
	},
	/// A length-prefixed vector (`Vec<T, N>`) of non-`u8` items parsed from a JSON array.
	Vec {
		item: Box<Self>,
		capacity: usize,
		prefix_bytes: usize,
	},
}

impl ArgKind {
	/// Whether parsing this argument requires the generated `types` helper module.
	#[must_use]
	pub fn uses_types_module(&self) -> bool {
		matches!(
			self,
			Self::Enum { .. }
				| Self::Struct { .. }
				| Self::Option { .. }
				| Self::FixedArray { .. }
				| Self::Vec { .. }
		)
	}

	fn needs_pina_reexport(&self, pod_mode: bool) -> bool {
		match self {
			Self::ByteVec { .. } | Self::FixedString { .. } | Self::Vec { .. } => true,
			Self::Option { item, prefix_bytes } => {
				pod_mode || *prefix_bytes != 1 || item.needs_pina_reexport(false)
			}
			Self::FixedArray { item, .. } => item.needs_pina_reexport(pod_mode),
			Self::Number { .. }
			| Self::Bool
			| Self::Pubkey
			| Self::FixedBytes { .. }
			| Self::Enum { .. }
			| Self::Struct { .. } => false,
		}
	}

	fn top_level_needs_pina_reexport(&self, compact: bool) -> bool {
		match self {
			Self::Option { item, prefix_bytes } => {
				if compact {
					match item.as_ref() {
						Self::FixedString { capacity: 0, .. }
						| Self::ByteVec { capacity: 0, .. } => false,
						Self::Vec {
							item: elem,
							capacity: 0,
							..
						} => elem.needs_pina_reexport(true),
						Self::FixedArray { .. } | Self::Option { .. } => true,
						_ => *prefix_bytes != 1 || item.needs_pina_reexport(false),
					}
				} else {
					item.needs_pina_reexport(true)
				}
			}
			Self::FixedArray { item, .. } => {
				if compact {
					matches!(item.as_ref(), Self::FixedArray { .. } | Self::Option { .. })
						|| item.needs_pina_reexport(false)
				} else {
					item.needs_pina_reexport(true)
				}
			}
			Self::Vec { item, .. } => item.needs_pina_reexport(true),
			_ => false,
		}
	}
}

/// How a CLI resolves one instruction account.
#[derive(Debug, Clone)]
pub struct AccountRefModel {
	/// Account name in `snake_case`; clap derives the kebab-case flag from it.
	pub snake: String,
	pub docs: Vec<String>,
	pub is_optional: bool,
	pub resolution: Resolution,
}

/// Account resolution strategy.
#[derive(Debug, Clone)]
pub enum Resolution {
	/// A constant address baked into the IDL.
	Constant(String),
	/// A PDA derived from seeds; the flag overrides the derived address.
	Pda { seeds: Vec<SeedModel> },
	/// Defaults to the payer keypair; the flag overrides it.
	Payer,
	/// Always provided through an explicit flag.
	Required,
}

/// One PDA seed expression.
#[derive(Debug, Clone)]
pub enum SeedModel {
	/// A UTF-8 constant seed.
	Utf8(String),
	/// A base58 constant seed.
	ConstPubkey(String),
	/// A little-endian constant number seed.
	ConstNumber { value: i128, rust_ty: &'static str },
	/// A seed taken from a previously resolved account (always a pubkey).
	Account(String),
	/// A seed taken from an instruction argument flag.
	Arg { arg: String, kind: ArgKind },
}

/// One fetchable state account.
#[derive(Debug, Clone)]
pub struct AccountModel {
	/// Account name in `snake_case`, e.g. `counter_state`.
	pub snake: String,
	/// Command name in kebab-case, e.g. `counter-state`.
	pub kebab: String,
	/// Client struct identifier, e.g. `CounterState`.
	pub pascal: String,
	pub docs: Vec<String>,
	/// PDA derivation seeds when the account is a PDA.
	pub seeds: Option<Vec<FetchSeedModel>>,
	/// Data fields rendered by `fetch` output.
	pub fields: Vec<FieldModel>,
	/// Compact accounts decode into `<Pascal>Ref` views instead of `<Pascal>Zc`.
	pub compact: bool,
}

/// One seed of a `fetch` PDA derivation: a fixed constant or a variable flag.
#[derive(Debug, Clone)]
pub struct FetchSeedModel {
	/// Seed name in `snake_case` (also the flag name for variables).
	pub snake: String,
	pub kind: ArgKind,
	/// Fixed constant seeds need no flag.
	pub constant: Option<SeedModel>,
}

/// One account data field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldModel {
	/// Field name in `snake_case`.
	pub snake: String,
	pub kind: FieldKind,
}

/// Accessor shape of one account data field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldKind {
	/// Plain in the zero-copy view (`u8`/`i8`) or pod-wrapped.
	Number {
		plain: bool,
	},
	Bool,
	Pubkey,
	/// Capacity-bound string, accessed through `as_str()`.
	String,
	/// Inline vector; elements are plain for `u8`/`i8`, pod-wrapped otherwise.
	Vec {
		plain_element: bool,
	},
	/// Fixed-size byte array, printed as lowercase hex.
	FixedBytes,
	/// Optional pod value.
	Option,
	/// Optional capacity-bound string.
	OptionString,
	/// Defined unit enum, rendered through `Display` (`to_string()`).
	Enum,
	/// Defined fixed struct, rendered through `crate::types::<snake>_json`.
	Struct {
		snake: String,
	},
	/// Fixed array or `Vec` of non-numeric items (structs, enums, pubkeys, bools).
	ItemList {
		item: Box<Self>,
		dynamic: bool,
	},
	/// Optional non-numeric/non-string item (structs, enums, pubkeys, bools, or
	/// dynamic compact tails).
	OptionItem {
		item: Box<Self>,
		dynamic: bool,
	},
}

/// One program error entry.
#[derive(Debug, Clone)]
pub struct ErrorModel {
	pub pascal: String,
	pub code: u32,
	#[allow(dead_code)] // reserved for future error-decoding surfaces
	pub message: String,
}

impl CliModel {
	/// Extract the CLI model from a Codama root node.
	///
	/// # Errors
	///
	/// Returns an error when the IDL uses argument, account, or seed shapes the
	/// generated CLIs cannot express.
	pub fn from_root(root: &RootNode) -> Result<Self> {
		let program = &root.program;
		let program_camel = program.name.as_ref().to_lower_camel_case();
		let program_snake = program_camel.to_snake_case();
		validate_identifier("program", &program_snake, &program_camel)?;

		let mut resolver = TypeResolver::new(program);

		let instructions = program
			.instructions
			.iter()
			.map(|instruction| instruction_model(instruction, program, &mut resolver))
			.collect::<Result<Vec<_>>>()?;

		let accounts = program
			.accounts
			.iter()
			.map(|account| account_model(account, program, &mut resolver))
			.collect::<Result<Vec<_>>>()?;

		let errors = program.errors.iter().map(error_model).collect::<Vec<_>>();
		let defined_types = resolver.into_defined_types();
		let client_emits_types_mod = program.defined_types.iter().any(|defined| {
			!defined
				.name
				.as_ref()
				.starts_with("pinaPodV1CompactCapacity")
		});
		if !client_emits_types_mod {
			for instruction in &instructions {
				for arg in &instruction.args {
					if arg.kind.top_level_needs_pina_reexport(instruction.compact) {
						return Err(RenderError::UnsupportedIdl {
							context: format!("instruction `{}`", instruction.pascal),
							reason: format!(
								"argument `{}` requires `types::__pina` from a program with \
								 defined types",
								arg.snake
							),
						});
					}
				}
			}
		}

		Ok(Self {
			about: about_for(program),
			docs: program.docs.iter().cloned().collect(),
			bin_name: format!("{}-cli", program_snake.to_kebab_case()),
			package_name: format!("{program_snake}_cli"),
			program_camel,
			program_snake,
			program_address: program.public_key.clone(),
			program_version: program.version.clone(),
			instructions,
			accounts,
			errors,
			defined_types,
		})
	}

	/// Whether the generated CLI needs `src/types.rs` for defined types or JSON
	/// argument parsing.
	#[must_use]
	pub fn needs_types_module(&self) -> bool {
		!self.defined_types.is_empty()
			|| self.instructions.iter().any(|instruction| {
				instruction
					.args
					.iter()
					.any(|arg| arg.kind.uses_types_module())
			})
	}

	/// Whether the program declares at least one command surface.
	#[must_use]
	pub fn has_commands(&self) -> bool {
		!self.instructions.is_empty() || !self.accounts.is_empty()
	}
}

fn about_for(program: &ProgramNode) -> String {
	program
		.docs
		.iter()
		.find(|line| !line.trim().is_empty())
		.map_or_else(
			|| format!("Command-line interface for {}", program.name.as_ref()),
			|line| line.trim_end_matches('.').to_string(),
		)
}

fn instruction_model(
	instruction: &InstructionNode,
	program: &ProgramNode,
	resolver: &mut TypeResolver<'_>,
) -> Result<InstructionModel> {
	let pascal = instruction.name.as_ref().to_upper_camel_case();
	let snake = pascal.to_snake_case();
	validate_identifier(
		&format!("instruction `{}`", instruction.name.as_ref()),
		&snake,
		&pascal,
	)?;
	let context = format!("instruction `{pascal}`");

	let args = instruction
		.arguments
		.iter()
		.filter(|argument| {
			argument.default_value_strategy != Some(DefaultValueStrategy::Omitted)
				|| argument.default_value.is_none()
		})
		.map(|argument| argument_model(argument, &context, resolver))
		.collect::<Result<Vec<_>>>()?;

	let mut accounts = Vec::new();
	for account in &instruction.accounts {
		accounts.push(account_ref_model(
			account, &accounts, &args, program, &context,
		)?);
	}

	let compute_unit_limit = instruction
		.plugins
		.iter()
		.any(|plugin| plugin.name.as_ref() == COMPUTE_UNITS_PLUGIN)
		.then(|| format!("{}_COMPUTE_UNIT_LIMIT", snake.to_uppercase()));

	let compact = instruction
		.arguments
		.iter()
		.any(|argument| is_compact_tail_type(&argument.r#type));

	Ok(InstructionModel {
		data_ident: format!("{pascal}InstructionData"),
		accounts_struct: pascal.clone(),
		pascal,
		snake,
		docs: instruction.docs.iter().cloned().collect(),
		args,
		accounts,
		compute_unit_limit,
		compact,
	})
}

fn is_compact_tail_type(type_node: &TypeNode) -> bool {
	match type_node {
		TypeNode::PreOffset(offset) => is_compact_tail_type(&offset.r#type),
		TypeNode::PostOffset(offset) => is_compact_tail_type(&offset.r#type),
		TypeNode::SizePrefix(prefix) => {
			matches!(
				prefix.r#type.as_ref(),
				TypeNode::String(_) | TypeNode::Bytes(_)
			)
		}
		TypeNode::Array(array) => matches!(array.count.as_ref(), CountNode::Prefixed(_)),
		TypeNode::Option(option) if option.fixed != Some(true) => {
			is_compact_tail_type(&option.item)
		}
		_ => false,
	}
}

fn argument_model(
	argument: &InstructionArgumentNode,
	context: &str,
	resolver: &mut TypeResolver<'_>,
) -> Result<ArgModel> {
	let pascal = argument.name.as_ref().to_upper_camel_case();
	let snake = pascal.to_snake_case();
	validate_identifier(
		&format!("{context} argument `{}`", argument.name.as_ref()),
		&snake,
		&pascal,
	)?;

	let mut visiting = Vec::new();
	let (kind, _) = resolver.arg_kind(&argument.r#type, context, &mut visiting)?;
	Ok(ArgModel {
		kind,
		docs: argument.docs.iter().cloned().collect(),
		snake,
	})
}

fn prefix_size(number: &NumberTypeNode, context: &str, allow_u64: bool) -> Result<usize> {
	little_endian(number, context)?;
	match number.format {
		NumberFormat::U8 => Ok(1),
		NumberFormat::U16 => Ok(2),
		NumberFormat::U32 => Ok(4),
		NumberFormat::U64 if allow_u64 => Ok(8),
		other => Err(unsupported_number(other, context)),
	}
}

fn size_prefix_arg_kind(
	prefix: &SizePrefixTypeNode<TypeNode>,
	fixed_size: Option<usize>,
	context: &str,
) -> Result<ArgKind> {
	let prefix_bytes = prefix_size(prefix.prefix.get_nested_type_node(), context, true)?;
	let capacity = match fixed_size {
		Some(total) => {
			total.checked_sub(prefix_bytes).ok_or_else(|| {
				RenderError::UnsupportedIdl {
					context: context.to_string(),
					reason: "fixed collection size is smaller than its length prefix".to_string(),
				}
			})?
		}
		None => 0,
	};
	match prefix.r#type.as_ref() {
		TypeNode::String(StringTypeNode { .. }) => {
			Ok(ArgKind::FixedString {
				capacity,
				prefix_bytes,
			})
		}
		TypeNode::Bytes(_) => {
			Ok(ArgKind::ByteVec {
				capacity,
				prefix_bytes,
			})
		}
		other => {
			Err(unsupported(
				other,
				context,
				"only UTF-8 size-prefixed strings or bytes",
			))
		}
	}
}

fn fixed_type_node_size(node: &TypeNode) -> Option<usize> {
	match node {
		TypeNode::PreOffset(offset) => fixed_type_node_size(&offset.r#type),
		TypeNode::PostOffset(offset) => fixed_type_node_size(&offset.r#type),
		TypeNode::Number(number) => {
			match number.format {
				NumberFormat::U8 | NumberFormat::I8 => Some(1),
				NumberFormat::U16 | NumberFormat::I16 => Some(2),
				NumberFormat::U32 | NumberFormat::I32 => Some(4),
				_ => Some(8),
			}
		}
		TypeNode::Boolean(_) => Some(1),
		TypeNode::PublicKey(_) => Some(32),
		TypeNode::FixedSize(fixed) => Some(fixed.size),
		TypeNode::Option(option) if option.fixed == Some(true) => {
			let prefix = match option.prefix.get_nested_type_node().format {
				NumberFormat::U8 => 1usize,
				NumberFormat::U16 => 2,
				_ => 4,
			};
			fixed_type_node_size(&option.item).and_then(|size| prefix.checked_add(size))
		}
		TypeNode::Array(array) => {
			match array.count.as_ref() {
				CountNode::Fixed(count) => {
					#[allow(clippy::cast_possible_truncation)]
					let len = count.value as usize;
					fixed_type_node_size(&array.item).and_then(|size| size.checked_mul(len))
				}
				CountNode::Prefixed(_) | CountNode::Remainder(_) => None,
			}
		}
		_ => None,
	}
}

fn little_endian(number: &NumberTypeNode, context: &str) -> Result<()> {
	little_endian_endian(number.endian, context)
}

fn little_endian_endian(endian: Endianness, context: &str) -> Result<()> {
	if matches!(endian, Endianness::Le) {
		Ok(())
	} else {
		Err(RenderError::UnsupportedIdl {
			context: context.to_string(),
			reason: "only little-endian numbers are supported".to_string(),
		})
	}
}

fn number_kind(format: NumberFormat) -> Option<&'static str> {
	match format {
		NumberFormat::U8 => Some("u8"),
		NumberFormat::U16 => Some("u16"),
		NumberFormat::U32 => Some("u32"),
		NumberFormat::U64 => Some("u64"),
		NumberFormat::I8 => Some("i8"),
		NumberFormat::I16 => Some("i16"),
		NumberFormat::I32 => Some("i32"),
		NumberFormat::I64 => Some("i64"),
		NumberFormat::ShortU16
		| NumberFormat::U128
		| NumberFormat::I128
		| NumberFormat::F32
		| NumberFormat::F64 => None,
	}
}

fn unsupported(type_node: &TypeNode, context: &str, reason: &str) -> RenderError {
	RenderError::UnsupportedIdl {
		context: context.to_string(),
		reason: format!("type `{}` is not supported ({reason})", type_node.kind()),
	}
}

fn unsupported_number(format: NumberFormat, context: &str) -> RenderError {
	RenderError::UnsupportedIdl {
		context: context.to_string(),
		reason: format!("number format `{format:?}` is not supported"),
	}
}

fn account_ref_model(
	account: &InstructionAccountNode,
	resolved: &[AccountRefModel],
	args: &[ArgModel],
	program: &ProgramNode,
	context: &str,
) -> Result<AccountRefModel> {
	let snake = account.name.as_ref().to_snake_case();
	validate_identifier(
		&format!("{context} account `{}`", account.name.as_ref()),
		&snake,
		&snake,
	)?;

	let resolution = match account.default_value.as_ref().as_ref() {
		Some(InstructionInputValueNode::PublicKeyValue(PublicKeyValueNode {
			public_key, ..
		})) => Resolution::Constant(public_key.clone()),
		Some(InstructionInputValueNode::PayerValue(_)) => Resolution::Payer,
		Some(InstructionInputValueNode::PdaValue(PdaValueNode { pda, seeds, .. })) => {
			Resolution::Pda {
				seeds: pda_seeds(pda, seeds, resolved, args, program, context)?,
			}
		}
		Some(other) => {
			return Err(RenderError::UnsupportedIdl {
				context: context.to_string(),
				reason: format!(
					"account default `{}` is not supported; use a constant, PDA, or payer default",
					other.kind(),
				),
			});
		}
		None if matches!(account.is_signer, IsSigner::True) => Resolution::Payer,
		None => Resolution::Required,
	};

	Ok(AccountRefModel {
		is_optional: account.is_optional.unwrap_or_default(),
		resolution,
		docs: account.docs.iter().cloned().collect(),
		snake,
	})
}

/// Build the ordered seed list for a PDA default by walking the linked
/// [`PdaNode`] and resolving variable seeds through the provided values.
fn pda_seeds(
	pda: &codama_nodes::PdaValuePda,
	values: &[PdaSeedValueNode],
	resolved: &[AccountRefModel],
	args: &[ArgModel],
	program: &ProgramNode,
	context: &str,
) -> Result<Vec<SeedModel>> {
	let pda_node: &PdaNode = match pda {
		codama_nodes::PdaValuePda::Pda(node) => node,
		codama_nodes::PdaValuePda::PdaLink(link) => {
			program
				.pdas
				.iter()
				.find(|candidate| candidate.name == link.name)
				.ok_or_else(|| {
					RenderError::UnsupportedIdl {
						context: context.to_string(),
						reason: format!("links to missing PDA `{}`", link.name.as_ref()),
					}
				})?
		}
	};

	let mut seeds = Vec::new();
	for seed in &pda_node.seeds {
		match seed {
			PdaSeedNode::Constant(ConstantPdaSeedNode { value, .. }) => {
				seeds.push(constant_seed(value, context)?);
			}
			PdaSeedNode::Variable(VariablePdaSeedNode { name, .. }) => {
				let value = values
					.iter()
					.find(|value| &value.name == name)
					.ok_or_else(|| {
						RenderError::UnsupportedIdl {
							context: context.to_string(),
							reason: format!("PDA seed `{}` has no provided value", name.as_ref()),
						}
					})?;
				seeds.push(seed_model(value, resolved, args, context)?);
			}
		}
	}
	Ok(seeds)
}

/// Map a constant PDA seed value to its rendered form.
fn constant_seed(value: &codama_nodes::ConstantPdaSeedValue, context: &str) -> Result<SeedModel> {
	use codama_nodes::ConstantPdaSeedValue;

	match value {
		ConstantPdaSeedValue::String(StringValueNode { string }) => {
			Ok(SeedModel::Utf8(string.clone()))
		}
		ConstantPdaSeedValue::PublicKey(PublicKeyValueNode { public_key, .. }) => {
			Ok(SeedModel::ConstPubkey(public_key.clone()))
		}
		ConstantPdaSeedValue::Number(NumberValueNode {
			number: Number::UnsignedInteger(value),
		}) => {
			Ok(SeedModel::ConstNumber {
				value: i128::from(*value),
				rust_ty: "u64",
			})
		}
		ConstantPdaSeedValue::Number(NumberValueNode {
			number: Number::SignedInteger(value),
		}) => {
			Ok(SeedModel::ConstNumber {
				value: i128::from(*value),
				rust_ty: "i64",
			})
		}
		other => {
			Err(RenderError::UnsupportedIdl {
				context: context.to_string(),
				reason: format!("constant PDA seed `{}` is not supported", other.kind()),
			})
		}
	}
}

fn seed_model(
	seed: &PdaSeedValueNode,
	resolved: &[AccountRefModel],
	args: &[ArgModel],
	context: &str,
) -> Result<SeedModel> {
	let PdaSeedValueNode { name, value } = seed;
	let seed_name = name.as_ref().to_snake_case();
	validate_identifier(
		&format!("{context} PDA seed `{}`", name.as_ref()),
		&seed_name,
		&seed_name,
	)?;

	match value.as_ref() {
		PdaSeedValueValue::Account(account) => {
			let account_snake = account.name.as_ref().to_snake_case();
			if !resolved
				.iter()
				.any(|resolved| resolved.snake == account_snake)
			{
				return Err(RenderError::UnsupportedIdl {
					context: context.to_string(),
					reason: format!(
						"PDA seed `{seed_name}` depends on account `{account_snake}`, which must \
						 be declared first"
					),
				});
			}
			Ok(SeedModel::Account(account_snake))
		}
		PdaSeedValueValue::Argument(argument) => {
			let arg_snake = argument.name.as_ref().to_snake_case();
			let kind = args
				.iter()
				.find(|arg| arg.snake == arg_snake)
				.map(|arg| arg.kind.clone())
				.filter(|kind| matches!(kind, ArgKind::Pubkey | ArgKind::Number { .. }))
				.ok_or_else(|| {
					RenderError::UnsupportedIdl {
						context: context.to_string(),
						reason: format!(
							"PDA seed `{seed_name}` must reference a pubkey or number argument"
						),
					}
				})?;
			Ok(SeedModel::Arg {
				arg: arg_snake,
				kind,
			})
		}
		PdaSeedValueValue::String(StringValueNode { string }) => {
			Ok(SeedModel::Utf8(string.clone()))
		}
		PdaSeedValueValue::PublicKey(PublicKeyValueNode { public_key, .. }) => {
			Ok(SeedModel::ConstPubkey(public_key.clone()))
		}
		PdaSeedValueValue::Number(NumberValueNode {
			number: Number::UnsignedInteger(value),
		}) => {
			Ok(SeedModel::ConstNumber {
				value: i128::from(*value),
				rust_ty: "u64",
			})
		}
		PdaSeedValueValue::Number(NumberValueNode {
			number: Number::SignedInteger(value),
		}) => {
			Ok(SeedModel::ConstNumber {
				value: i128::from(*value),
				rust_ty: "i64",
			})
		}
		other => {
			Err(RenderError::UnsupportedIdl {
				context: context.to_string(),
				reason: format!(
					"PDA seed `{seed_name}` uses an unsupported `{}` value",
					PdaSeedValueValue::kind(other),
				),
			})
		}
	}
}

fn account_model(
	account: &AccountNode,
	program: &ProgramNode,
	resolver: &mut TypeResolver<'_>,
) -> Result<AccountModel> {
	let pascal = account.name.as_ref().to_upper_camel_case();
	let snake = pascal.to_snake_case();
	validate_identifier(&format!("account `{pascal}`"), &snake, &pascal)?;

	let seeds = account
		.pda
		.as_ref()
		.map(|PdaLinkNode { name, .. }| {
			program
				.pdas
				.iter()
				.find(|pda| pda.name == *name)
				.ok_or_else(|| {
					RenderError::UnsupportedIdl {
						context: format!("account `{pascal}`"),
						reason: format!("links to missing PDA `{}`", name.as_ref()),
					}
				})
				.and_then(|pda| fetch_seeds(pda, &pascal, resolver))
		})
		.transpose()?;

	Ok(AccountModel {
		kebab: snake.to_kebab_case(),
		fields: data_fields(account, &pascal, resolver)?,
		compact: account
			.data
			.get_nested_type_node()
			.fields
			.iter()
			.any(|field| is_compact_tail(&field.r#type)),
		seeds,
		pascal,
		docs: account.docs.iter().cloned().collect(),
		snake,
	})
}

fn fetch_seeds(
	pda: &PdaNode,
	context: &str,
	resolver: &mut TypeResolver<'_>,
) -> Result<Vec<FetchSeedModel>> {
	let mut seeds = Vec::new();
	for seed in &pda.seeds {
		match seed {
			PdaSeedNode::Constant(ConstantPdaSeedNode { value, .. }) => {
				seeds.push(FetchSeedModel {
					snake: String::default(),
					kind: ArgKind::Pubkey,
					constant: Some(constant_seed(value, context)?),
				});
			}
			PdaSeedNode::Variable(VariablePdaSeedNode { name, r#type, .. }) => {
				let mut visiting = Vec::new();
				let (kind, _) = resolver.arg_kind(r#type, context, &mut visiting)?;
				if !matches!(kind, ArgKind::Pubkey | ArgKind::Number { .. }) {
					return Err(RenderError::UnsupportedIdl {
						context: context.to_string(),
						reason: format!(
							"PDA seed `{}` must be a pubkey or number value",
							name.as_ref()
						),
					});
				}
				seeds.push(FetchSeedModel {
					snake: name.as_ref().to_snake_case(),
					kind,
					constant: None,
				});
			}
		}
	}
	Ok(seeds)
}

/// Mirror of the client renderer's compact-tail detection so fetch decodes
/// through the same view type (`<Pascal>Ref`) the client exports.
fn is_compact_tail(type_node: &TypeNode) -> bool {
	fn core(type_node: &TypeNode) -> &TypeNode {
		match type_node {
			TypeNode::PreOffset(offset) => core(&offset.r#type),
			TypeNode::PostOffset(offset) => core(&offset.r#type),
			other => other,
		}
	}

	match core(type_node) {
		TypeNode::Array(array) => {
			matches!(
				array.count.as_ref(),
				CountNode::Prefixed(_) | CountNode::Remainder(_)
			) && !matches!(type_node, TypeNode::FixedSize(_))
		}
		TypeNode::SizePrefix(SizePrefixTypeNode { r#type, .. }) => {
			matches!(
				r#type.as_ref(),
				TypeNode::String(StringTypeNode { .. }) | TypeNode::Bytes(_)
			) && !matches!(type_node, TypeNode::FixedSize(_))
		}
		TypeNode::Option(option) if option.fixed != Some(true) => {
			matches!(option.item.as_ref(), TypeNode::Array(array)
				if matches!(array.count.as_ref(), CountNode::Prefixed(_) | CountNode::Remainder(_)))
				|| matches!(option.item.as_ref(), TypeNode::SizePrefix(SizePrefixTypeNode { r#type, .. })
				if matches!(
					r#type.as_ref(),
					TypeNode::String(StringTypeNode { .. }) | TypeNode::Bytes(_)
				))
		}
		_ => false,
	}
}

fn data_fields(
	account: &AccountNode,
	pascal: &str,
	resolver: &mut TypeResolver<'_>,
) -> Result<Vec<FieldModel>> {
	let context = format!("account `{pascal}`");
	let data_type = account.data.get_nested_type_node();
	let mut visiting = Vec::new();

	data_type
		.fields
		.iter()
		.filter(|field| field.default_value_strategy != Some(DefaultValueStrategy::Omitted))
		.map(|StructFieldTypeNode { name, r#type, .. }| {
			let (kind, _) = resolver.field_kind(r#type, &context, &mut visiting)?;
			Ok(FieldModel {
				snake: name.as_ref().to_snake_case(),
				kind,
			})
		})
		.collect()
}

struct TypeResolver<'a> {
	program: &'a ProgramNode,
	defined: BTreeMap<String, DefinedTypeModel>,
	arg_depths: BTreeMap<String, usize>,
	field_depths: BTreeMap<String, usize>,
}

impl<'a> TypeResolver<'a> {
	fn new(program: &'a ProgramNode) -> Self {
		Self {
			program,
			defined: BTreeMap::new(),
			arg_depths: BTreeMap::new(),
			field_depths: BTreeMap::new(),
		}
	}

	fn into_defined_types(self) -> Vec<DefinedTypeModel> {
		self.defined.into_values().collect()
	}

	fn lookup_defined(
		&self,
		link: &DefinedTypeLinkNode,
		context: &str,
		visiting: &[String],
	) -> Result<&'a DefinedTypeNode> {
		let name = link.name.as_ref();
		if visiting.iter().any(|entry| entry == name) {
			return Err(RenderError::UnsupportedIdl {
				context: context.to_string(),
				reason: format!("defined type `{name}` contains a cyclic reference"),
			});
		}
		if visiting.len() >= MAX_DEFINED_TYPE_DEPTH {
			return Err(RenderError::UnsupportedIdl {
				context: context.to_string(),
				reason: format!(
					"defined type `{name}` exceeds the maximum nesting depth of \
					 {MAX_DEFINED_TYPE_DEPTH}"
				),
			});
		}
		self.program
			.defined_types
			.iter()
			.find(|candidate| candidate.name == link.name)
			.ok_or_else(|| {
				RenderError::UnsupportedIdl {
					context: context.to_string(),
					reason: format!("links to missing defined type `{name}`"),
				}
			})
	}

	fn register_enum(
		&mut self,
		defined: &DefinedTypeNode,
		enum_type: &EnumTypeNode,
		context: &str,
	) -> Result<(String, String)> {
		let pascal = defined.name.as_ref().to_upper_camel_case();
		let snake = pascal.to_snake_case();
		validate_identifier(
			&format!("defined type `{}`", defined.name.as_ref()),
			&snake,
			&pascal,
		)?;

		let number = enum_type.size.get_nested_type_node();
		little_endian(number, context)?;
		if !matches!(
			number.format,
			NumberFormat::U8 | NumberFormat::U16 | NumberFormat::U32 | NumberFormat::U64
		) {
			return Err(unsupported_number(number.format, context));
		}

		if enum_type.variants.is_empty() {
			return Err(RenderError::UnsupportedIdl {
				context: context.to_string(),
				reason: format!("defined enum `{pascal}` must declare at least one unit variant"),
			});
		}

		let mut variants = Vec::with_capacity(enum_type.variants.len());
		for (index, variant) in enum_type.variants.iter().enumerate() {
			let EnumVariantTypeNode::Empty(empty) = variant else {
				return Err(RenderError::UnsupportedIdl {
					context: context.to_string(),
					reason: format!("defined enum `{pascal}` only supports unit variants"),
				});
			};
			let var_pascal = empty.name.as_ref().to_upper_camel_case();
			let var_snake = var_pascal.to_snake_case();
			validate_identifier(
				&format!("defined enum `{pascal}` variant `{}`", empty.name.as_ref()),
				&var_snake,
				&var_pascal,
			)?;
			variants.push(DefinedEnumVariantModel {
				kebab: var_snake.to_kebab_case(),
				pascal: var_pascal,
				snake: var_snake,
				value: empty.discriminator.map_or(index as u64, u64::from),
			});
		}

		self.defined.entry(snake.clone()).or_insert_with(|| {
			DefinedTypeModel::Enum(DefinedEnumModel {
				snake: snake.clone(),
				pascal: pascal.clone(),
				variants,
			})
		});

		Ok((snake, pascal))
	}

	fn resolve_struct_for_arg(
		&mut self,
		defined: &DefinedTypeNode,
		struct_type: &StructTypeNode,
		context: &str,
		visiting: &mut Vec<String>,
	) -> Result<(String, String, usize)> {
		let pascal = defined.name.as_ref().to_upper_camel_case();
		let snake = pascal.to_snake_case();
		validate_identifier(
			&format!("defined type `{}`", defined.name.as_ref()),
			&snake,
			&pascal,
		)?;

		if let Some(&sub_depth) = self.arg_depths.get(&snake) {
			if visiting.len() + sub_depth > MAX_DEFINED_TYPE_DEPTH {
				return Err(RenderError::UnsupportedIdl {
					context: context.to_string(),
					reason: format!(
						"defined type `{}` exceeds the maximum nesting depth of \
						 {MAX_DEFINED_TYPE_DEPTH}",
						defined.name.as_ref(),
					),
				});
			}
			return Ok((snake, pascal, sub_depth));
		}

		let mut fields = Vec::with_capacity(struct_type.fields.len());
		let mut max_depth = 0usize;
		for field in &struct_type.fields {
			let field_pascal = field.name.as_ref().to_upper_camel_case();
			let field_snake = field_pascal.to_snake_case();
			let field_camel = field.name.as_ref().to_lower_camel_case();
			validate_identifier(
				&format!("defined struct `{pascal}` field `{}`", field.name.as_ref()),
				&field_snake,
				&field_pascal,
			)?;
			let field_context = format!("defined struct `{pascal}` field `{field_snake}`");
			let (kind, field_depth) = self.arg_kind(&field.r#type, &field_context, visiting)?;
			max_depth = max_depth.max(field_depth);
			fields.push(DefinedStructArgField {
				snake: field_snake,
				camel: field_camel,
				kind,
			});
		}

		self.defined.insert(
			snake.clone(),
			DefinedTypeModel::Struct(DefinedStructModel {
				snake: snake.clone(),
				pascal: pascal.clone(),
				arg_fields: Some(fields),
				fetch_fields: None,
			}),
		);
		self.arg_depths.insert(snake.clone(), max_depth);

		Ok((snake, pascal, max_depth))
	}

	fn resolve_struct_for_field(
		&mut self,
		defined: &DefinedTypeNode,
		struct_type: &StructTypeNode,
		context: &str,
		visiting: &mut Vec<String>,
	) -> Result<(String, usize)> {
		let pascal = defined.name.as_ref().to_upper_camel_case();
		let snake = pascal.to_snake_case();
		validate_identifier(
			&format!("defined type `{}`", defined.name.as_ref()),
			&snake,
			&pascal,
		)?;

		if let Some(&sub_depth) = self.field_depths.get(&snake) {
			if visiting.len() + sub_depth > MAX_DEFINED_TYPE_DEPTH {
				return Err(RenderError::UnsupportedIdl {
					context: context.to_string(),
					reason: format!(
						"defined type `{}` exceeds the maximum nesting depth of \
						 {MAX_DEFINED_TYPE_DEPTH}",
						defined.name.as_ref(),
					),
				});
			}
			return Ok((snake, sub_depth));
		}

		let mut fields = Vec::with_capacity(struct_type.fields.len());
		let mut max_depth = 0usize;
		for field in &struct_type.fields {
			let field_pascal = field.name.as_ref().to_upper_camel_case();
			let field_snake = field_pascal.to_snake_case();
			validate_identifier(
				&format!("defined struct `{pascal}` field `{}`", field.name.as_ref()),
				&field_snake,
				&field_pascal,
			)?;
			let field_context = format!("defined struct `{pascal}` field `{field_snake}`");
			let (kind, field_depth) = self.field_kind(&field.r#type, &field_context, visiting)?;
			max_depth = max_depth.max(field_depth);
			fields.push(FieldModel {
				snake: field_snake,
				kind,
			});
		}

		match self.defined.get_mut(&snake) {
			Some(DefinedTypeModel::Struct(model)) => {
				model.fetch_fields = Some(fields);
			}
			_ => {
				self.defined.insert(
					snake.clone(),
					DefinedTypeModel::Struct(DefinedStructModel {
						snake: snake.clone(),
						pascal: pascal.clone(),
						arg_fields: None,
						fetch_fields: Some(fields),
					}),
				);
			}
		}
		self.field_depths.insert(snake.clone(), max_depth);

		Ok((snake, max_depth))
	}

	fn arg_kind(
		&mut self,
		type_node: &TypeNode,
		context: &str,
		visiting: &mut Vec<String>,
	) -> Result<(ArgKind, usize)> {
		match type_node {
			TypeNode::PreOffset(offset) => self.arg_kind(&offset.r#type, context, visiting),
			TypeNode::PostOffset(offset) => self.arg_kind(&offset.r#type, context, visiting),
			TypeNode::Number(number) => {
				little_endian(number, context).and_then(|()| {
					number_kind(number.format)
						.map(|rust_ty| (ArgKind::Number { rust_ty }, 0))
						.ok_or_else(|| unsupported_number(number.format, context))
				})
			}
			TypeNode::Boolean(_) => Ok((ArgKind::Bool, 0)),
			TypeNode::PublicKey(_) => Ok((ArgKind::Pubkey, 0)),
			TypeNode::SizePrefix(prefix) => {
				size_prefix_arg_kind(prefix, None, context).map(|kind| (kind, 0))
			}
			TypeNode::Array(array) => {
				self.array_arg_kind(array, None, type_node, context, visiting)
			}
			TypeNode::Option(option) => {
				let prefix_bytes =
					prefix_size(option.prefix.get_nested_type_node(), context, false)?;
				let (inner, depth) = self.arg_kind(&option.item, context, visiting)?;
				Ok((
					ArgKind::Option {
						item: Box::new(inner),
						prefix_bytes,
					},
					depth,
				))
			}
			TypeNode::Link(link) => self.link_arg_kind(link, context, visiting),
			TypeNode::FixedSize(fixed_size) => {
				match fixed_size.r#type.as_ref() {
					TypeNode::Bytes(_) => {
						Ok((
							ArgKind::FixedBytes {
								size: fixed_size.size,
							},
							0,
						))
					}
					TypeNode::SizePrefix(prefix) => {
						size_prefix_arg_kind(prefix, Some(fixed_size.size), context)
							.map(|kind| (kind, 0))
					}
					TypeNode::Array(array) => {
						self.array_arg_kind(
							array,
							Some(fixed_size.size),
							type_node,
							context,
							visiting,
						)
					}
					TypeNode::Link(link) => self.link_arg_kind(link, context, visiting),
					other => {
						Err(unsupported(
							other,
							context,
							"bytes, size-prefixed strings or bytes, arrays, or defined types",
						))
					}
				}
			}
			other => {
				Err(unsupported(
					other,
					context,
					"numbers, booleans, pubkeys, fixed bytes, fixed strings, options, arrays, or \
					 defined types",
				))
			}
		}
	}

	fn link_arg_kind(
		&mut self,
		link: &DefinedTypeLinkNode,
		context: &str,
		visiting: &mut Vec<String>,
	) -> Result<(ArgKind, usize)> {
		let defined = self.lookup_defined(link, context, visiting)?;
		visiting.push(defined.name.as_ref().to_string());
		let result = match defined.r#type.as_ref() {
			TypeNode::Enum(enum_type) => {
				let (snake, pascal) = self.register_enum(defined, enum_type, context)?;
				Ok((ArgKind::Enum { snake, pascal }, 1))
			}
			TypeNode::Struct(struct_type) => {
				let (snake, pascal, sub_depth) =
					self.resolve_struct_for_arg(defined, struct_type, context, visiting)?;
				Ok((ArgKind::Struct { snake, pascal }, 1 + sub_depth))
			}
			other => {
				let (kind, sub_depth) = self.arg_kind(other, context, visiting)?;
				Ok((kind, 1 + sub_depth))
			}
		};
		visiting.pop();
		result
	}

	fn array_arg_kind(
		&mut self,
		array: &codama_nodes::ArrayTypeNode,
		fixed_size: Option<usize>,
		type_node: &TypeNode,
		context: &str,
		visiting: &mut Vec<String>,
	) -> Result<(ArgKind, usize)> {
		if let TypeNode::Number(NumberTypeNode {
			format: NumberFormat::U8,
			endian,
			..
		}) = array.item.as_ref()
		{
			little_endian_endian(*endian, context)?;
			return match array.count.as_ref() {
				CountNode::Fixed(count) => {
					#[allow(clippy::cast_possible_truncation)]
					let size = count.value as usize;
					Ok((ArgKind::FixedBytes { size }, 0))
				}
				CountNode::Prefixed(count) => {
					let prefix_bytes =
						prefix_size(count.prefix.get_nested_type_node(), context, true)?;
					let capacity = match fixed_size {
						Some(total) => {
							total.checked_sub(prefix_bytes).ok_or_else(|| {
								RenderError::UnsupportedIdl {
									context: context.to_string(),
									reason: "fixed collection size is smaller than its length \
										         prefix"
										.to_string(),
								}
							})?
						}
						None => 0,
					};
					Ok((
						ArgKind::ByteVec {
							capacity,
							prefix_bytes,
						},
						0,
					))
				}
				CountNode::Remainder(_) => {
					Err(unsupported(type_node, context, "a bounded item count"))
				}
			};
		}

		let (item, depth) = self.arg_kind(&array.item, context, visiting)?;
		match array.count.as_ref() {
			CountNode::Fixed(count) => {
				#[allow(clippy::cast_possible_truncation)]
				let size = count.value as usize;
				Ok((
					ArgKind::FixedArray {
						item: Box::new(item),
						size,
					},
					depth,
				))
			}
			CountNode::Prefixed(count) => {
				let prefix_bytes = prefix_size(count.prefix.get_nested_type_node(), context, true)?;
				let capacity = match fixed_size {
					Some(total) => {
						let payload = total.checked_sub(prefix_bytes).ok_or_else(|| {
							RenderError::UnsupportedIdl {
								context: context.to_string(),
								reason: "fixed collection size is smaller than its length prefix"
									.to_string(),
							}
						})?;
						let item_size = fixed_type_node_size(&array.item).ok_or_else(|| {
							RenderError::UnsupportedIdl {
								context: context.to_string(),
								reason: "cannot determine fixed element byte size for PodVec"
									.to_string(),
							}
						})?;
						if item_size == 0 || payload % item_size != 0 {
							return Err(RenderError::UnsupportedIdl {
								context: context.to_string(),
								reason: "fixed PodVec size is not an exact number of elements"
									.to_string(),
							});
						}
						payload / item_size
					}
					None => 0,
				};
				Ok((
					ArgKind::Vec {
						item: Box::new(item),
						capacity,
						prefix_bytes,
					},
					depth,
				))
			}
			CountNode::Remainder(_) => Err(unsupported(type_node, context, "a bounded item count")),
		}
	}

	fn field_kind(
		&mut self,
		type_node: &TypeNode,
		context: &str,
		visiting: &mut Vec<String>,
	) -> Result<(FieldKind, usize)> {
		match type_node {
			TypeNode::PreOffset(offset) => self.field_kind(&offset.r#type, context, visiting),
			TypeNode::PostOffset(offset) => self.field_kind(&offset.r#type, context, visiting),
			TypeNode::SizePrefix(SizePrefixTypeNode { r#type, .. }) => {
				match r#type.as_ref() {
					TypeNode::String(StringTypeNode { .. }) => Ok((FieldKind::String, 0)),
					TypeNode::Bytes(_) => {
						Ok((
							FieldKind::Vec {
								plain_element: true,
							},
							0,
						))
					}
					other => {
						Err(unsupported(
							other,
							context,
							"only UTF-8 size-prefixed strings or bytes",
						))
					}
				}
			}
			TypeNode::Number(number) => {
				little_endian(number, context).and_then(|()| {
					number_kind(number.format)
						.map(|rust_ty| {
							(
								FieldKind::Number {
									plain: matches!(rust_ty, "u8" | "i8"),
								},
								0,
							)
						})
						.ok_or_else(|| unsupported_number(number.format, context))
				})
			}
			TypeNode::Boolean(_) => Ok((FieldKind::Bool, 0)),
			TypeNode::PublicKey(_) => Ok((FieldKind::Pubkey, 0)),
			TypeNode::Link(link) => self.link_field_kind(link, context, visiting),
			TypeNode::FixedSize(fixed_size) => {
				match fixed_size.r#type.as_ref() {
					TypeNode::Bytes(_) => Ok((FieldKind::FixedBytes, 0)),
					TypeNode::SizePrefix(SizePrefixTypeNode { r#type, .. }) => {
						match r#type.as_ref() {
							TypeNode::String(StringTypeNode { .. }) => Ok((FieldKind::String, 0)),
							TypeNode::Bytes(_) => {
								Ok((
									FieldKind::Vec {
										plain_element: true,
									},
									0,
								))
							}
							other => {
								Err(unsupported(
									other,
									context,
									"only UTF-8 size-prefixed strings or bytes",
								))
							}
						}
					}
					TypeNode::Array(array) => {
						self.array_field_kind(array, type_node, context, visiting)
					}
					TypeNode::Link(link) => self.link_field_kind(link, context, visiting),
					other => {
						Err(unsupported(
							other,
							context,
							"only strings, bytes, vectors, or defined types",
						))
					}
				}
			}
			TypeNode::Option(option) => {
				let dynamic = option.fixed != Some(true) && is_compact_tail(&option.item);
				let item_inner = match option.item.as_ref() {
					TypeNode::PreOffset(offset) => offset.r#type.as_ref(),
					other => other,
				};
				match item_inner {
					TypeNode::Number(NumberTypeNode { format, endian, .. }) => {
						little_endian_endian(*endian, context)?;
						let rust_ty = number_kind(*format)
							.ok_or_else(|| unsupported_number(*format, context))?;
						if matches!(rust_ty, "u8" | "i8") {
							Ok((
								FieldKind::OptionItem {
									item: Box::new(FieldKind::Number { plain: true }),
									dynamic: false,
								},
								0,
							))
						} else {
							Ok((FieldKind::Option, 0))
						}
					}
					TypeNode::SizePrefix(SizePrefixTypeNode { r#type, .. })
						if matches!(r#type.as_ref(), TypeNode::String(StringTypeNode { .. })) =>
					{
						Ok((FieldKind::OptionString, 0))
					}
					other => {
						let (inner, depth) = self.field_kind(other, context, visiting)?;
						Ok((
							FieldKind::OptionItem {
								item: Box::new(inner),
								dynamic,
							},
							depth,
						))
					}
				}
			}
			TypeNode::Array(array) => self.array_field_kind(array, type_node, context, visiting),
			other => {
				Err(unsupported(
					other,
					context,
					"numbers, booleans, pubkeys, strings, options, vectors, or defined types",
				))
			}
		}
	}

	fn link_field_kind(
		&mut self,
		link: &DefinedTypeLinkNode,
		context: &str,
		visiting: &mut Vec<String>,
	) -> Result<(FieldKind, usize)> {
		let defined = self.lookup_defined(link, context, visiting)?;
		visiting.push(defined.name.as_ref().to_string());
		let result = match defined.r#type.as_ref() {
			TypeNode::Enum(enum_type) => {
				let _ = self.register_enum(defined, enum_type, context)?;
				Ok((FieldKind::Enum, 1))
			}
			TypeNode::Struct(struct_type) => {
				let (snake, sub_depth) =
					self.resolve_struct_for_field(defined, struct_type, context, visiting)?;
				Ok((FieldKind::Struct { snake }, 1 + sub_depth))
			}
			other => {
				let (kind, sub_depth) = self.field_kind(other, context, visiting)?;
				Ok((kind, 1 + sub_depth))
			}
		};
		visiting.pop();
		result
	}

	fn array_field_kind(
		&mut self,
		array: &codama_nodes::ArrayTypeNode,
		type_node: &TypeNode,
		context: &str,
		visiting: &mut Vec<String>,
	) -> Result<(FieldKind, usize)> {
		if !matches!(
			array.count.as_ref(),
			CountNode::Fixed(_) | CountNode::Prefixed(_)
		) {
			return Err(unsupported(type_node, context, "a bounded item count"));
		}
		if let TypeNode::Number(NumberTypeNode { format, endian, .. }) = array.item.as_ref() {
			little_endian_endian(*endian, context)?;
			let rust_ty =
				number_kind(*format).ok_or_else(|| unsupported_number(*format, context))?;
			return Ok((
				FieldKind::Vec {
					plain_element: matches!(rust_ty, "u8" | "i8"),
				},
				0,
			));
		}
		let (item, depth) = self.field_kind(&array.item, context, visiting)?;
		let dynamic = matches!(array.count.as_ref(), CountNode::Prefixed(_))
			&& !matches!(type_node, TypeNode::FixedSize(_));
		Ok((
			FieldKind::ItemList {
				item: Box::new(item),
				dynamic,
			},
			depth,
		))
	}
}

fn error_model(error: &ErrorNode) -> ErrorModel {
	ErrorModel {
		pascal: error.name.as_ref().to_upper_camel_case(),
		code: error.code,
		message: error.message.clone(),
	}
}

/// Rust keywords that cannot be emitted as bare identifiers.
const RUST_KEYWORDS: &[&str] = &[
	"as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern",
	"false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub",
	"ref", "return", "self", "static", "struct", "super", "trait", "true", "type", "unsafe", "use",
	"where", "while", "abstract", "become", "box", "do", "final", "macro", "override", "priv",
	"try", "typeof", "unsized", "virtual", "yield", "gen",
];

/// Reject IDL names that would not emit as valid Rust identifiers.
///
/// Codama names only get case conversion, so a hostile or unusual name
/// (`match`, `3addr`, an empty string) would otherwise generate code that
/// fails to compile instead of a clear renderer error.
fn validate_identifier(context: &str, snake: &str, pascal: &str) -> Result<()> {
	let invalid = |reason: String| {
		RenderError::UnsupportedIdl {
			context: context.to_string(),
			reason,
		}
	};

	let starts_validly = snake
		.chars()
		.next()
		.is_some_and(|character| character.is_ascii_alphabetic() || character == '_');
	if !starts_validly {
		return Err(invalid(format!(
			"name converts to the invalid identifier `{snake}`; identifiers must start with an \
			 ASCII letter or underscore"
		)));
	}
	if !snake
		.chars()
		.all(|character| character.is_ascii_alphanumeric() || character == '_')
	{
		return Err(invalid(format!(
			"name converts to the invalid identifier `{snake}`; only ASCII letters, digits, and \
			 underscores are supported"
		)));
	}
	if RUST_KEYWORDS.contains(&snake) {
		return Err(invalid(format!(
			"name converts to the Rust keyword `{snake}`"
		)));
	}
	if pascal == "Self" {
		return Err(invalid(
			"name converts to the reserved Rust type name `Self`".to_string(),
		));
	}
	Ok(())
}

#[cfg(test)]
mod tests {
	use codama_nodes::BooleanValueNode;
	use codama_nodes::ConstantPdaSeedValue;

	use super::constant_seed;

	/// A constant seed the CLI cannot express must fail with its node kind
	/// named, not render a silently wrong seed.
	#[test]
	fn constant_seed_rejects_unsupported_value_kinds() {
		let error = constant_seed(
			&ConstantPdaSeedValue::Boolean(BooleanValueNode { boolean: true }),
			"journal pda seed",
		)
		.unwrap_err();

		assert!(
			error
				.to_string()
				.contains("constant PDA seed `booleanValueNode` is not supported"),
			"unexpected error: {error}"
		);
	}
}
