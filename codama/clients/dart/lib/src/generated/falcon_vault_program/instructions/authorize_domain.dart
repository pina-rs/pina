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

@immutable
class AuthorizeDomainInstructionData {
  const AuthorizeDomainInstructionData({
    required this.actionTag,
    required this.signature,
  }) : discriminator = 1;

  final int discriminator;
  final BigInt actionTag;
  final Uint8List signature;
}

Encoder<AuthorizeDomainInstructionData>
getAuthorizeDomainInstructionDataEncoder() {
  final structEncoder = getStructEncoder(<(String, Encoder<Object?>)>[
    ('discriminator', getU8Encoder()),
    ('actionTag', getU64Encoder()),
    (
      'signature',
      getPinaPodBoundedBytesEncoder(
        addEncoderSizePrefix(getBytesEncoder(), getU16Encoder()),
        666,
      ),
    ),
  ]);

  return transformEncoder(
    structEncoder,
    (AuthorizeDomainInstructionData value) => <String, Object?>{
      'discriminator': 1,
      'actionTag': value.actionTag,
      'signature': value.signature,
    },
  );
}

Decoder<AuthorizeDomainInstructionData>
getAuthorizeDomainInstructionDataDecoder() {
  final structDecoder = getStructDecoder(<(String, Decoder<Object?>)>[
    ('discriminator', getU8Decoder()),
    ('actionTag', getU64Decoder()),
    (
      'signature',
      getPinaPodBoundedBytesDecoder(
        addDecoderSizePrefix(
          getBytesDecoder(),
          getPinaPodBoundedCountDecoder(getU16Decoder(), 666),
        ),
        666,
      ),
    ),
  ]);

  Never throwInvalidByteLength(int expected, int bytesLength) {
    throw SolanaError(SolanaErrorCode.codecsInvalidByteLength, {
      'codecDescription': 'authorizeDomain instruction decoder',
      'expected': expected,
      'bytesLength': bytesLength,
    });
  }

  (AuthorizeDomainInstructionData, int) readTopLevel(
    Uint8List bytes,
    int offset,
  ) {
    getConstantDecoder(getU8Encoder().encode(1)).read(bytes, offset + 0);
    final (map, newOffset) = structDecoder.read(bytes, offset);
    if (newOffset != bytes.length) {
      throwInvalidByteLength(newOffset - offset, bytes.length - offset);
    }

    return (
      AuthorizeDomainInstructionData(
        actionTag: map['actionTag']! as BigInt,
        signature: map['signature']! as Uint8List,
      ),
      newOffset,
    );
  }

  return switch (structDecoder) {
    FixedSizeDecoder<Map<String, Object?>>() =>
      FixedSizeDecoder<AuthorizeDomainInstructionData>(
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
      VariableSizeDecoder<AuthorizeDomainInstructionData>(
        read: readTopLevel,
        maxSize: structDecoder.maxSize,
      ),
  };
}

Codec<AuthorizeDomainInstructionData, AuthorizeDomainInstructionData>
getAuthorizeDomainInstructionDataCodec() {
  return combineCodec(
    getAuthorizeDomainInstructionDataEncoder(),
    getAuthorizeDomainInstructionDataDecoder(),
  );
}

/// Creates a [AuthorizeDomain] instruction.
Instruction getAuthorizeDomainInstruction({
  required Address programAddress,
  required Address vault,
  required BigInt actionTag,
  required Uint8List signature,
}) {
  final instructionData = AuthorizeDomainInstructionData(
    actionTag: actionTag,
    signature: signature,
  );

  return Instruction(
    programAddress: programAddress,
    accounts: [AccountMeta(address: vault, role: AccountRole.writable)],
    data: getAuthorizeDomainInstructionDataEncoder().encode(instructionData),
  );
}

/// Parses a [AuthorizeDomain] instruction from raw instruction data.
AuthorizeDomainInstructionData parseAuthorizeDomainInstruction(
  Instruction instruction,
) {
  return getAuthorizeDomainInstructionDataDecoder().decode(instruction.data!);
}
