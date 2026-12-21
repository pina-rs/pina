// Auto-generated. Do not edit.
// ignore_for_file: type=lint

import 'dart:typed_data';

import 'package:meta/meta.dart';
import 'package:solana_kit_codecs_core/solana_kit_codecs_core.dart';
import 'package:solana_kit_codecs_data_structures/solana_kit_codecs_data_structures.dart';
import 'package:solana_kit_codecs_numbers/solana_kit_codecs_numbers.dart';

import './fee_config.dart';

@immutable
class MarketPolicy {
  const MarketPolicy({
    required this.primary,
    required this.fallback,
    required this.limits,
  });

  final FeeConfig primary;
  final FeeConfig? fallback;
  final List<int> limits;

  @override
  bool operator ==(Object other) =>
      identical(this, other) ||
      other is MarketPolicy &&
          runtimeType == other.runtimeType &&
          primary == other.primary &&
          fallback == other.fallback &&
          _listEquals(limits, other.limits);

  @override
  int get hashCode => Object.hash(primary, fallback, _listHashCode(limits));

  @override
  String toString() =>
      'MarketPolicy(primary: $primary, fallback: $fallback, limits: $limits)';
}

bool _listEquals<T>(List<T>? a, List<T>? b) {
  if (identical(a, b)) return true;
  if (a == null || b == null) return a == b;
  if (a.length != b.length) return false;
  for (var i = 0; i < a.length; i++) {
    final left = a[i];
    final right = b[i];
    if (left is List<Object?> && right is List<Object?>) {
      if (!_listEquals(left, right)) return false;
    } else if (left != right) {
      return false;
    }
  }
  return true;
}

Object? _deepHash(Object? value) {
  if (value is List<Object?>) {
    return Object.hashAll(value.map(_deepHash));
  }
  return value;
}

int _listHashCode<T>(List<T>? a) {
  if (a == null) return 0;
  return Object.hashAll(a.map(_deepHash));
}

Encoder<MarketPolicy> getMarketPolicyEncoder() {
  final structEncoder = getStructEncoder(<(String, Encoder<Object?>)>[
    ('primary', getFeeConfigEncoder()),
    (
      'fallback',
      getNullableEncoder<FeeConfig>(
        transformEncoder(
          fixEncoderSize(getFeeConfigEncoder(), 4, allowTruncation: false),
          (FeeConfig value) => value,
        ),
        noneValue: const ZeroesNoneValue(),
      ),
    ),
    (
      'limits',
      getArrayEncoder(
        transformEncoder(getU16Encoder(), (int value) => value),
        size: FixedArraySize(2),
      ),
    ),
  ]);

  return transformEncoder(
    structEncoder,
    (MarketPolicy value) => <String, Object?>{
      'primary': value.primary,
      'fallback': value.fallback,
      'limits': value.limits,
    },
  );
}

Decoder<MarketPolicy> getMarketPolicyDecoder() {
  final structDecoder = getStructDecoder(<(String, Decoder<Object?>)>[
    ('primary', getFeeConfigDecoder()),
    (
      'fallback',
      getNullableDecoder<FeeConfig>(
        fixDecoderSize(getFeeConfigDecoder(), 4),
        noneValue: const ZeroesNoneValue(),
      ),
    ),
    ('limits', getArrayDecoder(getU16Decoder(), size: FixedArraySize(2))),
  ]);

  return transformDecoder(
    structDecoder,
    (Map<String, Object?> map, Uint8List bytes, int offset) => MarketPolicy(
      primary: map['primary']! as FeeConfig,
      fallback: map['fallback'] as FeeConfig?,
      limits: map['limits']! as List<int>,
    ),
  );
}

Codec<MarketPolicy, MarketPolicy> getMarketPolicyCodec() {
  return combineCodec(getMarketPolicyEncoder(), getMarketPolicyDecoder());
}
