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

import '../types/fee_config.dart';
import '../types/fee_tier.dart';

@immutable
class TierBook {
  const TierBook({
    required this.bump,
    required this.authority,
    required this.defaultTier,
    required this.defaultFee,
    required this.label,
    required this.entries,
  }) : discriminator = 2,
       migrationVersion = 0;

  final int discriminator;
  final int migrationVersion;
  final int bump;
  final Address authority;
  final FeeTier defaultTier;
  final FeeConfig defaultFee;
  final String label;
  final List<FeeConfig> entries;

  @override
  bool operator ==(Object other) =>
      identical(this, other) ||
      other is TierBook &&
          runtimeType == other.runtimeType &&
          discriminator == other.discriminator &&
          migrationVersion == other.migrationVersion &&
          bump == other.bump &&
          authority == other.authority &&
          defaultTier == other.defaultTier &&
          defaultFee == other.defaultFee &&
          label == other.label &&
          entries == other.entries;

  @override
  int get hashCode => Object.hash(
    discriminator,
    migrationVersion,
    bump,
    authority,
    defaultTier,
    defaultFee,
    label,
    entries,
  );

  @override
  String toString() =>
      'TierBook(discriminator: $discriminator, migrationVersion: $migrationVersion, bump: $bump, authority: $authority, defaultTier: $defaultTier, defaultFee: $defaultFee, label: $label, entries: $entries)';
}

Encoder<TierBook> getTierBookEncoder() {
  final structEncoder = getStructEncoder(<(String, Encoder<Object?>)>[
    ('discriminator', getU8Encoder()),
    ('migrationVersion', getU8Encoder()),
    ('bump', getU8Encoder()),
    ('authority', getAddressEncoder()),
    ('defaultTier', getFeeTierEncoder()),
    ('defaultFee', getFeeConfigEncoder()),
    (
      'label',
      offsetEncoder(
        getPinaPodBoundedStringEncoder(
          addEncoderSizePrefix(
            getUtf8Encoder(),
            offsetEncoder(
              offsetEncoder(
                getU8Encoder(),
                OffsetConfig(preOffset: (scope) => 40),
              ),
              OffsetConfig(postOffset: (scope) => scope.preOffset + 0),
            ),
          ),
          24,
        ),
        OffsetConfig(preOffset: (scope) => scope.preOffset + 3),
      ),
    ),
    (
      'entries',
      getPinaPodBoundedArrayEncoder(
        getArrayEncoder(
          transformEncoder(getFeeConfigEncoder(), (FeeConfig value) => value),
          size: PrefixedArraySize(
            offsetEncoder(
              offsetEncoder(
                getU16Encoder(),
                OffsetConfig(preOffset: (scope) => 41),
              ),
              OffsetConfig(postOffset: (scope) => scope.preOffset + 0),
            ),
          ),
        ),
        4,
      ),
    ),
  ]);

  return transformEncoder(
    structEncoder,
    (TierBook value) => <String, Object?>{
      'discriminator': 2,
      'migrationVersion': 0,
      'bump': value.bump,
      'authority': value.authority,
      'defaultTier': value.defaultTier,
      'defaultFee': value.defaultFee,
      'label': value.label,
      'entries': value.entries,
    },
  );
}

Decoder<TierBook> getTierBookDecoder() {
  final structDecoder = getStructDecoder(<(String, Decoder<Object?>)>[
    ('discriminator', getU8Decoder()),
    ('migrationVersion', getU8Decoder()),
    ('bump', getU8Decoder()),
    ('authority', getAddressDecoder()),
    ('defaultTier', getFeeTierDecoder()),
    ('defaultFee', getFeeConfigDecoder()),
    (
      'label',
      offsetDecoder(
        getPinaPodBoundedStringDecoder(
          addDecoderSizePrefix(
            getUtf8Decoder(),
            getPinaPodBoundedCountDecoder(
              offsetDecoder(
                offsetDecoder(
                  getU8Decoder(),
                  OffsetConfig(preOffset: (scope) => 40),
                ),
                OffsetConfig(postOffset: (scope) => scope.preOffset + 0),
              ),
              24,
            ),
          ),
          24,
        ),
        OffsetConfig(preOffset: (scope) => scope.preOffset + 3),
      ),
    ),
    (
      'entries',
      getPinaPodBoundedArrayDecoder(
        getArrayDecoder(
          getFeeConfigDecoder(),
          size: PrefixedArraySize(
            offsetDecoder(
              offsetDecoder(
                getU16Decoder(),
                OffsetConfig(preOffset: (scope) => 41),
              ),
              OffsetConfig(postOffset: (scope) => scope.preOffset + 0),
            ),
          ),
        ),
        getPinaPodBoundedCountDecoder(
          offsetDecoder(
            offsetDecoder(
              getU16Decoder(),
              OffsetConfig(preOffset: (scope) => 41),
            ),
            OffsetConfig(postOffset: (scope) => scope.preOffset + 0),
          ),
          4,
        ),
        4,
      ),
    ),
  ]);

  Never throwInvalidByteLength(int expected, int bytesLength) {
    throw SolanaError(SolanaErrorCode.codecsInvalidByteLength, {
      'codecDescription': 'tierBook account decoder',
      'expected': expected,
      'bytesLength': bytesLength,
    });
  }

  (TierBook, int) readTopLevel(Uint8List bytes, int offset) {
    getConstantDecoder(getU8Encoder().encode(2)).read(bytes, offset + 0);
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
      TierBook(
        bump: map['bump']! as int,
        authority: map['authority']! as Address,
        defaultTier: map['defaultTier']! as FeeTier,
        defaultFee: map['defaultFee']! as FeeConfig,
        label: map['label']! as String,
        entries: map['entries']! as List<FeeConfig>,
      ),
      newOffset,
    );
  }

  return switch (structDecoder) {
    FixedSizeDecoder<Map<String, Object?>>() => FixedSizeDecoder<TierBook>(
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
      VariableSizeDecoder<TierBook>(
        read: readTopLevel,
        maxSize: structDecoder.maxSize,
      ),
  };
}

Codec<TierBook, TierBook> getTierBookCodec() {
  return combineCodec(getTierBookEncoder(), getTierBookDecoder());
}

Account<TierBook> decodeTierBook(EncodedAccount encodedAccount) {
  return decodeAccount(encodedAccount, getTierBookDecoder());
}

/// The account schema version this client was generated from.
const int tierBookMigrationVersion = 0;

/// Cheap envelope check for fetched `TierBook` bytes: returns true only when
/// the bytes carry this account's discriminator and a migration version older
/// than this client's schema — exactly the accounts [getMigrateInstruction]
/// can bring current. Decoding reports every other mismatch.
bool tierBookNeedsMigration(List<int> data) {
  if (data.length < 2) {
    return false;
  }
  if (data[0] != 2) {
    return false;
  }
  return data[1] < 0;
}
