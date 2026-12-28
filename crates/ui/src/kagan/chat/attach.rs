#![expect(
    clippy::disallowed_methods,
    reason = "temporary W0-B allowlist: UI filesystem and process call sites are cleaned up in W5"
)]
use crate::kagan::actions::CHAT_MENU;
use crate::kagan::chat::part::model::Staged;
use crate::kagan::chat::view::{ActivePopover, ChatView, ComposerMenu, PickComposerRow};
use crate::kagan::main_window;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    Anchor, AnyElement, App, AppContext as _, ClipboardEntry, Context, ElementId, ExternalPaths,
    FocusHandle, Focusable as _, Image, ImageFormat, ImageSource, InteractiveElement as _,
    IntoElement, KeyDownEvent, ParentElement as _, PathPromptOptions, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, WeakEntity, Window, div, img,
    px, relative,
};
use kg_domain::{ATTACHMENT_LIMIT, ATTACHMENT_MAX_BYTES, Attachment};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::popover::Popover;
use kg_kit::component::tooltip::Tooltip;
use kg_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use kg_kit::icons::IconName;

use crate::design::popover::PopoverTrigger;
use crate::design::{
    self, SpaceStep, control_height, fixed, geometry::composer as geo, note::ComposerNote, radius,
    space,
};
use crate::kagan::chat::chip::interactive_chip;
use crate::kagan::chat::composer::state::Shown;
use crate::kagan::controls::reported;
use crate::theme::{TypeScale as _, row_height};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

impl std::fmt::Debug for Staged {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Staged")
            .field("attachment", &self.attachment)
            .field("has_image", &self.image.is_some())
            .field("size", &self.size)
            .finish()
    }
}

impl Staged {
    pub(super) fn new(attachment: Attachment) -> Self {
        let (image, size) = match &attachment {
            Attachment::Image {
                data, uri, size, ..
            } if data.is_empty() => {
                let image = uri
                    .as_deref()
                    .filter(|path| !path.trim().is_empty())
                    .map(|path| {
                        ImageSource::Resource(gpui::Resource::Path(Arc::from(PathBuf::from(path))))
                    });
                (image, *size)
            }
            Attachment::Image { data, size, .. } => {
                let bytes = kg_domain::base64::decode(data).ok();
                let size = bytes.as_ref().map_or_else(
                    || {
                        if *size > 0 {
                            *size
                        } else {
                            data.len() as u64 * 3 / 4
                        }
                    },
                    |bytes| bytes.len() as u64,
                );
                let image = match (image_format(&attachment), bytes) {
                    (Some(format), Some(bytes)) => Some(ImageSource::Image(Arc::new(
                        Image::from_bytes(format, bytes),
                    ))),
                    _ => None,
                };
                (image, size)
            }
            Attachment::File { size, .. } => (None, *size),
            Attachment::Mention { .. } => (None, 0),
        };
        Self {
            attachment,
            image,
            size,
        }
    }

    pub(super) fn with_image(attachment: Attachment, image: Arc<Image>) -> Self {
        let size = image.bytes.len() as u64;
        Self {
            attachment,
            image: Some(ImageSource::Image(image)),
            size,
        }
    }

    fn name(&self) -> SharedString {
        self.attachment.name().to_owned().into()
    }

    fn path(&self) -> Option<&str> {
        match &self.attachment {
            Attachment::Image { uri, .. } => uri.as_deref(),
            Attachment::File { uri, .. } => Some(uri),
            Attachment::Mention { .. } => None,
        }
    }

    fn video(&self) -> bool {
        matches!(&self.attachment, Attachment::File { mime_type: Some(mime), .. }
            if mime.starts_with("video/"))
    }
}

pub(super) fn plus(
    view: &mut ChatView,
    shown: &Shown,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> Option<AnyElement> {
    if shown.archived {
        return None;
    }
    let focus = crate::design::tab_stop(window, cx, "chat-attach-focus");
    let item_focus = crate::design::tab_stop(window, cx, "chat-attach-files-focus");
    let open = matches!(
        view.popover,
        Some(ActivePopover::Composer(ComposerMenu::Attach))
    );
    let weak = cx.weak_entity();
    let opened = weak.clone();
    let closed = weak.clone();
    let escaped = weak.clone();
    let escape_focus = focus.clone();
    let content_item = item_focus.clone();
    let content_chip = focus.clone();
    let button = design::IconButton::new("chat-attach-button", IconName::Plus, "Add files")
        .tooltip("Add files")
        .focus(&focus);
    Some(
        reported(
            "chat-attach",
            Facts {
                focus: Some(focus),
                ..Facts::button("Add files")
            },
            div()
                .capture_key_down(move |event: &KeyDownEvent, window, cx| {
                    if open && event.keystroke.key == "escape" {
                        _ = escaped.update(cx, ChatView::close_composer_menu);
                        window.focus(&escape_focus, cx);
                        cx.stop_propagation();
                    }
                })
                .child(
                    Popover::new("chat-attach-popover")
                        .anchor(Anchor::BottomLeft)
                        .appearance(false)
                        .open(open)
                        .on_open_change(move |open, window, cx| {
                            if *open {
                                _ = opened.update(cx, |this, cx| {
                                    this.open_composer_menu(ComposerMenu::Attach, cx);
                                });
                                window.focus(&item_focus, cx);
                            } else {
                                _ = closed.update(cx, ChatView::close_composer_menu);
                            }
                        })
                        .trigger(PopoverTrigger(button))
                        .content(move |_, _window, cx| {
                            weak.update(cx, |_, cx| {
                                attach_menu(&weak, &content_item, &content_chip, cx)
                            })
                            .unwrap_or_else(|_| div().into_any_element())
                        }),
                ),
        )
        .into_any_element(),
    )
}

fn pick_attachments(weak: &WeakEntity<ChatView>, window: &mut Window, cx: &mut App) {
    _ = weak.update(cx, |this, cx| {
        this.close_composer_menu(cx);
        this.pick_attachments(window, cx);
    });
}

fn attach_menu(
    weak: &WeakEntity<ChatView>,
    row: &FocusHandle,
    chip: &FocusHandle,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let keys = weak.clone();
    let keys_chip = chip.clone();
    let action_weak = weak.clone();
    let picked = weak.clone();
    let focus = row.clone();
    let muted = cx.theme().muted_foreground;
    let item = interactive_chip("chat-attach-files-button", &focus, cx)
        .w_full()
        .h(px(design::ROW_TWO_LINE))
        .px(px(space(SpaceStep::Sm, cx)))
        .gap(px(space(SpaceStep::Sm, cx)))
        .rounded(px(radius(cx)))
        .hover(|row| row.bg(cx.theme().list_hover))
        .on_click(move |_, window, cx| pick_attachments(&picked, window, cx))
        .child(Icon::new(IconName::Paperclip).xsmall())
        .child(
            v_flex()
                .min_w_0()
                .flex_1()
                .line_height(relative(1.2))
                .child(
                    div()
                        .id("chat-attach-files-name")
                        .ui_container()
                        .child("Attach files"),
                )
                .child(
                    div()
                        .id("chat-attach-files-note")
                        .ui_container()
                        .type_caption(cx)
                        .text_color(muted)
                        .child(format!(
                            "Up to {ATTACHMENT_LIMIT} files, {} MB each",
                            ATTACHMENT_MAX_BYTES >> 20
                        )),
                ),
        );
    design::popover::card(
        "chat-attach-menu",
        design::popover::Width::At(design::popover::NARROW),
        cx,
    )
    .key_context(CHAT_MENU)
    .on_action(move |_: &PickComposerRow, window, cx| {
        cx.stop_propagation();
        pick_attachments(&action_weak, window, cx);
    })
    .capture_key_down(move |event: &KeyDownEvent, window, cx| {
        if matches!(event.keystroke.key.as_str(), "tab" | "escape") {
            _ = keys.update(cx, ChatView::close_composer_menu);
            window.focus(&keys_chip, cx);
            cx.stop_propagation();
        }
    })
    .child(reported(
        "chat-attach-files",
        Facts {
            role: Role::MenuItem,
            focus: Some(focus),
            ..Facts::button("Attach files")
        },
        item,
    ))
    .ui_container()
    .into_any_element()
}

pub(super) fn row(
    view: &mut ChatView,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> Option<AnyElement> {
    if view.attachments.is_empty() {
        return None;
    }
    let mut list = h_flex()
        .id("chat-attachments")
        .ui_container()
        .w_full()
        .flex_wrap()
        .gap(px(space(SpaceStep::Sm, cx)))
        .pb(px(space(SpaceStep::Sm, cx)));
    for (index, staged) in view.attachments.iter().enumerate() {
        list = list.child(staged_card(staged, Some(index), window, cx));
    }
    Some(list.into_any_element())
}

fn staged_card(
    staged: &Staged,
    remove: Option<usize>,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let id = remove.map_or_else(
        || format!("chat-attachment-{}", staged.name()),
        |index| format!("chat-attach-item-{index}"),
    );
    let name = staged.name();
    let size = kg_core::human_size(staged.size);
    let facts = Facts::label(name.clone(), format!("{name}, {size}"));
    let card = card_body(
        staged,
        &name,
        &id,
        &format!("{name} · {size}"),
        None,
        facts,
        cx,
    );
    let Some(index) = remove else {
        return card.into_any_element();
    };
    let remove_id = format!("chat-attach-remove-{index}");
    let focus = crate::design::tab_stop(window, cx, format!("{remove_id}-focus"));
    let tip = format!("Remove {name}");
    // Video's play mark sits at center, so the remove control uses a compact 20pt chip at the corner.
    let (mark, inset) = if staged.video() {
        let mark = interactive_chip(
            ElementId::Name(format!("{remove_id}-button").into()),
            &focus,
            cx,
        )
        .size(px(fixed::PILL))
        .justify_center()
        .rounded_full()
        .hover(|button| button.bg(cx.theme().list_hover))
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .on_click(cx.listener(move |this, _, _, cx| this.remove_attachment(index, cx)))
        .child(Icon::new(IconName::X).xsmall())
        .into_any_element();
        (mark, -space(SpaceStep::Xs, cx))
    } else {
        let mark = design::IconButton::new(
            format!("{remove_id}-button"),
            IconName::X,
            format!("Remove {name}"),
        )
        .tooltip(tip)
        .focus(&focus)
        .on_click(cx.listener(move |this, _, _, cx| this.remove_attachment(index, cx)))
        .into_any_element();
        (mark, space(SpaceStep::Xs, cx))
    };
    let chip = div()
        .absolute()
        .top(px(inset))
        .right(px(inset))
        .rounded_full()
        .bg(cx.theme().background)
        .child(reported(
            remove_id,
            Facts {
                focus: Some(focus),
                ..Facts::button(format!("Remove {name}"))
            },
            mark,
        ));
    if staged.video() {
        return div().relative().child(card).child(chip).into_any_element();
    }
    card.child(chip).into_any_element()
}

// Click fires inside window's update, so it reads the front entity rather than reopening.
fn preview_file(path: String, window: &mut Window, cx: &mut App) {
    let Some((_, kagan)) = main_window::front(cx) else {
        return;
    };
    kagan.update(cx, |kagan, cx| {
        kagan.show_preview(None, path, window, cx);
    });
}

fn tile_height(cx: &App) -> f32 {
    row_height(cx) * 2.
}

fn tile_width(cx: &App) -> f32 {
    tile_height(cx) + space(SpaceStep::Lg, cx)
}

fn file_height(cx: &App) -> f32 {
    control_height(cx) + space(SpaceStep::Lg, cx)
}

type Card = crate::ui_registry::Observed<gpui::Stateful<gpui::Div>>;

fn card_body(
    staged: &Staged,
    name: &str,
    id: &str,
    tip: &str,
    open: Option<String>,
    facts: Facts,
    cx: &App,
) -> Card {
    let size = kg_core::human_size(staged.size);
    if let Some(image) = &staged.image {
        return image_card(image, id, tip, open, facts, cx);
    }
    if staged.video() {
        return video_card(name, &size, id, tip, open, facts, cx);
    }
    file_card(name, &size, id, tip, open, facts, cx)
}

fn tile(id: &str, cx: &App) -> gpui::Stateful<gpui::Div> {
    div()
        .id(ElementId::Name(id.into()))
        .relative()
        .w(px(tile_width(cx)))
        .h(px(tile_height(cx)))
        .rounded(cx.theme().radius)
        .overflow_hidden()
        .border_1()
        .border_color(cx.theme().border)
}

fn with_preview(
    card: gpui::Stateful<gpui::Div>,
    tip: String,
    open: Option<String>,
    facts: Facts,
) -> Card {
    card.when_some(open, |card, path| {
        card.cursor_pointer()
            .on_click(move |_, window, cx| preview_file(path.clone(), window, cx))
    })
    .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
    .ui_observe_as(facts)
}

fn image_card(
    image: &ImageSource,
    id: &str,
    tip: &str,
    open: Option<String>,
    facts: Facts,
    cx: &App,
) -> Card {
    with_preview(tile(id, cx), tip.to_owned(), open, facts).child(
        img(image.clone())
            .size_full()
            .object_fit(gpui::ObjectFit::Cover),
    )
}

// Kagan has no video decoder, so a video gets the tile place with a play mark and its name and
// size, rather than a frame it cannot draw.
fn video_card(
    name: &str,
    size: &str,
    id: &str,
    tip: &str,
    open: Option<String>,
    facts: Facts,
    cx: &App,
) -> Card {
    with_preview(
        tile(id, cx).bg(cx.theme().secondary),
        tip.to_owned(),
        open,
        facts,
    )
    .child(
        v_flex()
            .size_full()
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .id(ElementId::Name(format!("{id}-play").into()))
                            .ui_container()
                            .child(
                                Icon::new(IconName::Play)
                                    .small()
                                    .text_color(cx.theme().muted_foreground),
                            ),
                    ),
            )
            .child(
                div()
                    .id(ElementId::Name(format!("{id}-name").into()))
                    .ui_container()
                    .w_full()
                    .px(px(space(SpaceStep::Xs, cx)))
                    .bg(cx.theme().background)
                    .line_height(relative(1.2))
                    .child(
                        div()
                            .min_w_0()
                            .type_caption(cx)
                            .text_color(cx.theme().foreground)
                            .text_ellipsis()
                            .child(name.to_owned()),
                    )
                    .child(
                        div()
                            .type_caption(cx)
                            .text_color(cx.theme().muted_foreground)
                            .child(size.to_owned()),
                    ),
            ),
    )
}

fn file_card(
    name: &str,
    size: &str,
    id: &str,
    tip: &str,
    open: Option<String>,
    facts: Facts,
    cx: &App,
) -> Card {
    let card = h_flex()
        .id(ElementId::Name(id.into()))
        .relative()
        .h(px(file_height(cx)))
        .min_w(px(geo::FILE_CARD_MIN))
        .max_w(px(geo::FILE_CARD_MAX))
        .gap(px(space(SpaceStep::Sm, cx)))
        .px(px(space(SpaceStep::Sm, cx)))
        // The x is drawn over the card's corner; this keeps the name out from under it.
        .pr(px(control_height(cx) + space(SpaceStep::Xs, cx)))
        .items_center()
        .rounded(cx.theme().radius)
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().secondary);
    with_preview(card, tip.to_owned(), open, facts)
        .child(
            Icon::new(IconName::File)
                .small()
                .text_color(cx.theme().muted_foreground),
        )
        .child(
            v_flex()
                .id(ElementId::Name(format!("{id}-name").into()))
                .ui_container()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .min_w_0()
                        .text_ellipsis()
                        .type_caption(cx)
                        .child(name.to_owned()),
                )
                .child(
                    div()
                        .type_caption(cx)
                        .text_color(cx.theme().muted_foreground)
                        .child(size.to_owned()),
                ),
        )
}

pub(super) fn sent(attachments: &[&Staged], cx: &mut App) -> Option<AnyElement> {
    if attachments.is_empty() {
        return None;
    }
    let total = attachments.len();
    let mut list = h_flex().flex_wrap().gap(px(space(SpaceStep::Sm, cx)));
    for (index, staged) in attachments.iter().enumerate() {
        let name = staged.name();
        let size = kg_core::human_size(staged.size);
        let path = staged.path().map(str::to_owned);
        let id = format!("chat-message-attachment-{index}-{name}");
        let spoken = if total > 1 {
            format!("{name}, {size}, {} of {total}", index + 1)
        } else {
            format!("{name}, {size}")
        };
        let tip = if total > 1 {
            format!("{name} · {size} · {} of {total}", index + 1)
        } else {
            format!("{name} · {size}")
        };
        let facts = Facts {
            hint: path.as_ref().map(|_| "Opens in Preview".into()),
            ..Facts::button(spoken)
        };
        let card = card_body(staged, &name, &id, &tip, path, facts, cx);
        list = list.child(card);
    }
    Some(list.into_any_element())
}

impl ChatView {
    pub(super) fn pick_attachments(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.notice = None;
        cx.notify();
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Attach files".into()),
        });
        let handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            _ = cx.update_window(handle, |_, window, cx| {
                _ = this.update(cx, |this, cx| {
                    this.attach_paths(paths, window, cx);
                });
            });
        })
        .detach();
    }

    pub(crate) fn attach_paths(
        &mut self,
        paths: Vec<PathBuf>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let remaining = ATTACHMENT_LIMIT.saturating_sub(self.attachments.len());
        if remaining == 0 {
            self.notice = Some(ComposerNote::needs(format!(
                "A message carries up to {ATTACHMENT_LIMIT} files."
            )));
            cx.notify();
            return;
        }
        self.notice = None;
        cx.notify();
        let read = cx.background_spawn(async move {
            let mut staged = Vec::new();
            let mut refused = None;
            for path in paths {
                if staged.len() == remaining {
                    refused = Some(format!("A message carries up to {ATTACHMENT_LIMIT} files."));
                    break;
                }
                match stage(&path) {
                    Ok(item) => staged.push(item),
                    Err(reason) => refused = Some(reason),
                }
            }
            (staged, refused)
        });
        cx.spawn(async move |this, cx| {
            let (staged, refused) = read.await;
            _ = this.update(cx, |this, cx| {
                let mut added = false;
                let mut refused = refused;
                for item in staged {
                    if this.attachments.len() >= ATTACHMENT_LIMIT {
                        refused =
                            Some(format!("A message carries up to {ATTACHMENT_LIMIT} files."));
                        break;
                    }
                    this.attachments.push(Staged::new(item));
                    added = true;
                }
                this.notice = refused.map(ComposerNote::needs);
                if added {
                    this.keep_draft(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn attach_image(&mut self, image: &Image, cx: &mut Context<Self>) {
        if self.attachments.len() >= ATTACHMENT_LIMIT {
            self.notice = Some(ComposerNote::needs(format!(
                "A message carries up to {ATTACHMENT_LIMIT} files."
            )));
            cx.notify();
            return;
        }
        let size = image.bytes.len() as u64;
        if size > ATTACHMENT_MAX_BYTES {
            self.notice = Some(ComposerNote::needs(format!(
                "Pasted image is {}; the limit is {} MB per file.",
                kg_core::human_size(size),
                ATTACHMENT_MAX_BYTES >> 20
            )));
            cx.notify();
            return;
        }
        let extension = match image.format {
            ImageFormat::Jpeg => "jpg",
            ImageFormat::Gif => "gif",
            ImageFormat::Webp => "webp",
            ImageFormat::Bmp => "bmp",
            ImageFormat::Svg => "svg",
            ImageFormat::Tiff => "tiff",
            ImageFormat::Ico => "ico",
            ImageFormat::Pnm => "pnm",
            ImageFormat::Png => "png",
        };
        let mime = mime_of(image.format);
        let attachment = Attachment::Image {
            name: format!("Pasted image.{extension}"),
            mime_type: mime.into(),
            data: kg_domain::base64::encode(&image.bytes),
            uri: None,
            size,
        };
        self.attachments
            .push(Staged::with_image(attachment, Arc::new(image.clone())));
        self.notice = None;
        self.keep_draft(cx);
        cx.notify();
    }

    pub(super) fn remove_attachment(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.attachments.len() {
            self.attachments.remove(index);
            self.notice = None;
            self.keep_draft(cx);
            cx.notify();
        }
    }

    // Run before textarea paste so files, images and thread ids land where they belong.
    pub(super) fn paste_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(clipboard) = cx.read_from_clipboard() else {
            return;
        };
        let (mut paths, mut images, mut strings) = (Vec::new(), Vec::new(), Vec::new());
        for entry in clipboard.entries {
            match entry {
                ClipboardEntry::ExternalPaths(files) => paths.extend(files.paths().iter().cloned()),
                ClipboardEntry::Image(image) => images.push(image),
                ClipboardEntry::String(text) => strings.push(text),
            }
        }
        if paths.is_empty() && images.is_empty() {
            if let [only] = strings.as_slice() {
                if let Some(id) = super::refs::parse_thread_ref(&only.text)
                    && super::refs::exists(&id, cx)
                {
                    self.push_thread_ref(id, cx);
                    window.focus(&self.prompt.read(cx).focus_handle(cx), cx);
                    cx.stop_propagation();
                    return;
                }
                let pasted = parse_pasted_paths(&only.text);
                if !pasted.is_empty() {
                    self.attach_paths(pasted, window, cx);
                    cx.stop_propagation();
                }
            }
            return;
        }
        for image in &images {
            self.attach_image(image, cx);
        }
        if !paths.is_empty() {
            self.attach_paths(paths, window, cx);
        }
        cx.stop_propagation();
    }

    pub(super) fn attachments(&self) -> Vec<Attachment> {
        self.attachments
            .iter()
            .map(|staged| staged.attachment.clone())
            .collect()
    }

    pub(super) fn clear_attachments(&mut self, cx: &mut Context<Self>) {
        self.attachments.clear();
        self.keep_draft(cx);
    }

    fn keep_draft(&mut self, cx: &mut Context<Self>) {
        let text = self.draft(cx);
        super::draft::keep(&self.thread, text, self.attachments(), cx);
    }

    pub(super) fn take_drop(
        &mut self,
        paths: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paths = paths.paths().to_vec();
        if !paths.is_empty() {
            self.attach_paths(paths, window, cx);
        }
    }
}

fn stage(path: &Path) -> Result<Attachment, String> {
    // The box reads this file now and the prompt reads it later from another folder, so the path
    // an attachment carries is absolute from the start.
    let path = std::path::absolute(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let metadata =
        std::fs::metadata(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    if !metadata.is_file() {
        return Err(format!("{} is not a file.", path.display()));
    }
    let name = path
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or("file")
        .to_owned();
    if metadata.len() > ATTACHMENT_MAX_BYTES {
        return Err(format!(
            "{name} is {}; the limit is {} MB per file.",
            kg_core::human_size(metadata.len()),
            ATTACHMENT_MAX_BYTES >> 20
        ));
    }
    Ok(match image_kind(&path) {
        Some(format) => Attachment::Image {
            name,
            mime_type: mime_of(format).into(),
            data: String::new(),
            uri: Some(path.display().to_string()),
            size: metadata.len(),
        },
        None => Attachment::File {
            name,
            uri: path.display().to_string(),
            mime_type: Some(mime_of_path(&path).into()),
            size: metadata.len(),
        },
    })
}

fn image_kind(path: &Path) -> Option<ImageFormat> {
    Some(match extension(path).as_str() {
        "png" => ImageFormat::Png,
        "jpg" | "jpeg" => ImageFormat::Jpeg,
        "gif" => ImageFormat::Gif,
        "webp" => ImageFormat::Webp,
        "bmp" => ImageFormat::Bmp,
        "svg" => ImageFormat::Svg,
        "tif" | "tiff" => ImageFormat::Tiff,
        "ico" => ImageFormat::Ico,
        "pnm" => ImageFormat::Pnm,
        _ => return None,
    })
}

fn image_format(attachment: &Attachment) -> Option<ImageFormat> {
    match attachment {
        Attachment::Image {
            name, mime_type, ..
        } => format_of_mime(mime_type).or_else(|| image_kind(Path::new(name))),
        Attachment::File { .. } | Attachment::Mention { .. } => None,
    }
}

fn format_of_mime(mime: &str) -> Option<ImageFormat> {
    Some(match mime {
        "image/png" => ImageFormat::Png,
        "image/jpeg" => ImageFormat::Jpeg,
        "image/gif" => ImageFormat::Gif,
        "image/webp" => ImageFormat::Webp,
        "image/bmp" => ImageFormat::Bmp,
        "image/svg+xml" => ImageFormat::Svg,
        "image/tiff" => ImageFormat::Tiff,
        "image/x-icon" | "image/vnd.microsoft.icon" => ImageFormat::Ico,
        "image/x-portable-anymap" => ImageFormat::Pnm,
        _ => return None,
    })
}

fn mime_of(format: ImageFormat) -> &'static str {
    match format {
        ImageFormat::Png => "image/png",
        ImageFormat::Jpeg => "image/jpeg",
        ImageFormat::Gif => "image/gif",
        ImageFormat::Webp => "image/webp",
        ImageFormat::Bmp => "image/bmp",
        ImageFormat::Svg => "image/svg+xml",
        ImageFormat::Tiff => "image/tiff",
        ImageFormat::Ico => "image/x-icon",
        ImageFormat::Pnm => "image/x-portable-anymap",
    }
}

fn mime_of_path(path: &Path) -> &'static str {
    match extension(path).as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "pdf" => "application/pdf",
        "json" => "application/json",
        "md" | "markdown" => "text/markdown",
        "csv" => "text/csv",
        "tsv" => "text/tab-separated-values",
        "html" | "htm" => "text/html",
        "txt" | "log" | "rs" | "toml" | "yaml" | "yml" | "js" | "ts" | "tsx" | "jsx" | "py"
        | "go" | "sh" | "zsh" | "bash" | "c" | "h" | "cpp" | "hpp" | "java" | "rb" | "php"
        | "css" | "scss" | "sql" | "xml" => "text/plain",
        _ => "application/octet-stream",
    }
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or_default()
        .to_ascii_lowercase()
}

fn parse_pasted_paths(text: &str) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for raw in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        let Some(path) = parse_one_pasted_path(raw) else {
            return Vec::new();
        };
        paths.push(path);
    }
    paths
}

fn parse_one_pasted_path(raw: &str) -> Option<PathBuf> {
    if raw.starts_with("file://") {
        let path = url::Url::parse(raw).ok()?.to_file_path().ok()?;
        return path.is_file().then_some(path);
    }
    let unquoted = raw
        .strip_prefix('\'')
        .and_then(|s| s.strip_suffix('\''))
        .or_else(|| raw.strip_prefix('"').and_then(|s| s.strip_suffix('"')))
        .unwrap_or(raw);
    let candidate = PathBuf::from(unquoted);
    if candidate.is_absolute() && candidate.is_file() {
        return Some(candidate);
    }
    #[cfg(unix)]
    if unquoted.contains('\\') {
        let unescaped = unescape_posix_path(unquoted);
        let candidate = PathBuf::from(unescaped);
        if candidate.is_absolute() && candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

#[cfg(unix)]
fn unescape_posix_path(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\'
            && let Some(next) = chars.next()
        {
            out.push(next);
            continue;
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // The box reads a file where the app runs and the prompt reads it from the thread's folder,
    // so the path an attachment carries must be absolute or the two reads name different files.
    #[test]
    fn a_relative_path_is_staged_as_the_file_the_box_read() {
        let cwd = std::env::current_dir().unwrap();
        let folder = tempfile::Builder::new()
            .prefix("attach-stage-")
            .tempdir_in(&cwd)
            .unwrap();
        let file = folder.path().join("relcheck.txt");
        std::fs::write(&file, "worktree\n").unwrap();
        let relative = file.strip_prefix(&cwd).unwrap();
        let attachment = stage(relative).unwrap();
        let Attachment::File { uri, .. } = attachment else {
            panic!("a text file is a file attachment");
        };
        assert_eq!(Path::new(&uri), std::path::absolute(&file).unwrap());
    }

    #[test]
    fn an_image_file_is_staged_without_inline_data() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("shot.png");
        let bytes = b"\x89PNG\r\n\x1a\npixels";
        std::fs::write(&file, bytes).unwrap();
        let staged = Staged::new(stage(&file).unwrap());
        let Attachment::Image {
            data, uri, size, ..
        } = &staged.attachment
        else {
            panic!("a png file is an image attachment");
        };
        assert!(data.is_empty(), "a staged image carries no base64 payload");
        let absolute = std::path::absolute(&file).unwrap();
        assert_eq!(uri.as_deref(), absolute.to_str());
        assert_eq!(*size, bytes.len() as u64);
        assert_eq!(staged.size, bytes.len() as u64);
        assert!(matches!(
            staged.image,
            Some(ImageSource::Resource(gpui::Resource::Path(_)))
        ));
    }

    #[test]
    fn a_uri_backed_image_is_staged_without_reading_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("missing.png");
        let staged = Staged::new(Attachment::Image {
            name: "shot.png".into(),
            mime_type: "image/png".into(),
            data: String::new(),
            uri: Some(path.display().to_string()),
            size: 42,
        });
        assert_eq!(staged.size, 42);
        let Some(ImageSource::Resource(gpui::Resource::Path(resource))) = &staged.image else {
            panic!("a URI-backed image loads from its path");
        };
        assert_eq!(resource.as_ref(), path.as_path());
    }

    #[test]
    fn pasted_local_file_paths_attach_and_plain_text_stays_text() {
        let dir = tempfile::tempdir().unwrap();
        let spaced = dir.path().join("Screenshot 2026.png");
        let second = dir.path().join("notes.txt");
        std::fs::write(&spaced, b"png").unwrap();
        std::fs::write(&second, b"hi").unwrap();

        assert_eq!(
            parse_pasted_paths(&spaced.to_string_lossy()),
            vec![spaced.clone()]
        );
        assert_eq!(
            parse_pasted_paths(&format!("'{}'\n\"{}\"", spaced.display(), second.display())),
            vec![spaced.clone(), second]
        );
        let url = url::Url::from_file_path(&spaced).unwrap();
        assert_eq!(parse_pasted_paths(url.as_str()), vec![spaced.clone()]);
        assert!(parse_pasted_paths("just some prose").is_empty());
        assert!(parse_pasted_paths(&format!("{}\nnot a path", spaced.display())).is_empty());
        assert!(parse_pasted_paths(&dir.path().to_string_lossy()).is_empty());
    }
}
