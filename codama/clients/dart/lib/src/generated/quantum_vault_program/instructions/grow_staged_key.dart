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
class GrowStagedKeyInstructionData {
  const GrowStagedKeyInstructionData({required this.identityHash})
    : discriminator = 4;

  final int discriminator;
  final Uint8List identityHash;
}

Encoder<GrowStagedKeyInstructionData> getGrowStagedKeyInstructionDataEncoder() {
  final structEncoder = getStructEncoder(<(String, Encoder<Object?>)>[
    ('discriminator', getU8Encoder()),
    (
      'identityHash',
      fixEncoderSize(getBytesEncoder(), 32, allowTruncation: false),
    ),
  ]);

  return transformEncoder(
    structEncoder,
    (GrowStagedKeyInstructionData value) => <String, Object?>{
      'discriminator': 4,
      'identityHash': value.identityHash,
    },
  );
}

Decoder<GrowStagedKeyInstructionData> getGrowStagedKeyInstructionDataDecoder() {
  final structDecoder = getStructDecoder(<(String, Decoder<Object?>)>[
    ('discriminator', getU8Decoder()),
    ('identityHash', fixDecoderSize(getBytesDecoder(), 32)),
  ]);

  Never throwInvalidByteLength(int expected, int bytesLength) {
    throw SolanaError(SolanaErrorCode.codecsInvalidByteLength, {
      'codecDescription': 'growStagedKey instruction decoder',
      'expected': expected,
      'bytesLength': bytesLength,
    });
  }

  (GrowStagedKeyInstructionData, int) readTopLevel(
    Uint8List bytes,
    int offset,
  ) {
    getConstantDecoder(getU8Encoder().encode(4)).read(bytes, offset + 0);
    final (map, newOffset) = structDecoder.read(bytes, offset);
    if (newOffset != bytes.length) {
      throwInvalidByteLength(newOffset - offset, bytes.length - offset);
    }

    return (
      GrowStagedKeyInstructionData(
        identityHash: map['identityHash']! as Uint8List,
      ),
      newOffset,
    );
  }

  return switch (structDecoder) {
    FixedSizeDecoder<Map<String, Object?>>() =>
      FixedSizeDecoder<GrowStagedKeyInstructionData>(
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
      VariableSizeDecoder<GrowStagedKeyInstructionData>(
        read: readTopLevel,
        maxSize: structDecoder.maxSize,
      ),
  };
}

Codec<GrowStagedKeyInstructionData, GrowStagedKeyInstructionData>
getGrowStagedKeyInstructionDataCodec() {
  return combineCodec(
    getGrowStagedKeyInstructionDataEncoder(),
    getGrowStagedKeyInstructionDataDecoder(),
  );
}

/// Creates a [GrowStagedKey] instruction.
Instruction getGrowStagedKeyInstruction({
  required Address programAddress,
  required Address payer,
  required Address stagedKey,
  required Address systemProgram,
  required Uint8List identityHash,
}) {
  final instructionData = GrowStagedKeyInstructionData(
    identityHash: identityHash,
  );

  return Instruction(
    programAddress: programAddress,
    accounts: [
      AccountMeta(address: payer, role: AccountRole.writableSigner),
      AccountMeta(address: stagedKey, role: AccountRole.writable),
      AccountMeta(address: systemProgram, role: AccountRole.readonly),
    ],
    data: getGrowStagedKeyInstructionDataEncoder().encode(instructionData),
  );
}

/// Parses a [GrowStagedKey] instruction from raw instruction data.
GrowStagedKeyInstructionData parseGrowStagedKeyInstruction(
  Instruction instruction,
) {
  return getGrowStagedKeyInstructionDataDecoder().decode(instruction.data!);
}
