# diavolo-dialogue

Data model and YAML format for diavolo dialogue scripts.

```rust
use diavolo_dialogue::Dialogue;

let dialogue: Dialogue = "nodes:\n  main:\n  - message: Hello world\n".parse()?;
```

`Dialogue::from_str` parses the YAML and then validates it (see [Validation](#validation)).

## File naming

Name dialogue files `<name>.dialogue.yml` (or `.dialogue.yaml`, `.dialogue.json`), e.g. `intro.dialogue.yml`. The parser does not look at the file name, but this pattern lets editors pick the [JSON Schema](#json-schema) by file name.

## Example

### Hello world

```yaml
nodes:
  main:
  - message: Hello world
```

### Complete

```yaml
name: Example dialogue
actor:
  num: 2
args:
  player_name: string
  score: mut integer
nodes:
  main:
  - owner: 0
    message:
      en: Hello ${player_name}.
      ja: こんにちは ${player_name}。
    options:
      emotion: happy
      speed: 1.0
      font:
        weight: 700
        color: "#ff0000"
        size: 32
      listeners: [1]
  - id: choice_a
    choice:
      foo:
        en: Foo
      bar:
        en: Bar
    options:
      message:
        owner: 0
        texts:
          en: Please select an option.
          ja: オプションを選択してください。
      default: bar
      timeout: 10.0
  - call: '${lines.choice_a.selected === "foo" ? "foo" : "bar"}'
  - confirm:
      en: Is this okay?
      ja: これでよろしいですか？
    owner: 1
    options:
      response:
        yes:
          en: Yes
          ja: はい
        no:
          en: No
          ja: いいえ
      message:
        speed: 0.5
  - if: prev.rejected
    goto: choice_a
  - exit: 0
  foo:
  - message:
      en: Foo is selected.
      ja: Fooが選択されました。
  - eval: score += 10
  bar:
  - message:
      en: Bar is selected.
      ja: Barが選択されました。
```

## Top-level keys

| Key | Required | Description |
|---|---|---|
| `$schema` | no | URL or path of the JSON Schema the file follows. Editor hint only; kept on round-trip, otherwise ignored. |
| `name` | no | Free-form name of the dialogue. |
| `actor.num` | no | Number of actors (`0`–`255`). Defaults to `1`. Actor IDs are `0` … `num - 1`. |
| `args` | no | Arguments passed in by the host, in declaration order. See [Args](#args). |
| `nodes` | yes | Map of node name to a list of lines. A node named `main` is required; execution starts there. |

Unknown top-level keys are rejected.

## Args

Each arg is declared as `<name>: [mut ]<type>`.

| Type | JSON type |
|---|---|
| `string` | string |
| `integer` | integer |
| `number` | number |
| `boolean` | boolean |

Every declared arg is required. Args are exposed to expressions as global variables. Only `mut` args can be assigned (e.g. in `eval`); assigning to an immutable arg has no effect.

## Lines

Every line has exactly one of these keys, which decides its type:

| Key | Description | Can be used with |
|---|---|---|
| `message` | Shows a message. | `owner`, `options` |
| `choice` | Shows choices and waits for a selection. | `options` |
| `confirm` | Asks a yes/no question. | `owner`, `options` |
| `eval` | Runs a JavaScript statement. | |
| `goto` | Jumps to a line in the current node. | |
| `call` | Calls another node. | |
| `return` | Returns from the current node with a value. | |
| `exit` | Ends the whole dialogue with an exit code. | |

Any line can also have:

- `id`: a name for the line, used by `goto` and by `lines.<id>` in expressions.
- `if`: a JavaScript expression. If it evaluates to `false`, the line is skipped. It must evaluate to a boolean.

Any other key is rejected.

### Texts

Wherever text is expected (`message`, `confirm`, choice items, `options.message.texts`, `options.response.yes/no`), either form is accepted:

```yaml
message: Hello            # monolingual
```

```yaml
message:                  # multilingual, keyed by BCP 47 language tag
  en: Hello
  ja: こんにちは
```

Text is evaluated as a JavaScript template literal, so `${expression}` is replaced with the value of the expression (e.g. `Hello ${player_name}`).

An expression containing `: ` (such as a ternary `a ? b : c`) must be quoted in YAML, e.g. `'${ok ? "yes" : "no"}'`.

### `message`

```yaml
- message: Hello
  owner: 0
  options:
    emotion: happy
    speed: 1.0
    font:
      weight: 700
      color: "#ff0000"
      size: 32
    listeners: [1]
```

| Key | Description |
|---|---|
| `owner` | Actor ID of the speaker. Defaults to `0`. |
| `options.emotion` | Free-form string. |
| `options.speed` | Typing speed factor (number). |
| `options.font.weight` | Integer (e.g. `400`, `700`). |
| `options.font.color` | String. |
| `options.font.size` | Number. |
| `options.listeners` | List of actor IDs. |

All `options` keys are optional.

### `choice`

Choices are a map of choice key to text, or a list (keys become `"0"`, `"1"`, …). It must not be empty.

```yaml
- choice:
    tokyo: 東京
    kyoto: 京都
  options:
    message:
      owner: 0
      texts: 日本の首都は？
      options:
        speed: 1.0
    default: tokyo
    timeout: 10.0
```

```yaml
- choice:
  - Yes
  - No
```

| Key | Description |
|---|---|
| `options.message` | A message shown with the choices. Its text goes under `texts` (not `message`); it accepts `owner` and the same `options` as a [`message`](#message) line. |
| `options.default` | Choice key selected when the timeout expires. Must be one of the choice keys. |
| `options.timeout` | Seconds (a non-negative number). |

The selected key is available as `lines.<id>.selected`.

### `confirm`

```yaml
- confirm: Is this okay?
  owner: 0
  options:
    response:
      yes: Yes
      no: No
    message:
      speed: 1.0
```

| Key | Description |
|---|---|
| `owner` | Actor ID of the speaker. Defaults to `0`. |
| `options.response.yes` / `no` | Texts of the two answers. Both are required when `response` is given. |
| `options.message` | The same options as a [`message`](#message) line (`emotion`, `speed`, `font`, `listeners`). |

The answer is available as `lines.<id>.approved` / `lines.<id>.rejected`.

### `eval`

Runs the value as JavaScript (not a template).

```yaml
- eval: score += 10
```

### `goto`

Jumps to a line in the current node, by index (number) or by `id`. The value is evaluated as a template, so `${...}` can be used.

```yaml
- goto: 0
- goto: choice_a
- goto: '${score > 10 ? "high" : "low"}'
```

### `call`

Calls a node by name. When the called node returns (by `return` or by reaching its last line), execution continues with the next line. The value is evaluated as a template.

```yaml
- call: foo
- call: '${lines.choice_a.selected === "foo" ? "foo" : "bar"}'
```

### `return`

Returns from the current node. The value is evaluated as JavaScript (not a template), so a string must be quoted inside it. `null` returns `undefined`. The returned value is available as `lines.<id>.returned` on the `call` line.

```yaml
- return: 42
- return: score > 10
- return: '"done"'
```

Reaching the last line of a node returns `undefined`. Returning from `main` ends the dialogue.

### `exit`

Ends the whole dialogue. The value is an exit code from `0` to `255`, or a string evaluated as JavaScript whose result is converted to an 8-bit unsigned integer.

```yaml
- exit: 0
- exit: 'score > 10 ? 0 : 1'
```

## Expressions

JavaScript is evaluated in these places:

| Where | How |
|---|---|
| Texts, `goto`, `call` | Template literal: `${...}` is replaced |
| `if`, `eval`, `return`, `exit` (string) | The whole value is JavaScript |

These globals are available:

| Global | Description |
|---|---|
| each arg | The arg's value. Writable if declared `mut`. |
| `lines` | Lines of the current node, by index (`lines[0]`) and by `id` (`lines.choice_a`). |
| `self` | The current line. |
| `prev` | The previous line in the current node. |
| `next` | The next line in the current node. |

Each line object has:

| Property | Lines | Description |
|---|---|---|
| `id` | all | Line ID (an auto-generated ID if none was given). |
| `visited` | all | Whether the line has been visited. |
| `visited_count` | all | Number of visits. |
| `visited_count_next` | all | `visited_count + 1`. |
| `selected` | `choice` | Selected choice key. |
| `selected_at` | `choice` | `Date` of the selection. |
| `approved` / `rejected` | `confirm` | The answer. |
| `returned` | `call` | Value returned by the called node. |

Properties that have no value yet (e.g. `selected` before a selection) are `undefined`.

## Validation

Parsing fails when:

- `nodes.main` is missing.
- A line has none of, or more than one of, the line type keys.
- `owner` is used with a line other than `message` / `confirm`, or `options` with a line other than `message` / `choice` / `confirm`.
- A choice list or map is empty.
- An arg type is unknown.
- `actor.num` is `0` and a `message`, `confirm`, or `choice` with `options.message` is present.
- An `owner` is `actor.num` or greater.
- A choice's `options.default` is not one of its choice keys.
- Two lines in the same node have the same `id` (the same `id` in different nodes is fine).
- `options.timeout` is negative or too large.

`goto` / `call` targets are not checked at parse time; an unknown target is an error when the line is run.

## JSON Schema

[`schema/dialogue.schema.json`](schema/dialogue.schema.json) describes the format for editors (completion and checks while writing YAML). With the YAML language server, put this at the top of a dialogue file:

```yaml
# yaml-language-server: $schema=<path or URL to>/dialogue.schema.json
```

Or map the [file naming](#file-naming) pattern to the schema in the editor settings, e.g. in VS Code with the YAML extension:

```json
"yaml.schemas": {
  "<path or URL to>/dialogue.schema.json": ["*.dialogue.yml", "*.dialogue.yaml"]
}
```

In a JSON dialogue file, a top-level `"$schema"` key also works.

The schema checks structure only. These are checked by the parser alone:

- An `owner` is `actor.num` or greater, or `actor.num` is `0` and a message is present.
- A choice's `options.default` is not one of its choice keys.
- Two lines in the same node have the same `id`.

The schema is stricter than the parser in one way: it rejects unknown keys inside `options`, `font` and `actor`, which the parser ignores, so that typos are flagged.

`tests/schema.rs` checks the README examples, the tester example and a list of valid and invalid cases against both the schema and the parser. When the format changes, update the schema until those tests pass.
