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

@immutable
class ApproveDisclosureSignedInstructionData {
  const ApproveDisclosureSignedInstructionData({
    required this.approvalCount,
    required this.custodianIndices,
    required this.signatures,
  }) : discriminator = 18;

  final int discriminator;
  final int approvalCount;
  final Uint8List custodianIndices;
  final Uint8List signatures;
}

Encoder<ApproveDisclosureSignedInstructionData>
getApproveDisclosureSignedInstructionDataEncoder() {
  final structEncoder = getStructEncoder(<(String, Encoder<Object?>)>[
    ('discriminator', getU8Encoder()),
    ('approvalCount', getU8Encoder()),
    (
      'custodianIndices',
      fixEncoderSize(getBytesEncoder(), 3, allowTruncation: false),
    ),
    (
      'signatures',
      fixEncoderSize(getBytesEncoder(), 192, allowTruncation: false),
    ),
  ]);

  return transformEncoder(
    structEncoder,
    (ApproveDisclosureSignedInstructionData value) => <String, Object?>{
      'discriminator': 18,
      'approvalCount': value.approvalCount,
      'custodianIndices': value.custodianIndices,
      'signatures': value.signatures,
    },
  );
}

Decoder<ApproveDisclosureSignedInstructionData>
getApproveDisclosureSignedInstructionDataDecoder() {
  final structDecoder = getStructDecoder(<(String, Decoder<Object?>)>[
    ('discriminator', getU8Decoder()),
    ('approvalCount', getU8Decoder()),
    ('custodianIndices', fixDecoderSize(getBytesDecoder(), 3)),
    ('signatures', fixDecoderSize(getBytesDecoder(), 192)),
  ]);

  Never throwInvalidByteLength(int expected, int bytesLength) {
    throw SolanaError(SolanaErrorCode.codecsInvalidByteLength, {
      'codecDescription': 'approveDisclosureSigned instruction decoder',
      'expected': expected,
      'bytesLength': bytesLength,
    });
  }

  (ApproveDisclosureSignedInstructionData, int) readTopLevel(
    Uint8List bytes,
    int offset,
  ) {
    getConstantDecoder(getU8Encoder().encode(18)).read(bytes, offset + 0);
    final (map, newOffset) = structDecoder.read(bytes, offset);
    if (newOffset != bytes.length) {
      throwInvalidByteLength(newOffset - offset, bytes.length - offset);
    }

    return (
      ApproveDisclosureSignedInstructionData(
        approvalCount: map['approvalCount']! as int,
        custodianIndices: map['custodianIndices']! as Uint8List,
        signatures: map['signatures']! as Uint8List,
      ),
      newOffset,
    );
  }

  return switch (structDecoder) {
    FixedSizeDecoder<Map<String, Object?>>() =>
      FixedSizeDecoder<ApproveDisclosureSignedInstructionData>(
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
      VariableSizeDecoder<ApproveDisclosureSignedInstructionData>(
        read: readTopLevel,
        maxSize: structDecoder.maxSize,
      ),
  };
}

Codec<
  ApproveDisclosureSignedInstructionData,
  ApproveDisclosureSignedInstructionData
>
getApproveDisclosureSignedInstructionDataCodec() {
  return combineCodec(
    getApproveDisclosureSignedInstructionDataEncoder(),
    getApproveDisclosureSignedInstructionDataDecoder(),
  );
}

/// Creates a [ApproveDisclosureSigned] instruction.
Instruction getApproveDisclosureSignedInstruction({
  required Address programAddress,
  required Address poolConfig,
  required Address custodianRegistry,
  required Address disclosureRequest,
  required Address disclosureLog,
  required Address clock,
  required int approvalCount,
  required Uint8List custodianIndices,
  required Uint8List signatures,
}) {
  final instructionData = ApproveDisclosureSignedInstructionData(
    approvalCount: approvalCount,
    custodianIndices: custodianIndices,
    signatures: signatures,
  );

  return Instruction(
    programAddress: programAddress,
    accounts: [
      AccountMeta(address: poolConfig, role: AccountRole.readonly),
      AccountMeta(address: custodianRegistry, role: AccountRole.readonly),
      AccountMeta(address: disclosureRequest, role: AccountRole.writable),
      AccountMeta(address: disclosureLog, role: AccountRole.writable),
      AccountMeta(address: clock, role: AccountRole.readonly),
    ],
    data: getApproveDisclosureSignedInstructionDataEncoder().encode(
      instructionData,
    ),
  );
}

/// Parses a [ApproveDisclosureSigned] instruction from raw instruction data.
ApproveDisclosureSignedInstructionData parseApproveDisclosureSignedInstruction(
  Instruction instruction,
) {
  return getApproveDisclosureSignedInstructionDataDecoder().decode(
    instruction.data!,
  );
}
