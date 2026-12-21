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

import '../types/fee_config.dart';
import '../types/fee_tier.dart';

@immutable
class InitializeTierBookInstructionData {
  const InitializeTierBookInstructionData({
    required this.bump,
    required this.defaultTier,
    required this.defaultFee,
  }) : discriminator = 2;

  final int discriminator;
  final int bump;
  final FeeTier defaultTier;
  final FeeConfig defaultFee;
}

Encoder<InitializeTierBookInstructionData>
getInitializeTierBookInstructionDataEncoder() {
  final structEncoder = getStructEncoder(<(String, Encoder<Object?>)>[
    ('discriminator', getU8Encoder()),
    ('bump', getU8Encoder()),
    ('defaultTier', getFeeTierEncoder()),
    ('defaultFee', getFeeConfigEncoder()),
  ]);

  return transformEncoder(
    structEncoder,
    (InitializeTierBookInstructionData value) => <String, Object?>{
      'discriminator': 2,
      'bump': value.bump,
      'defaultTier': value.defaultTier,
      'defaultFee': value.defaultFee,
    },
  );
}

Decoder<InitializeTierBookInstructionData>
getInitializeTierBookInstructionDataDecoder() {
  final structDecoder = getStructDecoder(<(String, Decoder<Object?>)>[
    ('discriminator', getU8Decoder()),
    ('bump', getU8Decoder()),
    ('defaultTier', getFeeTierDecoder()),
    ('defaultFee', getFeeConfigDecoder()),
  ]);

  Never throwInvalidByteLength(int expected, int bytesLength) {
    throw SolanaError(SolanaErrorCode.codecsInvalidByteLength, {
      'codecDescription': 'initializeTierBook instruction decoder',
      'expected': expected,
      'bytesLength': bytesLength,
    });
  }

  (InitializeTierBookInstructionData, int) readTopLevel(
    Uint8List bytes,
    int offset,
  ) {
    getConstantDecoder(getU8Encoder().encode(2)).read(bytes, offset + 0);
    final (map, newOffset) = structDecoder.read(bytes, offset);
    if (newOffset != bytes.length) {
      throwInvalidByteLength(newOffset - offset, bytes.length - offset);
    }

    return (
      InitializeTierBookInstructionData(
        bump: map['bump']! as int,
        defaultTier: map['defaultTier']! as FeeTier,
        defaultFee: map['defaultFee']! as FeeConfig,
      ),
      newOffset,
    );
  }

  return switch (structDecoder) {
    FixedSizeDecoder<Map<String, Object?>>() =>
      FixedSizeDecoder<InitializeTierBookInstructionData>(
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
      VariableSizeDecoder<InitializeTierBookInstructionData>(
        read: readTopLevel,
        maxSize: structDecoder.maxSize,
      ),
  };
}

Codec<InitializeTierBookInstructionData, InitializeTierBookInstructionData>
getInitializeTierBookInstructionDataCodec() {
  return combineCodec(
    getInitializeTierBookInstructionDataEncoder(),
    getInitializeTierBookInstructionDataDecoder(),
  );
}

/// Creates a [InitializeTierBook] instruction.
Instruction getInitializeTierBookInstruction({
  required Address programAddress,
  required Address authority,
  required Address tierBook,
  required Address systemProgram,
  required int bump,
  required FeeTier defaultTier,
  required FeeConfig defaultFee,
}) {
  final instructionData = InitializeTierBookInstructionData(
    bump: bump,
    defaultTier: defaultTier,
    defaultFee: defaultFee,
  );

  return Instruction(
    programAddress: programAddress,
    accounts: [
      AccountMeta(address: authority, role: AccountRole.writableSigner),
      AccountMeta(address: tierBook, role: AccountRole.writable),
      AccountMeta(address: systemProgram, role: AccountRole.readonly),
    ],
    data: getInitializeTierBookInstructionDataEncoder().encode(instructionData),
  );
}

/// Parses a [InitializeTierBook] instruction from raw instruction data.
InitializeTierBookInstructionData parseInitializeTierBookInstruction(
  Instruction instruction,
) {
  return getInitializeTierBookInstructionDataDecoder().decode(
    instruction.data!,
  );
}
