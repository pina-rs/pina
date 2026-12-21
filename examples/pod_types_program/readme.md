# pod_types_program

<br>

A focused end-to-end reference for reusable `#[pod]` structs and unit enums across fixed accounts, compact accounts, fixed and compact instructions, events, ABI migrations, and all seven generated client and CLI targets.

## Defined types

- `FeeTier`: `#[pod]` `u8` unit enum (`Standard = 0`, `Discount = 1`, `Vip = 2`).
- `FeeConfig`: `#[pod]` struct combining a little-endian `u16`, `FeeTier`, and `bool`.
- `MarketPolicy`: nested `#[pod]` struct holding `primary: FeeConfig`, `fallback: Option<FeeConfig>`, and `limits: [u16; 2]`.

## Covered use cases

- Sharing `#[pod]` structs and unit enums across fixed accounts (`PolicyAccount`), compact account headers and tails (`TierBook`), fixed instructions (`InitializePolicy`, `UpdatePolicy`, `InitializeTierBook`), compact instructions (`UpdateTierBook`), and events (`PolicyUpdated`).
- Enforcing signer and writable account privileges with capability handles (`WritableSignerAccount`, `WritableAccount`, `ReadonlyAccount`) and `#[discriminator(entrypoint)]` + `dispatch_entrypoint!`.
- Validating basis-point caps (`bps <= MAX_BPS`) on nested `#[pod]` payloads and rejecting corrupt enum discriminants, option tags, and boolean bytes at load time.
- Emitting `definedTypes` into `migrations/manifest.json`, `codama/idls/pod_types_program.json`, and all seven generated client/CLI families (`cpi`, `rust`, `typescript`, `dart`, `cli-rust`, `cli-ts`, `cli-dart`).

## Run

```sh
cd examples/pod_types_program
cargo test -p pod-types-program-surfpool-tests --lib
pina test
pina migrations check
pina generate
```
