use gpui::{AppContext as _, TestAppContext, point, px};
use kg_kit::base::actions::Cancel;

use super::{bounds_of, click, open, shows, wait_until};

#[gpui::test]
fn caller_focus_in_on_cancel_and_on_close_survives_dismissal(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    for close in [false, true] {
        let target = cx.update(|cx| cx.focus_handle());
        let caller = target.clone();
        cx.update_window(window, |_, window, cx| {
            let modal = crate::design::modal::Modal::new().title("Focus test");
            if close {
                modal
                    .on_close(move |window, cx| window.focus(&caller, cx))
                    .open(window, cx);
            } else {
                modal
                    .on_cancel(move |window, cx| {
                        window.focus(&caller, cx);
                        true
                    })
                    .open(window, cx);
            }
        })
        .unwrap();
        cx.run_until_parked();
        wait_until(cx, |cx| shows(cx, window, "modal-card"));
        cx.dispatch_action(window, Cancel);
        cx.run_until_parked();
        let focused = cx
            .update_window(window, |_, window, cx| window.focused(cx))
            .unwrap();
        assert_eq!(
            focused,
            Some(target),
            "caller focus was clobbered (on_close: {close})"
        );
    }
}

#[gpui::test]
fn a_backdrop_click_dismisses_but_a_card_click_does_not(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.update_window(window, |_, window, cx| {
        crate::design::modal::Modal::new()
            .title("Backdrop test")
            .backdrop_dismiss(true)
            .open(window, cx);
    })
    .unwrap();
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "modal-card"));
    click(cx, window, "modal-card");
    assert!(
        shows(cx, window, "modal-card"),
        "a card click dismissed the modal"
    );
    let scrim = bounds_of(cx, window, "modal-scrim");
    let at = point(scrim.origin.x + px(4.), scrim.origin.y + px(4.));
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::click_at(window, at, cx);
    })
    .unwrap();
    cx.run_until_parked();
    wait_until(cx, |cx| !shows(cx, window, "modal-card"));
}

#[gpui::test]
fn an_alert_modal_ignores_a_backdrop_click(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.update_window(window, |_, window, cx| {
        crate::design::modal::Modal::new()
            .title("Alert test")
            .open(window, cx);
    })
    .unwrap();
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "modal-card"));
    let scrim = bounds_of(cx, window, "modal-scrim");
    let at = point(scrim.origin.x + px(4.), scrim.origin.y + px(4.));
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::click_at(window, at, cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(
        shows(cx, window, "modal-card"),
        "a backdrop click dismissed an alert modal"
    );
}
