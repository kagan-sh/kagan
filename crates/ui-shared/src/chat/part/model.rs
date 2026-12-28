use crate::{chat::part::diff::DiffBody, design::prose};
use gpui::{ImageSource, SharedString};
use kg_domain::{Attachment, Role, ThreadId, Timestamp, ToolCall, TurnOutcome};
use std::{ops::Range, rc::Rc};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fold {
    Ignored,
    Dirty(Range<usize>),
}

#[derive(Clone, Copy, Debug)]
pub enum Boundary {
    TurnStarted,
    RunEnded(Timestamp),
    TurnEnded(TurnOutcome, Timestamp),
}

impl Boundary {
    #[must_use]
    pub fn of(event: &kg_domain::Event) -> Option<Self> {
        use kg_domain::EventKind;
        match &event.kind {
            EventKind::TurnStarted => Some(Self::TurnStarted),
            EventKind::TurnEnded { outcome, .. } => Some(Self::TurnEnded(*outcome, event.at)),
            EventKind::Message {
                role: Role::User, ..
            }
            | EventKind::Notice { .. }
            | EventKind::Answered { .. } => Some(Self::RunEnded(event.at)),
            _ => None,
        }
    }
}

#[must_use]
pub fn merge_range(
    left: Option<Range<usize>>,
    right: Option<Range<usize>>,
) -> Option<Range<usize>> {
    match (left, right) {
        (Some(a), Some(b)) => Some(a.start.min(b.start)..a.end.max(b.end)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

#[derive(Clone, Debug)]
pub struct Row {
    pub id: u64,
    pub kind: RowKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RowKey {
    Row(u64),
    Bundle(u64),
    Turn(u64),
}

#[derive(Clone, Debug)]
pub enum RowKind {
    Message {
        role: Role,
        text: SharedString,
        buffered: String,
        message_id: Option<String>,
        staged: Vec<Staged>,
        ending: prose::Ending,
        refs: Vec<ThreadId>,
        clock: SharedString,
    },
    Thought(Box<ThoughtRow>),
    Work(Box<ToolRow>),
    Bundle(Vec<Rc<Row>>),
    Notice(String),
    Turn(Box<TurnRow>),
}

#[derive(Clone, Debug)]
pub struct TurnRow {
    pub from: Timestamp,
    pub to: Timestamp,
    pub state: GroupState,
    pub members: Vec<Rc<Row>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupState {
    Open,
    RunEnded,
    Ended(TurnOutcome),
}

#[derive(Clone, Debug)]
pub struct ThoughtRow {
    pub text: String,
    pub message_id: Option<String>,
    pub from: Timestamp,
    pub to: Timestamp,
}

#[derive(Clone, Debug)]
pub struct ToolRow {
    pub call: ToolCall,
    pub counts: (usize, usize),
    pub lines: Option<usize>,
    pub diff_body: Option<DiffBody>,
    pub mcp_items: Option<usize>,
    pub from: Timestamp,
    pub to: Timestamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolStage {
    Waiting,
    Running,
    Settled,
}

#[derive(Clone)]
pub struct Staged {
    pub attachment: Attachment,
    pub image: Option<ImageSource>,
    pub size: u64,
}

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
    #[must_use]
    pub fn new(attachment: Attachment) -> Self {
        let (image, size) = match &attachment {
            Attachment::Image {
                data, uri, size, ..
            } if data.is_empty() => {
                let image = uri
                    .as_deref()
                    .filter(|path| !path.trim().is_empty())
                    .map(|path| {
                        ImageSource::Resource(gpui::Resource::Path(std::sync::Arc::from(
                            std::path::PathBuf::from(path),
                        )))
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
                    (Some(format), Some(bytes)) => Some(ImageSource::Image(std::sync::Arc::new(
                        gpui::Image::from_bytes(format, bytes),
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

    #[must_use]
    pub fn with_image(attachment: Attachment, image: std::sync::Arc<gpui::Image>) -> Self {
        let size = image.bytes.len() as u64;
        Self {
            attachment,
            image: Some(ImageSource::Image(image)),
            size,
        }
    }

    #[must_use]
    pub fn name(&self) -> SharedString {
        self.attachment.name().to_owned().into()
    }

    #[must_use]
    pub fn path(&self) -> Option<&str> {
        match &self.attachment {
            Attachment::Image { uri, .. } => uri.as_deref(),
            Attachment::File { uri, .. } => Some(uri),
            Attachment::Mention { .. } => None,
        }
    }

    #[must_use]
    pub fn video(&self) -> bool {
        matches!(&self.attachment, Attachment::File { mime_type: Some(mime), .. }
            if mime.starts_with("video/"))
    }
}

fn image_format(attachment: &Attachment) -> Option<gpui::ImageFormat> {
    match attachment {
        Attachment::Image {
            name, mime_type, ..
        } => format_of_mime(mime_type).or_else(|| image_kind(std::path::Path::new(name))),
        Attachment::File { .. } | Attachment::Mention { .. } => None,
    }
}

fn format_of_mime(mime: &str) -> Option<gpui::ImageFormat> {
    Some(match mime {
        "image/png" => gpui::ImageFormat::Png,
        "image/jpeg" => gpui::ImageFormat::Jpeg,
        "image/gif" => gpui::ImageFormat::Gif,
        "image/webp" => gpui::ImageFormat::Webp,
        "image/bmp" => gpui::ImageFormat::Bmp,
        "image/svg+xml" => gpui::ImageFormat::Svg,
        "image/tiff" => gpui::ImageFormat::Tiff,
        "image/x-icon" | "image/vnd.microsoft.icon" => gpui::ImageFormat::Ico,
        "image/x-portable-anymap" => gpui::ImageFormat::Pnm,
        _ => return None,
    })
}

fn image_kind(path: &std::path::Path) -> Option<gpui::ImageFormat> {
    let ext = path
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or_default()
        .to_ascii_lowercase();
    Some(match ext.as_str() {
        "png" => gpui::ImageFormat::Png,
        "jpg" | "jpeg" => gpui::ImageFormat::Jpeg,
        "gif" => gpui::ImageFormat::Gif,
        "webp" => gpui::ImageFormat::Webp,
        "bmp" => gpui::ImageFormat::Bmp,
        "svg" => gpui::ImageFormat::Svg,
        "tif" | "tiff" => gpui::ImageFormat::Tiff,
        "ico" => gpui::ImageFormat::Ico,
        "pnm" | "pbm" | "pgm" | "ppm" => gpui::ImageFormat::Pnm,
        _ => return None,
    })
}
