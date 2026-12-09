use std::fmt::Write as _;
use std::path::Path;

use kg_domain::{KeyPlatform, SHORTCUTS, Shortcut, ShortcutGroup, ShortcutScope, default_chord};

const INTRO: &str = "\
# Keyboard shortcuts

The tables here are generated from the shortcut table that Settings → Keyboard and the command list
read, so the three cannot disagree; change a key in Settings → Keyboard, or with `kg keymap set`.
The notes around the tables are written by hand.

On Linux and Windows most Cmd chords become Ctrl+Shift, the focused surfaces take plain Ctrl, and an
action that would need a third modifier is a two-key chord. The table says the key each platform
binds. Alt is the Option key on macOS. A row that says **Not set** has no default key: run it from
the command list, or bind one in Settings → Keyboard.

Quit is Cmd+Q on macOS and Ctrl+Shift+Q on Linux and Windows; Close is Cmd+W on macOS and the
system's Alt+F4 elsewhere. Hide, Hide Others and Minimize are macOS menu keys, and Zoom has no
chord; the command list runs all six. Cmd+click (Ctrl+click on Linux and Windows) opens the link
under the pointer. On Linux and Windows, Ctrl+Shift+C copies terminal text and Ctrl+Shift+V pastes
it, and Ctrl alone goes to the terminal program except the few chords the window takes on purpose.
";

const TAIL: &str = "\
Every saved built-in key lives in `<dataDir>/keymap.json`, one map per context, so the window, a
review, a chat, the new-thread form and the saved prompts list can each use the same key. A plugin
command's key is stored with its plugin instead. kagan reads the file again when it changes, so an
edit lands without a restart. The file starts at [`keymap.example.json`](keymap.example.json): copy
it into your data folder as `keymap.json` to import it.

The shortcut sheet, from its row above, lists every key grouped by where it applies and is
read-only; typing narrows it by name or by key, and Escape closes it. The welcome screen
prints the command list's and the shortcut sheet's keys while no thread is open.

Settings → Keyboard groups a row by where it applies. A window key can fire while a panel is open; a
panel key wins while that panel has the keyboard. A key another action already holds in the same
context is refused, and the row offers **Use <key>** and says the other action would lose it; taking it
leaves that action with no key. A fixed system key such as
**Quit** or the context-menu key keeps its key in every context, so no row can take it; a saved key it
owns is not bound, and its row says so. A plugin command's key is changed or removed on that
command's own row. Two actions in contexts that can be open at once may share a key; both rows say the screen in
front gets the key. Escape cancels a chord you are recording.

A key is one chord or two, such as `secondary-k secondary-n`. The recorder waits one second for a
second key. A window or new-thread shortcut must use Cmd, Alt, Ctrl+Shift, or an F key; a chat or
review shortcut may use a named key such as Escape. The terminal needs the plain keys, so the bare
Control chords kagan accepts are Ctrl+Tab, Ctrl+backtick, Ctrl+Page Up, Ctrl+Page Down and, off
macOS, Ctrl+1 through Ctrl+9, Ctrl+comma and Ctrl+full stop.

In the left sidebar, Up and Down move between rows. Enter or Space opens a thread. In the terminal,
Up and Down go to the program.

[Review changes](review.md#review-keys) lists the letters and arrows a review uses inside its body.

## Check the keymap

`kg keymap check` prints every pair of built-in shortcuts whose keys overlap in the same context, and
every key a fixed system key owns, with both names, and exits non-zero when it finds one. It
does not warn about keys in different contexts: Settings does, on both rows, for contexts that can
be open at once. `kg keymap check --platform windows` checks the Windows keys on any machine.

## Change a key

1. Open Settings → Keyboard. **All | Changed** narrows the list to the keys you changed; the search
   box beside it matches a shortcut's name or its key.
2. Click the keycap, or press Enter on a row, and press the new key, or a key and then the second
   one. Escape cancels and keeps the old key.
3. A key another shortcut already holds is a decision: the row says whose it is and offers **Use
   anyway**, which takes the key and leaves that shortcut with no key, or **Cancel**.
4. `…` on a row holds **Reset to default**, when the key differs from the default, and **Remove**.

```bash
kg keymap get
kg keymap set <shortcut> <key>
kg keymap set <shortcut> <key> --replace
kg keymap reset
kg keymap reset review
kg keymap export
kg keymap export ~/keys.json
kg keymap import ~/keys.json
```

To take the key off a built-in shortcut, use **Remove** in the row's `…` menu, or run
`kg keymap remove <shortcut>`. `kg keymap set <shortcut> \"\" --reset` puts its default key back.
`kg keymap reset` drops every saved key; `kg keymap reset <context>` drops one context's.
`kg keymap import` prints what changes and refuses a key another shortcut holds, unless `--force`.
Settings → Keyboard has **Export…**, **Import…**, **Reset all** and **Reset this context**.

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
        (ShortcutGroup::SavedPrompts, "Saved prompt keys"),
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
    expanded
        .split_whitespace()
        .map(|key| key_text(key, platform))
        .collect::<Vec<_>>()
        .join(", ")
}

fn key_text(chord: &str, platform: KeyPlatform) -> String {
    let (mut words, mut rest) = (Vec::new(), chord);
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
        ShortcutScope::Start => "The new-thread form",
        ShortcutScope::SavedPrompts => "The saved prompts list",
    }
}
