// Auto-generated. Do not edit.
// ignore_for_file: type=lint, constant_identifier_names

/// Error codes for the CompactInstructionsProgram program.

/// The signer does not match the board's recorded authority.
/// Message: "The signer does not match the board's recorded authority."
const int compactInstructionsProgramErrorAuthorityMismatch = 0x1bbc; // 7100

/// The instruction's expected revision did not match the board's revision.
/// Message: "The instruction's expected revision did not match the board's revision."
const int compactInstructionsProgramErrorStaleRevision = 0x1bbd; // 7101

/// Map of error codes to human-readable messages.
const Map<int, String> _compactInstructionsProgramErrorMessages = {
  compactInstructionsProgramErrorAuthorityMismatch:
      'The signer does not match the board\'s recorded authority.',
  compactInstructionsProgramErrorStaleRevision:
      'The instruction\'s expected revision did not match the board\'s revision.',
};

/// Get the error message for a CompactInstructionsProgram program error code.
String? getCompactInstructionsProgramErrorMessage(int code) {
  return _compactInstructionsProgramErrorMessages[code];
}

/// Check if an error code belongs to the CompactInstructionsProgram program.
bool isCompactInstructionsProgramError(int code) {
  return _compactInstructionsProgramErrorMessages.containsKey(code);
}
