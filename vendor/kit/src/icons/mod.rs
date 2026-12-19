//! The bundled icon subset used by kagan's window and the kept kit components.
use gpui::{
    AnyElement, AssetSource, IntoElement, RenderOnce, Result, SharedString, Styled, Window, svg,
};
use std::borrow::Cow;
/// The bundled icon names. Only the icons kagan and the kept kit components draw are kept.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, IntoElement)]
pub enum IconName {
    Archive,
    ArrowDown,
    ArrowRight,
    ArrowUp,
    BellMinus,
    BookOpen,
    Bot,
    Boxes,
    Brain,
    Calendar,
    ChartPie,
    Check,
    ChevronDown,
    ChevronLeft,
    ChevronRight,
    ChevronUp,
    ChevronsUpDown,
    Circle,
    CircleAlert,
    CircleCheck,
    CircleDot,
    CircleStop,
    Clock,
    Close,
    Columns2,
    Command,
    Copy,
    CornerDownLeft,
    CornerDownRight,
    Cpu,
    Ellipsis,
    ExternalLink,
    Eye,
    EyeOff,
    File,
    FileDiff,
    FileText,
    FileX,
    Folder,
    FolderOpen,
    Footprints,
    Frame,
    Gauge,
    GitBranch,
    Globe,
    Inbox,
    Keyboard,
    Layers,
    List,
    ListChecks,
    ListSortAscending,
    ListTree,
    Loader,
    Lock,
    Maximize,
    MessagesSquare,
    Minimize,
    Minus,
    Move,
    OctagonX,
    Palette,
    PanelLeft,
    PanelLeftOpen,
    PanelRight,
    Paperclip,
    Pencil,
    Pin,
    Play,
    Plus,
    Puzzle,
    RotateCw,
    Search,
    Settings,
    SlidersHorizontal,
    SquareTerminal,
    StarFill,
    Terminal,
    Trash,
    TriangleAlert,
    User,
    Users,
    Wrench,
    X,
}

impl IconName {
    /// Every bundled icon in variant-name order.
    pub const ALL: &'static [Self] = &[
        Self::Archive,
        Self::ArrowDown,
        Self::ArrowRight,
        Self::ArrowUp,
        Self::BellMinus,
        Self::BookOpen,
        Self::Bot,
        Self::Boxes,
        Self::Brain,
        Self::Calendar,
        Self::ChartPie,
        Self::Check,
        Self::ChevronDown,
        Self::ChevronLeft,
        Self::ChevronRight,
        Self::ChevronUp,
        Self::ChevronsUpDown,
        Self::Circle,
        Self::CircleAlert,
        Self::CircleCheck,
        Self::CircleDot,
        Self::CircleStop,
        Self::Clock,
        Self::Close,
        Self::Columns2,
        Self::Command,
        Self::Copy,
        Self::CornerDownLeft,
        Self::CornerDownRight,
        Self::Cpu,
        Self::Ellipsis,
        Self::ExternalLink,
        Self::Eye,
        Self::EyeOff,
        Self::File,
        Self::FileDiff,
        Self::FileText,
        Self::FileX,
        Self::Folder,
        Self::FolderOpen,
        Self::Footprints,
        Self::Frame,
        Self::Gauge,
        Self::GitBranch,
        Self::Globe,
        Self::Inbox,
        Self::Keyboard,
        Self::Layers,
        Self::List,
        Self::ListChecks,
        Self::ListSortAscending,
        Self::ListTree,
        Self::Loader,
        Self::Lock,
        Self::Maximize,
        Self::MessagesSquare,
        Self::Minimize,
        Self::Minus,
        Self::Move,
        Self::OctagonX,
        Self::Palette,
        Self::PanelLeft,
        Self::PanelLeftOpen,
        Self::PanelRight,
        Self::Paperclip,
        Self::Pencil,
        Self::Pin,
        Self::Play,
        Self::Plus,
        Self::Puzzle,
        Self::RotateCw,
        Self::Search,
        Self::Settings,
        Self::SlidersHorizontal,
        Self::SquareTerminal,
        Self::StarFill,
        Self::Terminal,
        Self::Trash,
        Self::TriangleAlert,
        Self::User,
        Self::Users,
        Self::Wrench,
        Self::X,
    ];

    /// The path understood by the bundled asset source.
    pub fn path(self) -> SharedString {
        match self {
            Self::Archive => "icons/archive.svg",
            Self::ArrowDown => "icons/arrow-down.svg",
            Self::ArrowRight => "icons/arrow-right.svg",
            Self::ArrowUp => "icons/arrow-up.svg",
            Self::BellMinus => "icons/bell-minus.svg",
            Self::BookOpen => "icons/book-open.svg",
            Self::Bot => "icons/bot.svg",
            Self::Boxes => "icons/boxes.svg",
            Self::Brain => "icons/brain.svg",
            Self::Calendar => "icons/calendar.svg",
            Self::ChartPie => "icons/chart-pie.svg",
            Self::Check => "icons/check.svg",
            Self::ChevronDown => "icons/chevron-down.svg",
            Self::ChevronLeft => "icons/chevron-left.svg",
            Self::ChevronRight => "icons/chevron-right.svg",
            Self::ChevronUp => "icons/chevron-up.svg",
            Self::ChevronsUpDown => "icons/chevrons-up-down.svg",
            Self::Circle => "icons/circle.svg",
            Self::CircleAlert => "icons/circle-alert.svg",
            Self::CircleCheck => "icons/circle-check.svg",
            Self::CircleDot => "icons/circle-dot.svg",
            Self::CircleStop => "icons/circle-stop.svg",
            Self::Clock => "icons/clock.svg",
            Self::Close => "icons/close.svg",
            Self::Columns2 => "icons/columns-2.svg",
            Self::Command => "icons/command.svg",
            Self::Copy => "icons/copy.svg",
            Self::CornerDownLeft => "icons/corner-down-left.svg",
            Self::CornerDownRight => "icons/corner-down-right.svg",
            Self::Cpu => "icons/cpu.svg",
            Self::Ellipsis => "icons/ellipsis.svg",
            Self::ExternalLink => "icons/external-link.svg",
            Self::Eye => "icons/eye.svg",
            Self::EyeOff => "icons/eye-off.svg",
            Self::File => "icons/file.svg",
            Self::FileDiff => "icons/file-diff.svg",
            Self::FileText => "icons/file-text.svg",
            Self::FileX => "icons/file-x.svg",
            Self::Folder => "icons/folder.svg",
            Self::FolderOpen => "icons/folder-open.svg",
            Self::Footprints => "icons/footprints.svg",
            Self::Frame => "icons/frame.svg",
            Self::Gauge => "icons/gauge.svg",
            Self::GitBranch => "icons/git-branch.svg",
            Self::Globe => "icons/globe.svg",
            Self::Inbox => "icons/inbox.svg",
            Self::Keyboard => "icons/keyboard.svg",
            Self::Layers => "icons/layers.svg",
            Self::List => "icons/list.svg",
            Self::ListChecks => "icons/list-checks.svg",
            Self::ListSortAscending => "icons/list-sort-ascending.svg",
            Self::ListTree => "icons/list-tree.svg",
            Self::Loader => "icons/loader.svg",
            Self::Lock => "icons/lock.svg",
            Self::Maximize => "icons/maximize.svg",
            Self::MessagesSquare => "icons/messages-square.svg",
            Self::Minimize => "icons/minimize.svg",
            Self::Minus => "icons/minus.svg",
            Self::Move => "icons/move.svg",
            Self::OctagonX => "icons/octagon-x.svg",
            Self::Palette => "icons/palette.svg",
            Self::PanelLeft => "icons/panel-left.svg",
            Self::PanelLeftOpen => "icons/panel-left-open.svg",
            Self::PanelRight => "icons/panel-right.svg",
            Self::Paperclip => "icons/paperclip.svg",
            Self::Pencil => "icons/pencil.svg",
            Self::Pin => "icons/pin.svg",
            Self::Play => "icons/play.svg",
            Self::Plus => "icons/plus.svg",
            Self::Puzzle => "icons/puzzle.svg",
            Self::RotateCw => "icons/rotate-cw.svg",
            Self::Search => "icons/search.svg",
            Self::Settings => "icons/settings.svg",
            Self::SlidersHorizontal => "icons/sliders-horizontal.svg",
            Self::SquareTerminal => "icons/square-terminal.svg",
            Self::StarFill => "icons/star-fill.svg",
            Self::Terminal => "icons/terminal.svg",
            Self::Trash => "icons/trash.svg",
            Self::TriangleAlert => "icons/triangle-alert.svg",
            Self::User => "icons/user.svg",
            Self::Users => "icons/users.svg",
            Self::Wrench => "icons/wrench.svg",
            Self::X => "icons/x.svg",
        }
        .into()
    }
}

/// A named icon that resolves to a path in an application's asset source.
pub trait IconNamed {
    fn path(self) -> SharedString;
}

impl IconNamed for IconName {
    fn path(self) -> SharedString {
        IconName::path(self)
    }
}

impl RenderOnce for IconName {
    fn render(self, window: &mut Window, _: &mut gpui::App) -> impl IntoElement {
        let text_style = window.text_style();
        svg()
            .path(self.path())
            .flex_shrink_0()
            .size(text_style.font_size.to_pixels(window.rem_size()))
            .text_color(text_style.color)
    }
}

impl From<IconName> for AnyElement {
    fn from(name: IconName) -> Self {
        name.into_any_element()
    }
}

fn load_icon(path: &str) -> Option<&'static [u8]> {
    Some(match path {
        "icons/archive.svg" => include_bytes!("icons/archive.svg"),
        "icons/arrow-down.svg" => include_bytes!("icons/arrow-down.svg"),
        "icons/arrow-right.svg" => include_bytes!("icons/arrow-right.svg"),
        "icons/arrow-up.svg" => include_bytes!("icons/arrow-up.svg"),
        "icons/bell-minus.svg" => include_bytes!("icons/bell-minus.svg"),
        "icons/book-open.svg" => include_bytes!("icons/book-open.svg"),
        "icons/bot.svg" => include_bytes!("icons/bot.svg"),
        "icons/boxes.svg" => include_bytes!("icons/boxes.svg"),
        "icons/brain.svg" => include_bytes!("icons/brain.svg"),
        "icons/calendar.svg" => include_bytes!("icons/calendar.svg"),
        "icons/chart-pie.svg" => include_bytes!("icons/chart-pie.svg"),
        "icons/check.svg" => include_bytes!("icons/check.svg"),
        "icons/chevron-down.svg" => include_bytes!("icons/chevron-down.svg"),
        "icons/chevron-left.svg" => include_bytes!("icons/chevron-left.svg"),
        "icons/chevron-right.svg" => include_bytes!("icons/chevron-right.svg"),
        "icons/chevron-up.svg" => include_bytes!("icons/chevron-up.svg"),
        "icons/chevrons-up-down.svg" => include_bytes!("icons/chevrons-up-down.svg"),
        "icons/circle.svg" => include_bytes!("icons/circle.svg"),
        "icons/circle-alert.svg" => include_bytes!("icons/circle-alert.svg"),
        "icons/circle-check.svg" => include_bytes!("icons/circle-check.svg"),
        "icons/circle-dot.svg" => include_bytes!("icons/circle-dot.svg"),
        "icons/circle-stop.svg" => include_bytes!("icons/circle-stop.svg"),
        "icons/clock.svg" => include_bytes!("icons/clock.svg"),
        "icons/close.svg" => include_bytes!("icons/close.svg"),
        "icons/columns-2.svg" => include_bytes!("icons/columns-2.svg"),
        "icons/command.svg" => include_bytes!("icons/command.svg"),
        "icons/copy.svg" => include_bytes!("icons/copy.svg"),
        "icons/corner-down-left.svg" => include_bytes!("icons/corner-down-left.svg"),
        "icons/corner-down-right.svg" => include_bytes!("icons/corner-down-right.svg"),
        "icons/cpu.svg" => include_bytes!("icons/cpu.svg"),
        "icons/ellipsis.svg" => include_bytes!("icons/ellipsis.svg"),
        "icons/external-link.svg" => include_bytes!("icons/external-link.svg"),
        "icons/eye.svg" => include_bytes!("icons/eye.svg"),
        "icons/eye-off.svg" => include_bytes!("icons/eye-off.svg"),
        "icons/file.svg" => include_bytes!("icons/file.svg"),
        "icons/file-diff.svg" => include_bytes!("icons/file-diff.svg"),
        "icons/file-text.svg" => include_bytes!("icons/file-text.svg"),
        "icons/file-x.svg" => include_bytes!("icons/file-x.svg"),
        "icons/folder.svg" => include_bytes!("icons/folder.svg"),
        "icons/folder-open.svg" => include_bytes!("icons/folder-open.svg"),
        "icons/footprints.svg" => include_bytes!("icons/footprints.svg"),
        "icons/frame.svg" => include_bytes!("icons/frame.svg"),
        "icons/gauge.svg" => include_bytes!("icons/gauge.svg"),
        "icons/git-branch.svg" => include_bytes!("icons/git-branch.svg"),
        "icons/globe.svg" => include_bytes!("icons/globe.svg"),
        "icons/inbox.svg" => include_bytes!("icons/inbox.svg"),
        "icons/keyboard.svg" => include_bytes!("icons/keyboard.svg"),
        "icons/layers.svg" => include_bytes!("icons/layers.svg"),
        "icons/list.svg" => include_bytes!("icons/list.svg"),
        "icons/list-checks.svg" => include_bytes!("icons/list-checks.svg"),
        "icons/list-sort-ascending.svg" => include_bytes!("icons/list-sort-ascending.svg"),
        "icons/list-tree.svg" => include_bytes!("icons/list-tree.svg"),
        "icons/loader.svg" => include_bytes!("icons/loader.svg"),
        "icons/lock.svg" => include_bytes!("icons/lock.svg"),
        "icons/maximize.svg" => include_bytes!("icons/maximize.svg"),
        "icons/messages-square.svg" => include_bytes!("icons/messages-square.svg"),
        "icons/minimize.svg" => include_bytes!("icons/minimize.svg"),
        "icons/minus.svg" => include_bytes!("icons/minus.svg"),
        "icons/move.svg" => include_bytes!("icons/move.svg"),
        "icons/octagon-x.svg" => include_bytes!("icons/octagon-x.svg"),
        "icons/palette.svg" => include_bytes!("icons/palette.svg"),
        "icons/panel-left.svg" => include_bytes!("icons/panel-left.svg"),
        "icons/panel-left-open.svg" => include_bytes!("icons/panel-left-open.svg"),
        "icons/panel-right.svg" => include_bytes!("icons/panel-right.svg"),
        "icons/paperclip.svg" => include_bytes!("icons/paperclip.svg"),
        "icons/pencil.svg" => include_bytes!("icons/pencil.svg"),
        "icons/pin.svg" => include_bytes!("icons/pin.svg"),
        "icons/play.svg" => include_bytes!("icons/play.svg"),
        "icons/plus.svg" => include_bytes!("icons/plus.svg"),
        "icons/puzzle.svg" => include_bytes!("icons/puzzle.svg"),
        "icons/rotate-cw.svg" => include_bytes!("icons/rotate-cw.svg"),
        "icons/search.svg" => include_bytes!("icons/search.svg"),
        "icons/settings.svg" => include_bytes!("icons/settings.svg"),
        "icons/sliders-horizontal.svg" => include_bytes!("icons/sliders-horizontal.svg"),
        "icons/square-terminal.svg" => include_bytes!("icons/square-terminal.svg"),
        "icons/star-fill.svg" => include_bytes!("icons/star-fill.svg"),
        "icons/terminal.svg" => include_bytes!("icons/terminal.svg"),
        "icons/trash.svg" => include_bytes!("icons/trash.svg"),
        "icons/triangle-alert.svg" => include_bytes!("icons/triangle-alert.svg"),
        "icons/user.svg" => include_bytes!("icons/user.svg"),
        "icons/users.svg" => include_bytes!("icons/users.svg"),
        "icons/wrench.svg" => include_bytes!("icons/wrench.svg"),
        "icons/x.svg" => include_bytes!("icons/x.svg"),
        _ => return None,
    })
}

fn list_icons(path: &str) -> Vec<SharedString> {
    IconName::ALL
        .iter()
        .map(|icon| icon.path())
        .filter(|name| name.starts_with(path))
        .collect()
}

/// The bundled icon asset source.
#[derive(Clone, Copy, Debug, Default)]
pub struct Assets;

/// The complete bundled icon source; the kept subset is the whole catalog.
#[derive(Clone, Copy, Debug, Default)]
pub struct AllAssets;

macro_rules! impl_asset_source {
    ($name:ident) => {
        impl AssetSource for $name {
            fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
                Ok(load_icon(path).map(Cow::Borrowed))
            }

            fn list(&self, path: &str) -> Result<Vec<SharedString>> {
                Ok(list_icons(path))
            }
        }
    };
}

impl_asset_source!(Assets);
impl_asset_source!(AllAssets);
