use super::no_window_message;
use crate::ui_driver::crop::{ClientCrop, WindowRect, client_crop};

#[test]
fn a_missing_window_says_how_to_get_one() {
    assert_eq!(no_window_message(0, 0), "no window yet: run kg open");
    assert_eq!(
        no_window_message(1, 1),
        "no window 1; the open windows are numbered 0 to 0"
    );
}

#[test]
fn the_windows_capture_crops_to_the_client_area() {
    let framed = client_crop(
        WindowRect {
            left: 100,
            top: 200,
            right: 900,
            bottom: 800,
        },
        (108, 231),
        (784, 538),
    );
    assert_eq!(
        framed,
        Some(ClientCrop {
            x: 8,
            y: 31,
            width: 784,
            height: 538,
        })
    );
    let borderless = client_crop(
        WindowRect {
            left: 0,
            top: 0,
            right: 320,
            bottom: 200,
        },
        (0, 0),
        (320, 200),
    );
    assert_eq!(
        borderless,
        Some(ClientCrop {
            x: 0,
            y: 0,
            width: 320,
            height: 200,
        })
    );
    assert_eq!(
        client_crop(
            WindowRect {
                left: 100,
                top: 200,
                right: 900,
                bottom: 800,
            },
            (108, 231),
            (800, 538),
        ),
        None
    );
}
