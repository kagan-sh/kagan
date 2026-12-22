use crate::kagan::Kagan;
use crate::tests::kagan::{
    bounds_of, click, open, open_panel_menu, present, repo_thread, run_shell, shows, value_of,
    wait_until, with_sh,
};
use gpui::{
    AnyWindowHandle, AppContext as _, Entity, InputEvent as _, Modifiers, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, TestAppContext, point, px,
};

fn review_open(cx: &mut TestAppContext) -> (Entity<Kagan>, AnyWindowHandle, tempfile::TempDir) {
    let (kagan, window, data) = open(cx);
    let (_thread, _repo) = repo_thread(cx, window, data.path());
    wait_until(cx, |cx| shows(cx, window, "change-notes.txt"));
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| shows(cx, window, "review"));
    (kagan, window, data)
}

#[gpui::test]
fn the_review_previews_the_file_on_screen(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = review_open(cx);
    click(cx, window, "review-preview");
    wait_until(cx, |cx| shows(cx, window, "right-tab-preview"));
    wait_until(cx, |cx| shows(cx, window, "preview-text-rows"));
    assert!(shows(cx, window, "right-overlay-panel"));
    assert!(present(cx, window, "preview-copy"));
    assert_eq!(value_of(cx, window, "preview-size"), Some("8 B".into()));
}

#[gpui::test]
fn copy_path_puts_the_previewed_path_on_the_clipboard(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = review_open(cx);
    click(cx, window, "review-preview");
    wait_until(cx, |cx| present(cx, window, "preview-copy"));
    click(cx, window, "preview-copy");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("notes.txt"));
}

#[gpui::test]
fn an_image_preview_shows_its_size_and_caption(cx: &mut TestAppContext) {
    const PIXEL: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f,
        0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8,
        0xcf, 0xc0, 0xf0, 0x1f, 0x00, 0x05, 0x00, 0x01, 0xff, 0x89, 0x99, 0x3d, 0x1d, 0x00, 0x00,
        0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];
    let (kagan, window, data) = open(cx);
    let (thread, repo) = repo_thread(cx, window, data.path());
    std::fs::write(repo.join("pixel.png"), PIXEL).unwrap();
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| {
            kagan.show_preview(Some(thread.clone()), "pixel.png".into(), window, cx);
        });
    })
    .unwrap();
    wait_until(cx, |cx| {
        value_of(cx, window, "preview-image-caption").is_some()
    });
    assert_eq!(
        value_of(cx, window, "preview-image-caption").as_deref(),
        Some("1×1 · PNG 70 B")
    );
    assert_eq!(value_of(cx, window, "preview-size"), Some("70 B".into()));
}

#[gpui::test]
fn a_high_resolution_image_fits_the_preview_viewport(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (thread, repo) = repo_thread(cx, window, data.path());
    let large = image::RgbaImage::from_pixel(2000, 3000, image::Rgba([32, 64, 128, 255]));
    image::DynamicImage::ImageRgba8(large)
        .save_with_format(repo.join("large.png"), image::ImageFormat::Png)
        .unwrap();
    cx.simulate_window_resize(window, gpui::size(gpui::px(600.), gpui::px(500.)));
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| {
            kagan.show_preview(Some(thread.clone()), "large.png".into(), window, cx);
        });
    })
    .unwrap();
    wait_until(cx, |cx| shows(cx, window, "preview-image"));
    for _ in 0..3 {
        cx.update_window(window, |_, window, cx| {
            crate::ui_dispatch::render_frame(window, cx);
        })
        .unwrap();
    }
    let image = bounds_of(cx, window, "preview-image");
    let height = image.size.height.as_f32();
    assert!(
        height > 0. && height < 500.,
        "preview-image height {height} escapes the 500px viewport"
    );
    let caption = bounds_of(cx, window, "preview-image-caption");
    let bottom = caption.origin.y.as_f32() + caption.size.height.as_f32();
    assert!(
        bottom <= 500.,
        "preview-image-caption bottom {bottom} escapes the 500px viewport"
    );
}

#[gpui::test]
fn a_csv_preview_lays_out_its_header_and_rows(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (thread, repo) = repo_thread(cx, window, data.path());
    std::fs::write(repo.join("scores.csv"), "name,score\nAda,10\nGrace,9\n").unwrap();
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| {
            kagan.show_preview(Some(thread.clone()), "scores.csv".into(), window, cx);
        });
    })
    .unwrap();
    wait_until(cx, |cx| shows(cx, window, "preview-csv-table"));
    let header = bounds_of(cx, window, "preview-csv-header");
    let first = bounds_of(cx, window, "preview-csv-row-0");
    let second = bounds_of(cx, window, "preview-csv-row-1");
    assert!(header.size.height > gpui::px(0.));
    assert!(first.origin.y >= header.bottom());
    assert!(second.origin.y >= first.bottom());
    let head0 = bounds_of(cx, window, "preview-csv-head-0");
    let head1 = bounds_of(cx, window, "preview-csv-head-1");
    assert!(head1.origin.x >= head0.right());
}

#[gpui::test]
fn a_path_outside_the_thread_keeps_the_tab_and_says_why(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (thread, _repo) = repo_thread(cx, window, data.path());
    std::fs::write(data.path().join("outside.txt"), "no\n").unwrap();
    let path = data.path().join("outside.txt").display().to_string();
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| {
            kagan.show_preview(Some(thread.clone()), path, window, cx);
        });
    })
    .unwrap();
    wait_until(cx, |cx| shows(cx, window, "right-tab-preview"));
    wait_until(cx, |cx| {
        value_of(cx, window, "preview-notice")
            .is_some_and(|notice| notice.contains("outside this thread's folder"))
    });
}

#[gpui::test]
fn a_thread_switch_closes_the_preview(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = review_open(cx);
    with_sh(cx);
    click(cx, window, "review-preview");
    wait_until(cx, |cx| shows(cx, window, "right-tab-preview"));

    let thread = crate::tests::kagan::run_thread(
        cx,
        crate::tests::kagan::terminal_run(kg_domain::ProjectId("prj_kagan".into()), "/bin/sh"),
    );
    click(cx, window, &format!("thread-{}", thread.0));
    wait_until(cx, |cx| !present(cx, window, "right-tab-preview"));
}

#[gpui::test]
fn a_preview_for_a_named_thread_opens_that_thread_and_its_tab(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (thread, _repo) = repo_thread(cx, window, data.path());
    let other = run_shell(cx);
    click(cx, window, &format!("thread-{}", other.0));
    wait_until(cx, |cx| {
        cx.update(|cx| kagan.read(cx).shown_thread(cx)) == Some(other.clone())
    });

    cx.update(|cx| crate::kagan::show_preview(Some(thread.clone()), "notes.txt".into(), cx));

    wait_until(cx, |cx| shows(cx, window, "right-tab-preview"));
    wait_until(cx, |cx| shows(cx, window, "preview-text-rows"));
    assert_eq!(
        cx.update(|cx| kagan.read(cx).shown_thread(cx)),
        Some(thread)
    );
    assert_eq!(value_of(cx, window, "preview-size"), Some("8 B".into()));
}

#[gpui::test]
fn right_clicking_a_link_in_markdown_preview_does_not_open_it(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (thread, repo) = repo_thread(cx, window, data.path());
    std::fs::write(
        repo.join("links.md"),
        "[https://example.com/x](https://example.com/x)\n",
    )
    .unwrap();
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| {
            kagan.show_preview(Some(thread.clone()), "links.md".into(), window, cx);
        });
    })
    .unwrap();
    wait_until(cx, |cx| shows(cx, window, "preview-markdown-rows"));
    let rows = bounds_of(cx, window, "preview-markdown-rows");
    let at = point(rows.origin.x + px(24.), rows.origin.y + px(22.));
    cx.update_window(window, |_, window, cx| {
        let modifiers = Modifiers::default();
        window.dispatch_event(
            MouseMoveEvent {
                position: at,
                pressed_button: None,
                modifiers,
            }
            .to_platform_input(),
            cx,
        );
        crate::ui_dispatch::render_frame(window, cx);
        window.dispatch_event(
            MouseDownEvent {
                button: MouseButton::Right,
                position: at,
                modifiers,
                click_count: 1,
                first_mouse: false,
            }
            .to_platform_input(),
            cx,
        );
        crate::ui_dispatch::render_frame(window, cx);
        window.dispatch_event(
            MouseUpEvent {
                button: MouseButton::Right,
                position: at,
                modifiers,
                click_count: 1,
            }
            .to_platform_input(),
            cx,
        );
        crate::ui_dispatch::render_frame(window, cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(cx.opened_url(), None);
}

#[gpui::test]
fn the_add_menu_does_not_offer_preview(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let (_thread, _repo) = repo_thread(cx, window, data.path());
    open_panel_menu(cx, window);
    assert!(!present(cx, window, "right-add-preview"));
    assert!(present(cx, window, "right-add-terminal"));
}

#[gpui::test]
fn a_long_line_fades_at_the_panes_edge(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (thread, repo) = repo_thread(cx, window, data.path());
    // A tab is four columns and a non-ASCII character two, so each of these is cut by the pane
    // while its character count alone would fit.
    let tabs = format!("{}x", "\t".repeat(30));
    let wide = "\u{6f22}".repeat(20);
    std::fs::write(
        repo.join("long.txt"),
        format!("{}\n{tabs}\n{wide}\n", "x".repeat(400)),
    )
    .unwrap();
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| {
            kagan.show_preview(Some(thread.clone()), "long.txt".into(), window, cx);
        });
    })
    .unwrap();
    wait_until(cx, |cx| shows(cx, window, "preview-text-rows"));
    // The fade measures the pane, which the first frame lays out.
    for _ in 0..3 {
        cx.update_window(window, |_, window, cx| {
            crate::ui_dispatch::render_frame(window, cx);
        })
        .unwrap();
    }
    for index in 0..3 {
        assert!(
            shows(cx, window, &format!("preview-fade-{index}")),
            "line {index} is wider than the pane and says it continues"
        );
    }
}

#[gpui::test]
fn the_short_line_has_no_fade(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (thread, repo) = repo_thread(cx, window, data.path());
    std::fs::write(repo.join("short.txt"), "one\ntwo\n").unwrap();
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| {
            kagan.show_preview(Some(thread.clone()), "short.txt".into(), window, cx);
        });
    })
    .unwrap();
    wait_until(cx, |cx| shows(cx, window, "preview-text-rows"));
    for _ in 0..3 {
        cx.update_window(window, |_, window, cx| {
            crate::ui_dispatch::render_frame(window, cx);
        })
        .unwrap();
    }
    for index in 0..2 {
        assert!(
            !present(cx, window, &format!("preview-fade-{index}")),
            "line {index} fits the pane and fades nowhere"
        );
    }
}
