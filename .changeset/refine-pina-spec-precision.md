---
pina_cli: patch
---

#### Refine `pina spec` sizing, PDA checks, and Unix stdout paths

Preserve raw non-UTF-8 Unix `--output` path bytes on stdout in `pina spec`, resolve `PinaPod` enum sizes recursively inside fixed-size containers such as `[Status; 4]`, treat compact account dynamic tails as variable-size rather than full capacity, and require `is_pda` before asserting enforced PDA seed checks.
