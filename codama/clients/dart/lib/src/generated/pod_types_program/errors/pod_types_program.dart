// Auto-generated. Do not edit.
// ignore_for_file: type=lint, constant_identifier_names

/// Error codes for the PodTypesProgram program.

/// The signer does not match the recorded account authority.
/// Message: "The signer does not match the recorded account authority."
const int podTypesProgramErrorAuthorityMismatch = 0x1c20; // 7200

/// A `FeeConfig::bps` value exceeded `MAX_BPS` (10,000).
/// Message: "A `FeeConfig::bps` value exceeded `MAX_BPS` (10,000)."
const int podTypesProgramErrorInvalidFeeBps = 0x1c21; // 7201

/// Map of error codes to human-readable messages.
const Map<int, String> _podTypesProgramErrorMessages = {
  podTypesProgramErrorAuthorityMismatch:
      'The signer does not match the recorded account authority.',
  podTypesProgramErrorInvalidFeeBps:
      'A `FeeConfig::bps` value exceeded `MAX_BPS` (10,000).',
};

/// Get the error message for a PodTypesProgram program error code.
String? getPodTypesProgramErrorMessage(int code) {
  return _podTypesProgramErrorMessages[code];
}

/// Check if an error code belongs to the PodTypesProgram program.
bool isPodTypesProgramError(int code) {
  return _podTypesProgramErrorMessages.containsKey(code);
}
