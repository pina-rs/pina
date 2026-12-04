// normalize-stderr-test: "\n$" -> ""

#![allow(dead_code)]

fn assert_current_instruction_program_id() -> Result<(), ()> {
	Ok(())
}

fn assert_top_level_instruction() -> Result<(), ()> {
	Ok(())
}

fn process_unsafe_sysvar_auth() -> Result<(), ()> {
	assert_current_instruction_program_id()?;
	Ok(())
}

fn process_safe_sysvar_auth() -> Result<(), ()> {
	assert_top_level_instruction()?;
	assert_current_instruction_program_id()?;
	Ok(())
}

#[allow(require_stack_height_for_sysvar_auth)]
fn process_allowlisted_sysvar_auth() -> Result<(), ()> {
	assert_current_instruction_program_id()?;
	Ok(())
}

fn main() {}

// check-warn
