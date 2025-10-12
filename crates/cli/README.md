# diavolo-cli

The `diavolo` command: tools for working with diavolo dialogue files from the terminal.

- `diavolo play` plays a dialogue file interactively in a terminal UI.
- `diavolo schema` prints the JSON Schema of the dialogue file format.

For the dialogue file format itself, see [diavolo-dialogue](../dialogue/README.md).

## Installation

The crate is not published to crates.io. Install it from a checkout of this repository:

```sh
cargo install --path crates/cli
```

Or run it without installing:

```sh
cargo run -p diavolo-cli -- <COMMAND>
```

## Usage

```text
diavolo <COMMAND>

Commands:
  play    Play a dialogue file interactively in the terminal
  schema  Print the JSON Schema of the dialogue file format
  help    Print this message or the help of the given subcommand(s)

Options:
  -h, --help     Print help
  -V, --version  Print version
```

### `diavolo play`

```text
diavolo play [OPTIONS] <DIALOGUE>
```

| Argument / option        | Description                                                              |
| ------------------------ | ------------------------------------------------------------------------ |
| `<DIALOGUE>`             | Path to the dialogue file (YAML or JSON).                                |
| `--actors <FILE>`        | Path to a JSON file with the actors (an array, e.g. `[{"name": "Alice"}]`). |
| `--args <FILE>`          | Path to a JSON file with the dialogue args (an object, e.g. `{"x": 42}`). |
| `--system-actor <BOOL>`  | Enable the system actor. Defaults to `true`.                             |

The dialogue is loaded and validated before the terminal UI starts, so parse and validation errors are printed to the normal terminal.

Example, using the dialogue that comes with this repository:

```sh
diavolo play crates/tester/examples/dialogues/example.dialogue.yml
```

With actors and args:

```sh
diavolo play intro.dialogue.yml --actors actors.json --args args.json
```

```json
// actors.json
[{ "name": "Alice" }, { "name": "Bob" }]
```

```json
// args.json
{ "player_name": "Alice", "score": 0 }
```

#### Key bindings

| Key       | Action                                                        |
| --------- | ------------------------------------------------------------- |
| `Enter`   | Advance the message, or confirm the selected choice / answer. |
| `↑` / `↓` | Move the cursor in a choice or confirm.                       |
| `Tab`     | Skip.                                                         |
| `f`       | Toggle fast-forward.                                          |
| `p`       | Pause / resume.                                               |
| `r`       | Restart the dialogue from the beginning with its original args. |
| `q`       | Quit.                                                         |

Logs are shown inside the terminal UI rather than printed to the terminal.

### `diavolo schema`

Prints the JSON Schema of the dialogue file format to stdout. Save it to point your editor at it:

```sh
diavolo schema > dialogue.schema.json
```

For example, with the VS Code YAML extension, in `.vscode/settings.json`:

```json
{
  "yaml.schemas": {
    "./dialogue.schema.json": "*.dialogue.{yml,yaml}"
  }
}
```
