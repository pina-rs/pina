// Auto-generated. Do not edit.
// ignore_for_file: type=lint, constant_identifier_names

/// Error codes for the FalconVaultProgram program.

/// Provided proof scheme tag is unknown.
/// Message: "Provided proof scheme tag is unknown."
const int falconVaultProgramErrorInvalidProofScheme = 0x1c84; // 7300

/// Provided Falcon-512 public key failed wire decoding or NTT preparation.
/// Message: "Provided Falcon-512 public key failed wire decoding or NTT preparation."
const int falconVaultProgramErrorInvalidPublicKey = 0x1c85; // 7301

/// Signer does not match `vault.close_authority`.
/// Message: "Signer does not match `vault.close_authority`."
const int falconVaultProgramErrorUnauthorized = 0x1c86; // 7302

/// Map of error codes to human-readable messages.
const Map<int, String> _falconVaultProgramErrorMessages = {
  falconVaultProgramErrorInvalidProofScheme:
      'Provided proof scheme tag is unknown.',
  falconVaultProgramErrorInvalidPublicKey:
      'Provided Falcon-512 public key failed wire decoding or NTT preparation.',
  falconVaultProgramErrorUnauthorized:
      'Signer does not match `vault.close_authority`.',
};

/// Get the error message for a FalconVaultProgram program error code.
String? getFalconVaultProgramErrorMessage(int code) {
  return _falconVaultProgramErrorMessages[code];
}

/// Check if an error code belongs to the FalconVaultProgram program.
bool isFalconVaultProgramError(int code) {
  return _falconVaultProgramErrorMessages.containsKey(code);
}
