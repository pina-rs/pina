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
import '../types/market_policy.dart';

@immutable
class UpdatePolicyInstructionData {
  const UpdatePolicyInstructionData({
    required this.policy,
    required this.overrideFee,
    required this.defaultTier,
  }) : discriminator = 1;

  final int discriminator;
  final MarketPolicy policy;
  final FeeConfig? overrideFee;
  final FeeTier defaultTier;
}

Encoder<UpdatePolicyInstructionData> getUpdatePolicyInstructionDataEncoder() {
  final structEncoder = getStructEncoder(<(String, Encoder<Object?>)>[
    ('discriminator', getU8Encoder()),
    ('policy', getMarketPolicyEncoder()),
    (
      'overrideFee',
      getNullableEncoder<FeeConfig>(
        transformEncoder(
          fixEncoderSize(getFeeConfigEncoder(), 4, allowTruncation: false),
          (FeeConfig value) => value,
        ),
        noneValue: const ZeroesNoneValue(),
      ),
    ),
    ('defaultTier', getFeeTierEncoder()),
  ]);

  return transformEncoder(
    structEncoder,
    (UpdatePolicyInstructionData value) => <String, Object?>{
      'discriminator': 1,
      'policy': value.policy,
      'overrideFee': value.overrideFee,
      'defaultTier': value.defaultTier,
    },
  );
}

Decoder<UpdatePolicyInstructionData> getUpdatePolicyInstructionDataDecoder() {
  final structDecoder = getStructDecoder(<(String, Decoder<Object?>)>[
    ('discriminator', getU8Decoder()),
    ('policy', getMarketPolicyDecoder()),
    (
      'overrideFee',
      getNullableDecoder<FeeConfig>(
        fixDecoderSize(getFeeConfigDecoder(), 4),
        noneValue: const ZeroesNoneValue(),
      ),
    ),
    ('defaultTier', getFeeTierDecoder()),
  ]);

  Never throwInvalidByteLength(int expected, int bytesLength) {
    throw SolanaError(SolanaErrorCode.codecsInvalidByteLength, {
      'codecDescription': 'updatePolicy instruction decoder',
      'expected': expected,
      'bytesLength': bytesLength,
    });
  }

  (UpdatePolicyInstructionData, int) readTopLevel(Uint8List bytes, int offset) {
    getConstantDecoder(getU8Encoder().encode(1)).read(bytes, offset + 0);
    final (map, newOffset) = structDecoder.read(bytes, offset);
    if (newOffset != bytes.length) {
      throwInvalidByteLength(newOffset - offset, bytes.length - offset);
    }

    return (
      UpdatePolicyInstructionData(
        policy: map['policy']! as MarketPolicy,
        overrideFee: map['overrideFee'] as FeeConfig?,
        defaultTier: map['defaultTier']! as FeeTier,
      ),
      newOffset,
    );
  }

  return switch (structDecoder) {
    FixedSizeDecoder<Map<String, Object?>>() =>
      FixedSizeDecoder<UpdatePolicyInstructionData>(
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
      VariableSizeDecoder<UpdatePolicyInstructionData>(
        read: readTopLevel,
        maxSize: structDecoder.maxSize,
      ),
  };
}

Codec<UpdatePolicyInstructionData, UpdatePolicyInstructionData>
getUpdatePolicyInstructionDataCodec() {
  return combineCodec(
    getUpdatePolicyInstructionDataEncoder(),
    getUpdatePolicyInstructionDataDecoder(),
  );
}

/// Creates a [UpdatePolicy] instruction.
Instruction getUpdatePolicyInstruction({
  required Address programAddress,
  required Address authority,
  required Address policyAccount,
  required MarketPolicy policy,
  required FeeConfig? overrideFee,
  required FeeTier defaultTier,
}) {
  final instructionData = UpdatePolicyInstructionData(
    policy: policy,
    overrideFee: overrideFee,
    defaultTier: defaultTier,
  );

  return Instruction(
    programAddress: programAddress,
    accounts: [
      AccountMeta(address: authority, role: AccountRole.writableSigner),
      AccountMeta(address: policyAccount, role: AccountRole.writable),
    ],
    data: getUpdatePolicyInstructionDataEncoder().encode(instructionData),
  );
}

/// Parses a [UpdatePolicy] instruction from raw instruction data.
UpdatePolicyInstructionData parseUpdatePolicyInstruction(
  Instruction instruction,
) {
  return getUpdatePolicyInstructionDataDecoder().decode(instruction.data!);
}
