---
pina_cli: minor
pina_codama_renderer_cli: minor
---

# Default generated Dart CLIs and clients to Transaction v1

Upgrade generated Dart clients and CLIs to require `solana_kit_* >=0.11.2 <1.0.0`, default generated Dart CLI commands to SIMD-0385 Transaction v1 (4,096-byte wire envelope with inline `V1TransactionConfig` resource limits and explicit `base64` submission), add `--tx-version v1|v0|legacy` fallback, and emit `get<Program>V1TransactionConfig` helpers in Dart `compute_units.dart` modules.
