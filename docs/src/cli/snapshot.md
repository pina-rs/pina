# Snapshot the CLI Surface

`pina snapshot` prints a normalized JSON description of Pina's entire CLI command tree, flags, arguments, and value parsers. Release automation diffs this capture against the committed baseline at `.monochange/cli-snapshots/pina.json` to classify CLI compatibility changes automatically.

## Usage

```bash
# Print the full CLI surface snapshot to stdout
pina snapshot

# Print compact structural views
pina snapshot --view light
pina snapshot --view index

# Update the committed baseline in-place
pina snapshot --save
```

## Options

| Flag            | Default | Purpose                                                                                             |
| --------------- | ------- | --------------------------------------------------------------------------------------------------- |
| `--view <VIEW>` | `full`  | `full` keeps every description; `light` drops descriptions; `index` keeps only command/option names |
| `--save`        | `false` | Write the normalized snapshot directly to `.monochange/cli-snapshots/pina.json`                     |

## When to run `--save`

Run `pina snapshot --save` after any intentional change to `pina`'s commands, flags, default values, or help descriptions, and commit the updated `.monochange/cli-snapshots/pina.json` alongside your CLI change.
