// Auto-generated. Do not edit.
// ignore_for_file: type=lint

import 'package:meta/meta.dart';
import 'package:solana_kit_addresses/solana_kit_addresses.dart';

@immutable
class VaultSeeds {
  const VaultSeeds({required this.identityHash});

  final Address identityHash;
}

/// Finds the program derived address for [Vault].
Future<(Address, int)> findVaultPda({
  required VaultSeeds seeds,
  required Address programAddress,
}) async {
  final seedValues = <Object>[
    'falcon-vault',
    getAddressEncoder().encode(seeds.identityHash),
  ];

  return getProgramDerivedAddress(
    programAddress: programAddress,
    seeds: seedValues,
  );
}
