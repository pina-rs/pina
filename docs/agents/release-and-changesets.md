# Release Process and Changesets

## Release workflow

This repo uses the monochange release workflow.

```sh
monochange run change
monochange run release
monochange step publish-packages
```

Native builders pass archives, standalone lint drivers, and checksums through CI artifacts. The attestation job seals their exact names and SHA-256 digests into a manifest. The publisher downloads that sealed artifact by ID, verifies its inventory and attestations, and packages those bytes for npm. Only the publisher can upload release assets, without clobbering; it checks the complete uploaded inventory again before making the release public.

Publication requires an empty draft release. A retry after a partial asset upload stops instead of replacing files. Inspect the failed run and remove its draft assets deliberately before retrying; never bypass the inventory checks or overwrite assets automatically.

## First-time package publication

Trusted publishing cannot publish a new crates.io crate or npm package until the package exists and its registry-side trusted publisher has been configured. Before merging a release that introduces a public package:

1. Ask a registry owner to preview and create its `0.0.0` placeholder:

   ```sh
   monochange step placeholder-publish --dry-run --package <package-id>
   monochange step placeholder-publish --package <package-id>
   ```

2. Ask the owner to configure the package's trusted publisher for repository `pina-rs/pina`, workflow `publish.yml`, and environment `publisher`.
3. Confirm the PR's `release-publish` job passes before merging.

The placeholder reserves the package name and gives the registry an existing package on which to configure OIDC trust. Agents must not attempt the real release and wait for it to fail as a way to discover missing setup, and must not use a maintainer's local registry credentials themselves.

## Required changesets

Any pull request that modifies code in:

- `crates/`
- `examples/`

must include at least one changeset file in `.changeset/`.

## Changeset format

Interactive:

```sh
monochange run change --package <package-id> --bump <bump> --reason <reason>
```

Manual:

```md
---
pina: feat
pina_cli: none
---

# Short heading

Detailed description of the change.
```

Each front-matter line maps one package id to its change type; list every affected package. The monochange changeset lints prefer the inline `package: type` form when the type already implies the bump.

After creating or editing changesets:

```sh
dprint fmt .changeset/* --allow-no-files
```

## Change types

Change types map to changelog sections and imply a bump:

- `breaking` (or `major`) — breaking changes
- `feat` — new backwards-compatible features (minor bump)
- `fix` — bug fixes (patch bump)
- `docs` — documentation-only changes (no bump)
- `none` — general notes (no bump)

The `--bump` flag on `monochange run change` accepts `none`, `patch`, `minor`, or `major` and overrides the type-implied bump when needed.

## Package names

### `core` group

- `pina`
- `pina_macros`
- `pina_sdk_ids`
- `pina_cli`
- `pina_cli_renderer`
- `pina_codama_renderer`
- `pina_cpi_renderer`
- `pina_lints`
- `pina_profile`
- `pina_test`
- `pina_codama_nodes`
- `pina_codama_renderer_cpi`
- `pina_codama_renderer_cli`
- `pina_cli_npm`
- `pina_cli_darwin_arm64`
- `pina_cli_darwin_x64`
- `pina_cli_freebsd_x64`
- `pina_cli_linux_arm64_gnu`
- `pina_cli_linux_arm64_musl`
- `pina_cli_linux_x64_gnu`
- `pina_cli_linux_x64_musl`
- `pina_cli_win32_arm64_msvc`
- `pina_cli_win32_x64_msvc`
- `pina_skill`

### `abi` group

- `pina_abi`

A single changeset file may reference multiple packages. All `core` packages share one release identity, while `pina_abi` releases independently under the `abi` group so CLI or renderer releases do not move `abiVersion`.

## Commit scope convention

Conventional commit scopes should map to package names where relevant.
