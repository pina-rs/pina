// Auto-generated. Do not edit.
// ignore_for_file: type=lint

import 'package:meta/meta.dart';
import 'package:solana_kit_addresses/solana_kit_addresses.dart';

@immutable
class StagedKeySeeds {
  const StagedKeySeeds({required this.identityHash});

  final Address identityHash;
}

/// Finds the program derived address for [StagedKey].
Future<(Address, int)> findStagedKeyPda({
  required StagedKeySeeds seeds,
  required Address programAddress,
}) async {
  final seedValues = <Object>[
    'staged-key',
    getAddressEncoder().encode(seeds.identityHash),
  ];

  return getProgramDerivedAddress(
    programAddress: programAddress,
    seeds: seedValues,
  );
}
