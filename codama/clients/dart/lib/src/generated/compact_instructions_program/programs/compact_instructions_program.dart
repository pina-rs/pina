// Auto-generated. Do not edit.
// ignore_for_file: type=lint

import 'dart:typed_data';

import 'package:solana_kit_addresses/solana_kit_addresses.dart';
import 'package:solana_kit_codecs_core/solana_kit_codecs_core.dart';
import 'package:solana_kit_codecs_numbers/solana_kit_codecs_numbers.dart';
import 'package:solana_kit_errors/solana_kit_errors.dart';
import 'package:solana_kit_instructions/solana_kit_instructions.dart';

import '../instructions/instructions.dart';

/// The address of the CompactInstructionsProgram program.
const compactInstructionsProgramProgramAddress = Address(
  '8ymf3QdFVfQ9d9zYdEYrbqa1N2voPdzCPFR3GDHCiuYS',
);

/// Known accounts for the CompactInstructionsProgram program.
enum CompactInstructionsProgramAccount { messageBoard }

/// Known instructions for the CompactInstructionsProgram program.
enum CompactInstructionsProgramInstruction { initialize, postMemo, postPayload }

/// Identifies the type of a CompactInstructionsProgram instruction.
CompactInstructionsProgramInstruction
identifyCompactInstructionsProgramInstruction(Uint8List data) {
  if (containsBytes(data, getU8Encoder().encode(0), 0)) {
    return CompactInstructionsProgramInstruction.initialize;
  }
  if (containsBytes(data, getU8Encoder().encode(1), 0)) {
    return CompactInstructionsProgramInstruction.postMemo;
  }
  if (containsBytes(data, getU8Encoder().encode(2), 0)) {
    return CompactInstructionsProgramInstruction.postPayload;
  }

  throw SolanaError(SolanaErrorCode.programClientsFailedToIdentifyInstruction, {
    'instructionData': data,
    'programName': 'compactInstructionsProgram',
  });
}

/// A parsed instruction from the CompactInstructionsProgram program.
sealed class ParsedCompactInstructionsProgramInstruction {
  const ParsedCompactInstructionsProgramInstruction(this.instructionType);

  final CompactInstructionsProgramInstruction instructionType;
}

/// A parsed Initialize instruction.
final class ParsedInitialize
    extends ParsedCompactInstructionsProgramInstruction {
  const ParsedInitialize({required this.data})
    : super(CompactInstructionsProgramInstruction.initialize);

  final InitializeInstructionData data;
}

/// A parsed PostMemo instruction.
final class ParsedPostMemo extends ParsedCompactInstructionsProgramInstruction {
  const ParsedPostMemo({required this.data})
    : super(CompactInstructionsProgramInstruction.postMemo);

  final PostMemoInstructionData data;
}

/// A parsed PostPayload instruction.
final class ParsedPostPayload
    extends ParsedCompactInstructionsProgramInstruction {
  const ParsedPostPayload({required this.data})
    : super(CompactInstructionsProgramInstruction.postPayload);

  final PostPayloadInstructionData data;
}

/// Parses a CompactInstructionsProgram instruction.
ParsedCompactInstructionsProgramInstruction
parseCompactInstructionsProgramInstruction(Instruction instruction) {
  return switch (identifyCompactInstructionsProgramInstruction(
    instruction.data ?? Uint8List(0),
  )) {
    CompactInstructionsProgramInstruction.initialize => ParsedInitialize(
      data: parseInitializeInstruction(instruction),
    ),
    CompactInstructionsProgramInstruction.postMemo => ParsedPostMemo(
      data: parsePostMemoInstruction(instruction),
    ),
    CompactInstructionsProgramInstruction.postPayload => ParsedPostPayload(
      data: parsePostPayloadInstruction(instruction),
    ),
  };
}
