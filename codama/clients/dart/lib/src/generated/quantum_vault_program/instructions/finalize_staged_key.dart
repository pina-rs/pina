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
class FinalizeStagedKeyInstructionData {
  const FinalizeStagedKeyInstructionData({
    required this.identityHash,
    required this.rawPublicKey,
  }) : discriminator = 5;

  final int discriminator;
  final Uint8List identityHash;
  final List<int> rawPublicKey;
}

Encoder<FinalizeStagedKeyInstructionData>
getFinalizeStagedKeyInstructionDataEncoder() {
  final structEncoder = getStructEncoder(<(String, Encoder<Object?>)>[
    ('discriminator', getU8Encoder()),
    (
      'identityHash',
      fixEncoderSize(getBytesEncoder(), 32, allowTruncation: false),
    ),
    (
      'rawPublicKey',
      getPinaPodBoundedArrayEncoder(
        getArrayEncoder(
          transformEncoder(getU8Encoder(), (int value) => value),
          size: PrefixedArraySize(getU16Encoder()),
        ),
        1312,
      ),
    ),
  ]);

  return transformEncoder(
    structEncoder,
    (FinalizeStagedKeyInstructionData value) => <String, Object?>{
      'discriminator': 5,
      'identityHash': value.identityHash,
      'rawPublicKey': value.rawPublicKey,
    },
  );
}

Decoder<FinalizeStagedKeyInstructionData>
getFinalizeStagedKeyInstructionDataDecoder() {
  final structDecoder = getStructDecoder(<(String, Decoder<Object?>)>[
    ('discriminator', getU8Decoder()),
    ('identityHash', fixDecoderSize(getBytesDecoder(), 32)),
    (
      'rawPublicKey',
      getPinaPodBoundedArrayDecoder(
        getArrayDecoder(
          getU8Decoder(),
          size: PrefixedArraySize(getU16Decoder()),
        ),
        getPinaPodBoundedCountDecoder(getU16Decoder(), 1312),
        1312,
      ),
    ),
  ]);

  Never throwInvalidByteLength(int expected, int bytesLength) {
    throw SolanaError(SolanaErrorCode.codecsInvalidByteLength, {
      'codecDescription': 'finalizeStagedKey instruction decoder',
      'expected': expected,
      'bytesLength': bytesLength,
    });
  }

  (FinalizeStagedKeyInstructionData, int) readTopLevel(
    Uint8List bytes,
    int offset,
  ) {
    getConstantDecoder(getU8Encoder().encode(5)).read(bytes, offset + 0);
    final (map, newOffset) = structDecoder.read(bytes, offset);
    if (newOffset != bytes.length) {
      throwInvalidByteLength(newOffset - offset, bytes.length - offset);
    }

    return (
      FinalizeStagedKeyInstructionData(
        identityHash: map['identityHash']! as Uint8List,
        rawPublicKey: map['rawPublicKey']! as List<int>,
      ),
      newOffset,
    );
  }

  return switch (structDecoder) {
    FixedSizeDecoder<Map<String, Object?>>() =>
      FixedSizeDecoder<FinalizeStagedKeyInstructionData>(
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
      VariableSizeDecoder<FinalizeStagedKeyInstructionData>(
        read: readTopLevel,
        maxSize: structDecoder.maxSize,
      ),
  };
}

Codec<FinalizeStagedKeyInstructionData, FinalizeStagedKeyInstructionData>
getFinalizeStagedKeyInstructionDataCodec() {
  return combineCodec(
    getFinalizeStagedKeyInstructionDataEncoder(),
    getFinalizeStagedKeyInstructionDataDecoder(),
  );
}

/// Creates a [FinalizeStagedKey] instruction.
Instruction getFinalizeStagedKeyInstruction({
  required Address programAddress,
  required Address stagedKey,
  required Uint8List identityHash,
  required List<int> rawPublicKey,
}) {
  final instructionData = FinalizeStagedKeyInstructionData(
    identityHash: identityHash,
    rawPublicKey: rawPublicKey,
  );

  return Instruction(
    programAddress: programAddress,
    accounts: [AccountMeta(address: stagedKey, role: AccountRole.writable)],
    data: getFinalizeStagedKeyInstructionDataEncoder().encode(instructionData),
  );
}

/// Parses a [FinalizeStagedKey] instruction from raw instruction data.
FinalizeStagedKeyInstructionData parseFinalizeStagedKeyInstruction(
  Instruction instruction,
) {
  return getFinalizeStagedKeyInstructionDataDecoder().decode(instruction.data!);
}
