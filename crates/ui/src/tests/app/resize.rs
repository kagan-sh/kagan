use gpui_kit::{AppContext as _, TestAppContext, px};
use kg_core::Workspace;
use kg_domain::{Op, OpError, OpResult, UI_RESIZE_VISIBLE, UiOp};

use crate::presentation::{Presentation, set_presentation};
use crate::tests::kagan::{open, open_then};

fn ui(cx: &mut TestAppContext, op: UiOp) -> Result<OpResult, OpError> {
    let task = cx.update(|cx| Workspace::dispatch(Op::Ui(op), cx));
    cx.foreground_executor().block_test(task)
}

fn resize() -> UiOp {
    UiOp::Resize {
        width: 800,
        height: 600,
        window: 0,
    }
}

#[gpui_kit::test]
fn a_resize_is_refused_on_a_window_a_person_sees(cx: &mut TestAppContext) {
    let (_kagan, _window, _data) = open(cx);
    assert_eq!(
        ui(cx, resize()),
        Err(OpError::Invalid(UI_RESIZE_VISIBLE.into()))
    );
}

#[gpui_kit::test]
fn a_resize_narrows_an_offscreen_window(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_then(cx, |cx| {
        set_presentation(cx, Presentation::Offscreen);
    });
    assert_eq!(ui(cx, resize()), Ok(OpResult::Done));
    cx.run_until_parked();
    let size = cx
        .update_window(window, |_, window, _| window.bounds().size)
        .unwrap();
    assert_eq!(size.width, px(800.), "the window keeps the width asked for");
    assert_eq!(
        size.height,
        px(600.),
        "the window keeps the height asked for"
    );
}
