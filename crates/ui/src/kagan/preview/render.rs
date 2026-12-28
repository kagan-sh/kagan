use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, ClipboardItem, Context, ElementId, Image, ImageSource,
    InteractiveElement as _, IntoElement, ListHorizontalSizingBehavior, ObjectFit,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, UniformListScrollHandle, UniformListScrollState, Window, div, img, px,
    uniform_list,
};
use kg_domain::{PreviewImageFormat, PreviewKind};
use kg_kit::base::TextView;
use kg_kit::component::{ActiveTheme as _, IconName, h_flex, v_flex};

use crate::kagan::preview::state::{Content, Preview, Scripts};

use crate::design::{IconButton, SpaceScale as _, SpaceStep, fixed, geometry::review, space};
use crate::kagan::Kagan;
use crate::kagan::controls::control;
use crate::kagan::tabs::is_web;
use crate::theme::{TypeScale as _, radius, type_body, type_mono};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

impl Preview {
    pub(in crate::kagan) fn render(
        &self,
        window: &mut Window,
        cx: &mut Context<Kagan>,
    ) -> AnyElement {
        let (directory, name) = self
            .path
            .rsplit_once(['/', '\\'])
            .map_or(("", self.path.as_str()), |(directory, name)| {
                (directory, name)
            });
        let size = match &self.content {
            Some(Content::File(file)) => kg_core::human_size(file.bytes),
            #[cfg(feature = "desktop")]
            Some(Content::Prototype(text)) => kg_core::human_size(text.len() as u64),
            None => "—".to_owned(),
        };
        let path = self.path.clone();
        #[cfg(feature = "desktop")]
        let prototype = matches!(&self.content, Some(Content::Prototype(_)));
        #[cfg(not(feature = "desktop"))]
        let prototype = false;
        v_flex()
            .id("preview")
            .ui_container()
            .size_full()
            .min_h_0()
            .tab_stop(true)
            .track_focus(&self.focus)
            .child(
                h_flex()
                    .id("preview-header")
                    .ui_container()
                    .flex_none()
                    .items_center()
                    .gap_sm(cx)
                    .h(px(fixed::HEADER_HEIGHT))
                    .px_sm(cx)
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        h_flex()
                            .id("preview-name")
                            .flex_1()
                            .min_w_0()
                            .whitespace_nowrap()
                            .type_caption(cx)
                            .when(!directory.is_empty(), |title| {
                                title.child(
                                    div()
                                        .min_w_0()
                                        .text_ellipsis_start()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(format!("{directory}/")),
                                )
                            })
                            .child(
                                div()
                                    .flex_none()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(name.to_owned()),
                            )
                            .ui_container(),
                    )
                    .child(
                        div()
                            .id("preview-size")
                            .ui_observe_as(Facts {
                                role: Role::Label,
                                value: Some(size.clone().into()),
                                ..Facts::button("File size")
                            })
                            .flex_none()
                            .type_caption(cx)
                            .text_color(cx.theme().muted_foreground)
                            .child(size),
                    )
                    .when(matches!(&self.content, Some(Content::File(_))), |header| {
                        header.child(control(
                            "preview-copy",
                            Facts::button("Copy path"),
                            IconButton::new("preview-copy-button", IconName::Copy, "Copy path")
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(path.clone()));
                                })),
                        ))
                    })
                    .when(prototype, |header| header.child(self.scripts_control(cx))),
            )
            .child(self.body(window, cx))
            .into_any_element()
    }

    // A reply's page runs no script; the person's press here is the one way to let its own
    // inline script run, and the header then says so instead of offering the press again.
    fn scripts_control(&self, cx: &mut Context<Kagan>) -> AnyElement {
        if self.scripts == Scripts::Run {
            return div()
                .id("preview-runs-script")
                .ui_observe_as(Facts::label("Runs script", "Runs script"))
                .flex_none()
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .child("Runs script")
                .into_any_element();
        }
        crate::design::Button::quiet("preview-run-scripts", "Run scripts")
            .focus(&self.scripts_focus)
            .on_click(cx.listener(|kagan, _, _, cx| kagan.run_preview_scripts(cx)))
            .into_any_element()
    }

    fn body(&self, window: &mut Window, cx: &mut Context<Kagan>) -> AnyElement {
        #[cfg(not(feature = "desktop"))]
        let _ = &window;
        if let Some(notice) = &self.notice {
            return sentence("preview-notice", notice.clone(), cx);
        }
        let Some(content) = self.content.as_ref() else {
            let text = if self.loading {
                "Reading…"
            } else {
                "No file."
            };
            return sentence("preview-loading", text.into(), cx);
        };
        #[cfg(feature = "desktop")]
        let file = match content {
            Content::Prototype(text) => {
                return crate::kagan::chat::prototype::panel(text, self.scripts, window, cx);
            }
            Content::File(file) => file,
        };
        #[cfg(not(feature = "desktop"))]
        let Content::File(file) = content;
        #[cfg(not(feature = "desktop"))]
        let _ = (self.scripts, window);
        let note = kg_core::preview_note(&file.kind);
        let content = match &file.kind {
            PreviewKind::Unavailable { reason } => {
                sentence("preview-notice", reason.clone().into(), cx)
            }
            PreviewKind::Text { text, .. } => plain_text(text, self, cx),
            PreviewKind::Markdown { text, .. } => markdown(text, cx),
            PreviewKind::Csv { rows, .. } => csv(rows, cx),
            PreviewKind::Image {
                format,
                width,
                height,
            } => image_body(self.image.clone(), *format, *width, *height, file.bytes, cx),
        };
        with_note(content, note, cx)
    }
}

fn with_note(content: AnyElement, note: Option<String>, cx: &mut Context<Kagan>) -> AnyElement {
    match note {
        Some(note) => v_flex()
            .id("preview-body")
            .flex_1()
            .min_h_0()
            .child(content)
            .child(sentence("preview-cut", note.into(), cx))
            .into_any_element(),
        None => content,
    }
}

fn sentence(id: &'static str, text: SharedString, cx: &mut Context<Kagan>) -> AnyElement {
    div()
        .id(id)
        .ui_observe_as(Facts {
            role: Role::Label,
            value: Some(text.clone()),
            ..Facts::button("Preview notice")
        })
        .type_caption(cx)
        .text_color(cx.theme().muted_foreground)
        .p(px(space(SpaceStep::Md, cx)))
        .child(text)
        .into_any_element()
}

struct CachedLines {
    source: String,
    lines: Rc<Vec<SharedString>>,
    widest: Option<usize>,
}

thread_local! {
    static TEXT_LINES: RefCell<Option<(usize, CachedLines)>> = const { RefCell::new(None) };
}

fn text_lines(key: usize, text: &str) -> (Rc<Vec<SharedString>>, Option<usize>) {
    TEXT_LINES.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some((stored, cached)) = cache.as_ref()
            && *stored == key
            && cached.source == text
        {
            return (cached.lines.clone(), cached.widest);
        }
        let lines: Vec<SharedString> = text
            .lines()
            .map(|line| SharedString::from(line.to_owned()))
            .collect();
        let widest = lines
            .iter()
            .enumerate()
            .max_by_key(|(_, line)| crate::theme::mono_columns(line))
            .map(|(index, _)| index);
        let lines = Rc::new(lines);
        *cache = Some((
            key,
            CachedLines {
                source: text.to_owned(),
                lines: lines.clone(),
                widest,
            },
        ));
        (lines, widest)
    })
}

fn list_scroll(handle: &gpui::ScrollHandle) -> UniformListScrollHandle {
    UniformListScrollHandle(Rc::new(RefCell::new(UniformListScrollState {
        base_handle: handle.clone(),
        ..UniformListScrollState::default()
    })))
}

fn plain_text(text: &str, preview: &Preview, cx: &mut Context<Kagan>) -> AnyElement {
    let fade_w = px(review::LINE_FADE_WIDTH);
    let (lines, widest) = text_lines(std::ptr::from_ref(preview) as usize, text);
    let scroll = preview.scroll.clone();
    let list_scroll = list_scroll(&preview.scroll);
    let row_height = gpui::rems(review::ROW_HEIGHT_REMS);
    let list = uniform_list(
        "preview-text-rows",
        lines.len(),
        move |range, _window, cx| {
            let edge = scroll.bounds().size.width - scroll.offset().x;
            range
                .map(|index| {
                    let line = &lines[index];
                    let width = gpui::px(crate::theme::mono_width(
                        crate::theme::mono_columns(line),
                        cx,
                    ));
                    let fade = (edge > fade_w && width > edge).then(|| {
                        div()
                            .id(ElementId::Name(format!("preview-fade-{index}").into()))
                            .ui_container()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left(edge - fade_w)
                            .w(fade_w)
                            .bg(gpui::linear_gradient(
                                90.,
                                gpui::linear_color_stop(cx.theme().background.opacity(0.), 0.),
                                gpui::linear_color_stop(cx.theme().background, 1.),
                            ))
                            .into_any_element()
                    });
                    div()
                        .relative()
                        .h(row_height)
                        .child(div().child(line.clone()))
                        .children(fade)
                        .into_any_element()
                })
                .collect::<Vec<_>>()
        },
    )
    .with_width_from_item(widest)
    .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
    .track_scroll(&list_scroll)
    .font_family(cx.theme().mono_font_family.clone())
    .text_size(px(type_mono(cx)))
    .whitespace_nowrap()
    .p(px(space(SpaceStep::Sm, cx)))
    .ui_container()
    .size_full();
    v_flex()
        .id("preview-text")
        .flex_1()
        .min_h_0()
        .child(list)
        .into_any_element()
}

fn markdown(text: &str, cx: &mut Context<Kagan>) -> AnyElement {
    v_flex()
        .id("preview-markdown")
        .flex_1()
        .min_h_0()
        .child(
            div()
                .id("preview-markdown-rows")
                .ui_container()
                .size_full()
                .overflow_y_scroll()
                .p(px(space(SpaceStep::Md, cx)))
                .child(
                    TextView::markdown("preview-markdown-text", text.to_owned())
                        .selectable(true)
                        .scrollable(false)
                        .image_source(document_image)
                        .on_link_click(|url, event, _, cx| {
                            if event.is_secondary() {
                                return false;
                            }
                            if let Some(url) = web_link(url) {
                                cx.open_url(url);
                            }
                            false
                        }),
                ),
        )
        .into_any_element()
}

fn document_image(_: &gpui::SharedUri) -> ImageSource {
    ImageSource::Image(Arc::new(Image::empty()))
}

fn web_link(url: &str) -> Option<&str> {
    is_web(url).then_some(url)
}

#[derive(Clone, Copy)]
enum CsvRowKind {
    Header,
    Body { index: usize, divider: bool },
}

fn csv_row(cells: &[String], columns: usize, kind: CsvRowKind, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (header, row_index, divider, id) = match kind {
        CsvRowKind::Header => (true, 1, false, ElementId::Name("preview-csv-header".into())),
        CsvRowKind::Body { index, divider } => (
            false,
            index + 2,
            divider,
            ElementId::Name(format!("preview-csv-row-{index}").into()),
        ),
    };
    let mut row = h_flex()
        .id(id)
        .role(Role::Row)
        .aria_row_index(row_index)
        .w_full()
        .items_center();
    if header {
        row = row
            .bg(theme.table_head)
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .border_b_1()
            .border_color(theme.table_row_border);
    } else if divider {
        row = row.border_b_1().border_color(theme.table_row_border);
    }
    row.children(
        (0..columns)
            .map(|column| {
                let text = cells.get(column).map_or("", String::as_str);
                let cell_id = match kind {
                    CsvRowKind::Header => {
                        ElementId::Name(format!("preview-csv-head-{column}").into())
                    }
                    CsvRowKind::Body { index, .. } => {
                        ElementId::Name(format!("preview-csv-cell-{index}-{column}").into())
                    }
                };
                div()
                    .id(cell_id)
                    .role(if header {
                        Role::ColumnHeader
                    } else {
                        Role::Cell
                    })
                    .aria_column_index(column + 1)
                    .flex_1()
                    .min_w(px(space(SpaceStep::Lg, cx) * 4.))
                    .px(px(space(SpaceStep::Sm, cx)))
                    .py(px(space(SpaceStep::Xs, cx)))
                    .text_color(if header {
                        theme.table_head_foreground
                    } else {
                        theme.foreground
                    })
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(text.to_owned())
                    .ui_container()
            })
            .collect::<Vec<_>>(),
    )
    .ui_container()
    .into_any_element()
}

fn csv(rows: &[Vec<String>], cx: &mut Context<Kagan>) -> AnyElement {
    let columns = rows.iter().map(Vec::len).max().unwrap_or_default().max(1);
    let table = v_flex()
        .id("preview-csv-grid")
        .role(Role::Table)
        .aria_label("CSV preview")
        .min_w_full()
        .text_size(px(type_body(cx)))
        .rounded(px(radius(cx)))
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().table)
        .overflow_hidden()
        .when_some(rows.first(), |table, header| {
            table.child(csv_row(header, columns, CsvRowKind::Header, cx))
        })
        .children(rows.iter().skip(1).enumerate().map(|(index, row)| {
            csv_row(
                row,
                columns,
                CsvRowKind::Body {
                    index,
                    divider: index + 1 < rows.len() - 1,
                },
                cx,
            )
        }));
    v_flex()
        .id("preview-csv")
        .flex_1()
        .min_h_0()
        .gap_sm(cx)
        .child(
            div()
                .id("preview-csv-table")
                .ui_container()
                .w_full()
                .min_w_0()
                .flex_1()
                .min_h_0()
                .p(px(space(SpaceStep::Sm, cx)))
                .overflow_scroll()
                .child(table),
        )
        .into_any_element()
}

fn image_body(
    image: Option<Arc<Image>>,
    format: PreviewImageFormat,
    width: u32,
    height: u32,
    bytes: u64,
    cx: &mut Context<Kagan>,
) -> AnyElement {
    let caption = format!(
        "{width}×{height} · {} {}",
        format.name(),
        kg_core::human_size(bytes)
    );
    let picture = image.map_or_else(
        || sentence("preview-image-loading", "Reading the image…".into(), cx),
        |image| {
            div()
                .id("preview-image")
                .ui_container()
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_hidden()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    img(ImageSource::Image(image))
                        .size_full()
                        .object_fit(ObjectFit::ScaleDown),
                )
                .into_any_element()
        },
    );
    v_flex()
        .id("preview-picture")
        .flex_1()
        .min_h_0()
        .gap_sm(cx)
        .p(px(space(SpaceStep::Sm, cx)))
        .child(picture)
        .child(
            div()
                .id("preview-image-caption")
                .ui_observe_as(Facts {
                    role: Role::Label,
                    value: Some(caption.clone().into()),
                    ..Facts::button("Image size")
                })
                .flex_none()
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .child(caption),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests;
