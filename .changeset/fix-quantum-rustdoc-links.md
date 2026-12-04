---
pina: patch
---

# Escape Keccak-p[1600] and Keccak-f[1600] brackets in rustdoc

Wrap `Keccak-p[1600]` and `Keccak-f[1600]` notation in backticks in `pina::quantum` doc comments so `cargo doc` with `-D warnings` succeeds without unresolved intra-doc link errors.
