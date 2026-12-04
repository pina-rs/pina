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
class AuthorizeWinternitzInstructionData {
  const AuthorizeWinternitzInstructionData({
    required this.actionTag,
    required this.publicKey,
    required this.signature,
  }) : discriminator = 1;

  final int discriminator;
  final BigInt actionTag;
  final Uint8List publicKey;
  final List<int> signature;
}

Encoder<AuthorizeWinternitzInstructionData>
getAuthorizeWinternitzInstructionDataEncoder() {
  final structEncoder = getStructEncoder(<(String, Encoder<Object?>)>[
    ('discriminator', getU8Encoder()),
    ('actionTag', getU64Encoder()),
    (
      'publicKey',
      fixEncoderSize(getBytesEncoder(), 41, allowTruncation: false),
    ),
    (
      'signature',
      getPinaPodBoundedArrayEncoder(
        getArrayEncoder(
          transformEncoder(getU8Encoder(), (int value) => value),
          size: PrefixedArraySize(getU16Encoder()),
        ),
        849,
      ),
    ),
  ]);

  return transformEncoder(
    structEncoder,
    (AuthorizeWinternitzInstructionData value) => <String, Object?>{
      'discriminator': 1,
      'actionTag': value.actionTag,
      'publicKey': value.publicKey,
      'signature': value.signature,
    },
  );
}

Decoder<AuthorizeWinternitzInstructionData>
getAuthorizeWinternitzInstructionDataDecoder() {
  final structDecoder = getStructDecoder(<(String, Decoder<Object?>)>[
    ('discriminator', getU8Decoder()),
    ('actionTag', getU64Decoder()),
    ('publicKey', fixDecoderSize(getBytesDecoder(), 41)),
    (
      'signature',
      getPinaPodBoundedArrayDecoder(
        getArrayDecoder(
          getU8Decoder(),
          size: PrefixedArraySize(getU16Decoder()),
        ),
        getPinaPodBoundedCountDecoder(getU16Decoder(), 849),
        849,
      ),
    ),
  ]);

  Never throwInvalidByteLength(int expected, int bytesLength) {
    throw SolanaError(SolanaErrorCode.codecsInvalidByteLength, {
      'codecDescription': 'authorizeWinternitz instruction decoder',
      'expected': expected,
      'bytesLength': bytesLength,
    });
  }

  (AuthorizeWinternitzInstructionData, int) readTopLevel(
    Uint8List bytes,
    int offset,
  ) {
    getConstantDecoder(getU8Encoder().encode(1)).read(bytes, offset + 0);
    final (map, newOffset) = structDecoder.read(bytes, offset);
    if (newOffset != bytes.length) {
      throwInvalidByteLength(newOffset - offset, bytes.length - offset);
    }

    return (
      AuthorizeWinternitzInstructionData(
        actionTag: map['actionTag']! as BigInt,
        publicKey: map['publicKey']! as Uint8List,
        signature: map['signature']! as List<int>,
      ),
      newOffset,
    );
  }

  return switch (structDecoder) {
    FixedSizeDecoder<Map<String, Object?>>() =>
      FixedSizeDecoder<AuthorizeWinternitzInstructionData>(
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
      VariableSizeDecoder<AuthorizeWinternitzInstructionData>(
        read: readTopLevel,
        maxSize: structDecoder.maxSize,
      ),
  };
}

Codec<AuthorizeWinternitzInstructionData, AuthorizeWinternitzInstructionData>
getAuthorizeWinternitzInstructionDataCodec() {
  return combineCodec(
    getAuthorizeWinternitzInstructionDataEncoder(),
    getAuthorizeWinternitzInstructionDataDecoder(),
  );
}

/// Creates a [AuthorizeWinternitz] instruction.
Instruction getAuthorizeWinternitzInstruction({
  required Address programAddress,
  required Address vault,
  required BigInt actionTag,
  required Uint8List publicKey,
  required List<int> signature,
}) {
  final instructionData = AuthorizeWinternitzInstructionData(
    actionTag: actionTag,
    publicKey: publicKey,
    signature: signature,
  );

  return Instruction(
    programAddress: programAddress,
    accounts: [AccountMeta(address: vault, role: AccountRole.writable)],
    data: getAuthorizeWinternitzInstructionDataEncoder().encode(
      instructionData,
    ),
  );
}

/// Parses a [AuthorizeWinternitz] instruction from raw instruction data.
AuthorizeWinternitzInstructionData parseAuthorizeWinternitzInstruction(
  Instruction instruction,
) {
  return getAuthorizeWinternitzInstructionDataDecoder().decode(
    instruction.data!,
  );
}
