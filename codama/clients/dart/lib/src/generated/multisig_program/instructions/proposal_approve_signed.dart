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
class ProposalApproveSignedInstructionData {
  const ProposalApproveSignedInstructionData({
    required this.approvalCount,
    required this.memberIndices,
    required this.signatures,
  }) : discriminator = 15;

  final int discriminator;
  final int approvalCount;
  final Uint8List memberIndices;
  final Uint8List signatures;
}

Encoder<ProposalApproveSignedInstructionData>
getProposalApproveSignedInstructionDataEncoder() {
  final structEncoder = getStructEncoder(<(String, Encoder<Object?>)>[
    ('discriminator', getU8Encoder()),
    ('approvalCount', getU8Encoder()),
    (
      'memberIndices',
      fixEncoderSize(getBytesEncoder(), 16, allowTruncation: false),
    ),
    (
      'signatures',
      fixEncoderSize(getBytesEncoder(), 1024, allowTruncation: false),
    ),
  ]);

  return transformEncoder(
    structEncoder,
    (ProposalApproveSignedInstructionData value) => <String, Object?>{
      'discriminator': 15,
      'approvalCount': value.approvalCount,
      'memberIndices': value.memberIndices,
      'signatures': value.signatures,
    },
  );
}

Decoder<ProposalApproveSignedInstructionData>
getProposalApproveSignedInstructionDataDecoder() {
  final structDecoder = getStructDecoder(<(String, Decoder<Object?>)>[
    ('discriminator', getU8Decoder()),
    ('approvalCount', getU8Decoder()),
    ('memberIndices', fixDecoderSize(getBytesDecoder(), 16)),
    ('signatures', fixDecoderSize(getBytesDecoder(), 1024)),
  ]);

  Never throwInvalidByteLength(int expected, int bytesLength) {
    throw SolanaError(SolanaErrorCode.codecsInvalidByteLength, {
      'codecDescription': 'proposalApproveSigned instruction decoder',
      'expected': expected,
      'bytesLength': bytesLength,
    });
  }

  (ProposalApproveSignedInstructionData, int) readTopLevel(
    Uint8List bytes,
    int offset,
  ) {
    getConstantDecoder(getU8Encoder().encode(15)).read(bytes, offset + 0);
    final (map, newOffset) = structDecoder.read(bytes, offset);
    if (newOffset != bytes.length) {
      throwInvalidByteLength(newOffset - offset, bytes.length - offset);
    }

    return (
      ProposalApproveSignedInstructionData(
        approvalCount: map['approvalCount']! as int,
        memberIndices: map['memberIndices']! as Uint8List,
        signatures: map['signatures']! as Uint8List,
      ),
      newOffset,
    );
  }

  return switch (structDecoder) {
    FixedSizeDecoder<Map<String, Object?>>() =>
      FixedSizeDecoder<ProposalApproveSignedInstructionData>(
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
      VariableSizeDecoder<ProposalApproveSignedInstructionData>(
        read: readTopLevel,
        maxSize: structDecoder.maxSize,
      ),
  };
}

Codec<
  ProposalApproveSignedInstructionData,
  ProposalApproveSignedInstructionData
>
getProposalApproveSignedInstructionDataCodec() {
  return combineCodec(
    getProposalApproveSignedInstructionDataEncoder(),
    getProposalApproveSignedInstructionDataDecoder(),
  );
}

/// Creates a [ProposalApproveSigned] instruction.
Instruction getProposalApproveSignedInstruction({
  required Address programAddress,
  required Address multisig,
  required Address proposal,
  required Address clock,
  required int approvalCount,
  required Uint8List memberIndices,
  required Uint8List signatures,
}) {
  final instructionData = ProposalApproveSignedInstructionData(
    approvalCount: approvalCount,
    memberIndices: memberIndices,
    signatures: signatures,
  );

  return Instruction(
    programAddress: programAddress,
    accounts: [
      AccountMeta(address: multisig, role: AccountRole.readonly),
      AccountMeta(address: proposal, role: AccountRole.writable),
      AccountMeta(address: clock, role: AccountRole.readonly),
    ],
    data: getProposalApproveSignedInstructionDataEncoder().encode(
      instructionData,
    ),
  );
}

/// Parses a [ProposalApproveSigned] instruction from raw instruction data.
ProposalApproveSignedInstructionData parseProposalApproveSignedInstruction(
  Instruction instruction,
) {
  return getProposalApproveSignedInstructionDataDecoder().decode(
    instruction.data!,
  );
}
