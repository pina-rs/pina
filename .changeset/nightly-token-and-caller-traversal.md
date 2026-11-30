---
pina_macros: none
pina_profile: none
---

# Keep comparison and caller-chain traversal finite

The comparison parser consumes tokens from its input iterator, and the profiler records each new caller link’s index before insertion. Mutation tests can exercise both paths without stalling on a token or following a link back to itself.
