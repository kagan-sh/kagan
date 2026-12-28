#![expect(
    clippy::disallowed_methods,
    reason = "temporary W0-B allowlist: UI filesystem and process call sites are cleaned up in W5"
)]
use gpui::hsla;
use kg_domain::{DiffFileView, DiffHunk, DiffLine, DiffLineKind, DiffSide};
use kg_kit::component::theme::HighlightTheme;

use super::{Paint, captures, language_of, runs};

fn line_of(kind: DiffLineKind, old: Option<u32>, new: Option<u32>, text: &str) -> DiffLine {
    DiffLine {
        kind,
        old,
        new,
        text: text.to_owned(),
    }
}

fn view(path: &str, file: Option<&str>, hunks: Vec<DiffHunk>) -> DiffFileView {
    DiffFileView {
        path: path.to_owned(),
        revision: "rev".to_owned(),
        binary: false,
        truncated: false,
        too_large: false,
        hunks,
        file: file.map(str::to_owned),
        added: 1,
        removed: 1,
    }
}

fn assert_token(
    syntax: &super::Syntax,
    side: DiffSide,
    line_number: u32,
    source: &str,
    token: &str,
    name: &str,
) {
    let start = source.find(token).expect("token");
    let at = start + token.len() / 2;
    let found = syntax
        .spans(side, line_number)
        .iter()
        .find(|(range, _)| range.contains(&at));
    assert!(
        found.is_some_and(|(_, found)| *found == name || found.starts_with(&format!("{name}."))),
        "at {at} in {source:?}: {:?}",
        syntax.spans(side, line_number)
    );
}

#[test]
fn a_rust_file_colors_keywords_on_both_sides() {
    let file = "fn main() {\n    let value = 1;\n}\n";
    let syntax = captures(
        &view(
            "src/main.rs",
            Some(file),
            vec![DiffHunk {
                old_start: 2,
                new_start: 2,
                lines: vec![
                    line_of(DiffLineKind::Remove, Some(2), None, "    let value = 0;"),
                    line_of(DiffLineKind::Add, None, Some(2), "    let value = 1;"),
                ],
            }],
        ),
        "src/main.rs",
        None,
    );
    assert_token(&syntax, DiffSide::New, 1, "fn main() {", "fn", "keyword");
    assert_token(&syntax, DiffSide::New, 1, "fn main() {", "main", "function");
    assert_token(
        &syntax,
        DiffSide::New,
        2,
        "    let value = 1;",
        "1",
        "constant.builtin",
    );
    assert_token(
        &syntax,
        DiffSide::Old,
        2,
        "    let value = 0;",
        "0",
        "constant.builtin",
    );
}

#[test]
fn a_string_opened_outside_the_hunk_still_colors_the_line() {
    let file = "let value = \"one\nTWO\nthree\";\n";
    let syntax = captures(
        &view(
            "src/main.rs",
            Some(file),
            vec![DiffHunk {
                old_start: 2,
                new_start: 2,
                lines: vec![
                    line_of(DiffLineKind::Remove, Some(2), None, "two"),
                    line_of(DiffLineKind::Add, None, Some(2), "TWO"),
                ],
            }],
        ),
        "src/main.rs",
        None,
    );
    assert_token(&syntax, DiffSide::New, 2, "TWO", "TWO", "string");
    assert_token(&syntax, DiffSide::Old, 2, "two", "two", "string");
}

#[test]
fn a_deleted_file_is_colored_from_its_hunk() {
    let syntax = captures(
        &view(
            "src/lib.rs",
            None,
            vec![DiffHunk {
                old_start: 1,
                new_start: 0,
                lines: vec![line_of(DiffLineKind::Remove, Some(1), None, "fn old() {}")],
            }],
        ),
        "src/lib.rs",
        None,
    );
    assert_token(&syntax, DiffSide::Old, 1, "fn old() {}", "fn", "keyword");
    assert!(syntax.spans(DiffSide::New, 1).is_empty());
}

#[test]
fn a_rename_uses_the_old_language_for_removed_lines() {
    let syntax = captures(
        &view(
            "new.rs",
            Some("fn go() {}\n"),
            vec![DiffHunk {
                old_start: 1,
                new_start: 1,
                lines: vec![
                    line_of(DiffLineKind::Remove, Some(1), None, "function go() {}"),
                    line_of(DiffLineKind::Add, None, Some(1), "fn go() {}"),
                ],
            }],
        ),
        "new.rs",
        Some("old.js"),
    );
    assert_token(
        &syntax,
        DiffSide::Old,
        1,
        "function go() {}",
        "function",
        "keyword",
    );
    assert_token(&syntax, DiffSide::New, 1, "fn go() {}", "fn", "keyword");
}

#[test]
fn an_unknown_file_and_a_long_line_stay_plain() {
    let notes = captures(
        &view(
            "notes.txt",
            Some("fn main() {}\n"),
            vec![DiffHunk {
                old_start: 0,
                new_start: 1,
                lines: vec![line_of(DiffLineKind::Add, None, Some(1), "fn main() {}")],
            }],
        ),
        "directory.rs/README",
        None,
    );
    assert!(notes.spans(DiffSide::New, 1).is_empty());

    let long = format!("fn {}\n", "a".repeat(1000));
    let syntax = captures(
        &view(
            "src/main.rs",
            Some(&long),
            vec![DiffHunk {
                old_start: 0,
                new_start: 1,
                lines: vec![line_of(DiffLineKind::Add, None, Some(1), long.trim_end())],
            }],
        ),
        "src/main.rs",
        None,
    );
    assert!(syntax.spans(DiffSide::New, 1).is_empty());
}

#[test]
fn a_changed_word_keeps_its_tint_over_the_syntax_color() {
    let source = "fn main() {}";
    let syntax = captures(
        &view(
            "src/main.rs",
            Some("fn main() {}\n"),
            vec![DiffHunk {
                old_start: 1,
                new_start: 1,
                lines: vec![
                    line_of(DiffLineKind::Remove, Some(1), None, "fn kept() {}"),
                    line_of(DiffLineKind::Add, None, Some(1), source),
                ],
            }],
        ),
        "src/main.rs",
        None,
    );
    let theme = HighlightTheme::default_dark();
    let keyword = theme.style("keyword").expect("keyword");
    let tint = hsla(0.4, 0.5, 0.5, 1.);
    let painted = runs(
        source,
        syntax.spans(DiffSide::New, 1),
        Some(&(3..7)),
        Some(tint),
        theme.as_ref(),
    );
    let keyword_run = painted
        .iter()
        .find(|(range, _)| range.contains(&0))
        .expect("fn");
    assert_eq!(keyword_run.0, 0..2);
    assert_eq!(keyword_run.1.color, keyword.color);
    assert!(keyword_run.1.background_color.is_none());
    let changed = painted
        .iter()
        .find(|(range, _)| *range == (3..7))
        .expect("main");
    assert_eq!(changed.1.background_color, Some(tint.opacity(0.30)));
    assert_eq!(
        changed.1.color,
        theme.style("function").expect("function").color
    );

    assert!(runs(source, &[], Some(&(0..0)), Some(tint), theme.as_ref()).is_empty());
    assert!(runs("    ", &[], Some(&(0..4)), Some(tint), theme.as_ref()).is_empty());
}

#[test]
fn each_added_line_keeps_its_own_number_and_its_own_text() {
    let syntax = captures(
        &view(
            "src/lib.rs",
            None,
            vec![DiffHunk {
                old_start: 0,
                new_start: 1,
                lines: vec![
                    line_of(DiffLineKind::Add, None, Some(1), "// first"),
                    line_of(DiffLineKind::Add, None, Some(2), "fn second() {}"),
                ],
            }],
        ),
        "src/lib.rs",
        None,
    );
    assert_token(&syntax, DiffSide::New, 2, "fn second() {}", "fn", "keyword");
}

#[test]
fn the_old_side_skips_added_lines_and_counts_context_lines() {
    let syntax = captures(
        &view(
            "src/lib.rs",
            Some("fn added() {}\nfn kept() {}\n"),
            vec![DiffHunk {
                old_start: 1,
                new_start: 1,
                lines: vec![
                    line_of(DiffLineKind::Add, None, Some(1), "fn added() {}"),
                    line_of(DiffLineKind::Context, Some(1), Some(2), "fn kept() {}"),
                ],
            }],
        ),
        "src/lib.rs",
        None,
    );
    assert_token(&syntax, DiffSide::Old, 1, "fn kept() {}", "fn", "keyword");
    assert!(syntax.spans(DiffSide::Old, 2).is_empty());
}

#[test]
fn a_binary_truncated_or_large_file_is_never_colored() {
    for (binary, truncated, too_large) in [
        (true, false, false),
        (false, true, false),
        (false, false, true),
    ] {
        let mut file = view("src/lib.rs", Some("fn main() {}\n"), vec![]);
        file.binary = binary;
        file.truncated = truncated;
        file.too_large = too_large;
        let syntax = captures(&file, "src/lib.rs", None);
        assert!(syntax.spans(DiffSide::New, 1).is_empty());
    }
}

#[test]
fn clearing_drops_every_span() {
    let mut syntax = captures(
        &view("src/lib.rs", Some("fn main() {}\n"), vec![]),
        "src/lib.rs",
        None,
    );
    assert_token(&syntax, DiffSide::New, 1, "fn main() {}", "fn", "keyword");
    syntax.clear();
    assert!(syntax.spans(DiffSide::New, 1).is_empty());
}

#[test]
fn a_plain_text_file_is_never_colored() {
    let syntax = captures(
        &view("notes.txt", Some("fn main() {}\n"), vec![]),
        "notes.txt",
        None,
    );
    assert!(syntax.spans(DiffSide::New, 1).is_empty());
}

#[test]
fn makefiles_and_cmake_lists_get_their_own_language() {
    assert_eq!(language_of("Makefile"), "make");
    assert_eq!(language_of("src/GNUmakefile"), "make");
    assert_eq!(language_of("CMakeLists.txt"), "cmake");
}

#[test]
fn hunks_longer_than_the_file_do_not_panic() {
    let hunks = vec![
        DiffHunk {
            old_start: 1,
            new_start: 1,
            lines: vec![
                line_of(DiffLineKind::Add, None, Some(1), "a"),
                line_of(DiffLineKind::Add, None, Some(2), "b"),
                line_of(DiffLineKind::Add, None, Some(3), "c"),
            ],
        },
        DiffHunk {
            old_start: 1,
            new_start: 10,
            lines: vec![line_of(DiffLineKind::Context, Some(1), Some(10), "z")],
        },
    ];
    captures(&view("src/lib.rs", Some("a\n"), hunks), "src/lib.rs", None);
}

use super::languages::{LANGUAGES, spec};
use super::tokenizer;

fn token_at<'a>(
    tokens: &'a [(std::ops::Range<usize>, &'static str)],
    source: &str,
    needle: &str,
) -> &'a str {
    let start = source.find(needle).expect("needle in source");
    let at = start + needle.len() / 2;
    tokens
        .iter()
        .find(|(range, _)| range.contains(&at))
        .map_or("", |(_, name)| *name)
}

fn assert_valid_tokens(language: &str, source: &str) {
    let tokens = tokenizer::highlight(language, source);
    let mut last_end = 0;
    for (range, name) in &tokens {
        assert!(!name.is_empty(), "{language}: empty token name");
        assert!(range.start < range.end, "{language}: empty range {range:?}");
        assert!(
            range.end <= source.len(),
            "{language}: out of range {range:?}"
        );
        assert!(
            source.is_char_boundary(range.start) && source.is_char_boundary(range.end),
            "{language}: not on a char boundary {range:?}"
        );
        assert!(
            range.start >= last_end,
            "{language}: overlapping or unsorted {last_end} -> {range:?}"
        );
        last_end = range.end;
    }
}

#[test]
fn keyword_tables_are_sorted_for_binary_search() {
    for language in LANGUAGES {
        let spec = spec(language).expect("a spec for every listed language");
        for (label, list) in [
            ("keywords", spec.keywords),
            ("types", spec.types),
            ("constants", spec.constants),
            ("builtins", spec.builtins),
        ] {
            assert!(
                list.windows(2).all(|pair| pair[0] <= pair[1]),
                "{language}: {label} are not sorted"
            );
        }
    }
}

#[test]
fn every_language_accepts_arbitrary_utf8_prefixes_without_panicking() {
    let samples = [
        "fn é(t: 世界) -> \"🦀\\n\" {\n  // 注释\n  let x = 1; /* open\n",
        "<div café=\"1\">x</div>\n[[x\né",
    ];
    for language in LANGUAGES {
        for sample in samples {
            assert_valid_tokens(language, sample);
            for (index, _) in sample.char_indices() {
                assert_valid_tokens(language, &sample[..index]);
            }
        }
    }
}

#[test]
fn unterminated_strings_and_comments_stay_bounded_and_valid() {
    let source = "let x = \"open\n/* comment\n`template\n'char\n[x\n[[ long\n";
    for language in LANGUAGES {
        assert_valid_tokens(language, source);
    }
}

#[test]
fn a_very_long_line_is_tokenized_in_a_single_pass() {
    let source = format!(
        "fn run() {{ let x = \"{}\"; let y = {}; }}\n",
        "b".repeat(100_000),
        "7".repeat(10_000)
    );
    assert_valid_tokens("rust", &source);
}

#[test]
fn rust_tokens_cover_attributes_macros_strings_comments_and_numbers() {
    let source = "#[derive(Debug)]\nfn main() {\n    // note\n    let text = \"hello\";\n    println!(\"{}\", 42);\n}\n";
    let tokens = tokenizer::highlight("rust", source);
    assert_valid_tokens("rust", source);
    assert_eq!(token_at(&tokens, source, "derive"), "attribute");
    assert_eq!(token_at(&tokens, source, "fn"), "keyword");
    assert_eq!(token_at(&tokens, source, "main"), "function");
    assert_eq!(token_at(&tokens, source, "note"), "comment");
    assert_eq!(token_at(&tokens, source, "hello"), "string");
    assert_eq!(token_at(&tokens, source, "println"), "function");
    assert_eq!(token_at(&tokens, source, "42"), "constant.builtin");
}

#[test]
fn typescript_and_tsx_color_keywords_types_props_tags_and_attributes() {
    let ts =
        "export function Card(props: Props) {\n  const name = props.name;\n  return name;\n}\n";
    let tokens = tokenizer::highlight("typescript", ts);
    assert_valid_tokens("typescript", ts);
    assert_eq!(token_at(&tokens, ts, "export"), "keyword");
    assert_eq!(token_at(&tokens, ts, "Card"), "function");
    assert_eq!(token_at(&tokens, ts, "Props"), "type");
    assert_eq!(token_at(&tokens, ts, "const"), "keyword");
    assert_eq!(token_at(&tokens, ts, "name;"), "property");

    let tsx = "export function Card() {\n  return <div className=\"card\">{title}</div>;\n}\n";
    let tokens = tokenizer::highlight("tsx", tsx);
    assert_valid_tokens("tsx", tsx);
    assert_eq!(token_at(&tokens, tsx, "div"), "tag");
    assert_eq!(token_at(&tokens, tsx, "className"), "attribute");
    assert_eq!(token_at(&tokens, tsx, "card"), "string");
    assert_eq!(token_at(&tokens, tsx, "title"), "variable");
}

#[test]
fn python_colors_decorators_types_functions_strings_and_comments() {
    let source = "@decorator\nclass Thing:\n    \"\"\"doc\"\"\"\n    def run(self, value=3):\n        return f\"{value}\" # note\n";
    let tokens = tokenizer::highlight("python", source);
    assert_valid_tokens("python", source);
    assert_eq!(token_at(&tokens, source, "decorator"), "attribute");
    assert_eq!(token_at(&tokens, source, "class"), "keyword");
    assert_eq!(token_at(&tokens, source, "Thing"), "type");
    assert_eq!(token_at(&tokens, source, "doc"), "string");
    assert_eq!(token_at(&tokens, source, "def"), "keyword");
    assert_eq!(token_at(&tokens, source, "run"), "function");
    assert_eq!(token_at(&tokens, source, "self"), "variable.special");
    assert_eq!(token_at(&tokens, source, "3"), "number");
    assert_eq!(token_at(&tokens, source, "note"), "comment");
}

#[test]
fn json_colors_keys_strings_numbers_booleans_and_null() {
    let source =
        "{\n  \"name\": \"kagan\",\n  \"count\": 3,\n  \"ok\": true,\n  \"none\": null\n}\n";
    let tokens = tokenizer::highlight("json", source);
    assert_valid_tokens("json", source);
    assert_eq!(token_at(&tokens, source, "name"), "property");
    assert_eq!(token_at(&tokens, source, "kagan"), "string");
    assert_eq!(token_at(&tokens, source, "3"), "number");
    assert_eq!(token_at(&tokens, source, "true"), "boolean");
    assert_eq!(token_at(&tokens, source, "null"), "constant.builtin");
}

#[test]
fn yaml_colors_comments_keys_scalars_numbers_and_list_markers() {
    let source = "# config\nname: kagan\ncount: 3\nenabled: true\nitems:\n  - item\n";
    let tokens = tokenizer::highlight("yaml", source);
    assert_valid_tokens("yaml", source);
    assert_eq!(token_at(&tokens, source, "config"), "comment");
    assert_eq!(token_at(&tokens, source, "name"), "property");
    assert_eq!(token_at(&tokens, source, "kagan"), "string");
    assert_eq!(token_at(&tokens, source, "3"), "number");
    assert_eq!(token_at(&tokens, source, "true"), "constant.builtin");
    assert_eq!(token_at(&tokens, source, "-"), "punctuation.list_marker");
    assert_eq!(token_at(&tokens, source, "item\n"), "string");
}

#[test]
fn toml_colors_comments_tables_keys_strings_and_booleans() {
    let source = "# note\n[package]\nname = \"kagan\"\nversion = \"1.0\"\nflag = true\n";
    let tokens = tokenizer::highlight("toml", source);
    assert_valid_tokens("toml", source);
    assert_eq!(token_at(&tokens, source, "note"), "comment");
    assert_eq!(token_at(&tokens, source, "package"), "property");
    assert_eq!(token_at(&tokens, source, "name ="), "property");
    assert_eq!(token_at(&tokens, source, "kagan"), "string");
    assert_eq!(token_at(&tokens, source, "true"), "constant.builtin");
    assert_eq!(token_at(&tokens, source, "["), "punctuation.bracket");
}

#[test]
fn markdown_colors_headings_links_inline_code_and_fences() {
    let source =
        "# Title\n\n- item with `code` and [link](https://x.dev)\n\n```rust\nfn main() {}\n```\n";
    let tokens = tokenizer::highlight("markdown", source);
    assert_valid_tokens("markdown", source);
    assert_eq!(token_at(&tokens, source, "Title"), "title");
    assert_eq!(token_at(&tokens, source, "code"), "string");
    assert_eq!(token_at(&tokens, source, "link"), "link_text");
    assert_eq!(token_at(&tokens, source, "x.dev"), "link_uri");
    assert_eq!(token_at(&tokens, source, "fn"), "keyword");
    assert_eq!(token_at(&tokens, source, "main"), "function");
}

#[test]
fn shell_colors_shebang_comments_keywords_builtins_variables_and_strings() {
    let source = "#!/bin/sh\n# note\nVAR=$HOME\nif [ -f \"$VAR/file\" ]; then\n    echo \"hi\" | grep -q hi\nfi\n";
    let tokens = tokenizer::highlight("bash", source);
    assert_valid_tokens("bash", source);
    assert_eq!(token_at(&tokens, source, "bin"), "comment");
    assert_eq!(token_at(&tokens, source, "note"), "comment");
    assert_eq!(token_at(&tokens, source, "if"), "keyword");
    assert_eq!(token_at(&tokens, source, "then"), "keyword");
    assert_eq!(token_at(&tokens, source, "fi\n"), "keyword");
    assert_eq!(token_at(&tokens, source, "$HOME"), "variable.special");
    assert_eq!(token_at(&tokens, source, "echo"), "function");
    assert_eq!(token_at(&tokens, source, "hi"), "string");
}

#[test]
fn diff_colors_file_headers_hunks_additions_and_deletions() {
    let source = "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -1 +1 @@\n-old\n+new\n";
    let tokens = tokenizer::highlight("diff", source);
    assert_valid_tokens("diff", source);
    assert_eq!(token_at(&tokens, source, "git"), "comment");
    assert_eq!(token_at(&tokens, source, "@@"), "comment");
    assert_eq!(token_at(&tokens, source, "old"), "keyword");
    assert_eq!(token_at(&tokens, source, "new"), "string");
}

#[test]
fn html_and_css_color_tags_attributes_text_and_declarations() {
    let html = "<!DOCTYPE html>\n<div class=\"card\" data-x=\"1\">Hello &amp;</div>\n<!-- hi -->\n<script>const x = 1;</script>\n<style>.card { color: #fff; }</style>\n";
    let tokens = tokenizer::highlight("html", html);
    assert_valid_tokens("html", html);
    assert_eq!(token_at(&tokens, html, "DOCTYPE"), "tag.doctype");
    assert_eq!(token_at(&tokens, html, "div"), "tag");
    assert_eq!(token_at(&tokens, html, "class"), "attribute");
    assert_eq!(token_at(&tokens, html, "card"), "string");
    assert_eq!(token_at(&tokens, html, "amp"), "string.special");
    assert_eq!(token_at(&tokens, html, "hi"), "comment");
    assert_eq!(token_at(&tokens, html, "const"), "keyword");
    assert_eq!(token_at(&tokens, html, "color"), "property");
    assert_eq!(token_at(&tokens, html, "fff"), "constant.builtin");

    let css = "@media (min-width: 600px) {\n  .card { color: #fff; margin: 8px; }\n}\n/* note */\n";
    let tokens = tokenizer::highlight("css", css);
    assert_valid_tokens("css", css);
    assert_eq!(token_at(&tokens, css, "@media"), "keyword");
    assert_eq!(token_at(&tokens, css, "card"), "property");
    assert_eq!(token_at(&tokens, css, "color"), "property");
    assert_eq!(token_at(&tokens, css, "fff"), "constant.builtin");
    assert_eq!(token_at(&tokens, css, "8px"), "number");
    assert_eq!(token_at(&tokens, css, "note"), "comment");
}

#[test]
fn make_colors_targets_variables_operators_and_recipe_commands() {
    let source = ".PHONY: build\nbuild: $(VAR)\n\techo $(VAR)\n";
    let tokens = tokenizer::highlight("make", source);
    assert_valid_tokens("make", source);
    assert_eq!(token_at(&tokens, source, "PHONY"), "property");
    assert_eq!(token_at(&tokens, source, "build:"), "property");
    assert_eq!(token_at(&tokens, source, "$(VAR)"), "variable.special");
    assert_eq!(token_at(&tokens, source, "echo"), "function");
}

fn check_representative(cases: &[(&str, &str, &str, &str)]) {
    for &(language, source, needle, expected) in cases {
        assert_valid_tokens(language, source);
        let tokens = tokenizer::highlight(language, source);
        assert_eq!(
            token_at(&tokens, source, needle),
            expected,
            "{language} token {needle:?}"
        );
    }
}

#[test]
fn compiled_languages_tokenize_their_representatives() {
    check_representative(&[
        (
            "go",
            "package main\nfunc main() { x := 1 }\n",
            "func",
            "keyword",
        ),
        (
            "c",
            "#include <stdio.h>\nint main(void) {\n  return 0;\n}\n",
            "int",
            "keyword",
        ),
        (
            "cpp",
            "class Foo { public: int bar() const; };\n",
            "class",
            "keyword",
        ),
        (
            "csharp",
            "public class Foo { public int Bar() => 1; }\n",
            "public",
            "keyword",
        ),
        (
            "java",
            "@Override public void run() { int x = 1; }\n",
            "@Override",
            "attribute",
        ),
        (
            "kotlin",
            "fun main() { val x: Int = 1 }\n",
            "fun",
            "keyword",
        ),
        (
            "swift",
            "func greet() -> String { \"hi\" }\n",
            "func",
            "keyword",
        ),
        (
            "zig",
            "const x: i32 = 1;\npub fn main() void {}\n",
            "const",
            "keyword",
        ),
        (
            "scala",
            "object Main { def main(args: Array[String]): Unit = {} }\n",
            "object",
            "keyword",
        ),
        (
            "proto",
            "syntax = \"proto3\";\nservice Api { rpc Get(Req) returns (Res); }\n",
            "service",
            "keyword",
        ),
        (
            "graphql",
            "query Me { user(id: 1) { name } }\n",
            "query",
            "keyword",
        ),
        (
            "sql",
            "SELECT count(*) FROM users WHERE active = true -- note\n",
            "SELECT",
            "keyword",
        ),
    ]);
}

#[test]
fn scripted_and_markup_languages_tokenize_their_representatives() {
    check_representative(&[
        (
            "ruby",
            "class Foo\n  def bar(x)\n    x + 1\n  end\nend\n",
            "def",
            "keyword",
        ),
        (
            "php",
            "<?php\nfunction foo($x) { return $x; }\n",
            "function",
            "keyword",
        ),
        (
            "elixir",
            "defmodule Foo do\n  def bar(x), do: x + 1\nend\n",
            "defmodule",
            "keyword",
        ),
        (
            "lua",
            "local function f(x)\n  return x + 1\nend\n",
            "function",
            "keyword",
        ),
        (
            "cmake",
            "cmake_minimum_required(VERSION 3.30)\nset(FOO ${BAR})\n",
            "cmake_minimum_required",
            "keyword",
        ),
        (
            "xml",
            "<?xml version=\"1.0\"?><root attr=\"1\">text</root>\n",
            "root",
            "tag",
        ),
        (
            "svg",
            "<svg viewBox=\"0 0 24 24\"><circle cx=\"12\"/></svg>\n",
            "svg",
            "tag",
        ),
        (
            "javascript",
            "const add = (a, b) => a + b;\n",
            "const",
            "keyword",
        ),
        (
            "typescript",
            "interface User { id: number }\n",
            "interface",
            "keyword",
        ),
        (
            "astro",
            "---\nconst x = 1;\n---\n<div>{x}</div>\n",
            "div",
            "tag",
        ),
        (
            "svelte",
            "<script>let x = 1;</script><p>{x}</p>\n",
            "script",
            "tag",
        ),
        ("erb", "<% if x %><p><%= y %></p><% end %>\n", "p", "tag"),
        ("ejs", "<% if (x) { %><p><%= y %></p><% } %>\n", "p", "tag"),
    ]);
}

#[test]
fn new_extensions_map_to_their_languages() {
    assert_eq!(language_of("db/schema.sql"), "sql");
    assert_eq!(language_of("layout.xml"), "html");
    assert_eq!(language_of("icon.svg"), "html");
    assert_eq!(language_of("Component.tsx"), "tsx");
    assert_eq!(language_of("Component.jsx"), "jsx");
    assert_eq!(language_of("script.zsh"), "bash");
    assert!(tokenizer::highlight("unknown", "fn main() {}").is_empty());
    assert!(tokenizer::highlight("rust", "").is_empty());
}

#[test]
fn html_non_ascii_attribute_names_stay_on_char_boundaries() {
    for language in ["html", "xml", "svg", "astro", "svelte", "erb", "ejs"] {
        for source in ["<div café=\"1\">x</div>", "<div 世界=\"x\">", "<a é>"] {
            assert_valid_tokens(language, source);
        }
        let source = "<div café=\"1\">";
        let tokens = tokenizer::highlight(language, source);
        let start = source.find("café").expect("attribute");
        assert!(
            tokens.iter().any(|(range, name)| *name == "attribute"
                && range.start == start
                && range.end == start + "café".len()),
            "{language}: {tokens:?}"
        );
    }
}

#[test]
fn toml_malformed_table_headers_stay_on_char_boundaries() {
    for source in ["[[x\né", "[[a]é", "[x\né", "[[x]", "[[x]]\né"] {
        assert_valid_tokens("toml", source);
    }
    let source = "[[x\né";
    let tokens = tokenizer::highlight("toml", source);
    assert_eq!(token_at(&tokens, source, "é"), "variable");
}

fn assert_linear_scaling(language: &str, small: &str, large: &str) {
    assert_valid_tokens(language, small);
    assert_valid_tokens(language, large);
    let size_ratio = large.len() as u128 / small.len() as u128;
    assert!(
        size_ratio >= 15,
        "{language}: {} bytes vs {} bytes is only {size_ratio}x",
        small.len(),
        large.len()
    );
    let limit = size_ratio * 2;
    let (_, small_work) = tokenizer::highlight_work(language, small);
    let (_, large_work) = tokenizer::highlight_work(language, large);
    let small_work = u128::try_from(small_work).unwrap();
    let large_work = u128::try_from(large_work).unwrap();
    assert!(small_work > 0, "{language}: no tokenizer work was counted");
    let ratio = large_work.saturating_mul(10) / small_work;
    assert!(
        large_work < small_work.saturating_mul(limit),
        "{language}: {} bytes took {small_work} steps, {} bytes took {large_work} steps (ratio {}.{}x, limit {limit}x)",
        small.len(),
        large.len(),
        ratio / 10,
        ratio % 10
    );
}

fn distinct_unmatched_backticks(runs: usize) -> String {
    let mut source = String::new();
    for length in 1..=runs {
        if length > 1 {
            source.push(' ');
        }
        for _ in 0..length {
            source.push('`');
        }
    }
    source
}

#[test]
fn unbalanced_html_entities_stay_linear() {
    let small = format!("<p>{}</p>", "&".repeat(25_000));
    let large = format!("<p>{}</p>", "&".repeat(400_000));
    assert_linear_scaling("html", &small, &large);
}

#[test]
fn unclosed_markdown_links_stay_linear() {
    assert_linear_scaling("markdown", &"[".repeat(25_000), &"[".repeat(400_000));
    assert_linear_scaling(
        "markdown",
        &"[a](x".repeat(12_500),
        &"[a](x".repeat(200_000),
    );
}

#[test]
fn unclosed_markdown_backticks_stay_linear() {
    let small = distinct_unmatched_backticks(350);
    let large = distinct_unmatched_backticks(1400);
    assert_linear_scaling("markdown", &small, &large);
}

#[test]
fn unclosed_make_variables_stay_within_their_line() {
    let line = format!("x: $(unclosed {}\n", "a".repeat(228));
    assert_linear_scaling("make", &line.repeat(125), &line.repeat(2000));
}

#[test]
fn a_source_above_the_input_bound_is_not_tokenized() {
    let source = "fn ".repeat(tokenizer::MAX_SOURCE / 3 + 1);
    assert!(source.len() > tokenizer::MAX_SOURCE);
    assert!(tokenizer::highlight("rust", &source).is_empty());
    let line = "a".repeat(tokenizer::MAX_SOURCE + 1);
    assert!(tokenizer::highlight("markdown", &line).is_empty());
    assert!(!tokenizer::highlight("rust", "fn main() {}\n").is_empty());
}

#[test]
fn resolved_lines_are_cached_until_revision_or_theme_changes() {
    let view = view(
        "src/main.rs",
        Some("fn main() {}\n"),
        vec![DiffHunk {
            old_start: 1,
            new_start: 1,
            lines: vec![line_of(DiffLineKind::Add, None, Some(1), "fn main() {}")],
        }],
    );
    let syntax = captures(&view, "src/main.rs", None);
    let theme = HighlightTheme::default_dark();
    let paint = Paint {
        theme: theme.as_ref(),
        revision: "r1",
        theme_key: "dark",
    };
    let _ = syntax.styled_line(DiffSide::New, 1, "fn main() {}", None, None, &paint);
    assert_eq!(syntax.resolved.borrow().lines.len(), 1);
    let _ = syntax.styled_line(DiffSide::New, 1, "fn main() {}", None, None, &paint);
    assert_eq!(syntax.resolved.borrow().lines.len(), 1);
    let next = Paint {
        theme: theme.as_ref(),
        revision: "r2",
        theme_key: "dark",
    };
    let _ = syntax.styled_line(DiffSide::New, 1, "fn main() {}", None, None, &next);
    assert_eq!(syntax.resolved.borrow().lines.len(), 1);
    assert_eq!(syntax.resolved.borrow().revision, "r2");
    let lit = Paint {
        theme: theme.as_ref(),
        revision: "r2",
        theme_key: "light",
    };
    let _ = syntax.styled_line(DiffSide::New, 1, "fn main() {}", None, None, &lit);
    assert_eq!(syntax.resolved.borrow().lines.len(), 1);
    assert_eq!(syntax.resolved.borrow().theme, "light");
}

#[test]
fn merging_changed_words_and_syntax_spans_keeps_every_boundary() {
    let theme = HighlightTheme::default_dark();
    let keyword = theme.style("keyword").expect("keyword");
    let function = theme.style("function").expect("function");
    let tint = hsla(0.4, 0.5, 0.5, 1.);
    let source = "fn abc";
    let spans = [(0..2, "keyword"), (3..6, "function")];
    let painted = runs(source, &spans, Some(&(2..5)), Some(tint), theme.as_ref());
    let background = Some(tint.opacity(0.30));
    let find = |range: std::ops::Range<usize>| {
        painted.iter().find(|(span, _)| *span == range).map_or_else(
            || panic!("missing {range:?} in {painted:?}"),
            |(_, style)| style,
        )
    };
    assert_eq!(find(0..2).color, keyword.color);
    assert_eq!(find(0..2).background_color, None);
    assert_eq!(find(2..3).background_color, background);
    assert_eq!(find(3..5).color, function.color);
    assert_eq!(find(3..5).background_color, background);
    assert_eq!(find(5..6).color, function.color);
    assert_eq!(find(5..6).background_color, None);
    assert!(
        painted
            .windows(2)
            .all(|pair| pair[0].0.end <= pair[1].0.start),
        "{painted:?}"
    );
}
