// Auto-generated. Do not edit.
// ignore_for_file: type=lint

import '../pina_pod_codecs.dart';

import 'dart:typed_data';

import 'package:meta/meta.dart';
import 'package:solana_kit_addresses/solana_kit_addresses.dart';
import 'package:solana_kit_codecs_core/solana_kit_codecs_core.dart';
import 'package:solana_kit_codecs_data_structures/solana_kit_codecs_data_structures.dart';
import 'package:solana_kit_codecs_numbers/solana_kit_codecs_numbers.dart';
import 'package:solana_kit_errors/solana_kit_errors.dart';
import 'package:solana_kit_instructions/solana_kit_instructions.dart';

@immutable
class InitializeVaultInstructionData {
  const InitializeVaultInstructionData({
    required this.bump,
    required this.proofScheme,
    required this.closeAuthority,
    required this.rawPublicKey,
  }) : discriminator = 0;

  final int discriminator;
  final int bump;
  final int proofScheme;
  final Address closeAuthority;
  final Uint8List rawPublicKey;
}

Encoder<InitializeVaultInstructionData>
getInitializeVaultInstructionDataEncoder() {
  final structEncoder = getStructEncoder(<(String, Encoder<Object?>)>[
    ('discriminator', getU8Encoder()),
    ('bump', getU8Encoder()),
    ('proofScheme', getU8Encoder()),
    ('closeAuthority', getAddressEncoder()),
    (
      'rawPublicKey',
      getPinaPodBoundedBytesEncoder(
        addEncoderSizePrefix(getBytesEncoder(), getU16Encoder()),
        897,
      ),
    ),
  ]);

  return transformEncoder(
    structEncoder,
    (InitializeVaultInstructionData value) => <String, Object?>{
      'discriminator': 0,
      'bump': value.bump,
      'proofScheme': value.proofScheme,
      'closeAuthority': value.closeAuthority,
      'rawPublicKey': value.rawPublicKey,
    },
  );
}

Decoder<InitializeVaultInstructionData>
getInitializeVaultInstructionDataDecoder() {
  final structDecoder = getStructDecoder(<(String, Decoder<Object?>)>[
    ('discriminator', getU8Decoder()),
    ('bump', getU8Decoder()),
    ('proofScheme', getU8Decoder()),
    ('closeAuthority', getAddressDecoder()),
    (
      'rawPublicKey',
      getPinaPodBoundedBytesDecoder(
        addDecoderSizePrefix(
          getBytesDecoder(),
          getPinaPodBoundedCountDecoder(getU16Decoder(), 897),
        ),
        897,
      ),
    ),
  ]);

  Never throwInvalidByteLength(int expected, int bytesLength) {
    throw SolanaError(SolanaErrorCode.codecsInvalidByteLength, {
      'codecDescription': 'initializeVault instruction decoder',
      'expected': expected,
      'bytesLength': bytesLength,
    });
  }

  (InitializeVaultInstructionData, int) readTopLevel(
    Uint8List bytes,
    int offset,
  ) {
    getConstantDecoder(getU8Encoder().encode(0)).read(bytes, offset + 0);
    final (map, newOffset) = structDecoder.read(bytes, offset);
    if (newOffset != bytes.length) {
      throwInvalidByteLength(newOffset - offset, bytes.length - offset);
    }

    return (
      InitializeVaultInstructionData(
        bump: map['bump']! as int,
        proofScheme: map['proofScheme']! as int,
        closeAuthority: map['closeAuthority']! as Address,
        rawPublicKey: map['rawPublicKey']! as Uint8List,
      ),
      newOffset,
    );
  }

  return switch (structDecoder) {
    FixedSizeDecoder<Map<String, Object?>>() =>
      FixedSizeDecoder<InitializeVaultInstructionData>(
        fixedSize: structDecoder.fixedSize,
        read: (bytes, offset) {
          final bytesLength = bytes.length - offset;
          if (bytesLength != structDecoder.fixedSize) {
            throwInvalidByteLength(structDecoder.fixedSize, bytesLength);
          }
          return readTopLevel(bytes, offset);
        },
      ),
    VariableSizeDecoder<Map<String, Object?>>() =>
      VariableSizeDecoder<InitializeVaultInstructionData>(
        read: readTopLevel,
        maxSize: structDecoder.maxSize,
      ),
  };
}

Codec<InitializeVaultInstructionData, InitializeVaultInstructionData>
getInitializeVaultInstructionDataCodec() {
  return combineCodec(
    getInitializeVaultInstructionDataEncoder(),
    getInitializeVaultInstructionDataDecoder(),
  );
}

/// Creates a [InitializeVault] instruction.
Instruction getInitializeVaultInstruction({
  required Address programAddress,
  required Address payer,
  required Address vault,
  required Address systemProgram,
  required int bump,
  required int proofScheme,
  required Address closeAuthority,
  required Uint8List rawPublicKey,
}) {
  final instructionData = InitializeVaultInstructionData(
    bump: bump,
    proofScheme: proofScheme,
    closeAuthority: closeAuthority,
    rawPublicKey: rawPublicKey,
  );

  return Instruction(
    programAddress: programAddress,
    accounts: [
      AccountMeta(address: payer, role: AccountRole.writableSigner),
      AccountMeta(address: vault, role: AccountRole.writable),
      AccountMeta(address: systemProgram, role: AccountRole.readonly),
    ],
    data: getInitializeVaultInstructionDataEncoder().encode(instructionData),
  );
}

/// Parses a [InitializeVault] instruction from raw instruction data.
InitializeVaultInstructionData parseInitializeVaultInstruction(
  Instruction instruction,
) {
  return getInitializeVaultInstructionDataDecoder().decode(instruction.data!);
}
