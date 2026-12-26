use std::cell::RefCell;

use gpui::{Font, FontWeight, Hsla, SharedString, TextRun, Window, px};

const CACHE_LIMIT: usize = 256;

type WidthKey = (SharedString, u32, FontWeight, SharedString);

thread_local! {
    static WIDTHS: RefCell<Vec<(WidthKey, f32)>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn text_width(
    text: &str,
    family: &SharedString,
    size: f32,
    weight: FontWeight,
    window: &mut Window,
) -> f32 {
    let bits = size.to_bits();
    if let Some(width) = WIDTHS.with(|cache| {
        cache
            .borrow()
            .iter()
            .find(|((seen_family, seen_size, seen_weight, seen_text), _)| {
                *seen_family == *family
                    && *seen_size == bits
                    && *seen_weight == weight
                    && seen_text.as_ref() == text
            })
            .map(|(_, width)| *width)
    }) {
        return width;
    }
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
    let width = window
        .text_system()
        .shape_line(SharedString::from(text), px(size), &[run], None)
        .width()
        .as_f32();
    WIDTHS.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() >= CACHE_LIMIT {
            cache.remove(0);
        }
        cache.push((
            (family.clone(), bits, weight, SharedString::from(text)),
            width,
        ));
    });
    width
}
