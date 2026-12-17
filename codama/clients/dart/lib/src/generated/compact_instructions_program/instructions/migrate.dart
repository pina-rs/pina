// Auto-generated. Do not edit.
// ignore_for_file: type=lint

import 'dart:typed_data';

import 'package:solana_kit_addresses/solana_kit_addresses.dart';
import 'package:solana_kit_instructions/solana_kit_instructions.dart';

import '../programs/compact_instructions_program.dart'
    show compactInstructionsProgramProgramAddress;

/// Discriminator reserved by Pina for the framework `Migrate` instruction.
const migrateDiscriminator = 255;

Uint8List getMigrateDiscriminatorBytes() => Uint8List.fromList(const [255]);

/// Creates the self-describing, chunkable framework `Migrate` instruction: it
/// runs the program's on-demand account migrations on their own, so the payer
/// authorizes exactly the migration cost and the business instruction that
/// follows sees current data. The intended flow around any instruction that
/// failed with a migration version mismatch is catch -> migrate -> retry.
///
/// Pass any combination or count of migratable account addresses in [accounts]
/// in any order; the program dispatches each account by discriminator under one
/// shared lamport budget. Pass [maxSteps] (`1..=255`) to advance accounts in
/// bounded chunks across multiple transactions. The [payer] funds rent deficits
/// and must sign; omit it when no migration needs funding. [systemProgram]
/// defaults to the system program, the only account the program accepts in slot
/// 1.
Instruction getMigrateInstruction({
  Address? programAddress,
  Address? payer,
  Address? systemProgram,
  List<Address> accounts = const [],
  int? maxSteps,
}) {
  final resolvedProgram =
      programAddress ?? compactInstructionsProgramProgramAddress;
  final discriminator = getMigrateDiscriminatorBytes();
  final Uint8List data;
  if (maxSteps == null) {
    data = discriminator;
  } else {
    if (maxSteps < 1 || maxSteps > 255) {
      throw RangeError.range(maxSteps, 1, 255, 'maxSteps');
    }
    data = Uint8List(discriminator.length + 1)
      ..setAll(0, discriminator)
      ..[discriminator.length] = maxSteps;
  }
  return Instruction(
    programAddress: resolvedProgram,
    accounts: <AccountMeta>[
      AccountMeta(
        address: payer ?? resolvedProgram,
        role: payer == null ? AccountRole.readonly : AccountRole.writableSigner,
      ),
      AccountMeta(
        address:
            systemProgram ?? const Address('11111111111111111111111111111111'),
        role: AccountRole.readonly,
      ),
      for (final account in accounts)
        AccountMeta(address: account, role: AccountRole.writable),
    ],
    data: data,
  );
}
