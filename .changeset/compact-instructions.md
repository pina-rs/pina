---
pina: minor
pina_abi: minor
pina_cli: minor
pina_cli_renderer: minor
pina_codama_renderer: minor
pina_codama_renderer_cli: minor
pina_cpi_renderer: patch
pina_macros: minor
---

# Support compact instruction data end-to-end

Add `#[instruction(..., compact)]` across the macro, runtime trait, ABI snapshot, IDL generator, and client/CLI renderers so variable-length instruction payloads (`String<N>`, `Vec<T, N>`) transmit only active bytes with strict exact-length wire validation:

- **`pina` & `pina_macros`**: Add `PinaCompactInstruction` and `#[instruction(..., compact)]` codegen (`HEADER_SIZE`, `MIN_SIZE`, `MAX_SIZE`, `TAIL_ALIGNMENT`, `<FIELD>_CAPACITY`, `projected_bytes`, `try_from_bytes`, `initialize`, `__initialize_zeroed`, `PinaValidate`), rejecting trailing unreferenced wire bytes.
- **`pina_abi`**: Permit `LayoutKind::Compact` on non-enveloped snapshot instruction contracts (`envelope: false`) while continuing to require fixed layouts on enveloped instruction migrations.
- **`pina_cli`**: Parse `#[instruction(..., compact)]`, lower single-tail and multi-tail compact layouts into Codama IDL nodes with capacity markers, record compact layout in migration scans, and harden JS/Dart generated codecs.
- **`pina_codama_renderer`, `pina_cli_renderer`, `@pina-rs/codama-renderer-cli`**: Generate compact `{Ix}InstructionWire`, `{Ix}InstructionPatch`, `{Ix}InstructionRef`, exact-length `from_bytes`, and patch-builder CLI commands.
- **Examples**: Add `examples/compact_instructions_program` with live Surfpool tests over Transaction v1.
