use super::value::DropSide;
use clap::Subcommand;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Subcommand)]
pub enum UiOp {
    /// Observed elements with stable ids, roles, bounds, and focus state
    Snapshot {
        #[arg(long, default_value_t = 0)]
        window: u32,
    },
    /// Click the center of an element. `--within` picks the one inside that element, when several match
    Click {
        element_id: String,
        #[arg(long)]
        within: Option<String>,
        #[arg(long, default_value_t = 0)]
        window: u32,
    },
    #[command(about = "Set a web page control's text")]
    Fill {
        element_id: String,
        text: String,
        #[arg(long, default_value_t = 0)]
        window: u32,
    },
    /// Send text to the focused control
    Type {
        text: String,
        #[arg(long, default_value_t = 0)]
        window: u32,
    },
    #[command(
        about = "Press enter, escape, tab, a letter, or an arrow in the web page the ref names"
    )]
    Press {
        element_id: String,
        key: String,
        #[arg(long, default_value_t = 0)]
        window: u32,
    },
    #[command(about = "Choose a web page select control's option")]
    Select {
        element_id: String,
        option: String,
        #[arg(long, default_value_t = 0)]
        window: u32,
    },
    /// Send one or more keystrokes separated by spaces, such as escape, cmd-, or "f7 f8"; keys never outlive the command
    Key {
        keystroke: String,
        #[arg(long, default_value_t = 0)]
        window: u32,
    },
    /// Attach a file to the shown chat's prompt, as a drop would
    Attach {
        /// The file to attach
        path: PathBuf,
        #[arg(long, default_value_t = 0)]
        window: u32,
    },
    /// Scroll an element by dy pixels: a negative dy scrolls down, a positive dy scrolls up
    Scroll {
        element_id: String,
        #[arg(allow_negative_numbers = true)]
        dy: f32,
        #[arg(long)]
        within: Option<String>,
        #[arg(long, default_value_t = 0)]
        window: u32,
    },
    /// Press an element, drag it onto another, and release. `--at` picks the target's top quarter,
    /// middle or bottom quarter. `--hold` keeps the button down: finish with `kg ui drop`, or cancel
    /// with `kg ui key escape`
    Drag {
        from: String,
        to: String,
        #[arg(long, value_enum, default_value_t)]
        at: DropSide,
        /// Pick both elements inside the element with this id
        #[arg(long)]
        within: Option<String>,
        #[arg(long)]
        hold: bool,
        #[arg(long, default_value_t = 0)]
        window: u32,
    },
    /// Release a drag that `kg ui drag --hold` left held, where the pointer is
    Drop {
        #[arg(long, default_value_t = 0)]
        window: u32,
    },
    /// Save a PNG without focusing the window
    Screenshot {
        path: PathBuf,
        #[arg(long, default_value_t = 0)]
        window: u32,
    },
    /// Resize an offscreen window, so a narrow state can be captured
    Resize {
        width: u16,
        height: u16,
        #[arg(long, default_value_t = 0)]
        window: u32,
    },
}

forward_enum! {
    UiOp => kg_domain::UiOp {
        Snapshot { window };
        Click { element_id, within, window };
        Fill { element_id, text, window };
        Type { text, window };
        Press { element_id, key, window };
        Select { element_id, option, window };
        Key { keystroke, window };
        Attach { path, window };
        Scroll { element_id, dy, within, window };
        Drag { from, to, at: into, within, hold, window };
        Drop { window };
        Screenshot { path, window };
        Resize { width, height, window };
    }
}
