use gpui::{Font, Hsla, SharedString, TextRun, Window, px};

pub(crate) fn text_width(
    text: &str,
    family: &SharedString,
    size: f32,
    weight: gpui::FontWeight,
    window: &mut Window,
) -> f32 {
    let run = TextRun {
        len: text.len(),
        font: Font {
            family: family.clone(),
            weight,
            ..Default::default()
        },
        color: Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_line(SharedString::from(text), px(size), &[run], None)
        .width()
        .as_f32()
}
