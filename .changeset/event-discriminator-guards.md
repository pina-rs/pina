---
pina_cli: fix
---

# Preserve event discriminator guard boundaries

Rewrite each generated event discriminator guard independently so that an incomplete guard cannot consume the next guard. Preserve guard offsets and already encoded discriminators.
