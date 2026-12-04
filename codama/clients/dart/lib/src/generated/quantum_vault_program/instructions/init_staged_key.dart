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
class InitStagedKeyInstructionData {
  const InitStagedKeyInstructionData({
    required this.bump,
    required this.identityHash,
  }) : discriminator = 3;

  final int discriminator;
  final int bump;
  final Uint8List identityHash;
}

Encoder<InitStagedKeyInstructionData> getInitStagedKeyInstructionDataEncoder() {
  final structEncoder = getStructEncoder(<(String, Encoder<Object?>)>[
    ('discriminator', getU8Encoder()),
    ('bump', getU8Encoder()),
    (
      'identityHash',
      fixEncoderSize(getBytesEncoder(), 32, allowTruncation: false),
    ),
  ]);

  return transformEncoder(
    structEncoder,
    (InitStagedKeyInstructionData value) => <String, Object?>{
      'discriminator': 3,
      'bump': value.bump,
      'identityHash': value.identityHash,
    },
  );
}

Decoder<InitStagedKeyInstructionData> getInitStagedKeyInstructionDataDecoder() {
  final structDecoder = getStructDecoder(<(String, Decoder<Object?>)>[
    ('discriminator', getU8Decoder()),
    ('bump', getU8Decoder()),
    ('identityHash', fixDecoderSize(getBytesDecoder(), 32)),
  ]);

  Never throwInvalidByteLength(int expected, int bytesLength) {
    throw SolanaError(SolanaErrorCode.codecsInvalidByteLength, {
      'codecDescription': 'initStagedKey instruction decoder',
      'expected': expected,
      'bytesLength': bytesLength,
    });
  }

  (InitStagedKeyInstructionData, int) readTopLevel(
    Uint8List bytes,
    int offset,
  ) {
    getConstantDecoder(getU8Encoder().encode(3)).read(bytes, offset + 0);
    final (map, newOffset) = structDecoder.read(bytes, offset);
    if (newOffset != bytes.length) {
      throwInvalidByteLength(newOffset - offset, bytes.length - offset);
    }

    return (
      InitStagedKeyInstructionData(
        bump: map['bump']! as int,
        identityHash: map['identityHash']! as Uint8List,
      ),
      newOffset,
    );
  }

  return switch (structDecoder) {
    FixedSizeDecoder<Map<String, Object?>>() =>
      FixedSizeDecoder<InitStagedKeyInstructionData>(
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
      VariableSizeDecoder<InitStagedKeyInstructionData>(
        read: readTopLevel,
        maxSize: structDecoder.maxSize,
      ),
  };
}

Codec<InitStagedKeyInstructionData, InitStagedKeyInstructionData>
getInitStagedKeyInstructionDataCodec() {
  return combineCodec(
    getInitStagedKeyInstructionDataEncoder(),
    getInitStagedKeyInstructionDataDecoder(),
  );
}

/// Creates a [InitStagedKey] instruction.
Instruction getInitStagedKeyInstruction({
  required Address programAddress,
  required Address payer,
  required Address stagedKey,
  required Address systemProgram,
  required int bump,
  required Uint8List identityHash,
}) {
  final instructionData = InitStagedKeyInstructionData(
    bump: bump,
    identityHash: identityHash,
  );

  return Instruction(
    programAddress: programAddress,
    accounts: [
      AccountMeta(address: payer, role: AccountRole.writableSigner),
      AccountMeta(address: stagedKey, role: AccountRole.writable),
      AccountMeta(address: systemProgram, role: AccountRole.readonly),
    ],
    data: getInitStagedKeyInstructionDataEncoder().encode(instructionData),
  );
}

/// Parses a [InitStagedKey] instruction from raw instruction data.
InitStagedKeyInstructionData parseInitStagedKeyInstruction(
  Instruction instruction,
) {
  return getInitStagedKeyInstructionDataDecoder().decode(instruction.data!);
}
