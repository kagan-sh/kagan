use gpui::{App, DefiniteLength, Global, Length, Styled};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub enum LayoutDirection {
    #[default]
    Ltr,
    Rtl,
}

#[derive(Clone, Copy)]
struct GlobalLayoutDirection(LayoutDirection);

impl Global for GlobalLayoutDirection {}

impl LayoutDirection {
    pub fn is_rtl(self) -> bool {
        self == Self::Rtl
    }

    pub fn global(cx: &App) -> Self {
        cx.try_global::<GlobalLayoutDirection>()
            .map(|direction| direction.0)
            .unwrap_or_default()
    }

    pub fn set_global(self, cx: &mut App) {
        if cx.try_global::<GlobalLayoutDirection>().map(|d| d.0) == Some(self) {
            return;
        }
        cx.set_global(GlobalLayoutDirection(self));
        cx.refresh_windows();
    }

    pub fn from_locale(locale: &str) -> Self {
        const RTL: [&str; 12] = [
            "ar", "ckb", "dv", "fa", "he", "iw", "ks", "ps", "sd", "ug", "ur", "yi",
        ];
        let language = locale.split(['-', '_', '.']).next().unwrap_or_default();
        if RTL.iter().any(|rtl| language.eq_ignore_ascii_case(rtl)) {
            Self::Rtl
        } else {
            Self::Ltr
        }
    }

    pub fn system() -> Self {
        sys_locale::get_locale()
            .map(|locale| Self::from_locale(&locale))
            .unwrap_or_default()
    }

    pub(crate) fn start_is_left(self) -> bool {
        self == Self::Ltr
    }
}

pub(crate) fn init(cx: &mut App) {
    if cx.has_global::<GlobalLayoutDirection>() {
        return;
    }
    let is_test = cx
        .background_executor()
        .scheduler_executor()
        .scheduler()
        .as_test()
        .is_some();
    let direction = if is_test {
        LayoutDirection::Ltr
    } else {
        LayoutDirection::system()
    };
    cx.set_global(GlobalLayoutDirection(direction));
}

macro_rules! logical_edge {
    ($(#[$doc:meta])* $name:ident, $start:ident, $end:ident, $len:ty) => {
        $(#[$doc])*
        fn $name(self, length: impl Into<$len> + Clone, cx: &App) -> Self {
            if LayoutDirection::global(cx).start_is_left() {
                self.$start(length)
            } else {
                self.$end(length)
            }
        }
    };
}

pub trait LogicalStyledExt: Styled + Sized {
    logical_edge!(ps, pl, pr, DefiniteLength);
    logical_edge!(pe, pr, pl, DefiniteLength);
    logical_edge!(ms, ml, mr, Length);
    logical_edge!(me, mr, ml, Length);
    logical_edge!(inset_s, left, right, Length);
    logical_edge!(inset_e, right, left, Length);

    fn flex_row_dir(self, cx: &App) -> Self {
        if LayoutDirection::global(cx).is_rtl() {
            self.flex().flex_row_reverse()
        } else {
            self.flex().flex_row()
        }
    }

    fn text_start(self, cx: &App) -> Self {
        if LayoutDirection::global(cx).start_is_left() {
            self.text_left()
        } else {
            self.text_right()
        }
    }
}

impl<T: Styled> LogicalStyledExt for T {}
