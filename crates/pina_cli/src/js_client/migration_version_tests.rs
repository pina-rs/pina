use std::error::Error;
use std::fmt::Write as _;

use super::MigratableAccount;
use super::js_needs_migration_module;
use super::run_typescript_test;

/// Runs the generated predicate on account envelopes at every supported width.
#[test]
fn generated_migration_predicate_reads_the_account_envelope() -> Result<(), Box<dyn Error>> {
	let mut script = String::from(
		r#"
import assert from "node:assert/strict";
import { Buffer } from "node:buffer";

function checkEnvelope(needsMigration, discriminator, versionWidth, current) {
	const headerLength = discriminator.length + versionWidth;
	const start = 5;
	const backing = new Uint8Array(start + headerLength + 1).fill(0xff);
	const data = backing.subarray(start, start + headerLength);
	const name = needsMigration.name;
	const version = Buffer.alloc(8);
	const checkVersion = (stored, expected) => {
		version.writeBigUInt64LE(stored);
		data.set(version.subarray(0, versionWidth), discriminator.length);
		assert.equal(needsMigration(data), expected, `${name} at version ${stored}`);
	};

	data.set(discriminator);
	checkVersion(current - 1n, true);
	assert.equal(needsMigration(backing.subarray(start)), true, `${name} with trailing payload`);
	assert.equal(needsMigration(data.subarray(0, -1)), false, `${name} with a truncated header`);

	for (const [index, byte] of discriminator.entries()) {
		data[index] = byte ^ 0x80;
		assert.equal(needsMigration(data), false, `${name} with a wrong discriminator byte at ${index}`);
		data[index] = byte;
	}

	checkVersion(current, false);
	checkVersion(current + 1n, false);
	if (versionWidth === 8) {
		checkVersion(1n << 56n, false);
	}
}
"#,
	);

	let discriminator = [0xf2, 0x17, 0x80, 0x6d, 0xc3, 0xb5, 0x45, 0xd9];
	// The four-byte and eight-byte cases set the signed bit of a 32-bit shift.
	// The eight-byte current version leaves room for adjacent exact JS numbers.
	let versions = [
		(1, 0x81),
		(2, 0x9181),
		(4, 0xa392_9181),
		(8, 0x0015_b6a5_a392_9181),
	];

	for discriminator_width in [1, 2, 4, 8] {
		for (version_bytes, version) in versions {
			let account = MigratableAccount {
				camel: format!("accountD{discriminator_width}V{version_bytes}"),
				shouting: format!("ACCOUNT_D{discriminator_width}_V{version_bytes}"),
				discriminator: discriminator[..discriminator_width].to_vec(),
				version,
				version_bytes,
			};

			script.push_str(&js_needs_migration_module(&account));
			let result = writeln!(
				script,
				"checkEnvelope({}NeedsMigration, {:?}, {version_bytes}, {version}n);",
				account.camel, account.discriminator,
			);
			result?;
		}
	}

	run_typescript_test(&script)?;
	Ok(())
}
