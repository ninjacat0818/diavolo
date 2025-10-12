pub(crate) mod actor_info;
pub(crate) mod args;
pub(crate) mod dialogue_name;
pub(crate) mod line;
pub(crate) mod lines;
pub(crate) mod location;
pub(crate) mod node;
pub(crate) mod nodes;
mod validate_impl;

use super::error::Error;
use actor_info::ActorInfo;
use args::Args;
use dialogue_name::DialogueName;
use nodes::*;

use serde::{Deserialize, Serialize};
use std::str::FromStr;

#[derive(Debug, PartialEq, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Dialogue {
    /// URL or path of the JSON Schema this file follows (`$schema`). Editor hint only:
    /// kept on round-trip, but it does not affect parsing or execution.
    #[serde(rename = "$schema", default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<DialogueName>,
    #[serde(default, skip_serializing_if = "ActorInfo::is_skip_serializing")]
    pub actor: ActorInfo,
    #[serde(default, skip_serializing_if = "Args::is_empty")]
    pub args: Args,
    pub nodes: Nodes,
}

impl Dialogue {
    pub fn actor_num(&self) -> u8 {
        *self.actor.num
    }

    pub fn is_message_allowed(&self) -> bool {
        self.actor.is_actor_num_not_zero()
    }
}

impl FromStr for Dialogue {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let dialogue: Self = serde_yaml::from_str(s)?;
        dialogue.validate()?;
        Ok(dialogue)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Error;

    #[test]
    fn serde_default() {
        let raw_dialogue = r#"
nodes:
  main: []
"#
        .trim_start();
        let default_dialogue = Dialogue::default();
        let deserialized: Dialogue = serde_yaml::from_str(raw_dialogue).unwrap();
        assert!(deserialized == default_dialogue);
        let serialized = serde_yaml::to_string(&default_dialogue).unwrap();
        assert_eq!(serialized, raw_dialogue);
    }

    #[test]
    fn schema_field_round_trip() {
        let raw_dialogue = r#"
$schema: https://example.com/dialogue.schema.json
nodes:
  main: []
"#
        .trim_start();
        let deserialized: Dialogue = raw_dialogue.parse().unwrap();
        assert_eq!(
            deserialized.schema.as_deref(),
            Some("https://example.com/dialogue.schema.json")
        );
        let serialized = serde_yaml::to_string(&deserialized).unwrap();
        assert_eq!(serialized, raw_dialogue);
    }

    #[test]
    fn explicit_actor_serializing() {
        let raw_dialogue = r#"
actor:
  num: 1
nodes:
  main: []
"#
        .trim_start();
        let deserialized: Dialogue = serde_yaml::from_str(raw_dialogue).unwrap();
        assert!(!deserialized.actor.is_skip_serializing());
        let serialized = serde_yaml::to_string(&deserialized).unwrap();
        assert_eq!(raw_dialogue, serialized);
    }

    #[test]
    fn deserialize_no_main() {
        let raw_dialogue = r#"
actor:
  num: 1
nodes:
  foo:
  - message:
      en: Hello
    owner: 0
"#
        .trim_start();
        let result = raw_dialogue.parse::<Dialogue>();
        assert!(matches!(result, Err(Error::YamlError(_))));
    }

    #[test]
    fn deserialize_owner_out_of_range() {
        let raw_dialogue = r#"
nodes:
  main:
  - message: Hello
    owner: 1
"#
        .trim_start();
        let result = raw_dialogue.parse::<Dialogue>();
        assert!(matches!(result, Err(Error::OwnerOutOfRange { .. })));
        assert_eq!(
            result.unwrap_err().to_string(),
            "Owner 1 exceeds maximum 0 at main[0]"
        );
    }

    #[test]
    fn deserialize_confirm_owner_out_of_range() {
        let raw_dialogue = r#"
actor:
  num: 2
nodes:
  main:
  - confirm: OK?
    owner: 1
  - confirm: OK?
    owner: 2
"#
        .trim_start();
        let result = raw_dialogue.parse::<Dialogue>();
        assert!(matches!(
            result,
            Err(Error::OwnerOutOfRange {
                owner: 2,
                max_owner: 1,
                ..
            })
        ));
        assert_eq!(
            result.unwrap_err().to_string(),
            "Owner 2 exceeds maximum 1 at main[1]"
        );
    }

    #[test]
    fn deserialize_confirm_actor_zero() {
        let raw_dialogue = r#"
actor:
  num: 0
nodes:
  main:
  - confirm: OK?
"#
        .trim_start();
        let result = raw_dialogue.parse::<Dialogue>();
        assert!(matches!(result, Err(Error::MessageNotAllowed { .. })));
    }

    #[test]
    fn deserialize_actor_zero() {
        let raw_dialogue = r#"
actor:
  num: 0
nodes:
  main:
  - message:
      en: This message should not be allowed because actor.num is 0.
    owner: 0
"#
        .trim_start();
        let result = raw_dialogue.parse::<Dialogue>();
        assert!(matches!(result, Err(Error::MessageNotAllowed { .. })));
        assert_eq!(
            result.unwrap_err().to_string(),
            "actor.num is 0, so no message is allowed at main[0]"
        );
    }

    #[test]
    fn deserialize_invalid_timeout() {
        for timeout in ["-1.0", "1e30"] {
            let raw_dialogue = format!(
                "nodes:\n  main:\n  - choice: [a, b]\n    options:\n      timeout: {timeout}\n"
            );
            let result = raw_dialogue.parse::<Dialogue>();
            assert!(
                matches!(result, Err(Error::YamlError(_))),
                "timeout {timeout}: {result:?}"
            );
        }
    }

    #[test]
    fn deserialize_choice_default_not_found() {
        let raw_dialogue = r#"
nodes:
  main:
  - choice:
      foo: Foo
      bar: Bar
    options:
      default: baz
"#
        .trim_start();
        let result = raw_dialogue.parse::<Dialogue>();
        assert!(matches!(result, Err(Error::ChoiceDefaultNotFound { .. })));
        assert_eq!(
            result.unwrap_err().to_string(),
            "Choice default 'baz' is not one of the choice keys at main[0]"
        );

        let raw_dialogue =
            "nodes:\n  main:\n  - choice: [a, b]\n    options:\n      default: '1'\n";
        assert!(raw_dialogue.parse::<Dialogue>().is_ok());
    }

    #[test]
    fn deserialize_duplicate_line_id() {
        let raw_dialogue = r#"
nodes:
  main:
  - id: a
    message: one
  - eval: x
  - id: a
    message: two
  other:
  - id: a
    message: same id in another node is fine
"#
        .trim_start();
        let result = raw_dialogue.parse::<Dialogue>();
        assert!(matches!(result, Err(Error::DuplicateLineId { .. })));
        assert_eq!(
            result.unwrap_err().to_string(),
            "Duplicate line id 'a' at main[2] (first defined at main[0])"
        );
    }

    #[test]
    fn args_preserve_order() {
        let raw_dialogue = r#"
args:
  zeta: string
  alpha: mut integer
  mid: boolean
nodes:
  main: []
"#
        .trim_start();
        let dialogue: Dialogue = raw_dialogue.parse().unwrap();
        assert_eq!(serde_yaml::to_string(&dialogue).unwrap(), raw_dialogue);
        assert_eq!(
            dialogue.args.to_json_schema()["required"],
            serde_json::json!(["zeta", "alpha", "mid"])
        );
    }

    #[test]
    fn deserialize() {
        let raw = r#"
  name: test dialogue script
  actor:
    num: 2
  args:
    key1: string
    key2: number
    key3: mut boolean
  nodes:
    main:
    - message:
        en: Hello
        ja: こんにちは
      options:
        emotion: happy
        speed: 1.0
    - choice:
        - indexed zero
        - indexed one
    - choice:
        foo:
          en: Foo choice
          ja: Foo選択肢
        bar:
          en: Bar choice
          ja: Bar選択肢
      options:
        message:
          texts:
            en: Please choose an option.
            ja: オプションを選んでください。
    foo_node:
    - message:
        en: Foo is selected.
        ja: Fooが選択されました。
    bar_node:
    - message:
        en: Bar is selected.
        ja: Barが選択されました。
"#;
        let _dialogue = raw.parse::<Dialogue>().unwrap();
    }
}
