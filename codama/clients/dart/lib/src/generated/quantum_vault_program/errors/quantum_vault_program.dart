// Auto-generated. Do not edit.
// ignore_for_file: type=lint, constant_identifier_names

/// Error codes for the QuantumVaultProgram program.

/// Provided signature scheme is unknown or not post-quantum.
/// Message: "Provided signature scheme is unknown or not post-quantum."
const int quantumVaultProgramErrorInvalidScheme = 0x1c20; // 7200

/// Provided vault account does not match the instruction's scheme.
/// Message: "Provided vault account does not match the instruction's scheme."
const int quantumVaultProgramErrorSchemeMismatch = 0x1c21; // 7201

/// Provided `max_leaves` is out of bounds for the selected scheme.
/// Message: "Provided `max_leaves` is out of bounds for the selected scheme."
const int quantumVaultProgramErrorInvalidLeafBound = 0x1c22; // 7202

/// Staged prepared-key account header or identity commitment is invalid.
/// Message: "Staged prepared-key account header or identity commitment is invalid."
const int quantumVaultProgramErrorInvalidStagedKey = 0x1c23; // 7203

/// Map of error codes to human-readable messages.
const Map<int, String> _quantumVaultProgramErrorMessages = {
  quantumVaultProgramErrorInvalidScheme:
      'Provided signature scheme is unknown or not post-quantum.',
  quantumVaultProgramErrorSchemeMismatch:
      'Provided vault account does not match the instruction\'s scheme.',
  quantumVaultProgramErrorInvalidLeafBound:
      'Provided `max_leaves` is out of bounds for the selected scheme.',
  quantumVaultProgramErrorInvalidStagedKey:
      'Staged prepared-key account header or identity commitment is invalid.',
};

/// Get the error message for a QuantumVaultProgram program error code.
String? getQuantumVaultProgramErrorMessage(int code) {
  return _quantumVaultProgramErrorMessages[code];
}

/// Check if an error code belongs to the QuantumVaultProgram program.
bool isQuantumVaultProgramError(int code) {
  return _quantumVaultProgramErrorMessages.containsKey(code);
}
