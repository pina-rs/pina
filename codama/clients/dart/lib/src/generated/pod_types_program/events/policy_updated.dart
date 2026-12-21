// Auto-generated. Do not edit.
// ignore_for_file: type=lint

import 'dart:typed_data';

import 'package:solana_kit_addresses/solana_kit_addresses.dart';
import 'package:solana_kit_codecs_numbers/solana_kit_codecs_numbers.dart';

import '../types/fee_config.dart';

import 'event_log.dart';

/// Event record `PolicyUpdated`.
class PolicyUpdatedEvent extends PodTypesProgramEvent {
  const PolicyUpdatedEvent({
    required this.discriminator,
    required this.migrationVersion,
    required this.authority,
    required this.revision,
    required this.primary,
  });

  final int discriminator;
  final int migrationVersion;
  final Address authority;
  final int revision;
  final FeeConfig primary;

  @override
  String get name => 'policyUpdated';

  String toString() =>
      'PolicyUpdatedEvent(discriminator: ${discriminator}, migrationVersion: ${migrationVersion}, authority: ${authority}, revision: ${revision}, primary: ${primary})';
}

/// The discriminator this event is emitted under.
const policyUpdatedEventDiscriminator = 1;

/// The discriminator bytes as stored at offset zero.
const List<int> _policyUpdatedEventDiscriminatorBytes = [1];

/// The migration version this event decodes.
const policyUpdatedEventMigrationVersion = 0;

/// Exact current byte length of a `PolicyUpdated` record, envelope included.
const policyUpdatedEventSize = 42;

/// Decode one `PolicyUpdated` record.
PolicyUpdatedEvent decodePolicyUpdatedEvent(Uint8List data) {
  if (data.length != policyUpdatedEventSize) {
    throw RangeError(
      'expected exactly ${policyUpdatedEventSize} bytes, received ${data.length}',
    );
  }
  var cursor = 0;
  final (v0, c0) = getU8Decoder().read(data, cursor);
  cursor = c0;
  if (v0 != 1) {
    throw RangeError(
      'the provided bytes do not match the "PolicyUpdated" event discriminator',
    );
  }
  final (v1, c1) = getU8Decoder().read(data, cursor);
  cursor = c1;
  if (v1 != 0) {
    throw RangeError(
      v1 < 0
          ? 'event migration version mismatch: expected 0, received $v1 (decode it with the event for that version)'
          : 'event migration version mismatch: expected 0, received $v1 (the log was written by a newer program; upgrade this client)',
    );
  }
  final (v2, c2) = getAddressDecoder().read(data, cursor);
  cursor = c2;
  final (v3, c3) = getU32Decoder().read(data, cursor);
  cursor = c3;
  final (v4, c4) = getFeeConfigDecoder().read(data, cursor);
  cursor = c4;

  return PolicyUpdatedEvent(
    discriminator: v0,
    migrationVersion: v1,
    authority: v2,
    revision: v3,
    primary: v4,
  );
}

/// A decoded `PolicyUpdated` log record.
typedef DecodedPolicyUpdatedEvent = PolicyUpdatedEvent;

/// Decode a `Program data:` log line, or return null when the line is not
/// this event.
PolicyUpdatedEvent? parsePolicyUpdatedEventFromLog(String log) {
  final bytes = decodeProgramDataLog(log);
  if (bytes == null || bytes.length < 2) {
    return null;
  }
  for (var index = 0; index < 1; index++) {
    if (bytes[index] != _policyUpdatedEventDiscriminatorBytes[index]) {
      return null;
    }
  }
  if (bytes[1] != policyUpdatedEventMigrationVersion) {
    return null;
  }
  return decodePolicyUpdatedEvent(bytes);
}
