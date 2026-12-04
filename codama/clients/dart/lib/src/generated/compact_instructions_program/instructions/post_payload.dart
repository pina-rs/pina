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
class PostPayloadInstructionData {
  const PostPayloadInstructionData({
    required this.expectedRevision,
    required this.payload,
  }) : discriminator = 2;

  final int discriminator;
  final BigInt expectedRevision;
  final List<int> payload;
}

Encoder<PostPayloadInstructionData> getPostPayloadInstructionDataEncoder() {
  final structEncoder = getStructEncoder(<(String, Encoder<Object?>)>[
    ('discriminator', getU8Encoder()),
    ('expectedRevision', getU64Encoder()),
    (
      'payload',
      getPinaPodBoundedArrayEncoder(
        getArrayEncoder(
          transformEncoder(getU8Encoder(), (int value) => value),
          size: PrefixedArraySize(getU16Encoder()),
        ),
        1024,
      ),
    ),
  ]);

  return transformEncoder(
    structEncoder,
    (PostPayloadInstructionData value) => <String, Object?>{
      'discriminator': 2,
      'expectedRevision': value.expectedRevision,
      'payload': value.payload,
    },
  );
}

Decoder<PostPayloadInstructionData> getPostPayloadInstructionDataDecoder() {
  final structDecoder = getStructDecoder(<(String, Decoder<Object?>)>[
    ('discriminator', getU8Decoder()),
    ('expectedRevision', getU64Decoder()),
    (
      'payload',
      getPinaPodBoundedArrayDecoder(
        getArrayDecoder(
          getU8Decoder(),
          size: PrefixedArraySize(getU16Decoder()),
        ),
        getPinaPodBoundedCountDecoder(getU16Decoder(), 1024),
        1024,
      ),
    ),
  ]);

  Never throwInvalidByteLength(int expected, int bytesLength) {
    throw SolanaError(SolanaErrorCode.codecsInvalidByteLength, {
      'codecDescription': 'postPayload instruction decoder',
      'expected': expected,
      'bytesLength': bytesLength,
    });
  }

  (PostPayloadInstructionData, int) readTopLevel(Uint8List bytes, int offset) {
    getConstantDecoder(getU8Encoder().encode(2)).read(bytes, offset + 0);
    final (map, newOffset) = structDecoder.read(bytes, offset);
    if (newOffset != bytes.length) {
      throwInvalidByteLength(newOffset - offset, bytes.length - offset);
    }

    return (
      PostPayloadInstructionData(
        expectedRevision: map['expectedRevision']! as BigInt,
        payload: map['payload']! as List<int>,
      ),
      newOffset,
    );
  }

  return switch (structDecoder) {
    FixedSizeDecoder<Map<String, Object?>>() =>
      FixedSizeDecoder<PostPayloadInstructionData>(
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
      VariableSizeDecoder<PostPayloadInstructionData>(
        read: readTopLevel,
        maxSize: structDecoder.maxSize,
      ),
  };
}

Codec<PostPayloadInstructionData, PostPayloadInstructionData>
getPostPayloadInstructionDataCodec() {
  return combineCodec(
    getPostPayloadInstructionDataEncoder(),
    getPostPayloadInstructionDataDecoder(),
  );
}

/// Creates a [PostPayload] instruction.
Instruction getPostPayloadInstruction({
  required Address programAddress,
  required Address authority,
  required Address board,
  required Address systemProgram,
  required BigInt expectedRevision,
  required List<int> payload,
}) {
  final instructionData = PostPayloadInstructionData(
    expectedRevision: expectedRevision,
    payload: payload,
  );

  return Instruction(
    programAddress: programAddress,
    accounts: [
      AccountMeta(address: authority, role: AccountRole.writableSigner),
      AccountMeta(address: board, role: AccountRole.writable),
      AccountMeta(address: systemProgram, role: AccountRole.readonly),
    ],
    data: getPostPayloadInstructionDataEncoder().encode(instructionData),
  );
}

/// Parses a [PostPayload] instruction from raw instruction data.
PostPayloadInstructionData parsePostPayloadInstruction(
  Instruction instruction,
) {
  return getPostPayloadInstructionDataDecoder().decode(instruction.data!);
}
