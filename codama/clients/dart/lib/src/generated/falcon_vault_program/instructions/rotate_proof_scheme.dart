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
class RotateProofSchemeInstructionData {
  const RotateProofSchemeInstructionData({required this.proofScheme})
    : discriminator = 3;

  final int discriminator;
  final int proofScheme;
}

Encoder<RotateProofSchemeInstructionData>
getRotateProofSchemeInstructionDataEncoder() {
  final structEncoder = getStructEncoder(<(String, Encoder<Object?>)>[
    ('discriminator', getU8Encoder()),
    ('proofScheme', getU8Encoder()),
  ]);

  return transformEncoder(
    structEncoder,
    (RotateProofSchemeInstructionData value) => <String, Object?>{
      'discriminator': 3,
      'proofScheme': value.proofScheme,
    },
  );
}

Decoder<RotateProofSchemeInstructionData>
getRotateProofSchemeInstructionDataDecoder() {
  final structDecoder = getStructDecoder(<(String, Decoder<Object?>)>[
    ('discriminator', getU8Decoder()),
    ('proofScheme', getU8Decoder()),
  ]);

  Never throwInvalidByteLength(int expected, int bytesLength) {
    throw SolanaError(SolanaErrorCode.codecsInvalidByteLength, {
      'codecDescription': 'rotateProofScheme instruction decoder',
      'expected': expected,
      'bytesLength': bytesLength,
    });
  }

  (RotateProofSchemeInstructionData, int) readTopLevel(
    Uint8List bytes,
    int offset,
  ) {
    getConstantDecoder(getU8Encoder().encode(3)).read(bytes, offset + 0);
    final (map, newOffset) = structDecoder.read(bytes, offset);
    if (newOffset != bytes.length) {
      throwInvalidByteLength(newOffset - offset, bytes.length - offset);
    }

    return (
      RotateProofSchemeInstructionData(proofScheme: map['proofScheme']! as int),
      newOffset,
    );
  }

  return switch (structDecoder) {
    FixedSizeDecoder<Map<String, Object?>>() =>
      FixedSizeDecoder<RotateProofSchemeInstructionData>(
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
      VariableSizeDecoder<RotateProofSchemeInstructionData>(
        read: readTopLevel,
        maxSize: structDecoder.maxSize,
      ),
  };
}

Codec<RotateProofSchemeInstructionData, RotateProofSchemeInstructionData>
getRotateProofSchemeInstructionDataCodec() {
  return combineCodec(
    getRotateProofSchemeInstructionDataEncoder(),
    getRotateProofSchemeInstructionDataDecoder(),
  );
}

/// Creates a [RotateProofScheme] instruction.
Instruction getRotateProofSchemeInstruction({
  required Address programAddress,
  required Address authority,
  required Address vault,
  required int proofScheme,
}) {
  final instructionData = RotateProofSchemeInstructionData(
    proofScheme: proofScheme,
  );

  return Instruction(
    programAddress: programAddress,
    accounts: [
      AccountMeta(address: authority, role: AccountRole.readonlySigner),
      AccountMeta(address: vault, role: AccountRole.writable),
    ],
    data: getRotateProofSchemeInstructionDataEncoder().encode(instructionData),
  );
}

/// Parses a [RotateProofScheme] instruction from raw instruction data.
RotateProofSchemeInstructionData parseRotateProofSchemeInstruction(
  Instruction instruction,
) {
  return getRotateProofSchemeInstructionDataDecoder().decode(instruction.data!);
}
