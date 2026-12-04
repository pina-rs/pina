// Auto-generated. Do not edit.
// ignore_for_file: type=lint

import 'package:meta/meta.dart';
import 'package:solana_kit_addresses/solana_kit_addresses.dart';

@immutable
class MessageBoardSeeds {
  const MessageBoardSeeds({required this.authority});

  final Address authority;
}

/// Finds the program derived address for [MessageBoard].
Future<(Address, int)> findMessageBoardPda({
  required MessageBoardSeeds seeds,
  required Address programAddress,
}) async {
  final seedValues = <Object>[
    'compact-board',
    getAddressEncoder().encode(seeds.authority),
  ];

  return getProgramDerivedAddress(
    programAddress: programAddress,
    seeds: seedValues,
  );
}
