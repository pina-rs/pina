// Auto-generated. Do not edit.
// ignore_for_file: type=lint

import 'dart:typed_data';

import 'package:solana_kit_addresses/solana_kit_addresses.dart';
import 'package:solana_kit_codecs_core/solana_kit_codecs_core.dart';
import 'package:solana_kit_codecs_numbers/solana_kit_codecs_numbers.dart';
import 'package:solana_kit_errors/solana_kit_errors.dart';
import 'package:solana_kit_instructions/solana_kit_instructions.dart';

import '../instructions/instructions.dart';

/// The address of the QuantumVaultProgram program.
const quantumVaultProgramProgramAddress = Address(
  '3K2o269QaN1NVe9LKqr7HLqspB9AWwzhi9F5HEFzJSva',
);

/// Known accounts for the QuantumVaultProgram program.
enum QuantumVaultProgramAccount { vault }

/// Known instructions for the QuantumVaultProgram program.
enum QuantumVaultProgramInstruction {
  initializeVault,
  authorizeWinternitz,
  authorizeXmss,
  initStagedKey,
  growStagedKey,
  finalizeStagedKey,
  authorizeMlDsa44,
  closeVault,
}

/// Identifies the type of a QuantumVaultProgram instruction.
QuantumVaultProgramInstruction identifyQuantumVaultProgramInstruction(
  Uint8List data,
) {
  if (containsBytes(data, getU8Encoder().encode(0), 0)) {
    return QuantumVaultProgramInstruction.initializeVault;
  }
  if (containsBytes(data, getU8Encoder().encode(1), 0)) {
    return QuantumVaultProgramInstruction.authorizeWinternitz;
  }
  if (containsBytes(data, getU8Encoder().encode(2), 0)) {
    return QuantumVaultProgramInstruction.authorizeXmss;
  }
  if (containsBytes(data, getU8Encoder().encode(3), 0)) {
    return QuantumVaultProgramInstruction.initStagedKey;
  }
  if (containsBytes(data, getU8Encoder().encode(4), 0)) {
    return QuantumVaultProgramInstruction.growStagedKey;
  }
  if (containsBytes(data, getU8Encoder().encode(5), 0)) {
    return QuantumVaultProgramInstruction.finalizeStagedKey;
  }
  if (containsBytes(data, getU8Encoder().encode(6), 0)) {
    return QuantumVaultProgramInstruction.authorizeMlDsa44;
  }
  if (containsBytes(data, getU8Encoder().encode(7), 0)) {
    return QuantumVaultProgramInstruction.closeVault;
  }

  throw SolanaError(SolanaErrorCode.programClientsFailedToIdentifyInstruction, {
    'instructionData': data,
    'programName': 'quantumVaultProgram',
  });
}

/// A parsed instruction from the QuantumVaultProgram program.
sealed class ParsedQuantumVaultProgramInstruction {
  const ParsedQuantumVaultProgramInstruction(this.instructionType);

  final QuantumVaultProgramInstruction instructionType;
}

/// A parsed InitializeVault instruction.
final class ParsedInitializeVault extends ParsedQuantumVaultProgramInstruction {
  const ParsedInitializeVault({required this.data})
    : super(QuantumVaultProgramInstruction.initializeVault);

  final InitializeVaultInstructionData data;
}

/// A parsed AuthorizeWinternitz instruction.
final class ParsedAuthorizeWinternitz
    extends ParsedQuantumVaultProgramInstruction {
  const ParsedAuthorizeWinternitz({required this.data})
    : super(QuantumVaultProgramInstruction.authorizeWinternitz);

  final AuthorizeWinternitzInstructionData data;
}

/// A parsed AuthorizeXmss instruction.
final class ParsedAuthorizeXmss extends ParsedQuantumVaultProgramInstruction {
  const ParsedAuthorizeXmss({required this.data})
    : super(QuantumVaultProgramInstruction.authorizeXmss);

  final AuthorizeXmssInstructionData data;
}

/// A parsed InitStagedKey instruction.
final class ParsedInitStagedKey extends ParsedQuantumVaultProgramInstruction {
  const ParsedInitStagedKey({required this.data})
    : super(QuantumVaultProgramInstruction.initStagedKey);

  final InitStagedKeyInstructionData data;
}

/// A parsed GrowStagedKey instruction.
final class ParsedGrowStagedKey extends ParsedQuantumVaultProgramInstruction {
  const ParsedGrowStagedKey({required this.data})
    : super(QuantumVaultProgramInstruction.growStagedKey);

  final GrowStagedKeyInstructionData data;
}

/// A parsed FinalizeStagedKey instruction.
final class ParsedFinalizeStagedKey
    extends ParsedQuantumVaultProgramInstruction {
  const ParsedFinalizeStagedKey({required this.data})
    : super(QuantumVaultProgramInstruction.finalizeStagedKey);

  final FinalizeStagedKeyInstructionData data;
}

/// A parsed AuthorizeMlDsa44 instruction.
final class ParsedAuthorizeMlDsa44
    extends ParsedQuantumVaultProgramInstruction {
  const ParsedAuthorizeMlDsa44({required this.data})
    : super(QuantumVaultProgramInstruction.authorizeMlDsa44);

  final AuthorizeMlDsa44InstructionData data;
}

/// A parsed CloseVault instruction.
final class ParsedCloseVault extends ParsedQuantumVaultProgramInstruction {
  const ParsedCloseVault({required this.data})
    : super(QuantumVaultProgramInstruction.closeVault);

  final CloseVaultInstructionData data;
}

/// Parses a QuantumVaultProgram instruction.
ParsedQuantumVaultProgramInstruction parseQuantumVaultProgramInstruction(
  Instruction instruction,
) {
  return switch (identifyQuantumVaultProgramInstruction(
    instruction.data ?? Uint8List(0),
  )) {
    QuantumVaultProgramInstruction.initializeVault => ParsedInitializeVault(
      data: parseInitializeVaultInstruction(instruction),
    ),
    QuantumVaultProgramInstruction.authorizeWinternitz =>
      ParsedAuthorizeWinternitz(
        data: parseAuthorizeWinternitzInstruction(instruction),
      ),
    QuantumVaultProgramInstruction.authorizeXmss => ParsedAuthorizeXmss(
      data: parseAuthorizeXmssInstruction(instruction),
    ),
    QuantumVaultProgramInstruction.initStagedKey => ParsedInitStagedKey(
      data: parseInitStagedKeyInstruction(instruction),
    ),
    QuantumVaultProgramInstruction.growStagedKey => ParsedGrowStagedKey(
      data: parseGrowStagedKeyInstruction(instruction),
    ),
    QuantumVaultProgramInstruction.finalizeStagedKey => ParsedFinalizeStagedKey(
      data: parseFinalizeStagedKeyInstruction(instruction),
    ),
    QuantumVaultProgramInstruction.authorizeMlDsa44 => ParsedAuthorizeMlDsa44(
      data: parseAuthorizeMlDsa44Instruction(instruction),
    ),
    QuantumVaultProgramInstruction.closeVault => ParsedCloseVault(
      data: parseCloseVaultInstruction(instruction),
    ),
  };
}
