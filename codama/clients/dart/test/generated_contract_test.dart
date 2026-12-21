import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:pina_codama_clients/account_realloc_program.dart'
    show Sample, getSampleDecoder, getSampleEncoder;
import 'package:pina_codama_clients/compact_accounts_program.dart'
    show Journal, getJournalDecoder, getJournalEncoder;
import 'package:pina_codama_clients/events_program.dart' as events_program;
import 'package:pina_codama_clients/migrations_program.dart'
    as migrations_program;
import 'package:pina_codama_clients/pod_types_program.dart' as pod_types;
import 'package:pina_codama_clients/profile_program.dart';
import 'package:pina_codama_clients/src/generated/compact_accounts_program/pina_pod_codecs.dart'
    show getPinaPodBoundedStringDecoder, getPinaPodBoundedStringEncoder;
import 'package:solana_kit_accounts/solana_kit_accounts.dart';
import 'package:solana_kit_addresses/solana_kit_addresses.dart';
import 'package:solana_kit_codecs_core/solana_kit_codecs_core.dart';
import 'package:solana_kit_codecs_numbers/solana_kit_codecs_numbers.dart';
import 'package:solana_kit_codecs_strings/solana_kit_codecs_strings.dart';
import 'package:solana_kit_errors/solana_kit_errors.dart';
import 'package:solana_kit_instructions/solana_kit_instructions.dart';
import 'package:solana_kit_rpc_types/solana_kit_rpc_types.dart';
import 'package:test/test.dart';

const systemAddress = Address('11111111111111111111111111111111');
final contractFixture = jsonDecode(
  File('../../contracts/profile_program.json').readAsStringSync(),
) as Map<String, Object?>;

void main() {
  group('generated client inventory', () {
    test('contains a public entrypoint for every example IDL', () {
      final idls =
          Directory('../../idls')
              .listSync()
              .whereType<File>()
              .map((file) => file.uri.pathSegments.last)
              .where((name) => name.endsWith('.json'))
              .map((name) => name.substring(0, name.length - '.json'.length))
              .toList()
            ..sort();
      final generatedRoot = Directory('lib/src/generated');
      final generated =
          generatedRoot
              .listSync()
              .whereType<Directory>()
              .map(
                (directory) =>
                    directory.uri.pathSegments.reversed.skip(1).first,
              )
              .toList()
            ..sort();
      final entrypoints =
          Directory('lib')
              .listSync()
              .whereType<File>()
              .map((file) => file.uri.pathSegments.last)
              .where((name) => name.endsWith('.dart'))
              .map((name) => name.substring(0, name.length - '.dart'.length))
              .toList()
            ..sort();

      expect(idls, expectedPrograms);
      expect(generated, expectedPrograms);
      expect(entrypoints, expectedPrograms);
    });
  });

  group('pod_types_program defined-type codecs', () {
    test(
      'round-trips fixed PolicyAccount with nested structs, option, and array',
      () {
        const primary = pod_types.FeeConfig(
          bps: 25,
          tier: pod_types.FeeTier.standard,
          active: true,
        );
        const fallback = pod_types.FeeConfig(
          bps: 10,
          tier: pod_types.FeeTier.discount,
          active: true,
        );
        const overrideFee = pod_types.FeeConfig(
          bps: 5,
          tier: pod_types.FeeTier.vip,
          active: false,
        );
        final account = pod_types.PolicyAccount(
          bump: 253,
          authority: systemAddress,
          revision: 7,
          policy: const pod_types.MarketPolicy(
            primary: primary,
            fallback: fallback,
            limits: [100, 10000],
          ),
          overrideFee: overrideFee,
          tiers: const [primary, fallback],
        );

        final encoded = pod_types.getPolicyAccountEncoder().encode(account);
        // 1 disc + 1 version + 1 bump + 32 authority + 4 revision + 13 policy + 5 override + 8 tiers = 65
        expect(encoded, hasLength(65));
        expect(encoded.sublist(0, 3), orderedEquals([1, 0, 253]));

        final decoded = pod_types.getPolicyAccountDecoder().decode(encoded);
        expect(decoded.bump, 253);
        expect(decoded.authority, systemAddress);
        expect(decoded.revision, 7);
        expect(decoded.policy, account.policy);
        expect(decoded.overrideFee, overrideFee);
        expect(decoded.tiers, orderedEquals(const [primary, fallback]));

        // Corrupt FeeTier discriminant inside nested policy.primary.tier (offset 39 + 2 = 41).
        final badTier = Uint8List.fromList(encoded)..[41] = 9;
        expect(
          () => pod_types.getPolicyAccountDecoder().decode(badTier),
          throwsA(anything),
        );
      },
    );

    test(
      'round-trips compact TierBook with pod header and dynamic entries',
      () {
        const defaultFee = pod_types.FeeConfig(
          bps: 30,
          tier: pod_types.FeeTier.standard,
          active: true,
        );
        const entries = [
          pod_types.FeeConfig(
            bps: 15,
            tier: pod_types.FeeTier.discount,
            active: true,
          ),
          pod_types.FeeConfig(
            bps: 5,
            tier: pod_types.FeeTier.vip,
            active: false,
          ),
        ];
        final book = pod_types.TierBook(
          bump: 251,
          authority: systemAddress,
          defaultTier: pod_types.FeeTier.discount,
          defaultFee: defaultFee,
          label: 'spot-v1',
          entries: entries,
        );

        final encoded = pod_types.getTierBookEncoder().encode(book);
        // Header 43 bytes (1 disc + 1 version + 1 bump + 32 authority + 1 tier + 4 fee + 1 label_len + 2 entries_len)
        // + 7 label bytes + 2 * 4 entry bytes = 58 bytes.
        expect(encoded, hasLength(58));
        final decoded = pod_types.getTierBookDecoder().decode(encoded);
        expect(decoded.bump, 251);
        expect(decoded.authority, systemAddress);
        expect(decoded.defaultTier, pod_types.FeeTier.discount);
        expect(decoded.defaultFee, defaultFee);
        expect(decoded.label, 'spot-v1');
        expect(decoded.entries, orderedEquals(entries));

        // Reject > 4 entries on encode.
        final tooMany = pod_types.TierBook(
          bump: 251,
          authority: systemAddress,
          defaultTier: pod_types.FeeTier.standard,
          defaultFee: defaultFee,
          label: 'ok',
          entries: List.filled(5, defaultFee),
        );
        expect(
          () => pod_types.getTierBookEncoder().encode(tooMany),
          throwsA(anything),
        );
      },
    );
  });

  group('ProfileState account codec', () {
    test('matches the exact PinaPod wire layout and round-trips', () {
      final state = ProfileState(
        bump: 254,
        name: 'A\u0000B',
        bio: 'bio',
        tags: [BigInt.from(7), BigInt.from(9)],
        favoriteTag: BigInt.from(42),
        active: true,
      );
      final encoded = getProfileStateEncoder().encode(state);
      final fixture = contractFixture['profileState']! as Map<String, Object?>;

      expect(encoded.length, fixture['size']);
      expect(
        encoded,
        orderedEquals(_decodeHex(fixture['encodedHex']! as String)),
      );
      // Envelope: discriminator, migration version, then the payload.
      expect(encoded.sublist(0, 3), orderedEquals([1, 0, 254]));
      expect(encoded.sublist(3, 7), orderedEquals([3, 65, 0, 66]));
      expect(encoded.sublist(36, 40), orderedEquals([3, 98, 105, 111]));
      expect(encoded.sublist(165, 167), orderedEquals([2, 0]));
      expect(
        encoded.sublist(167, 175),
        orderedEquals([7, 0, 0, 0, 0, 0, 0, 0]),
      );
      expect(
        encoded.sublist(175, 183),
        orderedEquals([9, 0, 0, 0, 0, 0, 0, 0]),
      );
      expect(
        encoded.sublist(231, 240),
        orderedEquals([1, 42, 0, 0, 0, 0, 0, 0, 0]),
      );
      expect(encoded[240], 1);

      final decoded = getProfileStateDecoder().decode(encoded);
      expect(decoded.discriminator, 1);
      expect(decoded.bump, 254);
      expect(decoded.name, 'A\u0000B');
      expect(decoded.bio, 'bio');
      expect(decoded.tags, [BigInt.from(7), BigInt.from(9)]);
      expect(decoded.favoriteTag, BigInt.from(42));
      expect(decoded.active, isTrue);
    });

    test('rejects over-capacity semantic values instead of truncating', () {
      final overlongName = _profile(name: List.filled(33, 'x').join());
      final tooManyTags = _profile(tags: List.filled(9, BigInt.zero));

      expect(
        () => getProfileStateEncoder().encode(overlongName),
        throwsA(isA<SolanaError>()),
      );
      expect(
        () => getProfileStateEncoder().encode(tooManyTags),
        throwsA(isA<SolanaError>()),
      );
    });

    test('rejects invalid discriminators, booleans, and option tags', () {
      final canonical = getProfileStateEncoder().encode(_profile());
      final badDiscriminator = Uint8List.fromList(canonical)..[0] = 2;
      final badOption = Uint8List.fromList(canonical)..[231] = 2;
      final badBoolean = Uint8List.fromList(canonical)..[240] = 2;

      expect(
        () => getProfileStateDecoder().decode(badDiscriminator),
        throwsA(isA<SolanaError>()),
      );
      expect(
        () => getProfileStateDecoder().decode(badOption),
        throwsA(isA<SolanaError>()),
      );
      expect(
        () => getProfileStateDecoder().decode(badBoolean),
        throwsA(isA<SolanaError>()),
      );
    });

    test('rejects malformed semantic string and vector storage', () {
      final canonical = getProfileStateEncoder().encode(_profile());
      final fixture = contractFixture['profileState']! as Map<String, Object?>;
      final nameOffset = fixture['nameOffset']! as int;
      final tagsOffset = fixture['tagsOffset']! as int;
      final overlongName = Uint8List.fromList(canonical)..[nameOffset] = 33;
      final malformedUtf8 = Uint8List.fromList(canonical)
        ..[nameOffset] = 2
        ..[nameOffset + 1] = 0xc3
        ..[nameOffset + 2] = 0x28;
      final tooManyTags = Uint8List.fromList(canonical)..[tagsOffset] = 9;

      expect(
        () => getProfileStateDecoder().decode(overlongName),
        throwsA(anything),
      );
      expect(
        () => getProfileStateDecoder().decode(malformedUtf8),
        throwsA(anything),
      );
      expect(
        () => getProfileStateDecoder().decode(tooManyTags),
        throwsA(anything),
      );
    });

    test('treats inactive option capacity as unobservable', () {
      final none = getProfileStateEncoder().encode(_profile());

      for (var index = 232; index < 240; index++) {
        none[index] = 0xa5;
      }

      final decoded = getProfileStateDecoder().decode(none);
      expect(decoded.favoriteTag, isNull);
    });

    test('rejects truncation and permits trailing account capacity', () {
      final bytes = getProfileStateEncoder().encode(_profile());
      final account = _encodedProfile(bytes);
      final oversized = _encodedProfile(Uint8List.fromList([...bytes, 0]));
      final truncated = _encodedProfile(
        Uint8List.sublistView(bytes, 0, bytes.length - 1),
      );

      expect(decodeProfileState(account).data.discriminator, 1);
      expect(decodeProfileState(oversized).data.discriminator, 1);
      expect(() => decodeProfileState(truncated), throwsA(isA<SolanaError>()));
    });
  });

  group('resizable account codec', () {
    test('round trips active compact values without capacity padding', () {
      final values = [BigInt.zero, BigInt.one, BigInt.two];
      final encoded = getSampleEncoder().encode(
        Sample(bump: 254, authority: systemAddress, values: values),
      );
      final decoded = getSampleDecoder().decode(encoded);

      // Envelope adds the migration version byte.
      expect(encoded, hasLength(37 + values.length * 8));
      expect(decoded.discriminator, 1);
      expect(decoded.bump, 254);
      expect(decoded.authority, systemAddress);
      expect(decoded.values, values);
    });

    test('round trips compact headers and dynamic tails', () {
      final entries = [BigInt.from(5), BigInt.from(8), BigInt.from(13)];
      final markers = Uint8List.fromList([21, 34]);
      const title = 'piña';
      final encoded = getJournalEncoder().encode(
        Journal(
          bump: 7,
          authority: systemAddress,
          revision: 4,
          featuredEntry: BigInt.from(13),
          title: title,
          entries: entries,
          markers: markers,
          note: null,
        ),
      );
      final decoded = getJournalDecoder().decode(encoded);

      expect(
        encoded,
        hasLength(
          60 + utf8.encode(title).length + entries.length * 8 + markers.length,
        ),
      );
      expect(encoded.sublist(39, 48), [1, 13, 0, 0, 0, 0, 0, 0, 0]);
      expect(encoded[48], utf8.encode(title).length);
      expect(encoded.sublist(49, 51), [3, 0]);
      expect(encoded.sublist(51, 59), [2, 0, 0, 0, 0, 0, 0, 0]);
      expect(encoded[59], 0);
      expect(encoded.sublist(60, 65), utf8.encode(title));
      expect(decoded.discriminator, 1);
      expect(decoded.bump, 7);
      expect(decoded.authority, systemAddress);
      expect(decoded.revision, 4);
      expect(decoded.featuredEntry, BigInt.from(13));
      expect(decoded.title, title);
      expect(decoded.entries, entries);
      expect(decoded.markers, markers);
    });

    test('rejects compact capacities at encode and decode boundaries', () {
      Journal journal({
        List<BigInt> entries = const [],
        Uint8List? markers,
        String title = '',
        String? note,
      }) => Journal(
        bump: 7,
        authority: systemAddress,
        revision: 4,
        featuredEntry: null,
        title: title,
        entries: entries,
        markers: markers ?? Uint8List(0),
        note: note,
      );

      expect(
        () => getJournalEncoder().encode(
          journal(entries: List.filled(9, BigInt.zero)),
        ),
        throwsA(anything),
      );
      expect(
        () => getJournalEncoder().encode(journal(markers: Uint8List(9))),
        throwsA(anything),
      );
      expect(
        () => getJournalEncoder().encode(
          journal(title: List.filled(25, 'x').join()),
        ),
        throwsA(anything),
      );
      expect(
        () => getJournalEncoder().encode(
          journal(note: List.filled(65, 'x').join()),
        ),
        throwsA(anything),
      );

      final empty = getJournalEncoder().encode(journal());
      final excessiveEntries = Uint8List.fromList(empty)..[49] = 9;
      final excessiveMarkers = Uint8List.fromList(empty)..[51] = 9;
      final invalidOption = Uint8List.fromList(empty)..[39] = 2;
      final invalidNoteOption = Uint8List.fromList(empty)..[59] = 2;
      final malformedUtf8 = Uint8List.fromList(
        getJournalEncoder().encode(journal(title: 'x')),
      )..[60] = 0xff;

      expect(
        () => getJournalDecoder().decode(excessiveEntries),
        throwsA(anything),
      );
      expect(
        () => getJournalDecoder().decode(excessiveMarkers),
        throwsA(anything),
      );
      expect(
        () => getJournalDecoder().decode(invalidOption),
        throwsA(anything),
      );
      expect(
        () => getJournalDecoder().decode(invalidNoteOption),
        throwsA(anything),
      );
      expect(
        () => getJournalDecoder().decode(malformedUtf8),
        throwsA(anything),
      );
    });
  });

  group('Profile instruction codecs', () {
    test('builds and parses the exact initialize layout', () {
      final instruction = getInitializeInstruction(
        programAddress: profileProgramProgramAddress,
        authority: systemAddress,
        profile: systemAddress,
        systemProgram: systemAddress,
        bump: 9,
        name: 'name',
        bio: 'bio',
      );
      final data = instruction.data!;
      final fixture =
          contractFixture['initializeInstruction']! as Map<String, Object?>;

      expect(data.length, fixture['size']);
      expect(data, orderedEquals(_decodeHex(fixture['encodedHex']! as String)));
      // Discriminator, bump, then the payload. The instruction is recorded
      // without a version envelope, so no version byte follows.
      expect(data.sublist(0, 2), orderedEquals([0, 9]));
      expect(data.sublist(2, 7), orderedEquals([4, 110, 97, 109, 101]));
      expect(data.sublist(35, 39), orderedEquals([3, 98, 105, 111]));

      final parsed = parseInitializeInstruction(instruction);
      expect(parsed.discriminator, 0);
      expect(parsed.bump, 9);
      expect(parsed.name, 'name');
      expect(parsed.bio, 'bio');
    });

    test('rejects malformed discriminators and trailing bytes', () {
      final canonical = getInitializeInstruction(
        programAddress: profileProgramProgramAddress,
        authority: systemAddress,
        profile: systemAddress,
        systemProgram: systemAddress,
        bump: 9,
        name: 'name',
        bio: 'bio',
      );
      final malformedData = Uint8List.fromList(canonical.data!)..[0] = 1;
      final malformed = Instruction(
        programAddress: canonical.programAddress,
        accounts: canonical.accounts,
        data: malformedData,
      );
      final trailing = Instruction(
        programAddress: canonical.programAddress,
        accounts: canonical.accounts,
        data: Uint8List.fromList([...canonical.data!, 0]),
      );

      expect(
        () => parseInitializeInstruction(malformed),
        throwsA(isA<SolanaError>()),
      );
      expect(
        () => parseInitializeInstruction(trailing),
        throwsA(isA<SolanaError>()),
      );
    });
  });

  test('generated enum codec pattern rejects undeclared discriminants', () {
    final decoder = _getStatusDecoder();

    expect(decoder.decode(Uint8List.fromList([0])), _Status.inactive);
    expect(decoder.decode(Uint8List.fromList([1])), _Status.active);
    expect(() => decoder.decode(Uint8List.fromList([2])), throwsRangeError);
  });
  group('migrations program migration helpers', () {
    test('exposes the reserved all-ones discriminator', () {
      expect(migrations_program.migrateDiscriminator, 255);
      expect(migrations_program.getMigrateDiscriminatorBytes(), [255]);
    });

    test('flags stale State envelopes only', () {
      expect(migrations_program.stateMigrationVersion, 2);
      final stale = List<int>.filled(10, 0)
        ..[0] = 1
        ..[1] = 0;
      expect(migrations_program.stateNeedsMigration(stale), isTrue);
      final current = List<int>.filled(10, 0)
        ..[0] = 1
        ..[1] = 2;
      expect(migrations_program.stateNeedsMigration(current), isFalse);
      final future = List<int>.filled(10, 0)
        ..[0] = 1
        ..[1] = 3;
      expect(migrations_program.stateNeedsMigration(future), isFalse);
      final foreign = List<int>.filled(10, 0)
        ..[0] = 9
        ..[1] = 0;
      expect(migrations_program.stateNeedsMigration(foreign), isFalse);
      expect(migrations_program.stateNeedsMigration(<int>[1]), isFalse);
    });

    test('composes placeholder-filled truncated migrate instructions', () {
      final program = migrations_program.migrationsProgramProgramAddress;
      final instruction = migrations_program.getMigrateInstruction(
        programAddress: program,
        payer: systemAddress,
        systemProgram: systemAddress,
        state: systemAddress,
      );
      expect(instruction.accounts!.length, 3);
      expect(instruction.accounts![0].address, systemAddress);
      expect(instruction.accounts![0].role, AccountRole.writableSigner);
      expect(instruction.accounts![1].role, AccountRole.readonly);
      expect(instruction.accounts![2].role, AccountRole.writable);
      expect(
        instruction.data!,
        migrations_program.getMigrateDiscriminatorBytes(),
      );
      expect(instruction.programAddress, program);

      final omitted = migrations_program.getMigrateInstruction(
        programAddress: program,
        compactState: systemAddress,
      );
      expect(omitted.accounts!.length, 5);
      // Slot 1 must be the system program, so it never takes the placeholder.
      expect(omitted.accounts![1].address, systemAddress);
      expect(omitted.accounts![2].address, program);

      final bare = migrations_program.getMigrateInstruction(
        programAddress: program,
      );
      expect(bare.accounts!.length, 2);
      expect(
        omitted.accounts!.take(4).map((meta) => meta.role),
        everyElement(AccountRole.readonly),
      );
      expect(omitted.accounts![4].role, AccountRole.writable);
    });
  });

  group('generated event log decoders', () {
    test('enforce the current envelope on a fetched record', () {
      final decoded = migrations_program.decodeValueChangedEventEvent(
        _valueChangedEventBytes(1, BigInt.from(42), 7),
      );
      expect(decoded.discriminator, 4);
      expect(decoded.migrationVersion, 1);
      expect(decoded.value, BigInt.from(42));
      expect(decoded.memo, 7);

      expect(
        () => migrations_program.decodeValueChangedEventEvent(
          _valueChangedEventBytes(2, BigInt.from(42), 7),
        ),
        throwsA(_rangeErrorContaining('upgrade this client')),
      );
      // A stale record that still has the current length reaches the version
      // check; a shorter record fails the exact-length check first.
      final stale = _valueChangedEventBytes(1, BigInt.from(42), 7)..[1] = 0;
      expect(
        () => migrations_program.decodeValueChangedEventEvent(stale),
        throwsA(_rangeErrorContaining('migration version mismatch')),
      );
      expect(
        () => migrations_program.decodeValueChangedEventEvent(
          _valueChangedEventBytes(0, BigInt.from(42), 0),
        ),
        throwsA(
          _rangeErrorContaining('expected exactly 12 bytes, received 10'),
        ),
      );
    });

    test('decode a log written at an older version with its own event', () {
      // Version zero carried only the u64 payload. It is decoded exactly as
      // written, by the event generated for that version.
      final historical = migrations_program.decodeValueChangedEventV0Event(
        _valueChangedEventBytes(0, BigInt.from(42), 0),
      );
      expect(historical.name, 'valueChangedEventV0');
      expect(historical.migrationVersion, 0);
      expect(historical.value, BigInt.from(42));

      expect(
        () => migrations_program.decodeValueChangedEventV0Event(
          _valueChangedEventBytes(1, BigInt.from(42), 7),
        ),
        throwsA(_rangeErrorContaining('expected exactly 10 bytes')),
      );
    });

    test('fail closed for unknown, truncated, and foreign records', () {
      final program = migrations_program.migrationsProgramProgramAddress.value;
      List<Object> parse(List<int> bytes) =>
          migrations_program.parseMigrationsProgramEventsFromLogs([
            'Program $program invoke [1]',
            'Program data: ${base64.encode(bytes)}',
            'Program $program success',
          ]);

      expect(
        () => parse(_valueChangedEventBytes(2, BigInt.from(42), 7)),
        throwsA(_rangeErrorContaining('which this client cannot decode')),
      );
      expect(
        () => parse(const [4]),
        throwsA(_rangeErrorContaining('too short for its version envelope')),
      );
      final foreign = _valueChangedEventBytes(0, BigInt.from(42), 0)..[0] = 9;
      expect(parse(foreign), isEmpty);
    });

    test('decode Program data log lines through the program parser', () {
      final historical =
          'Program data: '
          '${base64.encode(_valueChangedEventBytes(0, BigInt.from(7), 0))}';
      // Each version claims only the records it emitted.
      expect(
        migrations_program.parseValueChangedEventEventFromLog(historical),
        isNull,
      );
      final parsed = migrations_program.parseValueChangedEventV0EventFromLog(
        historical,
      );
      expect(parsed, isNotNull);
      expect(parsed!.value, BigInt.from(7));

      expect(
        migrations_program.parseValueChangedEventEventFromLog('nope'),
        isNull,
      );
      expect(
        migrations_program.parseValueChangedEventEventFromLog(
          'Program data: ${base64.encode(const [9, 1, 0])}',
        ),
        isNull,
      );

      final program = migrations_program.migrationsProgramProgramAddress.value;
      final discovered = migrations_program.parseMigrationsProgramEventsFromLogs(
        [
          'Program $program invoke [1]',
          'Program log: Instruction: Update',
          'Program data: '
              '${base64.encode(_valueChangedEventBytes(1, BigInt.from(5), 3))}',
          historical,
          'Program data: ${base64.encode(const [9, 1, 0])}',
          'Program $program success',
        ],
      );
      expect(discovered.map((event) => event.name), [
        'valueChangedEvent',
        'valueChangedEventV0',
      ]);
    });

    test('attribute log lines to the program that emitted them', () {
      final program = migrations_program.migrationsProgramProgramAddress.value;
      const other = '9xQeWvG816bUx9EPjHmaT23yvVM2ZWbrrpZb9PusVFin';
      String data(int version, int value) =>
          'Program data: '
          '${base64.encode(_valueChangedEventBytes(version, BigInt.from(value), 1))}';

      final discovered = migrations_program
          .parseMigrationsProgramEventsFromLogs([
            data(1, 99),
            'Program $program invoke [1]',
            data(1, 5),
            'Program $other invoke [2]',
            data(1, 99),
            data(9, 1),
            'Program $other failed: custom program error: 0x1',
            data(1, 6),
            'Program $program success',
            'Program $other invoke [1]',
            data(1, 99),
            'Program $other success',
          ]);
      expect(
        discovered.map(
          (event) => (event as migrations_program.ValueChangedEventEvent).value,
        ),
        [BigInt.from(5), BigInt.from(6)],
      );

      final forked = migrations_program.parseMigrationsProgramEventsFromLogs([
        'Program $other invoke [1]',
        data(1, 99),
        'Program $other success',
      ], programAddress: other);
      expect(forked, hasLength(1));
    });

    test('decode events at the current version envelope', () {
      final bytes = Uint8List(18);
      bytes[0] = 1;
      bytes[1] = 0;
      final view = ByteData.sublistView(bytes);
      view.setUint64(2, 5, Endian.little);
      final decoded = events_program.decodeMyEventEvent(bytes);
      expect(decoded.discriminator, 1);
      expect(decoded.data, BigInt.from(5));
      expect(decoded.label, everyElement(0));

      final log = 'Program data: ${base64.encode(bytes)}';
      final parsed = events_program.parseMyEventEventFromLog(log);
      expect(parsed, isNotNull);
      expect(parsed!.name, 'myEvent');
      final program = events_program.eventsProgramProgramAddress.value;
      expect(
        events_program.parseEventsProgramEventsFromLogs([
          'Program $program invoke [1]',
          log,
          'Program $program success',
        ]),
        hasLength(1),
      );
      expect(events_program.parseEventsProgramEventsFromLogs([log]), isEmpty);
    });
  });

  group('PinaPod bounded string Unicode byte length', () {
    test('matches utf8.encode length for 2-byte, 3-byte, surrogate pairs, and lone surrogates', () {
      final validSamples = <String>['a', 'piña', '€', '😀', 'é€😀'];
      final loneSurrogates = <String>['\uD800', '\uDC00', '\uD800a', 'a\uD800'];
      final baseEncoder = getUtf8Encoder();
      final baseDecoder = getUtf8Decoder();

      for (final sample in validSamples) {
        final byteLen = utf8.encode(sample).length;
        final exactEncoder = getPinaPodBoundedStringEncoder(
          baseEncoder,
          byteLen,
        );
        final tightEncoder = getPinaPodBoundedStringEncoder(
          baseEncoder,
          byteLen - 1,
        );
        final exactDecoder = getPinaPodBoundedStringDecoder(
          baseDecoder,
          byteLen,
        );
        final tightDecoder = getPinaPodBoundedStringDecoder(
          baseDecoder,
          byteLen - 1,
        );

        final encoded = exactEncoder.encode(sample);
        expect(encoded.length, byteLen);
        expect(
          () => tightEncoder.encode(sample),
          throwsA(_rangeErrorContaining('capacity')),
        );
        expect(exactDecoder.decode(encoded), sample);
        expect(
          () => tightDecoder.decode(encoded),
          throwsA(_rangeErrorContaining('capacity')),
        );
      }

      for (final sample in loneSurrogates) {
        final byteLen = utf8.encode(sample).length;
        final exactEncoder = getPinaPodBoundedStringEncoder(
          baseEncoder,
          byteLen,
        );
        final tightEncoder = getPinaPodBoundedStringEncoder(
          baseEncoder,
          byteLen - 1,
        );
        final rawDecoder = VariableSizeDecoder<String>(
          read: (bytes, offset) => (sample, bytes.length),
        );
        final exactDecoder = getPinaPodBoundedStringDecoder(
          rawDecoder,
          byteLen,
        );
        final tightDecoder = getPinaPodBoundedStringDecoder(
          rawDecoder,
          byteLen - 1,
        );

        // At exact byteLen the capacity guard passes and delegates to the
        // underlying UTF-8 encoder (which rejects lone surrogates).
        expect(() => exactEncoder.encode(sample), throwsA(isA<SolanaError>()));
        expect(
          () => tightEncoder.encode(sample),
          throwsA(_rangeErrorContaining('capacity')),
        );
        expect(exactDecoder.decode(Uint8List(0)), sample);
        expect(
          () => tightDecoder.decode(Uint8List(0)),
          throwsA(_rangeErrorContaining('capacity')),
        );
      }
    });
  });
}

Uint8List _valueChangedEventBytes(int version, BigInt value, int memo) {
  // Version zero carried only the u64 payload; later versions appended memo.
  final data = Uint8List(version == 0 ? 10 : 12);
  data[0] = 4;
  data[1] = version;
  final view = ByteData.sublistView(data);
  view.setUint64(2, value.toInt(), Endian.little);
  if (data.length == 12) {
    view.setUint16(10, memo, Endian.little);
  }
  return data;
}

Matcher _rangeErrorContaining(String message) {
  return isA<RangeError>().having(
    (error) => error.toString(),
    'message',
    contains(message),
  );
}

ProfileState _profile({String? name, List<BigInt>? tags}) {
  return ProfileState(
    bump: 7,
    name: name ?? 'name',
    bio: 'bio',
    tags: tags ?? const [],
    favoriteTag: null,
    active: false,
  );
}

enum _Status { inactive, active }

Decoder<_Status> _getStatusDecoder() {
  return transformDecoder(
    getU8Decoder(),
    (int value, Uint8List _, int _) => _Status.values[value],
  );
}

EncodedAccount _encodedProfile(Uint8List data) {
  return Account<Uint8List>(
    address: systemAddress,
    data: data,
    executable: false,
    lamports: Lamports(BigInt.zero),
    programAddress: profileProgramProgramAddress,
    space: BigInt.from(data.length),
  );
}

Uint8List _decodeHex(String value) {
  if (value.length.isOdd) {
    throw FormatException('hex strings must contain complete bytes', value);
  }

  return Uint8List.fromList([
    for (var offset = 0; offset < value.length; offset += 2)
      int.parse(value.substring(offset, offset + 2), radix: 16),
  ]);
}

const expectedPrograms = <String>[
  'account_realloc_program',
  'compact_accounts_program',
  'compact_instructions_program',
  'counter_program',
  'custom_errors_program',
  'declare_id_program',
  'declare_program',
  'duplicate_mutable_accounts_program',
  'escrow_program',
  'events_program',
  'falcon_vault_program',
  'float_accounts_program',
  'heap_alloc_program',
  'hello_solana_program',
  'migrations_program',
  'multisig_program',
  'optional_accounts_program',
  'pina_bpf_program',
  'pod_types_program',
  'privacy_pool_program',
  'profile_program',
  'prop_amm_program',
  'quantum_vault_program',
  'role_registry_program',
  'staking_rewards_program',
  'system_accounts_program',
  'sysvar_checks_program',
  'todo_program',
  'transfer_sol_program',
  'upstream_bpf_program',
  'validation_program',
  'vesting_program',
];
