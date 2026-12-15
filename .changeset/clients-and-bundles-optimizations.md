---
pina_cli: fix
pina_cpi_renderer: fix
pina_codama_renderer_cli: fix
pina_codama_renderer_cpi: feat
---

# Shrink client bundles, CPI buffers, and CLI decoders

- Tree-shake generated TypeScript `pinaPodCodecs.ts` helpers to emit only functions referenced by each client (-65% total helper size across all 31 generated clients), optimize UTF-8 validation and integer fast paths, hoist `fetchAllMaybe*` decoders out of `Array.map`, and emit ESM `"type": "module"` + `"sideEffects": false` manifests.
- Optimize generated Dart `pina_pod_codecs.dart` helpers with zero-copy `Uint8List.sublistView`, native `int` fast paths for widths `<= 4`, and allocation-free UTF-8 length validation.
- Bound variable-width CPI instruction `MAX_DATA_LEN` buffers using Pina's compact instruction capacity markers in `pina_cpi_renderer`, dropping all 9 variable CPI instructions from up to 65,587 B to <= 2,431 B (safely within Solana's 4 KiB SBF stack limit).
- Replace O(n^2) `BigInt` + `unshift`/`insert(0)` Base58 decoders in TypeScript and Dart CLI renderers with 3-digit 32-bit-limb lookup decoders (~14x faster on 2,420-byte ML-DSA-44 signatures), plus nibble hex decoding and zero-copy canonical Base64 validation.
- Resolve native `@pina-rs/cli` binaries in-process inside `@pina-rs/codama-renderer-cpi` to skip spawning an intermediate Node.js launcher process.
- Parallelize per-program isolated client generation in `scripts/generate-pina-clients.sh` while keeping shared Dart manifests deterministic, and add `scripts/benchmark-js.ts` + `scripts/tests/benchmark-js.test.ts` regression gates.
