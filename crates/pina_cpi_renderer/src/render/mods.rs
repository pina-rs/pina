//! Module and root page rendering.

use std::fmt::Write;

use codama_nodes::ProgramNode;

use super::helpers::pascal;

pub(crate) fn render_root_mod(
	program: &ProgramNode,
	has_types: bool,
	has_accounts: bool,
) -> String {
	let has_instructions = !program.instructions.is_empty();
	let mut out = String::new();

	if has_instructions {
		out.push_str("mod instructions;\n");
	}
	if has_types {
		out.push_str("pub(crate) mod types;\n");
	} else {
		// An empty module keeps the instruction pages' import path valid.
		out.push_str("pub(crate) mod generated_types {}\n");
	}
	if has_accounts {
		out.push_str("pub mod accounts;\n");
	}
	out.push_str("mod programs;\n");

	if has_types {
		// Instruction pages import the generated types through a name that
		// resolves whether or not this IDL needed any.
		out.push_str("\npub use types::*;\n\npub(crate) use types as generated_types;\n");
	}
	if has_instructions {
		out.push_str("\npub use instructions::*;\n");
	}
	out.push_str("\npub use programs::*;\n");

	if has_instructions {
		let _ = writeln!(
			out,
			"\n/// Number of instructions rendered for the `{}` program.\npub const \
			 INSTRUCTION_COUNT: usize = {};",
			program.name.as_ref(),
			program.instructions.len()
		);
	}

	out.pop();
	out
}

pub(crate) fn render_programs_mod(
	program: &ProgramNode,
	constants: &[(String, String, String)],
) -> String {
	let marker = pascal(program.name.as_ref());
	let primary_id = &constants[0].0;
	let program_name = program.name.as_ref();
	let mut out =
		String::from("use pina::Address;\nuse pina::CpiProgramId;\nuse pina::Program;\n\n");

	for (name, literal, docs) in constants {
		if !docs.is_empty() {
			for line in docs.lines() {
				let _ = writeln!(out, "/// {line}");
			}
			// Program docs are copied verbatim from the program source, so their
			// intra-doc links resolve in the program crate but not in this one.
			out.push_str(
				"#[allow(rustdoc::broken_intra_doc_links, clippy::doc_lazy_continuation)]\n",
			);
		}
		let _ = writeln!(
			out,
			"pub const {name}: Address = pina::address!({literal});\n"
		);
	}

	let _ = writeln!(
		out,
		"/// Marker for the `{program_name}` program used by generated CPI builders.\n#[derive(\
		 Clone, Copy, Debug)]\npub struct {marker};\n\nimpl CpiProgramId for {marker} {{\n\tconst \
		 ID: Address = {primary_id};\n}}\n\n/// A validated executable account for the \
		 `{program_name}` program.\npub type ProgramAccount<'a> = Program<'a, {marker}>;\n\n/// \
		 Whether `address` is the `{program_name}` program this crate calls.\n///\n/// Check this \
		 before a CPI when the address arrives from caller input, so a\n/// call can never be \
		 redirected to a program this crate was not imported\n/// for.\n#[inline(always)]\npub fn \
		 is_expected_program(address: &Address) -> bool {{\n\t*address == \
		 {primary_id}\n}}\n\n#[cfg(test)]\nmod tests {{\n\tuse super::*;\n\n\t/// Binds the \
		 compiled-in ID to a literal.\n\t///\n\t/// A swapped dependency could otherwise retarget \
		 every CPI in this crate\n\t/// without the source changing, so the expected address is \
		 asserted here in\n\t/// full rather than only through the constant.\n\t#[test]\n\tfn \
		 binds_the_expected_program_id() {{"
	);
	for (name, literal, _) in constants {
		let _ = writeln!(out, "\t\tassert_eq!({name}, pina::address!({literal}));");
	}
	let _ = write!(
		out,
		"\t\tassert_eq!({marker}::ID, {primary_id});\n\t\tassert!(is_expected_program(&\
		 {primary_id}));\n\t}}\n\n\t#[test]\n\tfn rejects_a_foreign_program_id() {{\n\t\tlet mut \
		 foreign_bytes = {primary_id}.to_bytes();\n\t\tforeign_bytes[0] ^= 0xFF;\n\t\tlet foreign \
		 = pina::Address::new_from_array(foreign_bytes);\n\t\tassert_ne!(foreign, \
		 {primary_id});\n\t\tassert!(!is_expected_program(&foreign));\n\t}}\n}}"
	);

	out
}
