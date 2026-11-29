---
pina_profile: fix
---

# Clamp SBF instruction ranges

The profiler clamps each byte range to the available `.text` section before counting complete SBF instructions, even when the requested end offset overflows.
