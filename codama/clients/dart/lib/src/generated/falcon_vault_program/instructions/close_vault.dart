// Auto-generated. Do not edit.
// ignore_for_file: type=lint

import 'dart:typed_data';

import 'package:meta/meta.dart';
import 'package:solana_kit_addresses/solana_kit_addresses.dart';
import 'package:solana_kit_codecs_core/solana_kit_codecs_core.dart';
import 'package:solana_kit_codecs_data_structures/solana_kit_codecs_data_structures.dart';
import 'package:solana_kit_codecs_numbers/solana_kit_codecs_numbers.dart';
import 'package:solana_kit_errors/solana_kit_errors.dart';
import 'package:solana_kit_instructions/solana_kit_instructions.dart';

@immutable
class CloseVaultInstructionData {
  const CloseVaultInstructionData() : discriminator = 4;

  final int discriminator;
}

Encoder<CloseVaultInstructionData> getCloseVaultInstructionDataEncoder() {
  final structEncoder = getStructEncoder(<(String, Encoder<Object?>)>[
    ('discriminator', getU8Encoder()),
  ]);

  return transformEncoder(
    structEncoder,
    (CloseVaultInstructionData value) => <String, Object?>{'discriminator': 4},
  );
}

Decoder<CloseVaultInstructionData> getCloseVaultInstructionDataDecoder() {
  final structDecoder = getStructDecoder(<(String, Decoder<Object?>)>[
    ('discriminator', getU8Decoder()),
  ]);

  Never throwInvalidByteLength(int expected, int bytesLength) {
    throw SolanaError(SolanaErrorCode.codecsInvalidByteLength, {
      'codecDescription': 'closeVault instruction decoder',
      'expected': expected,
      'bytesLength': bytesLength,
    });
  }

  (CloseVaultInstructionData, int) readTopLevel(Uint8List bytes, int offset) {
    getConstantDecoder(getU8Encoder().encode(4)).read(bytes, offset + 0);
    final (map, newOffset) = structDecoder.read(bytes, offset);
    if (newOffset != bytes.length) {
      throwInvalidByteLength(newOffset - offset, bytes.length - offset);
    }

    return (CloseVaultInstructionData(), newOffset);
  }

  return switch (structDecoder) {
    FixedSizeDecoder<Map<String, Object?>>() =>
      FixedSizeDecoder<CloseVaultInstructionData>(
        fixedSize: structDecoder.fixedSize,
        read: (bytes, offset) {
          final bytesLength = bytes.length - offset;
          if (bytesLength != structDecoder.fixedSize) {
            throwInvalidByteLength(structDecoder.fixedSize, bytesLength);
          }
          return readTopLevel(bytes, offset);
        },
      ),
    VariableSizeDecoder<Map<String, Object?>>() =>
      VariableSizeDecoder<CloseVaultInstructionData>(
        read: readTopLevel,
        maxSize: structDecoder.maxSize,
      ),
  };
}

Codec<CloseVaultInstructionData, CloseVaultInstructionData>
getCloseVaultInstructionDataCodec() {
  return combineCodec(
    getCloseVaultInstructionDataEncoder(),
    getCloseVaultInstructionDataDecoder(),
  );
}

/// Creates a [CloseVault] instruction.
Instruction getCloseVaultInstruction({
  required Address programAddress,
  required Address authority,
  required Address vault,
  required Address recipient,
}) {
  final instructionData = CloseVaultInstructionData();

  return Instruction(
    programAddress: programAddress,
    accounts: [
      AccountMeta(address: authority, role: AccountRole.readonlySigner),
      AccountMeta(address: vault, role: AccountRole.writable),
      AccountMeta(address: recipient, role: AccountRole.writable),
    ],
    data: getCloseVaultInstructionDataEncoder().encode(instructionData),
  );
}

/// Parses a [CloseVault] instruction from raw instruction data.
CloseVaultInstructionData parseCloseVaultInstruction(Instruction instruction) {
  return getCloseVaultInstructionDataDecoder().decode(instruction.data!);
}
