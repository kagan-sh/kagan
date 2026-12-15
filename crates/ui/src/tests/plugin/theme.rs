use std::collections::BTreeMap;

use gpui_kit::TestAppContext;
use kg_core::Workspace;
use kg_domain::{Appearance, Op, PluginId, ThemeOp};
use kg_plugins::HostUi;

use crate::tests::kagan::{open_with_plugins_then, wait_until};

fn css_vars(css: &str) -> BTreeMap<String, String> {
    let root = css
        .strip_prefix(":root{")
        .and_then(|rest| rest.split('}').next())
        .expect("the stylesheet starts with its root variables");
    root.split(';')
        .filter_map(|declaration| declaration.split_once(':'))
        .filter(|(name, _)| *name != "color-scheme")
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect()
}

#[gpui_kit::test]
fn the_native_theme_tokens_match_the_web_stylesheet(cx: &mut TestAppContext) {
    let _ = open_with_plugins_then(cx, |_| {});
    cx.run_until_parked();
    cx.update(|cx| {
        let theme = crate::web::workbench_theme(cx);
        let css = crate::web::theme_css(cx);
        assert_eq!(theme.css_vars, css_vars(&css));
        assert!(css.contains(&format!("color-scheme:{}", theme.mode)));
        assert_eq!(theme.colors.sidebar, theme.colors.surface);
        assert_eq!(theme.css_vars["--bg"], theme.colors.bg);
        assert_eq!(theme.css_vars["--action-ink"], theme.colors.action_ink);
    });
}

#[gpui_kit::test]
fn switching_theme_updates_the_native_tokens_and_wakes_context_waiters(cx: &mut TestAppContext) {
    let _ = open_with_plugins_then(cx, |_| {});
    cx.run_until_parked();
    let (sender, receiver) = async_channel::bounded(1);
    cx.update(|cx| {
        HostUi::global(cx).unwrap().update(cx, |ui, _| {
            ui.push_waiter(PluginId("dev.test.theme".into()), sender);
        });
    });
    let task = cx.update(|cx| {
        Workspace::dispatch(
            Op::Theme(ThemeOp::Set {
                theme: "fjord".into(),
                mode: Appearance::Dark,
            }),
            cx,
        )
    });
    cx.foreground_executor().block_test(task).unwrap();
    wait_until(cx, |cx| {
        cx.read(|cx| {
            HostUi::global(cx)
                .and_then(|ui| ui.read(cx).workbench_theme().cloned())
                .is_some_and(|theme| theme.id == "fjord")
        })
    });
    let stored = cx
        .update(|cx| HostUi::global(cx).and_then(|ui| ui.read(cx).workbench_theme().cloned()))
        .expect("the HostUi carries the live theme");
    assert_eq!(stored.id, "fjord");
    assert_eq!(stored.mode, "dark");
    assert_eq!(stored.colors.needs, "#ebc874");
    assert_eq!(stored.colors.working, "#8fc7d6");
    assert_eq!(stored.colors.failed, "#ec959c");
    assert_eq!(stored.colors.added, "#a8c98e");
    assert_eq!(stored.colors.sidebar, "#1c1f27");
    assert_eq!(stored.colors.raised, "#2f3440");
    assert_eq!(stored.colors.hover, "#272c36");
    assert_eq!(stored.colors.action, "#f0905f");
    assert_eq!(stored.colors.action_ink, "#22262f");
    let css = cx.update(|cx| crate::web::theme_css(cx));
    assert_eq!(stored.css_vars, css_vars(&css));
    let woken = receiver
        .try_recv()
        .expect("a theme change wakes onContextChanged");
    assert_eq!(
        woken.get("theme").and_then(|value| value.as_str()),
        Some("dark")
    );
}

#[gpui_kit::test]
fn starting_plugins_seeds_the_host_theme_without_a_window(cx: &mut TestAppContext) {
    let _ = crate::tests::kagan::host_then(cx, |_| {});
    cx.update(crate::plugins_ready);
    let theme = cx
        .update(|cx| HostUi::global(cx).and_then(|ui| ui.read(cx).workbench_theme().cloned()))
        .expect("the HostUi carries the live theme before a window opens");
    assert!(!theme.id.is_empty());
    assert!(!theme.colors.bg.is_empty());
    assert!(!theme.css_vars.is_empty());
}
