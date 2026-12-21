// Auto-generated. Do not edit.
// ignore_for_file: type=lint

import 'dart:typed_data';

import 'package:meta/meta.dart';
import 'package:solana_kit_codecs_core/solana_kit_codecs_core.dart';
import 'package:solana_kit_codecs_data_structures/solana_kit_codecs_data_structures.dart';
import 'package:solana_kit_codecs_numbers/solana_kit_codecs_numbers.dart';

import './fee_tier.dart';

@immutable
class FeeConfig {
  const FeeConfig({
    required this.bps,
    required this.tier,
    required this.active,
  });

  final int bps;
  final FeeTier tier;
  final bool active;

  @override
  bool operator ==(Object other) =>
      identical(this, other) ||
      other is FeeConfig &&
          runtimeType == other.runtimeType &&
          bps == other.bps &&
          tier == other.tier &&
          active == other.active;

  @override
  int get hashCode => Object.hash(bps, tier, active);

  @override
  String toString() => 'FeeConfig(bps: $bps, tier: $tier, active: $active)';
}

Encoder<FeeConfig> getFeeConfigEncoder() {
  final structEncoder = getStructEncoder(<(String, Encoder<Object?>)>[
    ('bps', getU16Encoder()),
    ('tier', getFeeTierEncoder()),
    ('active', getBooleanEncoder()),
  ]);

  return transformEncoder(
    structEncoder,
    (FeeConfig value) => <String, Object?>{
      'bps': value.bps,
      'tier': value.tier,
      'active': value.active,
    },
  );
}

Decoder<FeeConfig> getFeeConfigDecoder() {
  final structDecoder = getStructDecoder(<(String, Decoder<Object?>)>[
    ('bps', getU16Decoder()),
    ('tier', getFeeTierDecoder()),
    ('active', getBooleanDecoder()),
  ]);

  return transformDecoder(
    structDecoder,
    (Map<String, Object?> map, Uint8List bytes, int offset) => FeeConfig(
      bps: map['bps']! as int,
      tier: map['tier']! as FeeTier,
      active: map['active']! as bool,
    ),
  );
}

Codec<FeeConfig, FeeConfig> getFeeConfigCodec() {
  return combineCodec(getFeeConfigEncoder(), getFeeConfigDecoder());
}
