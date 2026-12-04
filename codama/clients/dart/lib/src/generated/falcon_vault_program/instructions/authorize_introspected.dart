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
class AuthorizeIntrospectedInstructionData {
  const AuthorizeIntrospectedInstructionData({
    required this.actionTag,
    required this.signature,
  }) : discriminator = 2;

  final int discriminator;
  final BigInt actionTag;
  final Uint8List signature;
}

Encoder<AuthorizeIntrospectedInstructionData>
getAuthorizeIntrospectedInstructionDataEncoder() {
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
    (AuthorizeIntrospectedInstructionData value) => <String, Object?>{
      'discriminator': 2,
      'actionTag': value.actionTag,
      'signature': value.signature,
    },
  );
}

Decoder<AuthorizeIntrospectedInstructionData>
getAuthorizeIntrospectedInstructionDataDecoder() {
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
      'codecDescription': 'authorizeIntrospected instruction decoder',
      'expected': expected,
      'bytesLength': bytesLength,
    });
  }

  (AuthorizeIntrospectedInstructionData, int) readTopLevel(
    Uint8List bytes,
    int offset,
  ) {
    getConstantDecoder(getU8Encoder().encode(2)).read(bytes, offset + 0);
    final (map, newOffset) = structDecoder.read(bytes, offset);
    if (newOffset != bytes.length) {
      throwInvalidByteLength(newOffset - offset, bytes.length - offset);
    }

    return (
      AuthorizeIntrospectedInstructionData(
        actionTag: map['actionTag']! as BigInt,
        signature: map['signature']! as Uint8List,
      ),
      newOffset,
    );
  }

  return switch (structDecoder) {
    FixedSizeDecoder<Map<String, Object?>>() =>
      FixedSizeDecoder<AuthorizeIntrospectedInstructionData>(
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
      VariableSizeDecoder<AuthorizeIntrospectedInstructionData>(
        read: readTopLevel,
        maxSize: structDecoder.maxSize,
      ),
  };
}

Codec<
  AuthorizeIntrospectedInstructionData,
  AuthorizeIntrospectedInstructionData
>
getAuthorizeIntrospectedInstructionDataCodec() {
  return combineCodec(
    getAuthorizeIntrospectedInstructionDataEncoder(),
    getAuthorizeIntrospectedInstructionDataDecoder(),
  );
}

/// Creates a [AuthorizeIntrospected] instruction.
Instruction getAuthorizeIntrospectedInstruction({
  required Address programAddress,
  required Address vault,
  required Address instructionsSysvar,
  required BigInt actionTag,
  required Uint8List signature,
}) {
  final instructionData = AuthorizeIntrospectedInstructionData(
    actionTag: actionTag,
    signature: signature,
  );

  return Instruction(
    programAddress: programAddress,
    accounts: [
      AccountMeta(address: vault, role: AccountRole.writable),
      AccountMeta(address: instructionsSysvar, role: AccountRole.readonly),
    ],
    data: getAuthorizeIntrospectedInstructionDataEncoder().encode(
      instructionData,
    ),
  );
}

/// Parses a [AuthorizeIntrospected] instruction from raw instruction data.
AuthorizeIntrospectedInstructionData parseAuthorizeIntrospectedInstruction(
  Instruction instruction,
) {
  return getAuthorizeIntrospectedInstructionDataDecoder().decode(
    instruction.data!,
  );
}
