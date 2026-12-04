// Auto-generated. Do not edit.
// ignore_for_file: type=lint

import '../pina_pod_codecs.dart';

import 'dart:typed_data';

import 'package:meta/meta.dart';
import 'package:solana_kit_accounts/solana_kit_accounts.dart';
import 'package:solana_kit_addresses/solana_kit_addresses.dart';
import 'package:solana_kit_codecs_core/solana_kit_codecs_core.dart';
import 'package:solana_kit_codecs_data_structures/solana_kit_codecs_data_structures.dart';
import 'package:solana_kit_codecs_numbers/solana_kit_codecs_numbers.dart';
import 'package:solana_kit_codecs_strings/solana_kit_codecs_strings.dart';
import 'package:solana_kit_errors/solana_kit_errors.dart';

@immutable
class MessageBoard {
  const MessageBoard({
    required this.bump,
    required this.authority,
    required this.revision,
    required this.memo,
    required this.payload,
  }) : discriminator = 1,
       migrationVersion = 0;

  final int discriminator;
  final int migrationVersion;
  final int bump;
  final Address authority;
  final BigInt revision;
  final String memo;
  final List<int> payload;

  @override
  bool operator ==(Object other) =>
      identical(this, other) ||
      other is MessageBoard &&
          runtimeType == other.runtimeType &&
          discriminator == other.discriminator &&
          migrationVersion == other.migrationVersion &&
          bump == other.bump &&
          authority == other.authority &&
          revision == other.revision &&
          memo == other.memo &&
          payload == other.payload;

  @override
  int get hashCode => Object.hash(
    discriminator,
    migrationVersion,
    bump,
    authority,
    revision,
    memo,
    payload,
  );

  @override
  String toString() =>
      'MessageBoard(discriminator: $discriminator, migrationVersion: $migrationVersion, bump: $bump, authority: $authority, revision: $revision, memo: $memo, payload: $payload)';
}

Encoder<MessageBoard> getMessageBoardEncoder() {
  final structEncoder = getStructEncoder(<(String, Encoder<Object?>)>[
    ('discriminator', getU8Encoder()),
    ('migrationVersion', getU8Encoder()),
    ('bump', getU8Encoder()),
    ('authority', getAddressEncoder()),
    ('revision', getU64Encoder()),
    (
      'memo',
      offsetEncoder(
        getPinaPodBoundedStringEncoder(
          addEncoderSizePrefix(
            getUtf8Encoder(),
            offsetEncoder(
              offsetEncoder(
                getU8Encoder(),
                OffsetConfig(preOffset: (scope) => 43),
              ),
              OffsetConfig(postOffset: (scope) => scope.preOffset + 0),
            ),
          ),
          128,
        ),
        OffsetConfig(preOffset: (scope) => scope.preOffset + 3),
      ),
    ),
    (
      'payload',
      getPinaPodBoundedArrayEncoder(
        getArrayEncoder(
          transformEncoder(getU8Encoder(), (int value) => value),
          size: PrefixedArraySize(
            offsetEncoder(
              offsetEncoder(
                getU16Encoder(),
                OffsetConfig(preOffset: (scope) => 44),
              ),
              OffsetConfig(postOffset: (scope) => scope.preOffset + 0),
            ),
          ),
        ),
        1024,
      ),
    ),
  ]);

  return transformEncoder(
    structEncoder,
    (MessageBoard value) => <String, Object?>{
      'discriminator': 1,
      'migrationVersion': 0,
      'bump': value.bump,
      'authority': value.authority,
      'revision': value.revision,
      'memo': value.memo,
      'payload': value.payload,
    },
  );
}

Decoder<MessageBoard> getMessageBoardDecoder() {
  final structDecoder = getStructDecoder(<(String, Decoder<Object?>)>[
    ('discriminator', getU8Decoder()),
    ('migrationVersion', getU8Decoder()),
    ('bump', getU8Decoder()),
    ('authority', getAddressDecoder()),
    ('revision', getU64Decoder()),
    (
      'memo',
      offsetDecoder(
        getPinaPodBoundedStringDecoder(
          addDecoderSizePrefix(
            getUtf8Decoder(),
            getPinaPodBoundedCountDecoder(
              offsetDecoder(
                offsetDecoder(
                  getU8Decoder(),
                  OffsetConfig(preOffset: (scope) => 43),
                ),
                OffsetConfig(postOffset: (scope) => scope.preOffset + 0),
              ),
              128,
            ),
          ),
          128,
        ),
        OffsetConfig(preOffset: (scope) => scope.preOffset + 3),
      ),
    ),
    (
      'payload',
      getPinaPodBoundedArrayDecoder(
        getArrayDecoder(
          getU8Decoder(),
          size: PrefixedArraySize(
            offsetDecoder(
              offsetDecoder(
                getU16Decoder(),
                OffsetConfig(preOffset: (scope) => 44),
              ),
              OffsetConfig(postOffset: (scope) => scope.preOffset + 0),
            ),
          ),
        ),
        getPinaPodBoundedCountDecoder(
          offsetDecoder(
            offsetDecoder(
              getU16Decoder(),
              OffsetConfig(preOffset: (scope) => 44),
            ),
            OffsetConfig(postOffset: (scope) => scope.preOffset + 0),
          ),
          1024,
        ),
        1024,
      ),
    ),
  ]);

  Never throwInvalidByteLength(int expected, int bytesLength) {
    throw SolanaError(SolanaErrorCode.codecsInvalidByteLength, {
      'codecDescription': 'messageBoard account decoder',
      'expected': expected,
      'bytesLength': bytesLength,
    });
  }

  (MessageBoard, int) readTopLevel(Uint8List bytes, int offset) {
    getConstantDecoder(getU8Encoder().encode(1)).read(bytes, offset + 0);
    final (storedMigrationVersion, _) = getU8Decoder().read(bytes, offset + 1);
    if (storedMigrationVersion != 0) {
      throw StateError(
        storedMigrationVersion < 0
            ? 'migration version mismatch: expected 0, received $storedMigrationVersion (the data predates this client; migrate it by sending a transaction to the program, or decode it with a client generated from an older IDL)'
            : 'migration version mismatch: expected 0, received $storedMigrationVersion (the data was written by a newer program; upgrade this client)',
      );
    }
    final (map, newOffset) = structDecoder.read(bytes, offset);

    return (
      MessageBoard(
        bump: map['bump']! as int,
        authority: map['authority']! as Address,
        revision: map['revision']! as BigInt,
        memo: map['memo']! as String,
        payload: map['payload']! as List<int>,
      ),
      newOffset,
    );
  }

  return switch (structDecoder) {
    FixedSizeDecoder<Map<String, Object?>>() => FixedSizeDecoder<MessageBoard>(
      fixedSize: structDecoder.fixedSize,
      read: (bytes, offset) {
        final bytesLength = bytes.length - offset;
        if (bytesLength < structDecoder.fixedSize) {
          throwInvalidByteLength(structDecoder.fixedSize, bytesLength);
        }
        return readTopLevel(bytes, offset);
      },
    ),
    VariableSizeDecoder<Map<String, Object?>>() =>
      VariableSizeDecoder<MessageBoard>(
        read: readTopLevel,
        maxSize: structDecoder.maxSize,
      ),
  };
}

Codec<MessageBoard, MessageBoard> getMessageBoardCodec() {
  return combineCodec(getMessageBoardEncoder(), getMessageBoardDecoder());
}

Account<MessageBoard> decodeMessageBoard(EncodedAccount encodedAccount) {
  return decodeAccount(encodedAccount, getMessageBoardDecoder());
}

/// The account schema version this client was generated from.
const int messageBoardMigrationVersion = 0;

/// Cheap envelope check for fetched `MessageBoard` bytes: returns true only when
/// the bytes carry this account's discriminator and a migration version older
/// than this client's schema — exactly the accounts [getMigrateInstruction]
/// can bring current. Decoding reports every other mismatch.
bool messageBoardNeedsMigration(List<int> data) {
  if (data.length < 2) {
    return false;
  }
  if (data[0] != 1) {
    return false;
  }
  return data[1] < 0;
}
