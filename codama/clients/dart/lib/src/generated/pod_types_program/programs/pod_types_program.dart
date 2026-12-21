// Auto-generated. Do not edit.
// ignore_for_file: type=lint

import 'dart:typed_data';

import 'package:solana_kit_addresses/solana_kit_addresses.dart';
import 'package:solana_kit_codecs_core/solana_kit_codecs_core.dart';
import 'package:solana_kit_codecs_numbers/solana_kit_codecs_numbers.dart';
import 'package:solana_kit_errors/solana_kit_errors.dart';
import 'package:solana_kit_instructions/solana_kit_instructions.dart';

import '../instructions/instructions.dart';

/// The address of the PodTypesProgram program.
const podTypesProgramProgramAddress = Address(
  'DgdMeQUEg3L1rHcuBtwQSg5EAEUof2W8z8yT86FVY2JP',
);

/// Known accounts for the PodTypesProgram program.
enum PodTypesProgramAccount { policyAccount, tierBook }

/// Known instructions for the PodTypesProgram program.
enum PodTypesProgramInstruction {
  initializePolicy,
  updatePolicy,
  initializeTierBook,
  updateTierBook,
}

/// Identifies the type of a PodTypesProgram instruction.
PodTypesProgramInstruction identifyPodTypesProgramInstruction(Uint8List data) {
  if (containsBytes(data, getU8Encoder().encode(0), 0)) {
    return PodTypesProgramInstruction.initializePolicy;
  }
  if (containsBytes(data, getU8Encoder().encode(1), 0)) {
    return PodTypesProgramInstruction.updatePolicy;
  }
  if (containsBytes(data, getU8Encoder().encode(2), 0)) {
    return PodTypesProgramInstruction.initializeTierBook;
  }
  if (containsBytes(data, getU8Encoder().encode(3), 0)) {
    return PodTypesProgramInstruction.updateTierBook;
  }

  throw SolanaError(SolanaErrorCode.programClientsFailedToIdentifyInstruction, {
    'instructionData': data,
    'programName': 'podTypesProgram',
  });
}

/// A parsed instruction from the PodTypesProgram program.
sealed class ParsedPodTypesProgramInstruction {
  const ParsedPodTypesProgramInstruction(this.instructionType);

  final PodTypesProgramInstruction instructionType;
}

/// A parsed InitializePolicy instruction.
final class ParsedInitializePolicy extends ParsedPodTypesProgramInstruction {
  const ParsedInitializePolicy({required this.data})
    : super(PodTypesProgramInstruction.initializePolicy);

  final InitializePolicyInstructionData data;
}

/// A parsed UpdatePolicy instruction.
final class ParsedUpdatePolicy extends ParsedPodTypesProgramInstruction {
  const ParsedUpdatePolicy({required this.data})
    : super(PodTypesProgramInstruction.updatePolicy);

  final UpdatePolicyInstructionData data;
}

/// A parsed InitializeTierBook instruction.
final class ParsedInitializeTierBook extends ParsedPodTypesProgramInstruction {
  const ParsedInitializeTierBook({required this.data})
    : super(PodTypesProgramInstruction.initializeTierBook);

  final InitializeTierBookInstructionData data;
}

/// A parsed UpdateTierBook instruction.
final class ParsedUpdateTierBook extends ParsedPodTypesProgramInstruction {
  const ParsedUpdateTierBook({required this.data})
    : super(PodTypesProgramInstruction.updateTierBook);

  final UpdateTierBookInstructionData data;
}

/// Parses a PodTypesProgram instruction.
ParsedPodTypesProgramInstruction parsePodTypesProgramInstruction(
  Instruction instruction,
) {
  return switch (identifyPodTypesProgramInstruction(
    instruction.data ?? Uint8List(0),
  )) {
    PodTypesProgramInstruction.initializePolicy => ParsedInitializePolicy(
      data: parseInitializePolicyInstruction(instruction),
    ),
    PodTypesProgramInstruction.updatePolicy => ParsedUpdatePolicy(
      data: parseUpdatePolicyInstruction(instruction),
    ),
    PodTypesProgramInstruction.initializeTierBook => ParsedInitializeTierBook(
      data: parseInitializeTierBookInstruction(instruction),
    ),
    PodTypesProgramInstruction.updateTierBook => ParsedUpdateTierBook(
      data: parseUpdateTierBookInstruction(instruction),
    ),
  };
}
