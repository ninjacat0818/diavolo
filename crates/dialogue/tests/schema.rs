//! Keeps `schema/dialogue.schema.json` in step with the parser (`Dialogue::from_str`).
//!
//! Every case is checked against both. When the format changes, a case here fails until
//! the schema is updated too.

use diavolo_dialogue::Dialogue;
use jsonschema::Validator;
use serde_json::Value;
use std::sync::LazyLock;

const SCHEMA: &str = include_str!("../schema/dialogue.schema.json");
const README: &str = include_str!("../README.md");
const TESTER_EXAMPLE: &str = include_str!("../../tester/examples/dialogues/example.dialogue.yml");

static VALIDATOR: LazyLock<Validator> = LazyLock::new(|| {
    let schema: Value = serde_json::from_str(SCHEMA).expect("schema is valid JSON");
    jsonschema::draft202012::meta::validate(&schema).expect("schema is a valid 2020-12 schema");
    jsonschema::draft202012::new(&schema).expect("schema compiles")
});

fn schema_errors(yaml: &str) -> Vec<String> {
    let instance: Value = serde_yaml::from_str(yaml).expect("case is valid YAML");
    VALIDATOR
        .iter_errors(&instance)
        .map(|e| format!("{} at {}", e, e.instance_path()))
        .collect()
}

fn parse(yaml: &str) -> Result<Dialogue, String> {
    yaml.parse::<Dialogue>().map_err(|e| e.to_string())
}

/// Wraps lines (YAML list items without indentation) into `nodes.main`.
fn in_main(lines: &str) -> String {
    let body: String = lines.trim().lines().map(|l| format!("  {l}\n")).collect();
    format!("nodes:\n  main:\n{body}")
}

/// Same, with two actors declared.
fn in_main_2actors(lines: &str) -> String {
    format!("actor:\n  num: 2\n{}", in_main(lines))
}

fn assert_both_accept(name: &str, yaml: &str) {
    if let Err(e) = parse(yaml) {
        panic!("[{name}] parser rejected: {e}\n---\n{yaml}");
    }
    let errors = schema_errors(yaml);
    assert!(
        errors.is_empty(),
        "[{name}] schema rejected:\n  {}\n---\n{yaml}",
        errors.join("\n  ")
    );
}

fn assert_both_reject(name: &str, yaml: &str) {
    assert!(
        parse(yaml).is_err(),
        "[{name}] parser accepted\n---\n{yaml}"
    );
    assert!(
        !schema_errors(yaml).is_empty(),
        "[{name}] schema accepted\n---\n{yaml}"
    );
}

/// Complete dialogues among the README's YAML blocks (those with a top-level `nodes:`).
fn readme_dialogues() -> Vec<String> {
    let mut blocks = Vec::new();
    let mut current: Option<String> = None;
    for line in README.lines() {
        match (&mut current, line.trim_end()) {
            (None, "```yaml") => current = Some(String::new()),
            (Some(block), "```") => {
                if block.lines().any(|l| l == "nodes:") {
                    blocks.push(block.clone());
                }
                current = None;
            }
            (Some(block), _) => {
                block.push_str(line);
                block.push('\n');
            }
            (None, _) => {}
        }
    }
    blocks
}

#[test]
fn examples_are_accepted() {
    let readme = readme_dialogues();
    assert!(readme.len() >= 2, "README examples not found");
    for (i, yaml) in readme.iter().enumerate() {
        assert_both_accept(&format!("README block {i}"), yaml);
    }
    assert_both_accept("tester example.dialogue.yml", TESTER_EXAMPLE);
}

#[test]
fn valid_cases_are_accepted() {
    let cases: &[(&str, String)] = &[
        ("empty main", "nodes:\n  main: []\n".into()),
        (
            "top level",
            "name: n\nactor:\n  num: 0\nargs:\n  a: string\n  b: mut integer\n  c: number\n  d: mut boolean\nnodes:\n  main: []\n  other: []\n".into(),
        ),
        (
            "$schema",
            "$schema: https://example.com/dialogue.schema.json\nnodes:\n  main: []\n".into(),
        ),
        ("actor num 255","actor:\n  num: 255\nnodes:\n  main: []\n".into()),
        ("message mono", in_main("- message: Hello")),
        ("message multi", in_main("- message:\n    en: Hello\n    ja: こんにちは\n    zh-Hant-TW: 你好")),
        ("message empty multi", in_main("- message: {}")),
        ("message id if", in_main("- id: a\n  if: x > 1\n  message: Hello")),
        (
            "message options",
            in_main_2actors(
                "- message: Hi\n  owner: 1\n  options:\n    emotion: happy\n    speed: 1.5\n    font:\n      weight: 700\n      color: red\n      size: 12.5\n    listeners: [0, 1]",
            ),
        ),
        ("message empty options", in_main("- message: Hi\n  options: {}")),
        ("confirm", in_main("- confirm: OK?")),
        (
            "confirm options",
            in_main("- confirm: OK?\n  owner: 0\n  options:\n    response:\n      yes: Y\n      no:\n        en: N\n    message:\n      speed: 0.5"),
        ),
        ("choice list", in_main("- choice: [a, b]")),
        ("choice map", in_main("- choice:\n    foo: Foo\n    bar:\n      en: Bar")),
        (
            "choice options",
            in_main(
                "- choice: [a, b]\n  options:\n    message:\n      texts: Pick\n      owner: 0\n      options:\n        speed: 1.0\n    default: '1'\n    timeout: 0",
            ),
        ),
        ("choice float timeout", in_main("- choice: [a]\n  options:\n    timeout: 2.5")),
        ("eval", in_main("- eval: score += 1")),
        ("goto number", in_main("- goto: 0")),
        ("goto id", in_main("- id: top\n  goto: top")),
        ("goto template", in_main("- goto: '${x ? \"a\" : \"b\"}'")),
        ("call", in_main("- call: other")),
        ("return string", in_main("- return: '\"done\"'")),
        ("return number", in_main("- return: 4.5")),
        ("return negative", in_main("- return: -1")),
        ("return bool", in_main("- return: false")),
        ("return null", in_main("- return: null")),
        ("exit code", in_main("- exit: 255")),
        ("exit expr", in_main("- exit: 'ok ? 0 : 1'")),
    ];
    for (name, yaml) in cases {
        assert_both_accept(name, yaml);
    }
}

#[test]
fn invalid_cases_are_rejected() {
    let cases: &[(&str, String)] = &[
        // top level
        ("no nodes", "name: n\n".into()),
        ("no main", "nodes:\n  other: []\n".into()),
        (
            "unknown top-level key",
            "foo: 1\nnodes:\n  main: []\n".into(),
        ),
        ("name not string", "name: [1]\nnodes:\n  main: []\n".into()),
        (
            "actor num too large",
            "actor:\n  num: 256\nnodes:\n  main: []\n".into(),
        ),
        (
            "actor num negative",
            "actor:\n  num: -1\nnodes:\n  main: []\n".into(),
        ),
        (
            "actor without num",
            "actor: {}\nnodes:\n  main: []\n".into(),
        ),
        (
            "unknown arg type",
            "args:\n  a: text\nnodes:\n  main: []\n".into(),
        ),
        (
            "arg mut only",
            "args:\n  a: mut\nnodes:\n  main: []\n".into(),
        ),
        (
            "arg not string",
            "args:\n  a: 1\nnodes:\n  main: []\n".into(),
        ),
        ("node not list", "nodes:\n  main: {}\n".into()),
        // line structure
        ("line not map", in_main("- Hello")),
        ("no line type", in_main("- id: a")),
        ("two line types", in_main("- message: a\n  goto: 0")),
        ("unknown line key", in_main("- message: a\n  foo: 1")),
        ("owner with choice", in_main("- choice: [a]\n  owner: 0")),
        ("owner with goto", in_main("- owner: 0\n  goto: 0")),
        ("options with eval", in_main("- eval: x\n  options: {}")),
        ("options with exit", in_main("- options: {}\n  exit: 0")),
        // values
        ("message number", in_main("- message: 1")),
        ("message list", in_main("- message: [a]")),
        (
            "bad language tag",
            in_main("- message:\n    not a tag: Hello"),
        ),
        ("multi text not string", in_main("- message:\n    en: [a]")),
        ("owner negative", in_main("- message: a\n  owner: -1")),
        ("owner too large", in_main("- message: a\n  owner: 256")),
        ("owner string", in_main("- message: a\n  owner: zero")),
        (
            "speed string",
            in_main("- message: a\n  options:\n    speed: fast"),
        ),
        (
            "font weight float",
            in_main("- message: a\n  options:\n    font:\n      weight: 1.5"),
        ),
        (
            "listeners not list",
            in_main("- message: a\n  options:\n    listeners: 1"),
        ),
        (
            "listener too large",
            in_main("- message: a\n  options:\n    listeners: [256]"),
        ),
        (
            "confirm response missing no",
            in_main("- confirm: OK?\n  options:\n    response:\n      yes: Y"),
        ),
        (
            "confirm response not map",
            in_main("- confirm: OK?\n  options:\n    response: Y"),
        ),
        ("choice empty list", in_main("- choice: []")),
        ("choice empty map", in_main("- choice: {}")),
        ("choice string", in_main("- choice: a")),
        ("choice item number", in_main("- choice: [1]")),
        (
            "choice message without texts",
            in_main("- choice: [a]\n  options:\n    message:\n      owner: 0"),
        ),
        (
            "choice message with message key",
            in_main("- choice: [a]\n  options:\n    message:\n      message: Pick"),
        ),
        (
            "choice default number",
            in_main("- choice: [a, b]\n  options:\n    default: 1"),
        ),
        (
            "choice timeout negative",
            in_main("- choice: [a]\n  options:\n    timeout: -1"),
        ),
        (
            "choice timeout string",
            in_main("- choice: [a]\n  options:\n    timeout: soon"),
        ),
        ("eval number", in_main("- eval: 1")),
        ("goto negative", in_main("- goto: -1")),
        ("goto float", in_main("- goto: 1.5")),
        ("goto bool", in_main("- goto: true")),
        ("call number", in_main("- call: 1")),
        ("return list", in_main("- return: [1]")),
        ("exit too large", in_main("- exit: 256")),
        ("exit negative", in_main("- exit: -1")),
        ("exit float", in_main("- exit: 1.5")),
        ("exit bool", in_main("- exit: true")),
    ];
    for (name, yaml) in cases {
        assert_both_reject(name, yaml);
    }
}

/// Rules that JSON Schema cannot express: only the parser checks them.
#[test]
fn semantic_rules_are_parser_only() {
    let cases: &[(&str, String)] = &[
        ("owner out of range", in_main("- message: a\n  owner: 1")),
        (
            "choice message owner out of range",
            in_main("- choice: [a]\n  options:\n    message:\n      texts: t\n      owner: 1"),
        ),
        (
            "message with actor num 0",
            format!("actor:\n  num: 0\n{}", in_main("- message: a")),
        ),
        (
            "choice default not a key",
            in_main("- choice: [a, b]\n  options:\n    default: c"),
        ),
        (
            "duplicate line id",
            in_main("- id: a\n  eval: x\n- id: a\n  eval: y"),
        ),
    ];
    for (name, yaml) in cases {
        assert!(
            parse(yaml).is_err(),
            "[{name}] parser accepted\n---\n{yaml}"
        );
        let errors = schema_errors(yaml);
        assert!(
            errors.is_empty(),
            "[{name}] schema rejected (expected parser-only):\n  {}",
            errors.join("\n  ")
        );
    }
}

/// The schema is stricter than the parser here on purpose, so that editors flag typos.
/// If the parser starts rejecting one of these, move it to `invalid_cases_are_rejected`.
#[test]
fn schema_is_stricter_on_unknown_option_keys() {
    let cases: &[(&str, String)] = &[
        (
            "unknown message option",
            in_main("- message: a\n  options:\n    speeed: 1.0"),
        ),
        (
            "unknown font key",
            in_main("- message: a\n  options:\n    font:\n      family: serif"),
        ),
        (
            "unknown choice option",
            in_main("- choice: [a]\n  options:\n    timout: 1"),
        ),
        (
            "unknown confirm option",
            in_main("- confirm: a\n  options:\n    respons: {}"),
        ),
        (
            "unknown actor key",
            "actor:\n  num: 1\n  names: []\nnodes:\n  main: []\n".into(),
        ),
    ];
    for (name, yaml) in cases {
        if let Err(e) = parse(yaml) {
            panic!("[{name}] parser rejected: {e}");
        }
        assert!(!schema_errors(yaml).is_empty(), "[{name}] schema accepted");
    }
}
