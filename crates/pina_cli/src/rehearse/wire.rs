//! Minimal decoder for the Solana transaction wire format.
//!
//! `pina rehearse` replays each transaction byte for byte, so it only needs the
//! parts of a message that name instructions and accounts: the static account
//! keys, each instruction's program and data, and the address lookup tables a
//! v0 message loads further accounts from. Legacy, v0, and v1 (SIMD-0385)
//! messages are supported; any other version is reported as undecodable.

/// Wire version prefix for SIMD-0385 v1 transactions (`0x80 | 1`).
const V1_PREFIX: u8 = 0x81;

/// Known config mask bits defined by SIMD-0385 (bits 0..=4).
const V1_CONFIG_KNOWN_BITS: u32 = 0b1_1111;

/// Priority-fee bit pair in a v1 config mask (bits 0..=1; both or neither).
const V1_CONFIG_PRIORITY_FEE: u32 = 0b0_0011;

/// Compute-unit-limit bit in a v1 config mask (bit 2, 4 bytes LE).
const V1_CONFIG_COMPUTE_UNIT_LIMIT: u32 = 0b0_0100;

/// Loaded-accounts-data-size-limit bit in a v1 config mask (bit 3, 4 bytes LE).
const V1_CONFIG_LOADED_ACCOUNTS_DATA_SIZE: u32 = 0b0_1000;

/// Heap-size bit in a v1 config mask (bit 4, 4 bytes LE).
const V1_CONFIG_HEAP_SIZE: u32 = 0b1_0000;

/// The parts of a signed transaction a rehearsal reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WireTransaction {
	/// Static account keys in message order.
	pub(crate) account_keys: Vec<[u8; 32]>,
	/// Address lookup tables referenced by a v0 message.
	pub(crate) lookup_tables: Vec<[u8; 32]>,
	/// Top-level instructions in execution order.
	pub(crate) instructions: Vec<WireInstruction>,
}

/// One top-level instruction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WireInstruction {
	/// Index of the invoked program in the static account keys.
	pub(crate) program_id_index: u8,
	/// Raw instruction data.
	pub(crate) data: Vec<u8>,
}

impl WireTransaction {
	/// Decode a serialized `VersionedTransaction` (legacy, v0, or v1).
	pub(crate) fn decode(bytes: &[u8]) -> Result<Self, String> {
		let mut reader = Reader { bytes, offset: 0 };
		if bytes.first() == Some(&V1_PREFIX) {
			return reader.v1_transaction();
		}

		let signatures = reader.compact_len()?;
		reader.take(signatures * 64)?;

		let versioned = reader.peek()? & 0x80 != 0;

		if versioned {
			let version = reader.byte()? & 0x7f;

			if version != 0 {
				return Err(format!("message version {version} is not supported"));
			}
		}

		reader.take(3)?;
		let key_count = reader.compact_len()?;
		let account_keys = (0..key_count)
			.map(|_| reader.key())
			.collect::<Result<Vec<_>, _>>()?;
		reader.take(32)?;

		let instruction_count = reader.compact_len()?;
		let instructions = (0..instruction_count)
			.map(|_| reader.instruction())
			.collect::<Result<Vec<_>, _>>()?;

		let mut lookup_tables = Vec::new();

		if versioned {
			for _ in 0..reader.compact_len()? {
				lookup_tables.push(reader.key()?);
				let writable = reader.compact_len()?;
				reader.take(writable)?;
				let readonly = reader.compact_len()?;
				reader.take(readonly)?;
			}
		}

		Ok(Self {
			account_keys,
			lookup_tables,
			instructions,
		})
	}

	/// Return the program an instruction invokes.
	pub(crate) fn program_id(&self, instruction: &WireInstruction) -> Option<&[u8; 32]> {
		self.account_keys
			.get(usize::from(instruction.program_id_index))
	}
}

/// Validate a SIMD-0385 `TransactionConfigMask` and return the byte size of
/// its inline config payload.
fn v1_config_size(mask: u32) -> Result<usize, String> {
	if mask & !V1_CONFIG_KNOWN_BITS != 0 {
		return Err(format!("v1 config mask {mask:#x} has unknown bits"));
	}

	let priority_fee_bits = mask & V1_CONFIG_PRIORITY_FEE;
	if priority_fee_bits != 0 && priority_fee_bits != V1_CONFIG_PRIORITY_FEE {
		return Err(format!(
			"v1 config mask {mask:#x} has invalid priority fee bits"
		));
	}

	let mut size = 0_usize;
	if priority_fee_bits == V1_CONFIG_PRIORITY_FEE {
		size += 8;
	}
	if mask & V1_CONFIG_COMPUTE_UNIT_LIMIT != 0 {
		size += 4;
	}
	if mask & V1_CONFIG_LOADED_ACCOUNTS_DATA_SIZE != 0 {
		size += 4;
	}
	if mask & V1_CONFIG_HEAP_SIZE != 0 {
		size += 4;
	}

	Ok(size)
}

struct Reader<'a> {
	bytes: &'a [u8],
	offset: usize,
}

impl<'a> Reader<'a> {
	fn take(&mut self, length: usize) -> Result<&'a [u8], String> {
		let end = self
			.offset
			.checked_add(length)
			.filter(|end| *end <= self.bytes.len())
			.ok_or_else(|| {
				format!(
					"transaction ends before byte {}",
					self.offset.saturating_add(length)
				)
			})?;
		let slice = &self.bytes[self.offset..end];
		self.offset = end;

		Ok(slice)
	}

	fn peek(&self) -> Result<u8, String> {
		self.bytes
			.get(self.offset)
			.copied()
			.ok_or_else(|| "transaction has no message".to_owned())
	}

	fn byte(&mut self) -> Result<u8, String> {
		Ok(self.take(1)?[0])
	}

	fn u16_le(&mut self) -> Result<u16, String> {
		let bytes = self.take(2)?;
		Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
	}

	fn u32_le(&mut self) -> Result<u32, String> {
		let bytes = self.take(4)?;
		Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
	}

	fn key(&mut self) -> Result<[u8; 32], String> {
		let mut key = [0_u8; 32];
		key.copy_from_slice(self.take(32)?);

		Ok(key)
	}

	/// Decode a SIMD-0385 Transaction V1 wire payload (version byte `0x81`,
	/// inline config, split instruction headers/payloads, trailing signatures).
	fn v1_transaction(&mut self) -> Result<WireTransaction, String> {
		let _prefix = self.byte()?;
		let num_required_signatures = usize::from(self.byte()?);
		// Skip `num_readonly_signed_accounts` and `num_readonly_unsigned_accounts`.
		self.take(2)?;
		let config_mask = self.u32_le()?;
		let config_size = v1_config_size(config_mask)?;
		// Skip 32-byte lifetime specifier (recent blockhash / durable nonce).
		self.take(32)?;
		let instruction_count = usize::from(self.byte()?);
		let key_count = usize::from(self.byte()?);
		let account_keys = (0..key_count)
			.map(|_| self.key())
			.collect::<Result<Vec<_>, _>>()?;
		self.take(config_size)?;

		let mut headers = Vec::with_capacity(instruction_count);
		for _ in 0..instruction_count {
			let program_id_index = self.byte()?;
			let account_count = usize::from(self.byte()?);
			let data_length = usize::from(self.u16_le()?);
			headers.push((program_id_index, account_count, data_length));
		}

		let mut instructions = Vec::with_capacity(instruction_count);
		for (program_id_index, account_count, data_length) in headers {
			self.take(account_count)?;
			let data = self.take(data_length)?.to_vec();
			instructions.push(WireInstruction {
				program_id_index,
				data,
			});
		}

		// Trailing fixed-count signature array (no length prefix).
		self.take(num_required_signatures * 64)?;

		Ok(WireTransaction {
			account_keys,
			lookup_tables: Vec::new(),
			instructions,
		})
	}

	/// Read Solana's `compact-u16` length prefix (at most three bytes).
	fn compact_len(&mut self) -> Result<usize, String> {
		let mut value = 0_usize;

		for position in 0..3 {
			let byte = self.byte()?;
			value |= usize::from(byte & 0x7f) << (position * 7);

			if byte & 0x80 == 0 {
				return u16::try_from(value)
					.map(usize::from)
					.map_err(|_| format!("compact length {value} exceeds u16"));
			}
		}

		Err("compact length is longer than three bytes".to_owned())
	}

	fn instruction(&mut self) -> Result<WireInstruction, String> {
		let program_id_index = self.byte()?;
		let accounts = self.compact_len()?;
		self.take(accounts)?;
		let data_length = self.compact_len()?;
		let data = self.take(data_length)?.to_vec();

		Ok(WireInstruction {
			program_id_index,
			data,
		})
	}
}

#[cfg(test)]
#[path = "wire_tests.rs"]
mod tests;
