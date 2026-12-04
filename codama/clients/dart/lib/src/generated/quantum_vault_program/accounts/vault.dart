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

@immutable
class Vault {
  const Vault({
    required this.bump,
    required this.scheme,
    required this.identityHash,
    required this.closeAuthority,
    required this.nextUsedLeaf,
    required this.maxLeaves,
    required this.actionCount,
    required this.lastDigest,
  }) : discriminator = 1,
       migrationVersion = 0;

  final int discriminator;
  final int migrationVersion;
  final int bump;
  final int scheme;
  final Uint8List identityHash;
  final Address closeAuthority;
  final int nextUsedLeaf;
  final int maxLeaves;
  final BigInt actionCount;
  final Uint8List lastDigest;

  @override
  bool operator ==(Object other) =>
      identical(this, other) ||
      other is Vault &&
          runtimeType == other.runtimeType &&
          discriminator == other.discriminator &&
          migrationVersion == other.migrationVersion &&
          bump == other.bump &&
          scheme == other.scheme &&
          identityHash == other.identityHash &&
          closeAuthority == other.closeAuthority &&
          nextUsedLeaf == other.nextUsedLeaf &&
          maxLeaves == other.maxLeaves &&
          actionCount == other.actionCount &&
          lastDigest == other.lastDigest;

  @override
  int get hashCode => Object.hash(
    discriminator,
    migrationVersion,
    bump,
    scheme,
    identityHash,
    closeAuthority,
    nextUsedLeaf,
    maxLeaves,
    actionCount,
    lastDigest,
  );

  @override
  String toString() =>
      'Vault(discriminator: $discriminator, migrationVersion: $migrationVersion, bump: $bump, scheme: $scheme, identityHash: $identityHash, closeAuthority: $closeAuthority, nextUsedLeaf: $nextUsedLeaf, maxLeaves: $maxLeaves, actionCount: $actionCount, lastDigest: $lastDigest)';
}

Encoder<Vault> getVaultEncoder() {
  final structEncoder = getStructEncoder(<(String, Encoder<Object?>)>[
    ('discriminator', getU8Encoder()),
    ('migrationVersion', getU8Encoder()),
    ('bump', getU8Encoder()),
    ('scheme', getU8Encoder()),
    (
      'identityHash',
      fixEncoderSize(getBytesEncoder(), 32, allowTruncation: false),
    ),
    ('closeAuthority', getAddressEncoder()),
    ('nextUsedLeaf', getU32Encoder()),
    ('maxLeaves', getU32Encoder()),
    ('actionCount', getU64Encoder()),
    (
      'lastDigest',
      fixEncoderSize(getBytesEncoder(), 32, allowTruncation: false),
    ),
  ]);

  return transformEncoder(
    structEncoder,
    (Vault value) => <String, Object?>{
      'discriminator': 1,
      'migrationVersion': 0,
      'bump': value.bump,
      'scheme': value.scheme,
      'identityHash': value.identityHash,
      'closeAuthority': value.closeAuthority,
      'nextUsedLeaf': value.nextUsedLeaf,
      'maxLeaves': value.maxLeaves,
      'actionCount': value.actionCount,
      'lastDigest': value.lastDigest,
    },
  );
}

Decoder<Vault> getVaultDecoder() {
  final structDecoder = getStructDecoder(<(String, Decoder<Object?>)>[
    ('discriminator', getU8Decoder()),
    ('migrationVersion', getU8Decoder()),
    ('bump', getU8Decoder()),
    ('scheme', getU8Decoder()),
    ('identityHash', fixDecoderSize(getBytesDecoder(), 32)),
    ('closeAuthority', getAddressDecoder()),
    ('nextUsedLeaf', getU32Decoder()),
    ('maxLeaves', getU32Decoder()),
    ('actionCount', getU64Decoder()),
    ('lastDigest', fixDecoderSize(getBytesDecoder(), 32)),
  ]);

  Never throwInvalidByteLength(int expected, int bytesLength) {
    throw SolanaError(SolanaErrorCode.codecsInvalidByteLength, {
      'codecDescription': 'vault account decoder',
      'expected': expected,
      'bytesLength': bytesLength,
    });
  }

  (Vault, int) readTopLevel(Uint8List bytes, int offset) {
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
      Vault(
        bump: map['bump']! as int,
        scheme: map['scheme']! as int,
        identityHash: map['identityHash']! as Uint8List,
        closeAuthority: map['closeAuthority']! as Address,
        nextUsedLeaf: map['nextUsedLeaf']! as int,
        maxLeaves: map['maxLeaves']! as int,
        actionCount: map['actionCount']! as BigInt,
        lastDigest: map['lastDigest']! as Uint8List,
      ),
      newOffset,
    );
  }

  return switch (structDecoder) {
    FixedSizeDecoder<Map<String, Object?>>() => FixedSizeDecoder<Vault>(
      fixedSize: structDecoder.fixedSize,
      read: (bytes, offset) {
        final bytesLength = bytes.length - offset;
        if (bytesLength < structDecoder.fixedSize) {
          throwInvalidByteLength(structDecoder.fixedSize, bytesLength);
        }
        return readTopLevel(bytes, offset);
      },
    ),
    VariableSizeDecoder<Map<String, Object?>>() => VariableSizeDecoder<Vault>(
      read: readTopLevel,
      maxSize: structDecoder.maxSize,
    ),
  };
}

Codec<Vault, Vault> getVaultCodec() {
  return combineCodec(getVaultEncoder(), getVaultDecoder());
}

Account<Vault> decodeVault(EncodedAccount encodedAccount) {
  return decodeAccount(encodedAccount, getVaultDecoder());
}

/// The account schema version this client was generated from.
const int vaultMigrationVersion = 0;

/// Cheap envelope check for fetched `Vault` bytes: returns true only when
/// the bytes carry this account's discriminator and a migration version older
/// than this client's schema — exactly the accounts [getMigrateInstruction]
/// can bring current. Decoding reports every other mismatch.
bool vaultNeedsMigration(List<int> data) {
  if (data.length < 2) {
    return false;
  }
  if (data[0] != 1) {
    return false;
  }
  return data[1] < 0;
}
