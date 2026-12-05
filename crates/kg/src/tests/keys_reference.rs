use std::fmt::Write as _;
use std::path::Path;

use kg_domain::{KeyPlatform, SHORTCUTS, Shortcut, ShortcutGroup, ShortcutScope, default_chord};

const INTRO: &str = "\
# Keyboard shortcuts

The tables here are generated from the shortcut table that Settings → Keyboard and the command list
read, so the three cannot disagree; change a key in Settings → Keyboard, or with `kg keymap set`.
The notes around the tables are written by hand.

On Linux and Windows most Cmd chords become Ctrl+Shift, and a few rows differ: the table says the key
each platform binds. Alt is the Option key on macOS. A row that says **Not set** has no default key:
run it from the command list, or bind one in Settings → Keyboard.

Quit (Cmd+Q), Close (Cmd+W), Hide (Cmd+H), Hide Others (Option+Cmd+H) and Minimize (Cmd+M) are the
macOS menu keys; Zoom is a Window menu action with no chord. Off macOS the five chords use the
platform key, Win on Windows and Super on Linux, which the system may take; the command list runs
all six. Cmd+click (Ctrl+click on Linux and Windows) opens the link under the pointer. On Linux and
Windows, Ctrl+Shift+C copies terminal text and Ctrl+Shift+V pastes it, and Ctrl alone always goes to
the terminal program.
";

const TAIL: &str = "\
In the saved prompts list, Cmd+D stars the selected row, Cmd+Alt+Backspace deletes it, Cmd+Alt+N
starts a new one, and Cmd+Alt+S saves a draft. Escape drops a draft before it closes the list.
Ctrl+Shift replaces Cmd off macOS there.

In the left sidebar, Up and Down move between rows. Enter or Space opens a thread. In the terminal,
Up and Down go to the program.

[Review changes](review.md#review-keys) lists the letters and arrows a review uses inside its body.

## Check the keymap

`kg keymap check` prints every pair of built-in and fixed shortcuts whose keys overlap, with both
names, and exits non-zero when it finds one. `kg keymap check --platform windows` checks the Windows
keys on any machine.

## Change a key

1. Open Settings → Keyboard.
2. Click **Change** or **Bind**.
3. Press the new key.

A window shortcut must use Cmd, Alt, Ctrl+Shift, or an F key. The terminal needs the plain keys.
Only Ctrl+Tab and Ctrl+backtick are taken bare, because a terminal reads neither.
kagan refuses a key that belongs to the program or to a different command.

```bash
kg keymap get
kg keymap set <id>:<command> <key>
kg keymap remove <id>:<command>
```

To take the key off a built-in shortcut, remove it in Settings → Keyboard, or run
`kg keymap remove <shortcut>`. `kg keymap set <shortcut> \"\" --reset` puts its default key back.

Settings → Keyboard lists plugin commands under the plugin name.
";

#[test]
fn keys_page_matches_the_shortcut_table() {
    let out = page();
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../book/src/keys.md");
    if std::env::var_os("KG_UPDATE_KEYS").is_some() {
        std::fs::write(&path, &out).expect("write keys.md");
    }
    let on_disk = std::fs::read_to_string(&path)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    assert_eq!(
        on_disk, out,
        "book/src/keys.md does not match the shortcut table; rerun with KG_UPDATE_KEYS=1"
    );
}

fn page() -> String {
    let mut out = String::from(INTRO);
    for (group, title) in [
        (ShortcutGroup::Window, "Window keys"),
        (ShortcutGroup::Thread, "Thread keys"),
        (ShortcutGroup::NewThread, "New thread keys"),
        (ShortcutGroup::Review, "Review keys"),
    ] {
        write!(
            out,
            "\n## {title}\n\n| macOS | Windows and Linux | Action | Where |\n| --- | --- | --- | --- |\n"
        )
        .expect("write keys.md");
        for shortcut in SHORTCUTS
            .iter()
            .filter(|shortcut| shortcut.settings_group == group)
        {
            writeln!(
                out,
                "| {} | {} | {} | {} |",
                chord(shortcut, KeyPlatform::Mac),
                chord(shortcut, KeyPlatform::Windows),
                shortcut.label,
                where_of(shortcut.scope),
            )
            .expect("write keys.md");
        }
    }
    out.push('\n');
    out.push_str(TAIL);
    out
}

fn chord(shortcut: &Shortcut, platform: KeyPlatform) -> String {
    let expanded = default_chord(shortcut.name, platform).unwrap_or_default();
    if expanded.is_empty() {
        return "Not set".to_owned();
    }
    let (mut words, mut rest) = (Vec::new(), expanded.as_str());
    while let Some((head, tail)) = rest.split_once('-') {
        if !matches!(head, "secondary" | "cmd" | "ctrl" | "shift" | "alt") {
            break;
        }
        words.push(head);
        rest = tail;
    }
    words.push(rest);
    words
        .into_iter()
        .map(|word| word_name(word, platform))
        .collect::<Vec<_>>()
        .join("+")
}

fn word_name(word: &str, platform: KeyPlatform) -> String {
    match word {
        "cmd" if platform == KeyPlatform::Linux => "Super".to_owned(),
        "cmd" if platform == KeyPlatform::Windows => "Win".to_owned(),
        "secondary" | "cmd" => "Cmd".to_owned(),
        "ctrl" => "Ctrl".to_owned(),
        "shift" => "Shift".to_owned(),
        "alt" => "Alt".to_owned(),
        "pageup" => "Page Up".to_owned(),
        "pagedown" => "Page Down".to_owned(),
        named if named.len() > 1 => {
            let mut chars = named.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(chars).collect()
            })
        }
        key => key.to_uppercase(),
    }
}

fn where_of(scope: ShortcutScope) -> &'static str {
    match scope {
        ShortcutScope::Window => "The window",
        ShortcutScope::Chat => "A chat",
        ShortcutScope::Review | ShortcutScope::ReviewSend => "A review",
    }
}
