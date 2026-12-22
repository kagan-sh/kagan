use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use gpui::{Bounds, point, px, size};

use crate::pending::{Eval, Pending, Queued};
use crate::view::visible_bounds;
use crate::{WebViewBuilder, builder::painted_background};

#[test]
fn a_page_paints_its_background_until_its_content_arrives() {
    let builder = WebViewBuilder::new().with_background_color([0x22, 0x26, 0x2f, 0xff]);
    assert_eq!(
        builder.configured_background(),
        Some([0x22, 0x26, 0x2f, 0xff])
    );
    assert_eq!(
        builder.with_transparent(true).configured_background(),
        Some([0, 0, 0, 0])
    );
    assert_eq!(WebViewBuilder::new().configured_background(), None);
    assert_eq!(
        painted_background(true, Some([0x22, 0x26, 0x2f, 0xff])),
        Some([0, 0, 0, 0])
    );
    assert_eq!(painted_background(false, None), None);
}

#[test]
fn a_server_error_response_fails_the_page_load() {
    assert!(crate::load::failed_response(500));
    assert!(crate::load::failed_response(503));
    assert!(crate::load::failed_response(599));
    assert!(!crate::load::failed_response(404));
    assert!(!crate::load::failed_response(200));
    assert!(!crate::load::failed_response(0));
}

#[test]
fn macos_cancelled_errors_do_not_fail_the_page_load() {
    assert!(crate::load::macos_error_is_cancelled(
        -999,
        "NSURLErrorDomain"
    ));
    assert!(!crate::load::macos_error_is_cancelled(
        -1004,
        "NSURLErrorDomain"
    ));
    assert!(!crate::load::macos_error_is_cancelled(-999, "kagan"));
}

#[test]
fn linux_cancelled_errors_do_not_fail_the_page_load() {
    assert!(crate::load::linux_error_is_cancelled(
        "WebKitNetworkError",
        302
    ));
    assert!(crate::load::linux_error_is_cancelled(
        "WebKitPolicyError",
        102
    ));
    assert!(!crate::load::linux_error_is_cancelled(
        "WebKitNetworkError",
        301
    ));
    assert!(!crate::load::linux_error_is_cancelled(
        "WebKitPolicyError",
        101
    ));
    assert!(!crate::load::linux_error_is_cancelled(
        "WebKitNetworkError",
        102
    ));
}

#[test]
fn windows_cancelled_navigations_do_not_fail_the_page_load() {
    assert!(!crate::load::windows_failure(false, None, 14));
    assert!(!crate::load::windows_failure(false, None, 9));
    assert!(!crate::load::windows_failure(false, Some(404), 0));
    assert!(!crate::load::windows_failure(false, Some(204), 0));
    assert!(!crate::load::windows_failure(false, Some(200), 0));
}

#[test]
fn windows_server_errors_fail_and_connection_failures_still_fail() {
    assert!(crate::load::windows_failure(false, Some(500), 0));
    assert!(crate::load::windows_failure(true, Some(503), 0));
    assert!(crate::load::windows_failure(false, None, 12));
    assert!(crate::load::windows_failure(false, None, 13));
    assert!(!crate::load::windows_failure(true, Some(404), 0));
    assert!(!crate::load::windows_failure(false, Some(204), 0));
    assert!(!crate::load::windows_failure(true, None, 0));
}

#[test]
fn visible_bounds_clip_at_fractional_scale() {
    let document = Bounds::new(point(px(0.5), px(0.5)), size(px(80.5), px(40.5)));
    let visible = Bounds::new(point(px(10.5), px(0.5)), size(px(70.5), px(30.0)));
    assert_eq!(visible_bounds(document, visible), visible);
    assert_eq!(visible_bounds(document, document), document);
    let empty = visible_bounds(
        document,
        Bounds::new(point(px(200.0), px(200.0)), size(px(10.0), px(10.0))),
    );
    assert!(empty.is_empty());
}

#[test]
fn visible_bounds_meet_the_document_with_every_clipping_ancestor() {
    let transcript = Bounds::new(point(px(265.0), px(45.0)), size(px(878.0), px(716.0)));
    let page = Bounds::new(point(px(325.0), px(75.0)), size(px(758.0), px(360.0)));
    assert_eq!(visible_bounds(page, transcript), page);
    let wider_than_column = Bounds::new(point(px(265.0), px(80.0)), size(px(2600.0), px(360.0)));
    assert_eq!(
        visible_bounds(wider_than_column, transcript),
        Bounds::new(point(px(265.0), px(80.0)), size(px(878.0), px(360.0)))
    );
    let above_top = Bounds::new(point(px(325.0), px(35.0)), size(px(758.0), px(360.0)));
    assert_eq!(
        visible_bounds(above_top, transcript),
        Bounds::new(point(px(325.0), px(45.0)), size(px(758.0), px(350.0)))
    );
    let page_clip = Bounds::new(point(px(325.0), px(411.0)), size(px(758.0), px(350.0)));
    let below_bottom = Bounds::new(point(px(325.0), px(435.0)), size(px(758.0), px(360.0)));
    assert_eq!(
        visible_bounds(below_bottom, page_clip),
        Bounds::new(point(px(325.0), px(435.0)), size(px(758.0), px(326.0)))
    );
}

#[test]
fn a_script_queued_before_navigation_keeps_its_callback() {
    let pending = Pending::new();
    let ran = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&ran);
    let eval = Eval::new(
        "1 + 1",
        Some(Box::new(move |value| {
            assert_eq!(value, "2");
            flag.store(true, Ordering::SeqCst);
        })),
    );
    assert!(
        matches!(pending.queue(eval), Queued::Wait),
        "the evaluation was not held"
    );
    let queued = pending.take().expect("the first commit drains the queue");
    assert_eq!(queued.len(), 1);
    let first = queued.into_iter().next().expect("one evaluation");
    assert_eq!(first.script, "1 + 1");
    let callback = first.callback.expect("the callback survives the wait");
    callback("2".to_owned());
    assert!(
        ran.load(Ordering::SeqCst),
        "the queued callback did not run"
    );
    let later = Eval::new("2 + 2", None);
    match pending.queue(later) {
        Queued::Run(eval) => assert_eq!(eval.script, "2 + 2"),
        _ => panic!("a script after the first commit must run at once"),
    }
}

#[test]
fn closing_a_page_before_commit_answers_queued_callbacks() {
    let pending = Pending::new();
    let copy = pending.clone();
    let (sender, receiver) = async_channel::bounded(1);
    let eval = Eval::new(
        "1 + 1",
        Some(Box::new(move |value| {
            let _ = sender.try_send(value);
        })),
    );
    assert!(
        matches!(pending.queue(eval), Queued::Wait),
        "the evaluation was not held"
    );
    drop(pending);
    assert!(
        receiver.try_recv().is_err(),
        "a copy of the queue still holds the page open"
    );
    drop(copy);
    assert_eq!(
        receiver.try_recv(),
        Ok(String::new()),
        "closing the page answers queued callbacks at once"
    );
}

#[cfg(target_os = "macos")]
mod macos {
    use gpui::{Bounds, DevicePixels, point, px, size};
    use objc2_foundation::NSSize;

    use crate::Response;
    use crate::composition::visible_device_bounds;
    use crate::macos::composition::{document_frame, document_rect};
    use crate::macos::scheme::response_headers;

    #[test]
    fn fractional_document_covers_the_clip_without_moving_its_top_edge() {
        let frame = document_frame(-4.5, 145.5, NSSize::new(200.25, 140.5));
        assert_eq!(frame.size, NSSize::new(201.0, 141.0));
        assert_eq!(frame.origin.x, -4.5);
        assert_eq!(frame.origin.y + frame.size.height, 145.5);
    }

    #[test]
    fn retina_physical_bounds_keep_the_child_inside_its_container() {
        let logical = Bounds::new(point(px(200.0), px(80.0)), size(px(640.0), px(480.0)));
        let physical = visible_device_bounds(logical, 2.0);
        assert_eq!(physical.origin, point(DevicePixels(400), DevicePixels(160)));
        assert_eq!(physical.size, size(DevicePixels(1280), DevicePixels(960)));
    }

    #[test]
    fn offscreen_logical_loading_bounds_do_not_shift_on_retina() {
        let on_screen = Bounds::new(point(px(0.0), px(0.0)), size(px(640.0), px(480.0)));
        let offscreen = Bounds::new(
            point(px(-20000.0), px(-20000.0)),
            size(px(640.0), px(480.0)),
        );
        assert_eq!(
            document_rect(offscreen, offscreen),
            document_rect(on_screen, on_screen)
        );
        let at_one = visible_device_bounds(offscreen, 1.0);
        assert_eq!(
            at_one.origin,
            point(DevicePixels(-20000), DevicePixels(-20000))
        );
        assert_eq!(at_one.size, size(DevicePixels(640), DevicePixels(480)));
        let at_two = visible_device_bounds(offscreen, 2.0);
        assert_eq!(
            at_two.origin,
            point(DevicePixels(-40000), DevicePixels(-40000))
        );
        assert_eq!(at_two.size, size(DevicePixels(1280), DevicePixels(960)));
    }

    #[test]
    fn plugin_protocol_headers_add_length_and_default_content_type() {
        let response = Response::new(
            200,
            vec![("Content-Type".to_owned(), "text/html".to_owned())],
            vec![1, 2, 3],
        );
        let headers = response_headers(&response);
        assert!(headers.contains(&("Content-Length".to_owned(), "3".to_owned())));
        assert_eq!(
            headers
                .iter()
                .filter(|(key, _)| key.eq_ignore_ascii_case("Content-Type"))
                .count(),
            1
        );
        assert_eq!(
            headers
                .iter()
                .filter(|(key, _)| key.eq_ignore_ascii_case("Content-Length"))
                .count(),
            1
        );

        let defaulted = response_headers(&Response::new(
            200,
            vec![("Content-Length".to_owned(), "99".to_owned())],
            vec![1, 2, 3],
        ));
        assert!(defaulted.contains(&(
            "Content-Type".to_owned(),
            "application/octet-stream".to_owned()
        )));
        assert!(defaulted.contains(&("Content-Length".to_owned(), "99".to_owned())));
        assert_eq!(
            defaulted
                .iter()
                .filter(|(key, _)| key.eq_ignore_ascii_case("Content-Length"))
                .count(),
            1
        );
    }

    #[test]
    fn plugin_protocol_headers_do_not_duplicate_existing_headers() {
        let headers = response_headers(&Response::new(
            200,
            vec![
                ("content-type".to_owned(), "text/css".to_owned()),
                ("content-length".to_owned(), "7".to_owned()),
            ],
            vec![1, 2, 3],
        ));
        assert_eq!(headers.len(), 2);
        assert!(headers.contains(&("content-type".to_owned(), "text/css".to_owned())));
        assert!(headers.contains(&("content-length".to_owned(), "7".to_owned())));
    }

    #[test]
    fn a_scheme_task_without_a_url_fails() {
        use std::cell::Cell;

        use objc2_foundation::NSURLRequest;

        use crate::{Request, Response};

        let request = NSURLRequest::new();
        assert!(request.URL().is_none());
        let handler = |_request: Request| Response::new(200, Vec::new(), Vec::new());
        let failed = Cell::new(false);
        crate::macos::scheme::start_scheme_task(
            &handler,
            &request,
            |_, _| panic!("a task with no URL got a response"),
            |error| {
                assert_eq!(error.domain().to_string(), "kagan");
                failed.set(true);
            },
        );
        assert!(
            failed.get(),
            "a scheme task with no URL was left unfinished"
        );
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use gpui::DevicePixels;

    use crate::linux::webview::logical_pixels;

    #[test]
    fn logical_pixels_rounds_device_pixels_for_gdk_scale() {
        assert_eq!(logical_pixels(DevicePixels(0), 2), 0);
        assert_eq!(logical_pixels(DevicePixels(1), 2), 1);
        assert_eq!(logical_pixels(DevicePixels(2), 2), 1);
        assert_eq!(logical_pixels(DevicePixels(3), 2), 2);
        assert_eq!(logical_pixels(DevicePixels(5), 2), 3);
        assert_eq!(logical_pixels(DevicePixels(4), 1), 4);
        assert_eq!(logical_pixels(DevicePixels(-3), 2), -1);
    }

    #[test]
    fn the_gtk_pump_tracks_live_webviews() {
        use crate::linux::GtkPump;
        let pump = GtkPump::new();
        assert!(!pump.running());
        assert!(pump.attach(), "the first view starts the pump");
        assert!(!pump.attach(), "a second view shares one pump");
        assert!(pump.running());
        pump.detach();
        assert!(pump.running());
        pump.detach();
        assert!(!pump.running(), "the last drop stops the pump");
        assert!(pump.attach(), "a later view starts it again");
    }

    #[test]
    fn linux_ipc_accepts_only_shim_messages() {
        use crate::linux::protocol::ipc_body;
        let token = "abc-1";
        assert_eq!(
            ipc_body("abc-1\n[\"post\",1]", token).as_deref(),
            Some("[\"post\",1]")
        );
        assert!(ipc_body("[\"post\",1]", token).is_none());
        assert!(ipc_body("other\n[\"post\",1]", token).is_none());
    }
}

#[cfg(target_os = "windows")]
mod windows {
    use gpui::{Bounds, DevicePixels, point, px, size};

    use crate::view::visible_bounds;
    use crate::windows::placed_bounds;
    use crate::windows::protocol::{
        is_workaround_uri, reason, revert_uri, workaround_for_protocol,
    };

    #[test]
    fn fractional_dpi_keeps_the_document_size_and_fully_visible_edge() {
        let document = Bounds::new(point(px(0.5), px(0.5)), size(px(80.5), px(40.5)));
        let visible = Bounds::new(point(px(10.5), px(0.5)), size(px(70.5), px(30.0)));
        assert_eq!(visible_bounds(document, visible), visible);
        assert_eq!(visible_bounds(document, document), document);
        let placed = placed_bounds(document, 1.25);
        assert_eq!(placed.origin, point(DevicePixels(1), DevicePixels(1)));
        assert_eq!(placed.size, size(DevicePixels(101), DevicePixels(51)));
        let placed_visible = placed_bounds(visible, 1.25);
        assert_eq!(
            placed_visible.origin,
            point(DevicePixels(13), DevicePixels(1))
        );
        assert_eq!(
            placed_visible.size,
            size(DevicePixels(88), DevicePixels(38))
        );
    }

    #[test]
    fn protocol_uri_rewrite_round_trips_through_the_workaround_host() {
        let uri = "kagan-plugin://my-plugin/page.html";
        let rewritten = workaround_for_protocol(uri, Some("kagan-plugin"));
        assert_eq!(rewritten, "http://kagan-plugin.my-plugin/page.html");
        assert!(is_workaround_uri(&rewritten, "kagan-plugin"));
        assert_eq!(revert_uri(&rewritten, "kagan-plugin"), uri);
        assert!(!is_workaround_uri(uri, "kagan-plugin"));
        assert_eq!(
            workaround_for_protocol("https://example.com/a", Some("kagan-plugin")),
            "https://example.com/a"
        );
        assert_eq!(workaround_for_protocol(uri, None), uri);
    }

    #[test]
    fn status_reasons_match_canonical_phrases() {
        assert_eq!(reason(200), "OK");
        assert_eq!(reason(204), "No Content");
        assert_eq!(reason(400), "Bad Request");
        assert_eq!(reason(403), "Forbidden");
        assert_eq!(reason(404), "Not Found");
        assert_eq!(reason(405), "Method Not Allowed");
        assert_eq!(reason(413), "Payload Too Large");
        assert_eq!(reason(500), "Internal Server Error");
        assert_eq!(reason(599), "OK");
    }
}

#[cfg(target_os = "windows")]
mod pointer {
    use gpui::{ScrollDelta, point, px};

    use crate::windows::pointer::{
        layer_pointer_down, layer_pointer_move, layer_pointer_up, page_owns_pointer_cursor,
        page_point, style_for, wheel_deltas,
    };

    #[test]
    fn page_cursor_yields_when_an_overlay_owns_the_pointer() {
        assert!(page_owns_pointer_cursor(true, true));
        assert!(!page_owns_pointer_cursor(true, false));
        assert!(!page_owns_pointer_cursor(false, true));
        assert!(!page_owns_pointer_cursor(false, false));
    }

    #[test]
    fn layer_sends_leave_when_hover_ends_without_a_capture() {
        assert_eq!(layer_pointer_move(false, true, false), (false, true));
        assert_eq!(layer_pointer_move(false, true, true), (true, false));
        assert_eq!(layer_pointer_move(true, false, false), (true, false));
    }

    #[test]
    fn layer_keeps_a_drag_until_release_even_off_the_page() {
        assert!(layer_pointer_down(true));
        assert!(!layer_pointer_down(false));
        assert_eq!(layer_pointer_up(false, true, false), (true, true));
        assert_eq!(layer_pointer_up(false, true, true), (true, false));
        assert_eq!(layer_pointer_up(true, false, false), (true, false));
        assert_eq!(layer_pointer_up(false, false, false), (false, false));
    }

    #[test]
    fn clearing_the_page_cursor_drops_the_style() {
        assert!(style_for(None).is_none());
    }

    #[test]
    fn a_line_away_keeps_the_win32_sign() {
        assert_eq!(
            wheel_deltas(ScrollDelta::Lines(point(0.0, 3.0)), 3.0, 3.0),
            (0, 120)
        );
        assert_eq!(
            wheel_deltas(ScrollDelta::Pixels(point(px(0.0), px(120.0))), 3.0, 3.0),
            (0, 120)
        );
    }

    #[test]
    fn horizontal_wheel_undoes_gpui_sign() {
        assert_eq!(
            wheel_deltas(ScrollDelta::Lines(point(-3.0, 0.0)), 3.0, 3.0),
            (120, 0)
        );
    }

    #[test]
    fn page_points_scale_with_the_monitor() {
        let origin = point(px(10.0), px(20.0));
        assert_eq!(page_point(origin, point(px(10.0), px(20.0)), 1.0), (0, 0));
        assert_eq!(page_point(origin, point(px(60.0), px(70.0)), 1.5), (75, 75));
        assert_eq!(
            page_point(origin, point(px(60.0), px(70.0)), 2.0),
            (100, 100)
        );
    }
}

#[cfg(target_os = "windows")]
mod virtual_keys {
    use crate::windows::keys::key_name;

    #[test]
    fn virtual_keys_become_gpui_names() {
        assert_eq!(key_name(0x4e).as_deref(), Some("n"));
        assert_eq!(key_name(0xdb).as_deref(), Some("["));
        assert_eq!(key_name(0x70).as_deref(), Some("f1"));
        assert_eq!(key_name(0x0d).as_deref(), Some("enter"));
        assert_eq!(key_name(0x01), None);
    }
}

#[test]
fn the_pending_queue_stops_at_its_script_and_byte_caps() {
    let pending = Pending::new();
    for index in 0..64 {
        assert!(
            matches!(pending.queue(Eval::new("1", None)), Queued::Wait),
            "script {index} was refused before the cap"
        );
    }
    assert!(
        matches!(pending.queue(Eval::new("1", None)), Queued::Full),
        "the 65th waiting script was accepted"
    );

    let pending = Pending::new();
    let big = "x".repeat(2 * 1024 * 1024);
    for index in 0..4 {
        assert!(
            matches!(pending.queue(Eval::new(&big, None)), Queued::Wait),
            "2 MiB script {index} was refused before the byte cap"
        );
    }
    assert!(
        matches!(pending.queue(Eval::new("1", None)), Queued::Full),
        "a script past the 8 MiB cap was accepted"
    );
}

#[test]
fn an_invalid_zoom_is_refused_without_changing_the_zoom() {
    let current = std::cell::Cell::new(1.25);
    for zoom in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        let result = crate::view::apply_zoom(&current, zoom, |_| {
            panic!("an invalid zoom reached the platform")
        });
        assert!(result.is_err(), "zoom {zoom} was accepted");
        assert_eq!(current.get(), 1.25, "zoom {zoom} changed the current zoom");
    }
    let result = crate::view::apply_zoom(&current, 2.0, |zoom| {
        assert_eq!(zoom, 2.0);
        Ok(())
    });
    assert!(result.is_ok());
    assert_eq!(current.get(), 2.0);
}

#[test]
fn png_round_trips_pixels() {
    let mut image = crate::Image::from_pixel(2, 2, image::Rgba([10, 20, 30, 255]));
    image.put_pixel(1, 1, image::Rgba([200, 100, 50, 128]));
    let bytes = crate::capture::encode_png(&image).expect("encode");
    assert_eq!(crate::capture::decode_png(&bytes).expect("decode"), image);
    assert!(matches!(
        crate::capture::decode_png(b"not a png"),
        Err(crate::CaptureError::Failed(_))
    ));
}

#[test]
fn composite_places_and_clips_page_pixels() {
    use gpui::{Bounds, point, px, size};
    let mut scene = crate::Image::from_pixel(20, 20, image::Rgba([0, 0, 0, 255]));
    let page = crate::Image::from_pixel(4, 4, image::Rgba([255, 0, 0, 255]));
    let bounds = Bounds::new(point(px(2.0), px(3.0)), size(px(4.0), px(4.0)));
    let clip = Bounds::new(point(px(4.0), px(3.0)), size(px(2.0), px(4.0)));
    crate::composite(&mut scene, &page, bounds, clip, 1.0);
    for y in 0..20 {
        for x in 0..20 {
            let expected = if (4..6).contains(&x) && (3..7).contains(&y) {
                [255, 0, 0, 255]
            } else {
                [0, 0, 0, 255]
            };
            assert_eq!(scene.get_pixel(x, y).0, expected, "pixel ({x}, {y})");
        }
    }
}

#[test]
fn composite_scales_the_page_into_its_bounds() {
    use gpui::{Bounds, point, px, size};
    let mut scene = crate::Image::from_pixel(8, 8, image::Rgba([0, 0, 0, 255]));
    let page = crate::Image::from_pixel(1, 1, image::Rgba([0, 255, 0, 255]));
    let bounds = Bounds::new(point(px(2.0), px(2.0)), size(px(2.0), px(2.0)));
    crate::composite(&mut scene, &page, bounds, bounds, 2.0);
    for y in 0..8 {
        for x in 0..8 {
            let expected = if (4..8).contains(&x) && (4..8).contains(&y) {
                [0, 255, 0, 255]
            } else {
                [0, 0, 0, 255]
            };
            assert_eq!(scene.get_pixel(x, y).0, expected, "pixel ({x}, {y})");
        }
    }
}

#[test]
fn shifted_symbols_keep_the_key_a_binding_names() {
    assert_eq!(crate::keyboard::unshifted_char('}'), ']');
    assert_eq!(crate::keyboard::unshifted_char('+'), '=');
    assert_eq!(crate::keyboard::unshifted_char('B'), 'b');
    assert_eq!(crate::keyboard::unshifted_char('n'), 'n');
}

#[cfg(target_os = "macos")]
#[test]
fn a_host_key_is_routed_only_while_the_page_has_the_keyboard() {
    use crate::macos::input::route_key_equivalent;
    use std::cell::Cell;

    let keystroke = || gpui::Keystroke {
        modifiers: gpui::Modifiers::default(),
        key: "b".to_owned(),
        key_char: None,
    };
    let hosts = Cell::new(0);
    let host = |_| {
        hosts.set(hosts.get() + 1);
        true
    };
    let pages = Cell::new(0);
    let page = || {
        pages.set(pages.get() + 1);
        false
    };
    assert!(!route_key_equivalent(
        false,
        Some(keystroke()),
        Some(&host),
        page
    ));
    assert_eq!(hosts.get(), 0);
    assert!(route_key_equivalent(
        true,
        Some(keystroke()),
        Some(&host),
        page
    ));
    assert_eq!(hosts.get(), 1);
    assert_eq!(pages.get(), 0);
    assert!(!route_key_equivalent(
        true,
        Some(keystroke()),
        Some(&|_| false),
        page
    ));
    assert!(!route_key_equivalent(true, None, Some(&host), page));
    assert!(!route_key_equivalent(true, Some(keystroke()), None, page));
    assert_eq!(hosts.get(), 1);
    assert_eq!(pages.get(), 3);
}

#[cfg(target_os = "macos")]
#[test]
fn an_unrouted_key_equivalent_is_left_to_wkwebview() {
    use crate::macos::input::route_key_equivalent;
    use std::cell::Cell;

    let keystroke = |key: &str| gpui::Keystroke {
        modifiers: gpui::Modifiers::default(),
        key: key.to_owned(),
        key_char: None,
    };
    let pages = Cell::new(0);
    let page = || {
        pages.set(pages.get() + 1);
        true
    };
    let host = |_| false;
    assert!(route_key_equivalent(
        true,
        Some(keystroke("left")),
        Some(&host),
        page
    ));
    assert_eq!(pages.get(), 1);
    assert!(route_key_equivalent(true, Some(keystroke("v")), None, page));
    assert_eq!(pages.get(), 2);
    assert!(!route_key_equivalent(
        true,
        Some(keystroke("left")),
        Some(&host),
        || false
    ));
    assert!(!route_key_equivalent(
        false,
        Some(keystroke("left")),
        Some(&host),
        || panic!("a page without the keyboard must not receive key equivalents")
    ));
    assert!(route_key_equivalent(
        true,
        Some(keystroke("b")),
        Some(&|_| true),
        || panic!("a host chord must not reach the page")
    ));
}

#[cfg(target_os = "macos")]
#[test]
fn a_non_bmp_key_is_not_read_as_a_function_key() {
    use crate::macos::input::keystroke_from_characters;

    let modifiers = gpui::Modifiers::default();
    let up = keystroke_from_characters("\u{1F700}", modifiers).expect("glyph key");
    assert_eq!(up.key, "\u{1F700}");
    let enter = keystroke_from_characters("\u{1000D}", modifiers).expect("glyph key");
    assert_eq!(enter.key, "\u{1000D}");
}

#[cfg(target_os = "macos")]
#[test]
fn a_mac_command_chord_becomes_a_gpui_keystroke() {
    use gpui::Modifiers;

    let modifiers = Modifiers {
        control: false,
        alt: true,
        shift: true,
        platform: true,
        function: false,
    };
    let key = crate::macos::input::key_from_parts("B", modifiers, u32::from('B'));
    assert_eq!(key.key, "b");
    assert_eq!(key.modifiers, modifiers);
    let bracket = crate::macos::input::key_from_parts("}", modifiers, u32::from('}'));
    assert_eq!(bracket.key, "]");
    let escape = crate::macos::input::key_from_parts("\u{1b}", Modifiers::default(), 0x1b);
    assert_eq!(escape.key, "escape");
}

#[cfg(target_os = "macos")]
#[test]
fn hiding_or_deactivating_a_focused_page_returns_an_unowned_keyboard_to_gpui() {
    use crate::macos::input::KeyboardOwner;

    assert!(KeyboardOwner::Page.release_returns_to_parent());
    assert!(KeyboardOwner::Window.release_returns_to_parent());
    assert!(!KeyboardOwner::OtherView.release_returns_to_parent());

    assert!(KeyboardOwner::Window.activation_returns_to_parent());
    assert!(!KeyboardOwner::Page.activation_returns_to_parent());
    assert!(!KeyboardOwner::OtherView.activation_returns_to_parent());
}

#[cfg(target_os = "macos")]
#[test]
fn function_keys_route_to_window_and_host_chords_consume_before_gpui_key_equivalents() {
    use crate::macos::keys::{PageKeyAction, page_key_down_action};
    use gpui::Modifiers;

    let plain = Modifiers::default();
    assert_eq!(
        page_key_down_action(plain, || panic!("plain typing must not hit host handler")),
        PageKeyAction::PassThrough
    );

    let arrow = Modifiers {
        function: true,
        ..Modifiers::default()
    };
    assert_eq!(
        page_key_down_action(arrow, || false),
        PageKeyAction::SendToWindow
    );
    assert_eq!(
        page_key_down_action(arrow, || true),
        PageKeyAction::Consumed
    );

    let cmd = Modifiers {
        platform: true,
        ..Modifiers::default()
    };
    assert_eq!(page_key_down_action(cmd, || true), PageKeyAction::Consumed);
    assert_eq!(
        page_key_down_action(cmd, || false),
        PageKeyAction::PassThrough
    );

    let cmd_arrow = Modifiers {
        platform: true,
        function: true,
        ..Modifiers::default()
    };
    assert_eq!(
        page_key_down_action(cmd_arrow, || false),
        PageKeyAction::PassThrough
    );
}
