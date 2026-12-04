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
class AuthorizeMlDsa44InstructionData {
  const AuthorizeMlDsa44InstructionData({
    required this.actionTag,
    required this.signature,
  }) : discriminator = 6;

  final int discriminator;
  final BigInt actionTag;
  final List<int> signature;
}

Encoder<AuthorizeMlDsa44InstructionData>
getAuthorizeMlDsa44InstructionDataEncoder() {
  final structEncoder = getStructEncoder(<(String, Encoder<Object?>)>[
    ('discriminator', getU8Encoder()),
    ('actionTag', getU64Encoder()),
    (
      'signature',
      getPinaPodBoundedArrayEncoder(
        getArrayEncoder(
          transformEncoder(getU8Encoder(), (int value) => value),
          size: PrefixedArraySize(getU16Encoder()),
        ),
        2420,
      ),
    ),
  ]);

  return transformEncoder(
    structEncoder,
    (AuthorizeMlDsa44InstructionData value) => <String, Object?>{
      'discriminator': 6,
      'actionTag': value.actionTag,
      'signature': value.signature,
    },
  );
}

Decoder<AuthorizeMlDsa44InstructionData>
getAuthorizeMlDsa44InstructionDataDecoder() {
  final structDecoder = getStructDecoder(<(String, Decoder<Object?>)>[
    ('discriminator', getU8Decoder()),
    ('actionTag', getU64Decoder()),
    (
      'signature',
      getPinaPodBoundedArrayDecoder(
        getArrayDecoder(
          getU8Decoder(),
          size: PrefixedArraySize(getU16Decoder()),
        ),
        getPinaPodBoundedCountDecoder(getU16Decoder(), 2420),
        2420,
      ),
    ),
  ]);

  Never throwInvalidByteLength(int expected, int bytesLength) {
    throw SolanaError(SolanaErrorCode.codecsInvalidByteLength, {
      'codecDescription': 'authorizeMlDsa44 instruction decoder',
      'expected': expected,
      'bytesLength': bytesLength,
    });
  }

  (AuthorizeMlDsa44InstructionData, int) readTopLevel(
    Uint8List bytes,
    int offset,
  ) {
    getConstantDecoder(getU8Encoder().encode(6)).read(bytes, offset + 0);
    final (map, newOffset) = structDecoder.read(bytes, offset);
    if (newOffset != bytes.length) {
      throwInvalidByteLength(newOffset - offset, bytes.length - offset);
    }

    return (
      AuthorizeMlDsa44InstructionData(
        actionTag: map['actionTag']! as BigInt,
        signature: map['signature']! as List<int>,
      ),
      newOffset,
    );
  }

  return switch (structDecoder) {
    FixedSizeDecoder<Map<String, Object?>>() =>
      FixedSizeDecoder<AuthorizeMlDsa44InstructionData>(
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
      VariableSizeDecoder<AuthorizeMlDsa44InstructionData>(
        read: readTopLevel,
        maxSize: structDecoder.maxSize,
      ),
  };
}

Codec<AuthorizeMlDsa44InstructionData, AuthorizeMlDsa44InstructionData>
getAuthorizeMlDsa44InstructionDataCodec() {
  return combineCodec(
    getAuthorizeMlDsa44InstructionDataEncoder(),
    getAuthorizeMlDsa44InstructionDataDecoder(),
  );
}

/// Creates a [AuthorizeMlDsa44] instruction.
Instruction getAuthorizeMlDsa44Instruction({
  required Address programAddress,
  required Address vault,
  required Address stagedKey,
  required BigInt actionTag,
  required List<int> signature,
}) {
  final instructionData = AuthorizeMlDsa44InstructionData(
    actionTag: actionTag,
    signature: signature,
  );

  return Instruction(
    programAddress: programAddress,
    accounts: [
      AccountMeta(address: vault, role: AccountRole.writable),
      AccountMeta(address: stagedKey, role: AccountRole.readonly),
    ],
    data: getAuthorizeMlDsa44InstructionDataEncoder().encode(instructionData),
  );
}

/// Parses a [AuthorizeMlDsa44] instruction from raw instruction data.
AuthorizeMlDsa44InstructionData parseAuthorizeMlDsa44Instruction(
  Instruction instruction,
) {
  return getAuthorizeMlDsa44InstructionDataDecoder().decode(instruction.data!);
}
