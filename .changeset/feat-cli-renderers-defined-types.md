---
pina_cli_renderer: feat
pina_codama_renderer: feat
pina_codama_renderer_cli: feat
---

# Support defined types in generated CLIs

Support `definedTypeLinkNode` (`#[pod]` unit enums and fixed structs), `Option<T>`, and typed fixed/prefixed arrays across Rust, TypeScript, and Dart generated CLIs, and implement `From<Struct> for StructZc` on generated Rust client defined structs.
