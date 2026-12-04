# `compact_instructions_program`

Demonstrates `#[instruction(..., compact)]` alongside `#[account(..., compact)]` for zero-padding variable-length instruction payloads (`String<128>` memos and `Vec<u8, 1024>` binary payloads) transmitted over SIMD-0385 Transaction v1.

## Highlights

- **`PostMemoIx`**: `#[instruction(discriminator = CompactIxInstruction::PostMemo, compact)]` carries a variable-length UTF-8 `String<128>` tail without fixed-capacity wire padding and rejects malformed UTF-8 or trailing garbage bytes.
- **`PostPayloadIx`**: `#[instruction(discriminator = CompactIxInstruction::PostPayload, compact)]` carries up to 1,024 bytes of variable-length binary data (for example, post-quantum signatures, proofs, or encrypted note envelopes) in a compact instruction tail.
- **`MessageBoard`**: Compact PDA account that resizes atomically via `UpdateResizableAccount` as memos and payloads grow or shrink.
