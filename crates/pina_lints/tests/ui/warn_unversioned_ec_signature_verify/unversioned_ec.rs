// normalize-stderr-test: "\n$" -> ""

#![allow(dead_code)]

struct Address([u8; 32]);

const ED25519_PROGRAM_ID: Address = Address([1u8; 32]);

enum SignatureScheme {
	Ed25519,
	MlDsa44,
}

fn assert_preceding_instruction_program_id(_program_id: &Address) -> Result<(), ()> {
	Ok(())
}

fn secp256k1_recover(_hash: &[u8; 32], _recovery_id: u8, _sig: &[u8; 64]) -> Result<(), ()> {
	Ok(())
}

fn process_unversioned_ed25519() -> Result<(), ()> {
	assert_preceding_instruction_program_id(&ED25519_PROGRAM_ID)
}

fn process_unversioned_secp256k1(hash: &[u8; 32], sig: &[u8; 64]) -> Result<(), ()> {
	secp256k1_recover(hash, 0, sig)
}

fn process_direct_ed25519_compare(program_id: &Address) -> bool {
	program_id.0 == ED25519_PROGRAM_ID.0
}

fn process_versioned_signature_scheme(scheme: SignatureScheme) -> Result<(), ()> {
	match scheme {
		SignatureScheme::Ed25519 => assert_preceding_instruction_program_id(&ED25519_PROGRAM_ID),
		SignatureScheme::MlDsa44 => Ok(()),
	}
}

fn process_versioned_match(sig_version: u8) -> Result<(), ()> {
	match sig_version {
		0 => assert_preceding_instruction_program_id(&ED25519_PROGRAM_ID),
		_ => Err(()),
	}
}

#[allow(warn_unversioned_ec_signature_verify)]
fn process_allowlisted_ec_verify() -> Result<(), ()> {
	assert_preceding_instruction_program_id(&ED25519_PROGRAM_ID)
}

fn offchain_helper() -> Result<(), ()> {
	assert_preceding_instruction_program_id(&ED25519_PROGRAM_ID)
}

fn main() {}

// check-warn
