---
pina_cli: minor
pina_codama_renderer: minor
pina_cpi_renderer: minor
pina_cli_renderer: minor
pina_codama_renderer_cli: minor
---

Lower `PodVec<u8, N, PFX>` / `Vec<u8, N>` fields to `sizePrefixTypeNode(bytesTypeNode)` so generated TypeScript and Dart clients emit native `ReadonlyUint8Array` / `Uint8List` codecs instead of per-element `Array<number>` / `List<int>` codecs, and support `@<path>`, `base64:`, `hex:`/`0x`, and base58 byte argument inputs across generated Rust, TypeScript, and Dart CLIs.
