#![expect(
    clippy::disallowed_methods,
    reason = "temporary W0-B allowlist: UI filesystem and process call sites are cleaned up in W5"
)]
use super::*;
use gpui::AppContext as _;

// The harness cannot see a TextView's image source, so this proves the
// resolver's payload; the `.image_source(document_image)` wiring is read, not run.
#[test]
fn a_markdown_image_resolves_to_nothing() {
    let uri = gpui::SharedUri::from("https://example.com/pixel.png");
    let ImageSource::Image(image) = document_image(&uri) else {
        panic!("a document image must not become a resource")
    };
    assert!(image.bytes.is_empty());
}

// Likewise, the harness cannot observe `cx.open_url`; this proves the
// production decision the handler calls, not that the handler is wired.
#[test]
fn a_link_opens_only_on_the_web() {
    assert_eq!(web_link("https://example.com"), Some("https://example.com"));
    assert_eq!(
        web_link("http://localhost:3000"),
        Some("http://localhost:3000")
    );
    for denied in [
        "file:///etc/passwd",
        "javascript:alert(1)",
        "data:text/html,x",
    ] {
        assert_eq!(web_link(denied), None, "{denied} must not open");
    }
}

#[test]
fn split_lines_are_cached_until_the_text_changes() {
    let (lines, widest) = text_lines(7, "one\nlonger line");
    assert_eq!(lines.len(), 2);
    assert_eq!(widest, Some(1));
    let (again, _) = text_lines(7, "one\nlonger line");
    assert!(std::rc::Rc::ptr_eq(&lines, &again));
    let (changed, _) = text_lines(7, "one");
    assert_eq!(changed.len(), 1);
    TEXT_LINES.with(|cache| {
        *cache.borrow_mut() = None;
    });
}

fn render(cx: &mut gpui::TestAppContext, window: gpui::AnyWindowHandle) {
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::render_frame(window, cx);
    })
    .unwrap();
}

fn present(cx: &mut gpui::TestAppContext, window: gpui::AnyWindowHandle, id: &str) -> bool {
    cx.update_window(window, |_, window, _| {
        crate::ui_registry::find(window, &ElementId::Name(id.to_owned().into())).is_some()
    })
    .unwrap()
}

fn bounds(
    cx: &mut gpui::TestAppContext,
    window: gpui::AnyWindowHandle,
    id: &str,
) -> gpui::Bounds<gpui::Pixels> {
    cx.update_window(window, |_, window, _| {
        crate::ui_registry::find(window, &ElementId::Name(id.to_owned().into()))
            .map(|element| element.bounds)
    })
    .unwrap()
    .unwrap_or_else(|| panic!("{id} is not drawn"))
}

fn open_file_preview(
    cx: &mut gpui::TestAppContext,
    name: &str,
    body: &str,
) -> (
    gpui::Entity<crate::kagan::Kagan>,
    gpui::AnyWindowHandle,
    tempfile::TempDir,
) {
    let (kagan, window, data) = crate::tests::kagan::open(cx);
    let id = crate::tests::kagan::run_shell(cx);
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| kagan.select(id.clone(), window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    let root = cx
        .update(|cx| {
            let client = crate::HostClient::global(cx);
            let thread = client.thread(&id, cx)?;
            let environment = client.environment(thread.environment_id.as_ref()?, cx)?;
            Some(environment.path)
        })
        .unwrap();
    std::fs::write(root.join(name), body).unwrap();
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| {
            kagan.show_preview(Some(id.clone()), name.to_owned(), window, cx);
        });
    })
    .unwrap();
    (kagan, window, data)
}

#[gpui::test]
fn a_long_csv_preview_fits_the_pane_and_scrolls_within_it(cx: &mut gpui::TestAppContext) {
    let csv: String = std::iter::once("name,value\n".to_owned())
        .chain((0..200).map(|index| format!("row{index},value{index}\n")))
        .collect();
    let (_kagan, window, _data) = open_file_preview(cx, "many.csv", &csv);
    crate::tests::kagan::wait_until(cx, |cx| {
        render(cx, window);
        present(cx, window, "preview-csv-table")
    });
    render(cx, window);
    let table = bounds(cx, window, "preview-csv-table");
    let body = bounds(cx, window, "right-sidebar-body");
    assert!(
        table.origin.y + table.size.height <= body.origin.y + body.size.height + gpui::px(1.),
        "the csv table {table:?} escapes its pane {body:?}"
    );
}

#[gpui::test]
fn a_long_text_preview_builds_only_the_visible_rows(cx: &mut gpui::TestAppContext) {
    use std::fmt::Write as _;
    let mut body = String::new();
    for index in 0..500 {
        let _ = writeln!(body, "{index} {}", "x".repeat(300));
    }
    let (_kagan, window, _data) = open_file_preview(cx, "long.txt", &body);
    crate::tests::kagan::wait_until(cx, |cx| {
        render(cx, window);
        present(cx, window, "preview-text-rows")
    });
    render(cx, window);
    assert!(present(cx, window, "preview-fade-0"));
    assert!(
        !present(cx, window, "preview-fade-400"),
        "an off-screen text row was built"
    );
}
