import 'dart:typed_data';

import 'package:pina_codama_clients/counter_program.dart';
import 'package:solana_kit_addresses/solana_kit_addresses.dart';
import 'package:solana_kit_instructions/solana_kit_instructions.dart';
import 'package:test/test.dart';

const systemAddress = Address('11111111111111111111111111111111');
const forkAddress = Address('9xQeWvG816bUx9EPjHmaT23yvVM2ZWbrrpZb9PusVFin');

Instruction counterInstruction(List<int> data, {Address? programAddress}) {
  return Instruction(
    programAddress: programAddress ?? counterProgramProgramAddress,
    data: Uint8List.fromList(data),
  );
}

void main() {
  group('getCounterProgramComputeUnitLimit', () {
    final initialize = counterInstruction([0, 254]);
    final increment = counterInstruction([1]);

    test('each recorded limit covers its measurement', () {
      expect(
        incrementComputeUnitLimit,
        greaterThan(incrementMeasuredComputeUnits),
      );
      expect(
        initializeComputeUnitLimit,
        greaterThan(initializeMeasuredComputeUnits),
      );
    });

    test("sums the recorded limits of this program's instructions", () {
      expect(
        getCounterProgramComputeUnitLimit([increment]),
        incrementComputeUnitLimit,
      );
      expect(
        getCounterProgramComputeUnitLimit([
          initialize,
          Instruction(
            programAddress: systemAddress,
            data: Uint8List.fromList([2, 0, 0, 0]),
          ),
          increment,
        ]),
        initializeComputeUnitLimit + incrementComputeUnitLimit,
      );
    });

    test('returns null without a measured instruction for this program', () {
      expect(getCounterProgramComputeUnitLimit([]), isNull);
      expect(
        getCounterProgramComputeUnitLimit([
          const Instruction(programAddress: systemAddress),
        ]),
        isNull,
      );
      expect(
        getCounterProgramComputeUnitLimit([
          increment,
          counterInstruction([9]),
        ]),
        isNull,
      );
      expect(
        getCounterProgramComputeUnitLimit([
          const Instruction(programAddress: counterProgramProgramAddress),
        ]),
        isNull,
      );
      expect(
        getCounterProgramComputeUnitLimit([counterInstruction([])]),
        isNull,
      );
    });

    test('counts a program deployed at another address when told to', () {
      final forked = counterInstruction([1], programAddress: forkAddress);

      expect(getCounterProgramComputeUnitLimit([forked]), isNull);
      expect(
        getCounterProgramComputeUnitLimit([
          forked,
        ], programAddress: forkAddress),
        incrementComputeUnitLimit,
      );
    });

    test('caps the sum at the transaction maximum', () {
      expect(
        getCounterProgramComputeUnitLimit(List.filled(10000, increment)),
        1400000,
      );
    });
  });

  group('getCounterProgramV1TransactionConfig', () {
    final increment = counterInstruction([1]);

    test('uses recorded limit and 64 MiB loaded accounts limit', () {
      final config = getCounterProgramV1TransactionConfig([increment]);
      expect(config.computeUnitLimit, incrementComputeUnitLimit);
      expect(config.loadedAccountsDataSizeLimit, 67108864);
      expect(config.heapSize, isNull);
      expect(config.priorityFeeLamports, isNull);
    });

    test('falls back to 200000 CU when unmeasured and forwards overrides', () {
      final config = getCounterProgramV1TransactionConfig(
        const [],
        loadedAccountsDataSizeLimit: 262144,
        heapSize: 65536,
        priorityFeeLamports: BigInt.from(5000),
      );
      expect(config.computeUnitLimit, 200000);
      expect(config.loadedAccountsDataSizeLimit, 262144);
      expect(config.heapSize, 65536);
      expect(config.priorityFeeLamports, BigInt.from(5000));
    });
  });
}
