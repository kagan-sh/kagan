use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// An opaque color, written `#RRGGBB`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color(u32);

impl Color {
    /// The color `0xRRGGBB`; higher bits are dropped.
    #[must_use]
    pub const fn new(rgb: u32) -> Self {
        Self(rgb & 0xff_ffff)
    }

    #[must_use]
    pub const fn rgb(self) -> u32 {
        self.0
    }

    #[must_use]
    pub fn hex(self) -> String {
        format!("#{:06x}", self.0)
    }
}

impl Serialize for Color {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.hex())
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        let hex = text
            .strip_prefix('#')
            .filter(|hex| hex.len() == 6 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()));
        hex.and_then(|hex| u32::from_str_radix(hex, 16).ok())
            .map(Self)
            .ok_or_else(|| serde::de::Error::custom("expected #RRGGBB"))
    }
}

/// The colors of one mode of a theme.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Palette {
    pub bg: Color,
    /// The window ground behind the lifted page and the thread list. A theme without it uses `bg`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sky: Option<Color>,
    pub surface: Color,
    pub raised: Color,
    pub ink: Color,
    pub muted: Color,
    pub line: Color,
    pub accent: Color,
    pub primary_foreground: Color,
    /// The one commit button's fill. A theme without it uses `ink`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<Color>,
    pub working: Color,
    pub needs: Color,
    pub failed: Color,
    pub idle: Color,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hover: Option<Color>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<Color>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection: Option<Color>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<Color>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal: Option<TerminalColors>,
}

impl Palette {
    /// The window ground behind the lifted page. A theme without `sky` uses `bg`.
    #[must_use]
    pub fn sky(&self) -> Color {
        self.sky.unwrap_or(self.bg)
    }

    /// The terminal colors. A theme without them keeps the xterm colors that programs expect.
    #[must_use]
    pub fn terminal(&self) -> TerminalColors {
        self.terminal.unwrap_or_else(|| xterm(self.bg, self.ink))
    }

    /// Added lines and counts. A theme without `added` uses `working`.
    #[must_use]
    pub fn added(&self) -> Color {
        self.added.unwrap_or(self.working)
    }

    /// Selected text. A theme without `selection` uses `accent`: the kit draws a selection at 30%
    /// alpha, where `raised` over the `raised` fill of a box shows nothing.
    #[must_use]
    pub fn selection(&self) -> Color {
        self.selection.unwrap_or(self.accent)
    }

    /// Fields and other inputs. A theme without `input` uses `line`.
    #[must_use]
    pub fn input(&self) -> Color {
        self.input.unwrap_or(self.line)
    }
}

/// The six spacing steps of the window, from smallest to largest, in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Space {
    pub xs: u16,
    pub sm: u16,
    pub md: u16,
    pub lg: u16,
    pub xl: u16,
    pub xxl: u16,
}

impl Default for Space {
    fn default() -> Self {
        Self {
            xs: 4,
            sm: 8,
            md: 12,
            lg: 16,
            xl: 24,
            xxl: 32,
        }
    }
}

/// The one corner radius of the window, in pixels: every surface and control, except pills and
/// round marks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Radius {
    pub radius: u16,
}

impl Default for Radius {
    fn default() -> Self {
        Self { radius: 8 }
    }
}

/// The text sizes of the window, in pixels: a caption, body text, a title, and the one display
/// size the welcome moment draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct TypeSizes {
    pub caption: u16,
    pub body: u16,
    pub title: u16,
    pub display: u16,
    pub mono: u16,
}

impl Default for TypeSizes {
    fn default() -> Self {
        Self {
            caption: 11,
            body: 13,
            title: 15,
            display: 28,
            mono: 12,
        }
    }
}

/// The density and type sizes a theme gives the host and its web panels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Look {
    pub space: Space,
    pub radius: Radius,
    #[serde(rename = "type")]
    pub type_sizes: TypeSizes,
    /// The height of a list row, such as a thread row, in pixels.
    pub row: u16,
    /// The height of a compact control, such as a sidebar project row, in pixels.
    pub control: u16,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            space: Space::default(),
            radius: Radius::default(),
            type_sizes: TypeSizes::default(),
            row: 28,
            control: 24,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TerminalColors {
    pub bg: Color,
    pub fg: Color,
    pub cursor: Color,
    pub black: Color,
    pub red: Color,
    pub green: Color,
    pub yellow: Color,
    pub blue: Color,
    pub magenta: Color,
    pub cyan: Color,
    pub white: Color,
    pub bright_black: Color,
    pub bright_red: Color,
    pub bright_green: Color,
    pub bright_yellow: Color,
    pub bright_blue: Color,
    pub bright_magenta: Color,
    pub bright_cyan: Color,
    pub bright_white: Color,
}

fn xterm(bg: Color, fg: Color) -> TerminalColors {
    TerminalColors {
        bg,
        fg,
        cursor: fg,
        black: Color(0x00_0000),
        red: Color(0xcd_0000),
        green: Color(0x00_cd00),
        yellow: Color(0xcd_cd00),
        blue: Color(0x00_00ee),
        magenta: Color(0xcd_00cd),
        cyan: Color(0x00_cdcd),
        white: Color(0xe5_e5e5),
        bright_black: Color(0x7f_7f7f),
        bright_red: Color(0xff_0000),
        bright_green: Color(0x00_ff00),
        bright_yellow: Color(0xff_ff00),
        bright_blue: Color(0x5c_5cff),
        bright_magenta: Color(0xff_00ff),
        bright_cyan: Color(0x00_ffff),
        bright_white: Color(0xff_ffff),
    }
}
