use clap::Subcommand;
use kg_domain::ThreadId;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Subcommand)]
pub enum BrowserOp {
    /// Give this thread the Browser tab's page and load a URL
    Open {
        url: String,
        #[arg(long, value_name = "ID")]
        tab: Option<u32>,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    /// The page this thread drives: thread, url, title, and whether the tab is drawn
    Status {
        #[arg(long, value_name = "ID")]
        tab: Option<u32>,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    /// Controls and text on the page, each control with a ref for the next command
    Snapshot {
        #[arg(long, value_name = "ID")]
        tab: Option<u32>,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    /// Load another URL in the page
    Goto {
        url: String,
        #[arg(long, value_name = "ID")]
        tab: Option<u32>,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    /// Go back in the page's history
    Back {
        #[arg(long, value_name = "ID")]
        tab: Option<u32>,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    /// Go forward in the page's history
    Forward {
        #[arg(long, value_name = "ID")]
        tab: Option<u32>,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    /// Load the page again
    Reload {
        #[arg(long, value_name = "ID")]
        tab: Option<u32>,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    /// Click the control with this ref
    Click {
        #[arg(value_name = "ref")]
        ref_id: u32,
        #[arg(long, value_name = "ID")]
        tab: Option<u32>,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    #[command(about = "Hover the control with this ref")]
    Hover {
        #[arg(
            value_name = "ref",
            help = "The control's ref from the latest snapshot"
        )]
        ref_id: u32,
        #[arg(long, value_name = "ID")]
        tab: Option<u32>,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    /// Set a control's text, or read it from --file
    Fill {
        #[arg(value_name = "ref")]
        ref_id: u32,
        /// The text. Omit it when `--file` is set
        #[arg(required_unless_present = "file", conflicts_with = "file")]
        text: Option<String>,
        /// Read the text from this path, or `-` for stdin
        #[arg(long, value_name = "PATH")]
        file: Option<PathBuf>,
        #[arg(long, value_name = "ID")]
        tab: Option<u32>,
        #[arg(long, env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    /// Insert text into the focused control
    Type {
        text: String,
        #[arg(long, value_name = "ID")]
        tab: Option<u32>,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    /// Press enter, escape, tab, a letter, or an arrow
    Press {
        key: String,
        #[arg(long, value_name = "ID")]
        tab: Option<u32>,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    /// Choose a <select> option by value or label
    Select {
        #[arg(value_name = "ref")]
        ref_id: u32,
        option: String,
        #[arg(long, value_name = "ID")]
        tab: Option<u32>,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    /// Scroll the page by dy pixels
    Scroll {
        #[arg(allow_hyphen_values = true)]
        dy: f32,
        #[arg(long, value_name = "ID")]
        tab: Option<u32>,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    #[command(about = "Wait for text, a selector, or the page to finish loading")]
    Wait {
        #[arg(
            long,
            value_name = "SUBSTR",
            help = "Wait until visible page text contains this"
        )]
        text: Option<String>,
        #[arg(
            long,
            value_name = "CSS",
            help = "Wait until this CSS selector matches an element"
        )]
        selector: Option<String>,
        #[arg(
            long,
            value_name = "MS",
            default_value_t = 10_000,
            help = "How long to wait, in milliseconds (at most 30000)"
        )]
        timeout_ms: u64,
        #[arg(long, value_name = "ID")]
        tab: Option<u32>,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    #[command(about = "Read captured console entries, clearing them with --clear")]
    Console {
        #[arg(long)]
        clear: bool,
        #[arg(long, value_name = "ID")]
        tab: Option<u32>,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    #[command(about = "Evaluate a JavaScript expression in the page and return its JSON result")]
    Eval {
        js: String,
        #[arg(long, value_name = "ID")]
        tab: Option<u32>,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    #[command(about = "Capture only the Browser tab's page to a PNG")]
    Screenshot {
        #[arg(long, help = "File to write. Omit to write under the data directory")]
        path: Option<PathBuf>,
        #[arg(long, value_name = "ID")]
        tab: Option<u32>,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    /// Stop driving; the page stays as the person's
    Close {
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    #[command(about = "List the Browser's tabs")]
    Tabs {
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    #[command(about = "Open a new Browser tab, optionally at a URL")]
    TabNew {
        #[arg(long, value_name = "URL")]
        url: Option<String>,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    #[command(about = "Select the Browser tab with this id")]
    TabSelect {
        #[arg(value_name = "id")]
        tab: u32,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    #[command(about = "Close a Browser tab; the active tab when id is omitted")]
    TabClose {
        #[arg(long, value_name = "ID")]
        tab: Option<u32>,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
}

impl From<BrowserOp> for kg_domain::BrowserOp {
    fn from(value: BrowserOp) -> Self {
        match browser_browserop_part_1(value) {
            Ok(value) => value,
            Err(value) => match browser_browserop_part_2(value) {
                Ok(value) => value,
                Err(_) => unreachable!("all BrowserOp variants are converted"),
            },
        }
    }
}

fn browser_browserop_part_1(value: BrowserOp) -> Result<kg_domain::BrowserOp, BrowserOp> {
    match value {
        BrowserOp::Open {
            url,
            tab,
            thread_id,
        } => Ok(kg_domain::BrowserOp::Open {
            url,
            tab,
            thread_id,
        }),
        BrowserOp::Status { tab, thread_id } => Ok(kg_domain::BrowserOp::Status { tab, thread_id }),
        BrowserOp::Snapshot { tab, thread_id } => {
            Ok(kg_domain::BrowserOp::Snapshot { tab, thread_id })
        }
        BrowserOp::Goto {
            url,
            tab,
            thread_id,
        } => Ok(kg_domain::BrowserOp::Goto {
            url,
            tab,
            thread_id,
        }),
        BrowserOp::Back { tab, thread_id } => Ok(kg_domain::BrowserOp::Back { tab, thread_id }),
        BrowserOp::Forward { tab, thread_id } => {
            Ok(kg_domain::BrowserOp::Forward { tab, thread_id })
        }
        BrowserOp::Reload { tab, thread_id } => Ok(kg_domain::BrowserOp::Reload { tab, thread_id }),
        BrowserOp::Click {
            ref_id,
            tab,
            thread_id,
        } => Ok(kg_domain::BrowserOp::Click {
            ref_id,
            tab,
            thread_id,
        }),
        BrowserOp::Hover {
            ref_id,
            tab,
            thread_id,
        } => Ok(kg_domain::BrowserOp::Hover {
            ref_id,
            tab,
            thread_id,
        }),
        BrowserOp::Fill {
            ref_id,
            text,
            file,
            tab,
            thread_id,
        } => Ok(kg_domain::BrowserOp::Fill {
            ref_id,
            text,
            file,
            tab,
            thread_id,
        }),
        BrowserOp::Type {
            text,
            tab,
            thread_id,
        } => Ok(kg_domain::BrowserOp::Type {
            text,
            tab,
            thread_id,
        }),
        BrowserOp::Press {
            key,
            tab,
            thread_id,
        } => Ok(kg_domain::BrowserOp::Press {
            key,
            tab,
            thread_id,
        }),
        BrowserOp::Select {
            ref_id,
            option,
            tab,
            thread_id,
        } => Ok(kg_domain::BrowserOp::Select {
            ref_id,
            option,
            tab,
            thread_id,
        }),
        BrowserOp::Scroll { dy, tab, thread_id } => {
            Ok(kg_domain::BrowserOp::Scroll { dy, tab, thread_id })
        }
        other => Err(other),
    }
}

fn browser_browserop_part_2(value: BrowserOp) -> Result<kg_domain::BrowserOp, BrowserOp> {
    match value {
        BrowserOp::Wait {
            text,
            selector,
            timeout_ms,
            tab,
            thread_id,
        } => Ok(kg_domain::BrowserOp::Wait {
            text,
            selector,
            timeout_ms,
            tab,
            thread_id,
        }),
        BrowserOp::Console {
            clear,
            tab,
            thread_id,
        } => Ok(kg_domain::BrowserOp::Console {
            clear,
            tab,
            thread_id,
        }),
        BrowserOp::Eval { js, tab, thread_id } => {
            Ok(kg_domain::BrowserOp::Eval { js, tab, thread_id })
        }
        BrowserOp::Screenshot {
            path,
            tab,
            thread_id,
        } => Ok(kg_domain::BrowserOp::Screenshot {
            path,
            tab,
            thread_id,
        }),
        BrowserOp::Close { thread_id } => Ok(kg_domain::BrowserOp::Close { thread_id }),
        BrowserOp::Tabs { thread_id } => Ok(kg_domain::BrowserOp::Tabs { thread_id }),
        BrowserOp::TabNew { url, thread_id } => Ok(kg_domain::BrowserOp::TabNew { url, thread_id }),
        BrowserOp::TabSelect { tab, thread_id } => {
            Ok(kg_domain::BrowserOp::TabSelect { tab, thread_id })
        }
        BrowserOp::TabClose { tab, thread_id } => {
            Ok(kg_domain::BrowserOp::TabClose { tab, thread_id })
        }
        other => Err(other),
    }
}
