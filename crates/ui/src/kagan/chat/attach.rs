//! The files a prompt carries: the paperclip's menu, the row in the box, and the message's cards.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, App, AppContext as _, ClipboardEntry, Context, ElementId, ExternalPaths,
    Image, ImageFormat, ImageSource, InteractiveElement as _, IntoElement, ParentElement as _,
    PathPromptOptions, Role, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, img, px,
};
use kg_domain::{ATTACHMENT_LIMIT, ATTACHMENT_MAX_BYTES, Attachment};

use super::ChatView;
use super::composer::Shown;
use crate::kagan::controls::control;
use crate::theme::{TypeScale as _, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

// One file as the box and the transcript draw it: the log's attachment, its thumbnail when it is
// an image, and how many bytes it holds.
#[derive(Clone, Debug)]
pub(super) struct Staged {
    pub(super) attachment: Attachment,
    pub(super) image: Option<Arc<Image>>,
    pub(super) size: u64,
}

impl Staged {
    pub(super) fn new(attachment: Attachment) -> Self {
        let (image, size) = match &attachment {
            Attachment::Image { data, .. } => {
                match base64::engine::general_purpose::STANDARD.decode(data) {
                    Ok(bytes) => (
                        image_format(&attachment)
                            .map(|format| Arc::new(Image::from_bytes(format, bytes.clone()))),
                        bytes.len() as u64,
                    ),
                    Err(_) => (None, data.len() as u64 * 3 / 4),
                }
            }
            Attachment::File { size, .. } => (None, *size),
        };
        Self {
            attachment,
            image,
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
        }
    }

    fn video(&self) -> bool {
        matches!(&self.attachment, Attachment::File { mime_type: Some(mime), .. }
            if mime.starts_with("video/"))
    }
}

pub(super) fn plus(
    _view: &mut ChatView,
    shown: &Shown,
    cx: &mut Context<ChatView>,
) -> Option<AnyElement> {
    if shown.archived {
        return None;
    }
    let weak = cx.weak_entity();
    Some(
        control(
            "chat-attach",
            Facts::button("Add files"),
            Button::new("chat-attach-button")
                .small()
                .ghost()
                .icon(IconName::Plus)
                .accessibility_label("Add files")
                .tooltip("Add files")
                .dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, _, _cx| {
                    let weak = weak.clone();
                    menu.item(PopupMenuItem::element(|_, cx| attach_item(cx)).on_click(
                        move |_, window, cx| {
                            _ = weak.update(cx, |this, cx| this.pick_attachments(window, cx));
                        },
                    ))
                    .item(PopupMenuItem::label(format!(
                        "Up to {ATTACHMENT_LIMIT} files, {} MB each",
                        ATTACHMENT_MAX_BYTES >> 20
                    )))
                }),
        )
        .into_any_element(),
    )
}

fn attach_item(cx: &App) -> crate::ui_registry::Observed<gpui_kit::Stateful<gpui_kit::Div>> {
    h_flex()
        .id("chat-attach-files")
        .ui_observe_as(Facts {
            role: Role::MenuItem,
            ..Facts::button("Attach files")
        })
        .items_center()
        .gap_2()
        .px(px(space(crate::theme::SpaceStep::Sm, cx)))
        .child(Icon::new(IconName::Paperclip).xsmall())
        .child("Attach files")
}

// The files waiting in the box, above its controls: a thumbnail for an image, a named card for
// anything else, and the x that takes each one back out.
pub(super) fn row(view: &mut ChatView, cx: &mut Context<ChatView>) -> Option<AnyElement> {
    if view.attachments.is_empty() {
        return None;
    }
    let mut list = h_flex()
        .id("chat-attachments")
        .ui_container()
        .w_full()
        .flex_wrap()
        .gap_2();
    for (index, staged) in view.attachments.iter().enumerate() {
        list = list.child(staged_card(staged, Some(index), cx));
    }
    Some(list.into_any_element())
}

fn staged_card(staged: &Staged, remove: Option<usize>, cx: &mut Context<ChatView>) -> AnyElement {
    let id = remove.map_or_else(
        || format!("chat-attachment-{}", staged.name()),
        |index| format!("chat-attach-item-{index}"),
    );
    let name = staged.name();
    let size = kg_core::human_size(staged.size);
    let mut card = card_body(staged, &name, &size, ElementId::Name(id.into()), None, cx);
    if let Some(index) = remove {
        card = card.child(
            div()
                .absolute()
                .top_1()
                .right_1()
                .rounded(px(999.))
                .bg(cx.theme().background)
                .child(control(
                    format!("chat-attach-remove-{index}"),
                    Facts::button(format!("Remove {name}")),
                    Button::new(ElementId::Name(
                        format!("chat-attach-remove-{index}-button").into(),
                    ))
                    .small()
                    .ghost()
                    .icon(IconName::X)
                    .accessibility_label(format!("Remove {name}"))
                    .tooltip(format!("Remove {name}"))
                    .on_click(cx.listener(move |this, _, _, cx| this.remove_attachment(index, cx))),
                )),
        );
    }
    card.into_any_element()
}

// A click fires inside the window's own update, so it reads the front entity rather than
// reopening the window, which a nested update cannot do.
fn preview_file(path: String, window: &mut Window, cx: &mut App) {
    let Some((_, kagan)) = crate::kagan::window::front(cx) else {
        return;
    };
    kagan.update(cx, |kagan, cx| {
        kagan.show_preview(None, path, window, cx);
    });
}

fn card_body(
    staged: &Staged,
    name: &str,
    size: &str,
    id: ElementId,
    open: Option<String>,
    cx: &App,
) -> crate::ui_registry::Observed<gpui_kit::Stateful<gpui_kit::Div>> {
    if let Some(image) = &staged.image {
        return div()
            .id(id)
            .relative()
            .w(px(72.))
            .h(px(56.))
            .rounded(cx.theme().radius)
            .overflow_hidden()
            .border_1()
            .border_color(cx.theme().border)
            .when_some(open, |card, path| {
                card.cursor_pointer()
                    .on_click(move |_, window, cx| preview_file(path.clone(), window, cx))
            })
            .tooltip({
                let tip = format!("{name} · {size}");
                move |window, cx| Tooltip::new(tip.clone()).build(window, cx)
            })
            .ui_observe_as(Facts::label(name.to_owned(), format!("{name}, {size}")))
            .child(
                img(ImageSource::Image(image.clone()))
                    .size_full()
                    .object_fit(gpui_kit::ObjectFit::Cover),
            );
    }
    let icon = if staged.video() {
        IconName::FilePlay
    } else {
        IconName::File
    };
    h_flex()
        .id(id)
        .relative()
        .h(px(40.))
        .min_w(px(120.))
        .max_w(px(220.))
        .gap_2()
        .px_2()
        .items_center()
        .rounded(cx.theme().radius)
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().secondary)
        .when_some(open, |card, path| {
            card.cursor_pointer()
                .on_click(move |_, window, cx| preview_file(path.clone(), window, cx))
        })
        .tooltip({
            let tip = format!("{name} · {size}");
            move |window, cx| Tooltip::new(tip.clone()).build(window, cx)
        })
        .ui_observe_as(Facts::label(name.to_owned(), format!("{name}, {size}")))
        .child(
            Icon::new(icon)
                .small()
                .text_color(cx.theme().muted_foreground),
        )
        .child(
            v_flex()
                .min_w_0()
                .child(
                    div()
                        .min_w_0()
                        .text_ellipsis()
                        .type_small(cx)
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

// The cards on a sent message, in the transcript. Each opens in the preview panel.
pub(super) fn sent(attachments: &[Staged], cx: &mut App) -> Option<AnyElement> {
    if attachments.is_empty() {
        return None;
    }
    let mut list = h_flex().flex_wrap().gap_2();
    for staged in attachments {
        let name = staged.name();
        let size = kg_core::human_size(staged.size);
        let path = staged.path().map(str::to_owned);
        let id = ElementId::Name(format!("chat-message-attachment-{name}").into());
        let card = card_body(staged, &name, &size, id, path, cx);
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

    // A dialog, a drop and a paste all land here: each file is read once, and one the box cannot
    // take is named rather than silently dropped.
    pub(crate) fn attach_paths(
        &mut self,
        paths: Vec<PathBuf>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut added = false;
        let mut refused = None;
        for path in paths {
            if self.attachments.len() >= ATTACHMENT_LIMIT {
                refused = Some(format!("A message carries up to {ATTACHMENT_LIMIT} files."));
                break;
            }
            match stage(&path) {
                Ok(staged) => {
                    self.attachments.push(staged);
                    added = true;
                }
                Err(reason) => refused = Some(reason),
            }
        }
        self.notice = refused.map(Into::into);
        if added {
            self.keep_draft(cx);
        }
        cx.notify();
    }

    pub(super) fn attach_image(&mut self, image: &Image, cx: &mut Context<Self>) {
        if self.attachments.len() >= ATTACHMENT_LIMIT {
            self.notice = Some(format!("A message carries up to {ATTACHMENT_LIMIT} files.").into());
            cx.notify();
            return;
        }
        let extension = match image.format {
            ImageFormat::Jpeg => "jpg",
            ImageFormat::Gif => "gif",
            ImageFormat::Webp => "webp",
            _ => "png",
        };
        let mime = mime_of(image.format);
        let attachment = Attachment::Image {
            name: format!("Pasted image.{extension}"),
            mime_type: mime.into(),
            data: base64::engine::general_purpose::STANDARD.encode(&image.bytes),
            uri: None,
        };
        self.attachments.push(Staged::new(attachment));
        self.notice = None;
        self.keep_draft(cx);
        cx.notify();
    }

    pub(super) fn remove_attachment(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.attachments.len() {
            self.attachments.remove(index);
            self.keep_draft(cx);
            cx.notify();
        }
    }

    // The clipboard is read before the text area's own paste: a file or an image becomes an
    // attachment, and plain text still goes to the draft.
    pub(super) fn paste_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(clipboard) = cx.read_from_clipboard() else {
            return;
        };
        let mut paths = Vec::new();
        let mut images = Vec::new();
        for entry in clipboard.entries {
            match entry {
                ClipboardEntry::ExternalPaths(files) => paths.extend(files.paths().iter().cloned()),
                ClipboardEntry::Image(image) => images.push(image),
                ClipboardEntry::String(_) => {}
            }
        }
        if paths.is_empty() && images.is_empty() {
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

fn stage(path: &Path) -> Result<Staged, String> {
    let metadata =
        std::fs::metadata(path).map_err(|error| format!("{}: {error}", path.display()))?;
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
    let bytes =
        std::fs::read(path).map_err(|error| format!("{name} could not be read: {error}"))?;
    let attachment = match image_kind(path) {
        Some(format) => Attachment::Image {
            name,
            mime_type: mime_of(format).into(),
            data: base64::engine::general_purpose::STANDARD.encode(&bytes),
            uri: None,
        },
        None => Attachment::File {
            name,
            uri: path.display().to_string(),
            mime_type: Some(mime_of_path(path).into()),
            size: metadata.len(),
        },
    };
    Ok(Staged::new(attachment))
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
        _ => return None,
    })
}

fn image_format(attachment: &Attachment) -> Option<ImageFormat> {
    match attachment {
        Attachment::Image {
            name, mime_type, ..
        } => format_of_mime(mime_type).or_else(|| image_kind(Path::new(name))),
        Attachment::File { .. } => None,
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
        ImageFormat::Pnm => "application/octet-stream",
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
