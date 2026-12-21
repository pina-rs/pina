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
import '../types/market_policy.dart';

@immutable
class InitializePolicyInstructionData {
  const InitializePolicyInstructionData({
    required this.bump,
    required this.policy,
    required this.overrideFee,
    required this.tiers,
  }) : discriminator = 0;

  final int discriminator;
  final int bump;
  final MarketPolicy policy;
  final FeeConfig? overrideFee;
  final List<FeeConfig> tiers;
}

Encoder<InitializePolicyInstructionData>
getInitializePolicyInstructionDataEncoder() {
  final structEncoder = getStructEncoder(<(String, Encoder<Object?>)>[
    ('discriminator', getU8Encoder()),
    ('bump', getU8Encoder()),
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
    (
      'tiers',
      getArrayEncoder(
        transformEncoder(
          fixEncoderSize(getFeeConfigEncoder(), 4, allowTruncation: false),
          (FeeConfig value) => value,
        ),
        size: FixedArraySize(2),
      ),
    ),
  ]);

  return transformEncoder(
    structEncoder,
    (InitializePolicyInstructionData value) => <String, Object?>{
      'discriminator': 0,
      'bump': value.bump,
      'policy': value.policy,
      'overrideFee': value.overrideFee,
      'tiers': value.tiers,
    },
  );
}

Decoder<InitializePolicyInstructionData>
getInitializePolicyInstructionDataDecoder() {
  final structDecoder = getStructDecoder(<(String, Decoder<Object?>)>[
    ('discriminator', getU8Decoder()),
    ('bump', getU8Decoder()),
    ('policy', getMarketPolicyDecoder()),
    (
      'overrideFee',
      getNullableDecoder<FeeConfig>(
        fixDecoderSize(getFeeConfigDecoder(), 4),
        noneValue: const ZeroesNoneValue(),
      ),
    ),
    (
      'tiers',
      getArrayDecoder(
        fixDecoderSize(getFeeConfigDecoder(), 4),
        size: FixedArraySize(2),
      ),
    ),
  ]);

  Never throwInvalidByteLength(int expected, int bytesLength) {
    throw SolanaError(SolanaErrorCode.codecsInvalidByteLength, {
      'codecDescription': 'initializePolicy instruction decoder',
      'expected': expected,
      'bytesLength': bytesLength,
    });
  }

  (InitializePolicyInstructionData, int) readTopLevel(
    Uint8List bytes,
    int offset,
  ) {
    getConstantDecoder(getU8Encoder().encode(0)).read(bytes, offset + 0);
    final (map, newOffset) = structDecoder.read(bytes, offset);
    if (newOffset != bytes.length) {
      throwInvalidByteLength(newOffset - offset, bytes.length - offset);
    }

    return (
      InitializePolicyInstructionData(
        bump: map['bump']! as int,
        policy: map['policy']! as MarketPolicy,
        overrideFee: map['overrideFee'] as FeeConfig?,
        tiers: map['tiers']! as List<FeeConfig>,
      ),
      newOffset,
    );
  }

  return switch (structDecoder) {
    FixedSizeDecoder<Map<String, Object?>>() =>
      FixedSizeDecoder<InitializePolicyInstructionData>(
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
      VariableSizeDecoder<InitializePolicyInstructionData>(
        read: readTopLevel,
        maxSize: structDecoder.maxSize,
      ),
  };
}

Codec<InitializePolicyInstructionData, InitializePolicyInstructionData>
getInitializePolicyInstructionDataCodec() {
  return combineCodec(
    getInitializePolicyInstructionDataEncoder(),
    getInitializePolicyInstructionDataDecoder(),
  );
}

/// Creates a [InitializePolicy] instruction.
Instruction getInitializePolicyInstruction({
  required Address programAddress,
  required Address authority,
  required Address policyAccount,
  required Address systemProgram,
  required int bump,
  required MarketPolicy policy,
  required FeeConfig? overrideFee,
  required List<FeeConfig> tiers,
}) {
  final instructionData = InitializePolicyInstructionData(
    bump: bump,
    policy: policy,
    overrideFee: overrideFee,
    tiers: tiers,
  );

  return Instruction(
    programAddress: programAddress,
    accounts: [
      AccountMeta(address: authority, role: AccountRole.writableSigner),
      AccountMeta(address: policyAccount, role: AccountRole.writable),
      AccountMeta(address: systemProgram, role: AccountRole.readonly),
    ],
    data: getInitializePolicyInstructionDataEncoder().encode(instructionData),
  );
}

/// Parses a [InitializePolicy] instruction from raw instruction data.
InitializePolicyInstructionData parseInitializePolicyInstruction(
  Instruction instruction,
) {
  return getInitializePolicyInstructionDataDecoder().decode(instruction.data!);
}
