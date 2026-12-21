// Auto-generated. Do not edit.
// ignore_for_file: type=lint

import 'dart:typed_data';

import 'package:meta/meta.dart';
import 'package:solana_kit_accounts/solana_kit_accounts.dart';
import 'package:solana_kit_addresses/solana_kit_addresses.dart';
import 'package:solana_kit_codecs_core/solana_kit_codecs_core.dart';
import 'package:solana_kit_codecs_data_structures/solana_kit_codecs_data_structures.dart';
import 'package:solana_kit_codecs_numbers/solana_kit_codecs_numbers.dart';
import 'package:solana_kit_errors/solana_kit_errors.dart';

import '../types/fee_config.dart';
import '../types/market_policy.dart';

@immutable
class PolicyAccount {
  const PolicyAccount({
    required this.bump,
    required this.authority,
    required this.revision,
    required this.policy,
    required this.overrideFee,
    required this.tiers,
  }) : discriminator = 1,
       migrationVersion = 0;

  final int discriminator;
  final int migrationVersion;
  final int bump;
  final Address authority;
  final int revision;
  final MarketPolicy policy;
  final FeeConfig? overrideFee;
  final List<FeeConfig> tiers;

  @override
  bool operator ==(Object other) =>
      identical(this, other) ||
      other is PolicyAccount &&
          runtimeType == other.runtimeType &&
          discriminator == other.discriminator &&
          migrationVersion == other.migrationVersion &&
          bump == other.bump &&
          authority == other.authority &&
          revision == other.revision &&
          policy == other.policy &&
          overrideFee == other.overrideFee &&
          tiers == other.tiers;

  @override
  int get hashCode => Object.hash(
    discriminator,
    migrationVersion,
    bump,
    authority,
    revision,
    policy,
    overrideFee,
    tiers,
  );

  @override
  String toString() =>
      'PolicyAccount(discriminator: $discriminator, migrationVersion: $migrationVersion, bump: $bump, authority: $authority, revision: $revision, policy: $policy, overrideFee: $overrideFee, tiers: $tiers)';
}

Encoder<PolicyAccount> getPolicyAccountEncoder() {
  final structEncoder = getStructEncoder(<(String, Encoder<Object?>)>[
    ('discriminator', getU8Encoder()),
    ('migrationVersion', getU8Encoder()),
    ('bump', getU8Encoder()),
    ('authority', getAddressEncoder()),
    ('revision', getU32Encoder()),
    ('policy', getMarketPolicyEncoder()),
    (
      'overrideFee',
      getNullableEncoder<FeeConfig>(
        transformEncoder(
          fixEncoderSize(getFeeConfigEncoder(), 4, allowTruncation: false),
          (FeeConfig value) => value,
        ),
        noneValue: const ZeroesNoneValue(),
      ),
    ),
    (
      'tiers',
      getArrayEncoder(
        transformEncoder(
          fixEncoderSize(getFeeConfigEncoder(), 4, allowTruncation: false),
          (FeeConfig value) => value,
        ),
        size: FixedArraySize(2),
      ),
    ),
  ]);

  return transformEncoder(
    structEncoder,
    (PolicyAccount value) => <String, Object?>{
      'discriminator': 1,
      'migrationVersion': 0,
      'bump': value.bump,
      'authority': value.authority,
      'revision': value.revision,
      'policy': value.policy,
      'overrideFee': value.overrideFee,
      'tiers': value.tiers,
    },
  );
}

Decoder<PolicyAccount> getPolicyAccountDecoder() {
  final structDecoder = getStructDecoder(<(String, Decoder<Object?>)>[
    ('discriminator', getU8Decoder()),
    ('migrationVersion', getU8Decoder()),
    ('bump', getU8Decoder()),
    ('authority', getAddressDecoder()),
    ('revision', getU32Decoder()),
    ('policy', getMarketPolicyDecoder()),
    (
      'overrideFee',
      getNullableDecoder<FeeConfig>(
        fixDecoderSize(getFeeConfigDecoder(), 4),
        noneValue: const ZeroesNoneValue(),
      ),
    ),
    (
      'tiers',
      getArrayDecoder(
        fixDecoderSize(getFeeConfigDecoder(), 4),
        size: FixedArraySize(2),
      ),
    ),
  ]);

  Never throwInvalidByteLength(int expected, int bytesLength) {
    throw SolanaError(SolanaErrorCode.codecsInvalidByteLength, {
      'codecDescription': 'policyAccount account decoder',
      'expected': expected,
      'bytesLength': bytesLength,
    });
  }

  (PolicyAccount, int) readTopLevel(Uint8List bytes, int offset) {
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
      PolicyAccount(
        bump: map['bump']! as int,
        authority: map['authority']! as Address,
        revision: map['revision']! as int,
        policy: map['policy']! as MarketPolicy,
        overrideFee: map['overrideFee'] as FeeConfig?,
        tiers: map['tiers']! as List<FeeConfig>,
      ),
      newOffset,
    );
  }

  return switch (structDecoder) {
    FixedSizeDecoder<Map<String, Object?>>() => FixedSizeDecoder<PolicyAccount>(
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
      VariableSizeDecoder<PolicyAccount>(
        read: readTopLevel,
        maxSize: structDecoder.maxSize,
      ),
  };
}

Codec<PolicyAccount, PolicyAccount> getPolicyAccountCodec() {
  return combineCodec(getPolicyAccountEncoder(), getPolicyAccountDecoder());
}

Account<PolicyAccount> decodePolicyAccount(EncodedAccount encodedAccount) {
  return decodeAccount(encodedAccount, getPolicyAccountDecoder());
}

/// The account schema version this client was generated from.
const int policyAccountMigrationVersion = 0;

/// Cheap envelope check for fetched `PolicyAccount` bytes: returns true only when
/// the bytes carry this account's discriminator and a migration version older
/// than this client's schema — exactly the accounts [getMigrateInstruction]
/// can bring current. Decoding reports every other mismatch.
bool policyAccountNeedsMigration(List<int> data) {
  if (data.length < 2) {
    return false;
  }
  if (data[0] != 1) {
    return false;
  }
  return data[1] < 0;
}
