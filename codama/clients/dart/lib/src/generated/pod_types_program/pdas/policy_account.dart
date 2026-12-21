// Auto-generated. Do not edit.
// ignore_for_file: type=lint

import 'package:meta/meta.dart';
import 'package:solana_kit_addresses/solana_kit_addresses.dart';

@immutable
class PolicyAccountSeeds {
  const PolicyAccountSeeds({required this.authority});

  final Address authority;
}

/// Finds the program derived address for [PolicyAccount].
Future<(Address, int)> findPolicyAccountPda({
  required PolicyAccountSeeds seeds,
  required Address programAddress,
}) async {
  final seedValues = <Object>[
    'pod-policy',
    getAddressEncoder().encode(seeds.authority),
  ];

  return getProgramDerivedAddress(
    programAddress: programAddress,
    seeds: seedValues,
  );
}
