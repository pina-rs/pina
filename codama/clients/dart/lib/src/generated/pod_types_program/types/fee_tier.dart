// Auto-generated. Do not edit.
// ignore_for_file: type=lint

import 'dart:typed_data';

import 'package:solana_kit_codecs_core/solana_kit_codecs_core.dart';
import 'package:solana_kit_codecs_numbers/solana_kit_codecs_numbers.dart';

enum FeeTier { standard, discount, vip }

Encoder<FeeTier> getFeeTierEncoder() {
  return transformEncoder(getU8Encoder(), (FeeTier value) => value.index);
}

Decoder<FeeTier> getFeeTierDecoder() {
  return transformDecoder(
    getU8Decoder(),
    (int value, Uint8List bytes, int offset) => FeeTier.values[value],
  );
}

Codec<FeeTier, FeeTier> getFeeTierCodec() {
  return combineCodec(getFeeTierEncoder(), getFeeTierDecoder());
}
