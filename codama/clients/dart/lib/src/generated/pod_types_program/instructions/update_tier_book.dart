// Auto-generated. Do not edit.
// ignore_for_file: type=lint

import '../pina_pod_codecs.dart';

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
class UpdateTierBookInstructionData {
  const UpdateTierBookInstructionData({
    required this.defaultTier,
    required this.defaultFee,
    required this.entries,
  }) : discriminator = 3;

  final int discriminator;
  final FeeTier defaultTier;
  final FeeConfig defaultFee;
  final List<FeeConfig> entries;
}

Encoder<UpdateTierBookInstructionData>
getUpdateTierBookInstructionDataEncoder() {
  final structEncoder = getStructEncoder(<(String, Encoder<Object?>)>[
    ('discriminator', getU8Encoder()),
    ('defaultTier', getFeeTierEncoder()),
    ('defaultFee', getFeeConfigEncoder()),
    (
      'entries',
      getPinaPodBoundedArrayEncoder(
        getArrayEncoder(
          transformEncoder(getFeeConfigEncoder(), (FeeConfig value) => value),
          size: PrefixedArraySize(getU16Encoder()),
        ),
        4,
      ),
    ),
  ]);

  return transformEncoder(
    structEncoder,
    (UpdateTierBookInstructionData value) => <String, Object?>{
      'discriminator': 3,
      'defaultTier': value.defaultTier,
      'defaultFee': value.defaultFee,
      'entries': value.entries,
    },
  );
}

Decoder<UpdateTierBookInstructionData>
getUpdateTierBookInstructionDataDecoder() {
  final structDecoder = getStructDecoder(<(String, Decoder<Object?>)>[
    ('discriminator', getU8Decoder()),
    ('defaultTier', getFeeTierDecoder()),
    ('defaultFee', getFeeConfigDecoder()),
    (
      'entries',
      getPinaPodBoundedArrayDecoder(
        getArrayDecoder(
          getFeeConfigDecoder(),
          size: PrefixedArraySize(getU16Decoder()),
        ),
        getPinaPodBoundedCountDecoder(getU16Decoder(), 4),
        4,
      ),
    ),
  ]);

  Never throwInvalidByteLength(int expected, int bytesLength) {
    throw SolanaError(SolanaErrorCode.codecsInvalidByteLength, {
      'codecDescription': 'updateTierBook instruction decoder',
      'expected': expected,
      'bytesLength': bytesLength,
    });
  }

  (UpdateTierBookInstructionData, int) readTopLevel(
    Uint8List bytes,
    int offset,
  ) {
    getConstantDecoder(getU8Encoder().encode(3)).read(bytes, offset + 0);
    final (map, newOffset) = structDecoder.read(bytes, offset);
    if (newOffset != bytes.length) {
      throwInvalidByteLength(newOffset - offset, bytes.length - offset);
    }

    return (
      UpdateTierBookInstructionData(
        defaultTier: map['defaultTier']! as FeeTier,
        defaultFee: map['defaultFee']! as FeeConfig,
        entries: map['entries']! as List<FeeConfig>,
      ),
      newOffset,
    );
  }

  return switch (structDecoder) {
    FixedSizeDecoder<Map<String, Object?>>() =>
      FixedSizeDecoder<UpdateTierBookInstructionData>(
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
      VariableSizeDecoder<UpdateTierBookInstructionData>(
        read: readTopLevel,
        maxSize: structDecoder.maxSize,
      ),
  };
}

Codec<UpdateTierBookInstructionData, UpdateTierBookInstructionData>
getUpdateTierBookInstructionDataCodec() {
  return combineCodec(
    getUpdateTierBookInstructionDataEncoder(),
    getUpdateTierBookInstructionDataDecoder(),
  );
}

/// Creates a [UpdateTierBook] instruction.
Instruction getUpdateTierBookInstruction({
  required Address programAddress,
  required Address authority,
  required Address tierBook,
  required Address systemProgram,
  required FeeTier defaultTier,
  required FeeConfig defaultFee,
  required List<FeeConfig> entries,
}) {
  final instructionData = UpdateTierBookInstructionData(
    defaultTier: defaultTier,
    defaultFee: defaultFee,
    entries: entries,
  );

  return Instruction(
    programAddress: programAddress,
    accounts: [
      AccountMeta(address: authority, role: AccountRole.writableSigner),
      AccountMeta(address: tierBook, role: AccountRole.writable),
      AccountMeta(address: systemProgram, role: AccountRole.readonly),
    ],
    data: getUpdateTierBookInstructionDataEncoder().encode(instructionData),
  );
}

/// Parses a [UpdateTierBook] instruction from raw instruction data.
UpdateTierBookInstructionData parseUpdateTierBookInstruction(
  Instruction instruction,
) {
  return getUpdateTierBookInstructionDataDecoder().decode(instruction.data!);
}
