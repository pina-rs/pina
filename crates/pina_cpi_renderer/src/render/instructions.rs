//! Per-instruction CPI builder pages.

use std::fmt::Write;

use codama_nodes::InstructionAccountNode;
use codama_nodes::InstructionArgumentNode;
use codama_nodes::InstructionNode;
use codama_nodes::IsSigner;
use codama_nodes::OptionalAccountStrategy;
use heck::ToSnakeCase;

use super::args::RenderedArgument;
use super::discriminator::render_constant_discriminator;
use super::helpers::pascal;
use super::helpers::render_doc;
use super::helpers::render_docs;
use super::helpers::rust_identifier;
use super::helpers::snake;
use super::wire::TypeIndex;
use crate::error::RenderError;
use crate::error::Result;

fn push_lines(out: &mut String, lines: impl IntoIterator<Item = impl AsRef<str>>) {
	for line in lines {
		out.push_str(line.as_ref());
		out.push('\n');
	}
}

pub(crate) fn render_instructions_mod(rendered: &[String], skipped: &[(String, String)]) -> String {
	let mut out = String::new();

	// A skipped instruction is absent from the client, so the reason is
	// recorded here where a reviewer of the generated crate sees it first.
	for (name, reason) in skipped {
		let _ = writeln!(
			out,
			"// Skipped `{name}`: {}",
			reason.replace('\n', "\n// ")
		);
	}
	if !skipped.is_empty() {
		out.push('\n');
	}

	for name in rendered {
		let _ = writeln!(out, "pub(crate) mod r#{name};");
	}

	out.push('\n');

	for name in rendered {
		let _ = writeln!(out, "pub use self::r#{name}::*;");
	}

	out.pop();
	out
}

/// Renders one instruction page.
///
/// Arguments first try the terse fixed-layout renderer. Anything it rejects is
/// re-planned through [`super::wire`], which knows how to encode `definedTypes`
/// references, structs, enums, options, and length-prefixed collections. A
/// wire plan that is genuinely variable-length switches the instruction to a
/// caller-buffer encoder, so the CPI still runs without an allocator.
pub(crate) fn render_instruction_page(
	instruction: &InstructionNode,
	types: &mut TypeIndex,
) -> Result<String> {
	let snake_name = snake(instruction.name.as_ref());
	let struct_name = pascal(instruction.name.as_ref());
	let ix_name = format!("{struct_name}Ix");
	let context = format!("instruction `{struct_name}`");
	let discriminator = render_constant_discriminator(
		&snake_name,
		&instruction.discriminators,
		&instruction.arguments,
		&context,
	)?;

	let arguments = render_arguments(
		instruction.name.as_ref(),
		&instruction.arguments,
		types,
		&context,
	)?;
	let accounts = render_accounts(instruction, &context)?;
	let variable = arguments.iter().any(|argument| argument.variable);
	// `definedTypes` arguments write through a cursor; instructions whose
	// arguments are all fixed-layout keep their literal per-argument offsets,
	// which keeps previously generated clients byte-identical.
	let planned = arguments.iter().any(|argument| argument.planned);
	let disc_len = discriminator.bytes.len();
	// Saturating so an unbounded length prefix (whose declared maximum is
	// `usize::MAX`) reports a ceiling instead of overflowing. A variable
	// instruction sizes its buffer from this ceiling.
	let wire_size = arguments.iter().fold(disc_len, |total, argument| {
		total.saturating_add(argument.wire_size)
	});
	let has_accounts = !accounts.is_empty();
	let has_addresses = arguments
		.iter()
		.any(|argument| argument.rust_type.contains("Address"));
	let has_borrowed_arguments = arguments.iter().any(|argument| argument.borrows);
	let ix_generics = lifetime_generics(false, has_borrowed_arguments);
	let struct_generics = lifetime_generics(has_accounts, has_borrowed_arguments);

	let mut out = String::from("#![allow(rustdoc::broken_intra_doc_links)]\n\n");
	if has_accounts {
		out.push_str("use pina::AccountView;\n");
	}
	if has_addresses {
		out.push_str("use pina::Address;\n");
	}
	out.push_str(
		"use pina::CpiContext;\nuse pina::CpiHandle;\nuse pina::ProgramResult;\nuse \
		 pina::ProgramError;\nuse pina::Signer;\n\nuse crate::ProgramAccount;\n\n",
	);
	if planned {
		// Generated argument types live in a sibling module, which only
		// carries content once an argument references the IDL's `definedTypes`.
		out.push_str("#[allow(unused_imports)]\nuse crate::generated_types::*;\n\n");
	}

	push_lines(&mut out, render_docs(&instruction.docs, 0));
	let _ = writeln!(
		out,
		"/// CPI call for the `{snake_name}` instruction.\n#[derive(Clone, Copy, \
		 Debug)]\n#[must_use = \"the CPI has no effect until invoke or invoke_signed is \
		 called\"]\npub struct {struct_name}{struct_generics} {{"
	);
	for (index, account) in accounts.iter().enumerate() {
		if index > 0 {
			out.push('\n');
		}
		push_lines(&mut out, &account.docs);
		let _ = writeln!(out, "\tpub {}: {},", account.field, account.rust_type());
	}
	if has_accounts {
		out.push('\n');
	}
	let instruction_derives = if arguments.is_empty() {
		"#[derive(Clone, Copy, Debug, Default)]"
	} else {
		"#[derive(Clone, Copy, Debug)]"
	};
	let _ = writeln!(
		out,
		"\t/// Instruction arguments encoded and sent as CPI data for `{snake_name}`.\n\tpub ix: \
		 {ix_name}{ix_generics},\n}}\n\n/// Instruction arguments for the `{snake_name}` CPI \
		 call.\n{instruction_derives}"
	);
	if arguments.is_empty() {
		let _ = writeln!(out, "pub struct {ix_name};\n");
	} else {
		let _ = writeln!(out, "pub struct {ix_name}{ix_generics} {{");
		for (index, argument) in arguments.iter().enumerate() {
			if index > 0 {
				out.push('\n');
			}
			push_lines(&mut out, &argument.docs);
			let _ = writeln!(out, "\tpub {}: {},", argument.field, argument.rust_type);
		}
		out.push_str("}\n\n");
	}

	let ix_impl = impl_header(&ix_name, false, has_borrowed_arguments);
	let _ = writeln!(
		out,
		"{ix_impl} {{\n\t/// Number of bytes in the encoded instruction, including its \
		 discriminator."
	);
	if variable {
		let _ = writeln!(
			out,
			"\t/// Largest encoded instruction length, including its discriminator.\n\tpub const \
			 MAX_DATA_LEN: usize = {wire_size};\n\n\t/// Encodes the discriminator and arguments \
			 into `buffer`, returning the bytes written.\n\t///\n\t/// The caller owns the buffer \
			 because these arguments carry caller-supplied \
			 lengths.\n\t#[inline(always)]\n\t#[allow(clippy::needless_borrow)]\n\tpub fn \
			 encode_into(&self, buffer: &mut [u8]) -> Result<usize, ProgramError> {{\n\t\tlet \
			 data = buffer;\n\t\tlet mut offset = 0usize;\n\t\tif offset + {disc_len} > \
			 data.len() {{\n\t\t\treturn \
			 Err(ProgramError::InvalidInstructionData);\n\t\t}}\n\t\tdata[offset..offset + \
			 {disc_len}].copy_from_slice(&{});\n\t\toffset += {disc_len};",
			discriminator.name
		);
		for argument in &arguments {
			let _ = writeln!(out, "{}", render_argument_write(argument));
		}
		out.push_str("\n\t\tOk(offset)\n\t}\n}\n\n");
	} else {
		let _ = writeln!(
			out,
			"\tpub const LEN: usize = {wire_size};\n\n\t/// Encodes the discriminator and \
			 instruction arguments for CPI.\n\t#[inline(always)]\n\tpub fn to_bytes(&self) -> \
			 Result<[u8; {wire_size}], ProgramError> {{\n\t\tlet mut data = [0u8; \
			 {wire_size}];\n\t\tdata[..{disc_len}].copy_from_slice(&{});",
			discriminator.name
		);
		if planned {
			// A planned argument writes through a cursor, so every argument
			// shares it and advances it by its own width.
			let _ = writeln!(
				out,
				"\t\t#[allow(unused_mut, unused_variables)]\n\t\tlet mut offset = \
				 {disc_len}usize;"
			);
			for argument in &arguments {
				let _ = writeln!(out, "{}", render_argument_write(argument));
			}
		} else {
			let mut offset = disc_len;
			for argument in &arguments {
				let _ = writeln!(out, "{}", render_argument_write_at(argument, offset));
				offset += argument.wire_size;
			}
		}
		out.push_str("\n\t\tOk(data)\n\t}\n}\n\n");
	}

	let builder_impl = impl_header(&struct_name, has_accounts, has_borrowed_arguments);
	let _ = writeln!(
		out,
		"{builder_impl} {{\n\t/// Invokes the instruction with no PDA seeds."
	);
	if variable {
		out.push_str(
			"\t///\n\t/// `buffer` receives the encoded instruction data and must be at least \
			 [`Self::MAX_DATA_LEN`] bytes.\n\t#[inline(always)]\n\tpub fn invoke(\n\t\t&self,\n\t\t\
			 program: &ProgramAccount<'_>,\n\t\tbuffer: &mut [u8],\n\t) -> ProgramResult \
			 {\n\t\tself.invoke_signed(program, &[], buffer)\n\t}\n\n\t/// Invokes the \
			 instruction, signing with the provided PDA seeds.\n\t#[inline(always)]\n\tpub fn \
			 invoke_signed(\n\t\t&self,\n\t\tprogram: &ProgramAccount<'_>,\n\t\tsigners: \
			 &[Signer<'_, '_>],\n\t\tbuffer: &mut [u8],\n\t) -> ProgramResult {\n",
		);
	} else {
		out.push_str(
			"\t#[inline(always)]\n\tpub fn invoke(&self, program: &ProgramAccount<'_>) -> \
			 ProgramResult {\n\t\tself.invoke_signed(program, &[])\n\t}\n\n\t/// Invokes the \
			 instruction, signing with the provided PDA seeds.\n\t#[inline(always)]\n\tpub fn \
			 invoke_signed(\n\t\t&self,\n\t\tprogram: &ProgramAccount<'_>,\n\t\tsigners: \
			 &[Signer<'_, '_>],\n\t) -> ProgramResult {\n",
		);
	}
	write_account_handles(&mut out, &accounts);
	if variable {
		out.push_str(
			"\t\tlet len = self.ix.encode_into(buffer)?;\n\t\tlet context = \
			 CpiContext::new(*program, accounts);\n\n\t\tcontext.invoke_signed(&buffer[..len], \
			 signers)\n\t}\n}\n\n",
		);
	} else {
		out.push_str(
			"\t\tlet data = self.ix.to_bytes()?;\n\t\tlet context = CpiContext::new(*program, \
			 accounts);\n\n\t\tcontext.invoke_signed(&data, signers)\n\t}\n}\n\n",
		);
	}
	let _ = write!(
		out,
		"const {}: [u8; {disc_len}] = {:?};",
		discriminator.name, discriminator.bytes
	);

	Ok(out)
}

fn lifetime_generics(has_accounts: bool, has_arguments: bool) -> &'static str {
	match (has_accounts, has_arguments) {
		(false, false) => "",
		(true, false) => "<'account>",
		(false, true) => "<'argument>",
		(true, true) => "<'account, 'argument>",
	}
}

fn impl_header(name: &str, has_accounts: bool, has_arguments: bool) -> String {
	let generics = lifetime_generics(has_accounts, has_arguments);
	if generics.is_empty() {
		format!("impl {name}")
	} else {
		format!("impl{generics} {name}{generics}")
	}
}

fn write_account_handles(out: &mut String, accounts: &[RenderedAccount]) {
	let _ = writeln!(
		out,
		"\t\tlet accounts: [CpiHandle<'_>; {}] = [",
		accounts.len()
	);
	for account in accounts {
		account.write_handle(out);
	}
	out.push_str("\t\t];\n");
}

struct RenderedAccount {
	field: String,
	is_writable: bool,
	is_optional: bool,
	is_signer: IsSigner,
	docs: Vec<String>,
}

impl RenderedAccount {
	fn rust_type(&self) -> &'static str {
		match (self.is_optional, self.is_signer == IsSigner::Either) {
			(true, true) => "Option<(&'account AccountView, bool)>",
			(true, false) => "Option<&'account AccountView>",
			(false, true) => "(&'account AccountView, bool)",
			(false, false) => "&'account AccountView",
		}
	}

	fn write_handle(&self, out: &mut String) {
		let field = &self.field;
		match (self.is_optional, self.is_signer) {
			(true, IsSigner::Either) => {
				let _ = writeln!(
					out,
					"\t\t\tmatch self.{field} {{\n\t\t\t\tSome((account, true)) => \
					 {},\n\t\t\t\tSome((account, false)) => {},\n\t\t\t\tNone => \
					 CpiHandle::readonly(program.account()),\n\t\t\t}},",
					self.constructor("account", true),
					self.constructor("account", false)
				);
			}
			(true, signer) => {
				let _ = writeln!(
					out,
					"\t\t\tmatch self.{field} {{\n\t\t\t\tSome(account) => {},\n\t\t\t\tNone => \
					 CpiHandle::readonly(program.account()),\n\t\t\t}},",
					self.constructor("account", signer == IsSigner::True)
				);
			}
			(false, IsSigner::Either) => {
				let _ = writeln!(
					out,
					"\t\t\tmatch self.{field} {{\n\t\t\t\t(account, true) => {},\n\t\t\t\t\
					 (account, false) => {},\n\t\t\t}},",
					self.constructor("account", true),
					self.constructor("account", false)
				);
			}
			(false, signer) => {
				let _ = writeln!(
					out,
					"\t\t\t{},",
					self.constructor(&format!("self.{field}"), signer == IsSigner::True)
				);
			}
		}
	}

	fn constructor(&self, account: &str, is_signer: bool) -> String {
		let constructor = match (self.is_writable, is_signer) {
			(true, true) => "writable_signer",
			(true, false) => "writable",
			(false, true) => "readonly_signer",
			(false, false) => "readonly",
		};
		let suffix = if self.is_writable { "?" } else { "" };

		format!("CpiHandle::{constructor}({account}){suffix}")
	}
}

/// Renders the CPI account list.
///
/// Under Anchor's `omitted` strategy an absent optional account is dropped from
/// the account list entirely rather than replaced by a placeholder. The
/// generated handle set is a fixed-size `[CpiHandle; N]` array — the crate is
/// `no_std`, so there is no allocation to shorten a list with — and every
/// account slot has to be filled. Dropping an account is therefore impossible
/// without silently shifting the accounts after it, so the strategy is
/// rejected with the instruction named; regenerate against an IDL using the
/// `programId` strategy, whose absent accounts the renderer can represent.
fn render_accounts(instruction: &InstructionNode, context: &str) -> Result<Vec<RenderedAccount>> {
	if instruction.optional_account_strategy.unwrap_or_default() == OptionalAccountStrategy::Omitted
	{
		return Err(RenderError::UnsupportedAccount {
			context: context.to_string(),
			account: "optional accounts".to_string(),
			reason: "the omitted optional-account strategy drops an absent account from the \
			         account list entirely, and a fixed-size handle set cannot express a \
			         shortened list without shifting the accounts after the hole; this renderer \
			         only supports the `programId` strategy, which replaces an absent account \
			         with the program ID"
				.to_string(),
		});
	}

	instruction
		.accounts
		.iter()
		.map(|account| render_account(account, context))
		.collect()
}

fn render_account(account: &InstructionAccountNode, context: &str) -> Result<RenderedAccount> {
	let name = account.name.as_ref().to_string();
	// Names come from the input IDL, which is untrusted. Route the line through
	// `render_doc` so an embedded newline becomes another comment line instead
	// of escaping the comment and emitting source.
	let mut docs = render_doc(&format!("CPI account `{name}`."), 1);
	docs.extend(render_docs(&account.docs, 1));
	let privilege = match (account.is_writable, account.is_signer) {
		(true, IsSigner::True) => "Required privileges: writable and signer.",
		(true, IsSigner::False) => "Required privileges: writable.",
		(true, IsSigner::Either) => {
			"Required privileges: writable; the tuple flag selects signer status."
		}
		(false, IsSigner::True) => "Required privileges: read-only and signer.",
		(false, IsSigner::False) => "Required privileges: read-only.",
		(false, IsSigner::Either) => {
			"Required privileges: read-only; the tuple flag selects signer status."
		}
	};
	docs.push(format!("\t/// {privilege}"));
	if account.is_optional == Some(true) {
		docs.push(
			"\t/// Pass `None` to use the target program ID as the account placeholder."
				.to_string(),
		);
	}

	Ok(RenderedAccount {
		field: rust_identifier(&account.name.as_ref().to_snake_case(), context)?,
		is_writable: account.is_writable,
		is_optional: account.is_optional == Some(true),
		is_signer: account.is_signer,
		docs,
	})
}

fn render_arguments(
	instruction_name: &str,
	arguments: &[InstructionArgumentNode],
	types: &mut TypeIndex,
	context: &str,
) -> Result<Vec<RenderedArgument>> {
	arguments
		.iter()
		.filter(|argument| {
			!matches!(
				argument.default_value_strategy,
				Some(codama_nodes::DefaultValueStrategy::Omitted)
			)
		})
		.map(|argument| render_argument_with_docs(instruction_name, argument, types, context))
		.collect()
}

fn render_argument_with_docs(
	instruction_name: &str,
	argument: &InstructionArgumentNode,
	types: &mut TypeIndex,
	context: &str,
) -> Result<RenderedArgument> {
	if matches!(
		argument.default_value_strategy,
		Some(codama_nodes::DefaultValueStrategy::Optional)
	) {
		return Err(RenderError::UnsupportedType {
			context: context.to_string(),
			kind: "instructionArgumentNode",
			reason: format!(
				"argument `{}` has an optional default; optional arguments are not supported yet",
				argument.name.as_ref()
			),
		});
	}

	let capacity = types.instruction_capacity(instruction_name, argument.name.as_ref());
	let mut rendered = RenderedArgument::render(
		argument.name.as_ref(),
		&argument.r#type,
		types,
		capacity,
		context,
	)?;
	// See `render_account`: the argument name is untrusted IDL input, so it goes
	// through the newline-splitting helper rather than a raw format.
	rendered.docs = render_doc(
		&format!("Instruction argument `{}`.", argument.name.as_ref()),
		1,
	);
	rendered.docs.extend(render_docs(&argument.docs, 1));

	Ok(rendered)
}

/// Renders one argument's write when every argument shares a cursor.
///
/// The cursor starts just past the discriminator. A planned argument advances
/// it itself; a terse one writes at the cursor and advances it by its width.
fn render_argument_write(argument: &RenderedArgument) -> String {
	// A terse write is identified by its `{offset}` placeholders.
	if !argument.write.contains("{offset}") {
		return indent(&argument.write, 2);
	}

	let write = argument
		.write
		.replace("{offset}", "offset")
		.replace("{offset_end}", &format!("offset + {}", argument.wire_size));

	// The buffer is caller-owned and may be shorter than the instruction needs,
	// so every write is bounds-checked instead of allowed to panic.
	format!(
		"\t\tif offset + {} > data.len() {{\n\t\t\treturn \
		 Err(ProgramError::InvalidInstructionData);\n\t\t}}\n\t\t{write}\n\t\toffset += {};",
		argument.wire_size, argument.wire_size
	)
}

/// Renders one argument's write at its literal position.
///
/// Used when no argument needs the general planner, so the generated
/// instruction data keeps the exact offsets this renderer has always emitted.
fn render_argument_write_at(argument: &RenderedArgument, offset: usize) -> String {
	let write = argument
		.write
		.replace("{offset}", &offset.to_string())
		.replace("{offset_end}", &(offset + argument.wire_size).to_string());

	format!("\t\t{write}")
}

fn indent(body: &str, levels: usize) -> String {
	let tab = "\t".repeat(levels);

	body.lines()
		.map(|line| format!("{tab}{line}"))
		.collect::<Vec<_>>()
		.join("\n")
}
