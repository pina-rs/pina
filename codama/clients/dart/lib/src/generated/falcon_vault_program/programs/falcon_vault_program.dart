// Auto-generated. Do not edit.
// ignore_for_file: type=lint

import 'dart:typed_data';

import 'package:solana_kit_addresses/solana_kit_addresses.dart';
import 'package:solana_kit_codecs_core/solana_kit_codecs_core.dart';
import 'package:solana_kit_codecs_numbers/solana_kit_codecs_numbers.dart';
import 'package:solana_kit_errors/solana_kit_errors.dart';
import 'package:solana_kit_instructions/solana_kit_instructions.dart';

import '../instructions/instructions.dart';

/// The address of the FalconVaultProgram program.
const falconVaultProgramProgramAddress = Address(
  '51T5ZJJd816Xi3M3yf81j9AAXsRWJBNTmKystogP5jw9',
);

/// Known accounts for the FalconVaultProgram program.
enum FalconVaultProgramAccount { vault }

/// Known instructions for the FalconVaultProgram program.
enum FalconVaultProgramInstruction {
  initializeVault,
  authorizeDomain,
  authorizeIntrospected,
  rotateProofScheme,
  closeVault,
}

/// Identifies the type of a FalconVaultProgram instruction.
FalconVaultProgramInstruction identifyFalconVaultProgramInstruction(
  Uint8List data,
) {
  if (containsBytes(data, getU8Encoder().encode(0), 0)) {
    return FalconVaultProgramInstruction.initializeVault;
  }
  if (containsBytes(data, getU8Encoder().encode(1), 0)) {
    return FalconVaultProgramInstruction.authorizeDomain;
  }
  if (containsBytes(data, getU8Encoder().encode(2), 0)) {
    return FalconVaultProgramInstruction.authorizeIntrospected;
  }
  if (containsBytes(data, getU8Encoder().encode(3), 0)) {
    return FalconVaultProgramInstruction.rotateProofScheme;
  }
  if (containsBytes(data, getU8Encoder().encode(4), 0)) {
    return FalconVaultProgramInstruction.closeVault;
  }

  throw SolanaError(SolanaErrorCode.programClientsFailedToIdentifyInstruction, {
    'instructionData': data,
    'programName': 'falconVaultProgram',
  });
}

/// A parsed instruction from the FalconVaultProgram program.
sealed class ParsedFalconVaultProgramInstruction {
  const ParsedFalconVaultProgramInstruction(this.instructionType);

  final FalconVaultProgramInstruction instructionType;
}

/// A parsed InitializeVault instruction.
final class ParsedInitializeVault extends ParsedFalconVaultProgramInstruction {
  const ParsedInitializeVault({required this.data})
    : super(FalconVaultProgramInstruction.initializeVault);

  final InitializeVaultInstructionData data;
}

/// A parsed AuthorizeDomain instruction.
final class ParsedAuthorizeDomain extends ParsedFalconVaultProgramInstruction {
  const ParsedAuthorizeDomain({required this.data})
    : super(FalconVaultProgramInstruction.authorizeDomain);

  final AuthorizeDomainInstructionData data;
}

/// A parsed AuthorizeIntrospected instruction.
final class ParsedAuthorizeIntrospected
    extends ParsedFalconVaultProgramInstruction {
  const ParsedAuthorizeIntrospected({required this.data})
    : super(FalconVaultProgramInstruction.authorizeIntrospected);

  final AuthorizeIntrospectedInstructionData data;
}

/// A parsed RotateProofScheme instruction.
final class ParsedRotateProofScheme
    extends ParsedFalconVaultProgramInstruction {
  const ParsedRotateProofScheme({required this.data})
    : super(FalconVaultProgramInstruction.rotateProofScheme);

  final RotateProofSchemeInstructionData data;
}

/// A parsed CloseVault instruction.
final class ParsedCloseVault extends ParsedFalconVaultProgramInstruction {
  const ParsedCloseVault({required this.data})
    : super(FalconVaultProgramInstruction.closeVault);

  final CloseVaultInstructionData data;
}

/// Parses a FalconVaultProgram instruction.
ParsedFalconVaultProgramInstruction parseFalconVaultProgramInstruction(
  Instruction instruction,
) {
  return switch (identifyFalconVaultProgramInstruction(
    instruction.data ?? Uint8List(0),
  )) {
    FalconVaultProgramInstruction.initializeVault => ParsedInitializeVault(
      data: parseInitializeVaultInstruction(instruction),
    ),
    FalconVaultProgramInstruction.authorizeDomain => ParsedAuthorizeDomain(
      data: parseAuthorizeDomainInstruction(instruction),
    ),
    FalconVaultProgramInstruction.authorizeIntrospected =>
      ParsedAuthorizeIntrospected(
        data: parseAuthorizeIntrospectedInstruction(instruction),
      ),
    FalconVaultProgramInstruction.rotateProofScheme => ParsedRotateProofScheme(
      data: parseRotateProofSchemeInstruction(instruction),
    ),
    FalconVaultProgramInstruction.closeVault => ParsedCloseVault(
      data: parseCloseVaultInstruction(instruction),
    ),
  };
}
