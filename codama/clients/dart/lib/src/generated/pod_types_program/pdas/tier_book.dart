// Auto-generated. Do not edit.
// ignore_for_file: type=lint

import 'package:meta/meta.dart';
import 'package:solana_kit_addresses/solana_kit_addresses.dart';

@immutable
class TierBookSeeds {
  const TierBookSeeds({required this.authority});

  final Address authority;
}

/// Finds the program derived address for [TierBook].
Future<(Address, int)> findTierBookPda({
  required TierBookSeeds seeds,
  required Address programAddress,
}) async {
  final seedValues = <Object>[
    'pod-tier-book',
    getAddressEncoder().encode(seeds.authority),
  ];

  return getProgramDerivedAddress(
    programAddress: programAddress,
    seeds: seedValues,
  );
}
