use super::prose::{Ending, ending};

fn mdast_ending(text: &str) -> Ending {
    let root = markdown::to_mdast(text, &markdown::ParseOptions::gfm()).unwrap();
    match root.children().and_then(|children| children.last()) {
        Some(markdown::mdast::Node::Code(_) | markdown::mdast::Node::Table(_)) => Ending::Block,
        _ => Ending::Words,
    }
}

#[test]
fn ending_matches_mdast_across_markdown_shapes() {
    let cases = [
        "",
        "   \n\n  ",
        "plain paragraph",
        "line one\nline two",
        "```rust\nfn main() {}\n```",
        "```rust\nfn unclosed() {",
        "~~~python\nprint(1)\n~~~",
        "````md\n```rs\ncode\n```\n````",
        "intro\n\n```rust\nlet x = 1;\n```\n\noutro words",
        "intro\n\n```rust\nlet x = 1;\n```\n\n",
        "| a | b |\n| - | - |\n| 1 | 2 |",
        "| a | b |\n| - | - |\n| 1 | 2 |\n\nafter table",
        "    indented code block",
        "paragraph\n    lazy continuation",
        "- list item\n\n  ```rust\n  nested()\n  ```",
        "> ```rust\n> quoted()\n> ```",
        "<!--\n```rust\ncommented()\n```\n-->",
        "<div>\n```rust\nhtml()\n```\n</div>",
        "  ```rust\n  two_space_fence()\n  ```",
        "- item\n\n    continuation",
        "- item\n\n\tcontinuation",
        "- item\n\n  | a | b |\n  | - | - |\n  | 1 | 2 |",
        "heading\n===\n\n```sh\necho hi\n```",
    ];
    for case in cases {
        assert_eq!(ending(case), mdast_ending(case), "mismatch for: {case:?}");
    }

    let streamed = "Intro paragraph.\n\n```rust\nfn a() {}\n```\n\nMiddle words.\n\n| k | v |\n|---|---|\n| 1 | 2 |\n\nDone.";
    for end in 0..=streamed.len() {
        if streamed.is_char_boundary(end) {
            let prefix = &streamed[..end];
            assert_eq!(
                ending(prefix),
                mdast_ending(prefix),
                "prefix mismatch at {end}: {prefix:?}"
            );
        }
    }
}
