use serde_json::json;

use kg_domain::SkillSource;

use super::frontmatter::parse;
use super::parse_skill;

fn skill(description: &str) -> String {
    format!("---\nname: demo\ndescription: {description}\n---\n\nBody\n")
}

const MATH_OLYMPIAD: &str = "\
---
name: math-olympiad
description:
  \"Solve competition math problems (IMO, Putnam, USAMO, AIME) with adversarial
  verification that catches the errors self-verification misses. Activates when
  asked to 'solve this IMO problem', 'prove this olympiad inequality', 'verify
  this competition proof', 'find a counterexample', 'is this proof correct', or
  for any problem with 'IMO', 'Putnam', 'USAMO', 'olympiad', or 'competition
  math' in it. Uses pure reasoning (no tools) — then a fresh-context adversarial
  verifier attacks the proof using specific failure patterns, not generic 'check
  logic'. Outputs calibrated confidence — will say 'no confident solution'
  rather than bluff. If LaTeX is available, produces a clean PDF after
  verification passes.\"
version: 0.1.0
---

Body
";

#[test]
fn frontmatter_folds_multiline_plain_scalars() {
    let value = parse("description: This skill does X\n  and continues here.\n")
        .expect("multiline plain scalar");
    assert_eq!(
        value["description"],
        json!("This skill does X and continues here.")
    );
    let spaced = parse("description: line one\n\n  line two\n").expect("blank line");
    assert_eq!(spaced["description"], json!("line one\nline two"));
    let below = parse("description:\n  This skill does X\n  and continues here.\n")
        .expect("plain scalar on the next line");
    assert_eq!(
        below["description"],
        json!("This skill does X and continues here.")
    );
}

#[test]
fn frontmatter_folds_multiline_double_quoted_scalars() {
    let value = parse("description: \"first\n  second\n  third\"\n")
        .expect("multiline double-quoted scalar");
    assert_eq!(value["description"], json!("first second third"));
    let spaced = parse("description: \"first\n\n  second\"\n").expect("blank line");
    assert_eq!(spaced["description"], json!("first\nsecond"));
    let escaped = parse("description: \"first\\\n  second\"\n").expect("escaped newline");
    assert_eq!(escaped["description"], json!("firstsecond"));
}

#[test]
fn frontmatter_folds_multiline_single_quoted_scalars() {
    let value = parse("description: 'first\n  second'\n").expect("multiline single-quoted scalar");
    assert_eq!(value["description"], json!("first second"));
    let spaced = parse("description: 'first\n\n  second'\n").expect("blank line");
    assert_eq!(spaced["description"], json!("first\nsecond"));
}

#[test]
fn frontmatter_keeps_quoted_trailing_spaces_and_blank_lines() {
    let double = parse("description: \"first\n  second   \"\n").expect("trailing spaces");
    assert_eq!(double["description"], json!("first second   "));
    let single = parse("description: 'first\n  second   '\n").expect("single trailing spaces");
    assert_eq!(single["description"], json!("first second   "));
    let escaped =
        parse("description: \"first\\\n\n  second\"\n").expect("escaped newline before blank");
    assert_eq!(escaped["description"], json!("first\nsecond"));
    let two_blanks =
        parse("description: \"first\\\n\n\n  second\"\n").expect("escaped newline before blanks");
    assert_eq!(two_blanks["description"], json!("first\n\nsecond"));
}

#[test]
fn frontmatter_accepts_quoted_continuations_anywhere() {
    let col0 = parse("description: \"first\nsecond\"\n").expect("column zero continuation");
    assert_eq!(col0["description"], json!("first second"));
    let single = parse("description: 'first\nsecond'\n").expect("single column zero");
    assert_eq!(single["description"], json!("first second"));
    let key_indent = parse("a:\n  b: \"first\n  second\"\n").expect("key-indent continuation");
    assert_eq!(key_indent["a"]["b"], json!("first second"));
    let seq = parse("items:\n  - \"first\n second\"\n").expect("sequence continuation");
    assert_eq!(seq["items"][0], json!("first second"));
    let close =
        parse("description: \"first\n  second\n\"\n").expect("closing quote on its own line");
    assert_eq!(close["description"], json!("first second "));
}

#[test]
fn frontmatter_reports_escape_error_line_in_multiline_quote() {
    let error = parse("name: demo\ndescription: \"first\n  bad\\q\"\n").expect_err("bad escape");
    assert_eq!(error.line, 3);
    assert_eq!(error.to_string(), "line 3: invalid escape sequence");
    let hex = parse("name: demo\ndescription: \"first\n  bad\\xZZ\"\n").expect_err("bad hex");
    assert_eq!(hex.line, 3);
    assert_eq!(hex.to_string(), "line 3: invalid hex escape");
}

#[test]
fn frontmatter_plain_continuations_match_serde_shapes() {
    let dash = parse("description: first\n  - second\n").expect("dash continuation");
    assert_eq!(dash["description"], json!("first - second"));
    let next_line = parse("description:\n  - second\n").expect("sequence on the next line");
    assert_eq!(next_line["description"], json!(["second"]));
    let bracket = parse("description: first\n  [a]\n").expect("bracket continuation");
    assert_eq!(bracket["description"], json!("first [a]"));
    let braces = parse("description: first\n  {a:b}\n").expect("braces without mapping colon");
    assert_eq!(braces["description"], json!("first {a:b}"));
    let flow = parse("description: first\n  {a: 1}\n").expect_err("flow mapping continuation");
    assert_eq!(
        flow.to_string(),
        "line 2: unexpected indentation in mapping"
    );
    let bracket_flow =
        parse("description: first\n  [a: 1]\n").expect_err("bracket mapping continuation");
    assert_eq!(
        bracket_flow.to_string(),
        "line 2: unexpected indentation in mapping"
    );
}

#[test]
fn frontmatter_anchor_and_alias_block_values_name_their_line() {
    let anchor = parse("a: &x\n  b: 1\n").expect_err("anchor block value");
    assert_eq!(anchor.to_string(), "line 1: anchors are not supported");
    let alias = parse("a: *x\n  b: 1\n").expect_err("alias block value");
    assert_eq!(alias.to_string(), "line 1: anchors are not supported");
}

#[test]
fn frontmatter_error_lines_cover_remaining_paths() {
    let duplicate = parse("name: demo\nname: other\n").expect_err("duplicate key");
    assert_eq!(duplicate.to_string(), "line 2: duplicate key name");
    let tab = parse("name: demo\n\tdescription: bad\n").expect_err("tab indentation");
    assert_eq!(tab.to_string(), "line 2: tab indentation is not allowed");
    let block = parse("description: |\n    one\n  two\n").expect_err("bad block indentation");
    assert_eq!(block.to_string(), "line 3: bad indentation in block scalar");
    let trailing = parse("- one\nname: demo\n").expect_err("trailing content");
    assert_eq!(trailing.to_string(), "line 2: unexpected trailing content");
}

#[test]
fn frontmatter_parses_the_math_olympiad_skill() {
    let (skill, body) = parse_skill("math-olympiad", MATH_OLYMPIAD, SkillSource::Plugin, None)
        .expect("math-olympiad skill");
    assert_eq!(
        skill.description,
        "Solve competition math problems (IMO, Putnam, USAMO, AIME) with adversarial \
         verification that catches the errors self-verification misses. Activates when \
         asked to 'solve this IMO problem', 'prove this olympiad inequality', 'verify \
         this competition proof', 'find a counterexample', 'is this proof correct', or \
         for any problem with 'IMO', 'Putnam', 'USAMO', 'olympiad', or 'competition \
         math' in it. Uses pure reasoning (no tools) — then a fresh-context adversarial \
         verifier attacks the proof using specific failure patterns, not generic 'check \
         logic'. Outputs calibrated confidence — will say 'no confident solution' \
         rather than bluff. If LaTeX is available, produces a clean PDF after \
         verification passes."
    );
    assert_eq!(body, "Body");
}

#[test]
fn frontmatter_errors_name_the_line() {
    let error = parse("name: demo\ndescription: [a, b\n").expect_err("bad flow sequence");
    assert_eq!(error.line, 2);
    assert_eq!(error.to_string(), "line 2: unterminated flow sequence");
    let error = parse("name: demo\ndescription: &x one\n").expect_err("anchor");
    assert_eq!(error.to_string(), "line 2: anchors are not supported");
    let error = parse("name: demo\ndescription: *x\n").expect_err("alias");
    assert_eq!(error.to_string(), "line 2: anchors are not supported");
}

#[test]
fn frontmatter_parses_quoted_scalars_and_comments() {
    let value = parse("name: demo\ndescription: 'it''s fine' # note\nhint: \"a\\u0041\\n\"\n")
        .expect("frontmatter");
    assert_eq!(value["description"], json!("it's fine"));
    assert_eq!(value["hint"], json!("aA\n"));
    let (parsed, body) =
        parse_skill("demo", &skill("'it''s fine'"), SkillSource::User, None).expect("a skill");
    assert_eq!(parsed.description, "it's fine");
    assert_eq!(body, "Body");
}

#[test]
fn frontmatter_parses_literal_and_folded_blocks() {
    let folded = "---\nname: demo\ndescription: >-\n  one line\n  two lines\n---\nBody";
    let (parsed, _) = parse_skill("demo", folded, SkillSource::User, None).expect("folded");
    assert_eq!(parsed.description, "one line two lines");

    let literal = "description: |\n  first\n  second\n";
    let value = parse(literal).expect("literal");
    assert_eq!(value["description"], json!("first\nsecond\n"));
    let stripped = parse("description: |-\n  first\n  second\n").expect("stripped");
    assert_eq!(stripped["description"], json!("first\nsecond"));
    let kept = parse("description: |+\n  first\n\n").expect("kept");
    assert_eq!(kept["description"], json!("first\n\n"));
}

#[test]
fn frontmatter_parses_sequences_and_scalars() {
    let value = parse(
        "name: demo\ntags:\n  - one\n  - two\ninline: [a, 2, true, null]\nnested:\n  enabled: false\n  count: 12\n  ratio: 1.5\n  items:\n    - 'x'\n",
    )
    .expect("yaml");
    assert_eq!(value["tags"], json!(["one", "two"]));
    assert_eq!(value["inline"], json!(["a", 2, true, null]));
    assert_eq!(value["nested"]["enabled"], json!(false));
    assert_eq!(value["nested"]["count"], json!(12));
    assert_eq!(value["nested"]["ratio"], json!(1.5));
    assert_eq!(value["nested"]["items"], json!(["x"]));
    let (parsed, _) = parse_skill(
        "demo",
        "---\nname: demo\ndescription: Demo\ntags: [one, two]\n---\nBody",
        SkillSource::User,
        None,
    )
    .expect("a skill with ignored extras");
    assert_eq!(parsed.name, "demo");
}

#[test]
fn frontmatter_parses_flow_collections_and_sequence_comments() {
    let value = parse("{name: demo, description: hi}").expect("flow mapping");
    assert_eq!(value["name"], json!("demo"));
    assert_eq!(value["description"], json!("hi"));
    let (skill, _) = parse_skill(
        "demo",
        "---\n{name: demo, description: Flow}\n---\nBody",
        SkillSource::User,
        None,
    )
    .expect("a flow skill");
    assert_eq!(skill.description, "Flow");
    let value =
        parse("items:\n  - {a: 1, b: 2}\n  - [\"a: b\"]\n  - foo # note: bar\n").expect("sequence");
    assert_eq!(value["items"], json!([{"a": 1, "b": 2}, ["a: b"], "foo"]));
}

#[test]
fn frontmatter_refuses_deep_nesting() {
    let flow = format!("x: {}1{}", "[".repeat(200), "]".repeat(200));
    assert!(parse(&flow).is_err());
    let flow_map = format!("x: {}1{}", "{a: ".repeat(200), "}".repeat(200));
    assert!(parse(&flow_map).is_err());
    let ok = format!("x: {}1{}", "[".repeat(50), "]".repeat(50));
    assert!(parse(&ok).is_ok());
    let mut block = String::new();
    for depth in 0..140 {
        block.push_str(&" ".repeat(depth * 2));
        block.push_str("x:\n");
    }
    block.push_str(&" ".repeat(280));
    block.push_str("value\n");
    assert!(parse(&block).is_err());
    let mut sequence = String::new();
    for depth in 0..200 {
        sequence.push_str(&" ".repeat(depth * 2));
        sequence.push_str("- x:\n");
    }
    assert!(parse(&sequence).is_err());
}

#[test]
fn frontmatter_refuses_malformed_yaml() {
    for text in [
        "name: demo\nname: other\n",
        "name: demo\n\tdescription: bad\n",
        "name: demo\ndescription: \"unterminated\n",
        "name: demo\ndescription: \"bad\\qescape\"\n",
        "name: demo\ndescription: [a, b\n",
        "name: demo\ndescription: &\n",
        "name: demo\ndescription: one\n  nested: two\n",
    ] {
        assert!(parse(text).is_err(), "{text:?} should fail");
    }
    for text in [
        "---\nname: demo\ndescription: 12\n---\nBody",
        "---\nname: demo\ndescription: true\n---\nBody",
        "---\nname: demo\n---\nBody",
        "---\nname: demo\ndescription:\n---\nBody",
        "---\nname: demo\ndescription: \"two\\nlines\"\n---\nBody",
    ] {
        assert!(
            parse_skill("demo", text, SkillSource::User, None).is_err(),
            "{text:?} should fail"
        );
    }
}
