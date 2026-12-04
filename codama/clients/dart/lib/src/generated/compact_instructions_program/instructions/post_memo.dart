// Auto-generated. Do not edit.
// ignore_for_file: type=lint

import '../pina_pod_codecs.dart';

import 'dart:typed_data';

import 'package:meta/meta.dart';
import 'package:solana_kit_addresses/solana_kit_addresses.dart';
import 'package:solana_kit_codecs_core/solana_kit_codecs_core.dart';
import 'package:solana_kit_codecs_data_structures/solana_kit_codecs_data_structures.dart';
import 'package:solana_kit_codecs_numbers/solana_kit_codecs_numbers.dart';
import 'package:solana_kit_codecs_strings/solana_kit_codecs_strings.dart';
import 'package:solana_kit_errors/solana_kit_errors.dart';
import 'package:solana_kit_instructions/solana_kit_instructions.dart';

@immutable
class PostMemoInstructionData {
  const PostMemoInstructionData({
    required this.expectedRevision,
    required this.memo,
  }) : discriminator = 1;

  final int discriminator;
  final BigInt expectedRevision;
  final String memo;
}

Encoder<PostMemoInstructionData> getPostMemoInstructionDataEncoder() {
  final structEncoder = getStructEncoder(<(String, Encoder<Object?>)>[
    ('discriminator', getU8Encoder()),
    ('expectedRevision', getU64Encoder()),
    (
      'memo',
      getPinaPodBoundedStringEncoder(
        addEncoderSizePrefix(getUtf8Encoder(), getU8Encoder()),
        128,
      ),
    ),
  ]);

  return transformEncoder(
    structEncoder,
    (PostMemoInstructionData value) => <String, Object?>{
      'discriminator': 1,
      'expectedRevision': value.expectedRevision,
      'memo': value.memo,
    },
  );
}

Decoder<PostMemoInstructionData> getPostMemoInstructionDataDecoder() {
  final structDecoder = getStructDecoder(<(String, Decoder<Object?>)>[
    ('discriminator', getU8Decoder()),
    ('expectedRevision', getU64Decoder()),
    (
      'memo',
      getPinaPodBoundedStringDecoder(
        addDecoderSizePrefix(
          getUtf8Decoder(),
          getPinaPodBoundedCountDecoder(getU8Decoder(), 128),
        ),
        128,
      ),
    ),
  ]);

  Never throwInvalidByteLength(int expected, int bytesLength) {
    throw SolanaError(SolanaErrorCode.codecsInvalidByteLength, {
      'codecDescription': 'postMemo instruction decoder',
      'expected': expected,
      'bytesLength': bytesLength,
    });
  }

  (PostMemoInstructionData, int) readTopLevel(Uint8List bytes, int offset) {
    getConstantDecoder(getU8Encoder().encode(1)).read(bytes, offset + 0);
    final (map, newOffset) = structDecoder.read(bytes, offset);
    if (newOffset != bytes.length) {
      throwInvalidByteLength(newOffset - offset, bytes.length - offset);
    }

    return (
      PostMemoInstructionData(
        expectedRevision: map['expectedRevision']! as BigInt,
        memo: map['memo']! as String,
      ),
      newOffset,
    );
  }

  return switch (structDecoder) {
    FixedSizeDecoder<Map<String, Object?>>() =>
      FixedSizeDecoder<PostMemoInstructionData>(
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
      VariableSizeDecoder<PostMemoInstructionData>(
        read: readTopLevel,
        maxSize: structDecoder.maxSize,
      ),
  };
}

Codec<PostMemoInstructionData, PostMemoInstructionData>
getPostMemoInstructionDataCodec() {
  return combineCodec(
    getPostMemoInstructionDataEncoder(),
    getPostMemoInstructionDataDecoder(),
  );
}

/// Creates a [PostMemo] instruction.
Instruction getPostMemoInstruction({
  required Address programAddress,
  required Address authority,
  required Address board,
  required Address systemProgram,
  required BigInt expectedRevision,
  required String memo,
}) {
  final instructionData = PostMemoInstructionData(
    expectedRevision: expectedRevision,
    memo: memo,
  );

  return Instruction(
    programAddress: programAddress,
    accounts: [
      AccountMeta(address: authority, role: AccountRole.writableSigner),
      AccountMeta(address: board, role: AccountRole.writable),
      AccountMeta(address: systemProgram, role: AccountRole.readonly),
    ],
    data: getPostMemoInstructionDataEncoder().encode(instructionData),
  );
}

/// Parses a [PostMemo] instruction from raw instruction data.
PostMemoInstructionData parsePostMemoInstruction(Instruction instruction) {
  return getPostMemoInstructionDataDecoder().decode(instruction.data!);
}
