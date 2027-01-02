use kg_domain::{Link, ThreadId};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RootTab {
    #[default]
    Threads,
    Approvals,
    Settings,
}

impl RootTab {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Threads => "Threads",
            Self::Approvals => "Approvals",
            Self::Settings => "Settings",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThreadTab {
    Chat,
    Terminal,
    Changes,
    Approvals,
}

impl ThreadTab {
    #[must_use]
    pub const fn default_for(link: Link) -> Self {
        match link {
            Link::Acp => Self::Chat,
            Link::Terminal => Self::Terminal,
        }
    }

    #[must_use]
    pub const fn tabs_for(link: Link) -> &'static [Self] {
        match link {
            Link::Acp => &[Self::Chat, Self::Changes, Self::Approvals],
            Link::Terminal => &[Self::Terminal, Self::Chat, Self::Changes, Self::Approvals],
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Chat => "Chat",
            Self::Terminal => "Terminal",
            Self::Changes => "Changes",
            Self::Approvals => "Approvals",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    Pair,
    Threads,
    Root(RootTab),
    NewThread,
    Thread { id: ThreadId, tab: ThreadTab },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Navigation {
    stack: Vec<Route>,
}

impl Default for Navigation {
    fn default() -> Self {
        Self::new(Route::Pair)
    }
}

impl Navigation {
    #[must_use]
    pub fn new(initial: Route) -> Self {
        Self {
            stack: vec![initial],
        }
    }

    #[must_use]
    pub fn current(&self) -> &Route {
        self.stack.last().unwrap_or(&Route::Pair)
    }

    #[must_use]
    pub fn can_go_back(&self) -> bool {
        self.stack.len() > 1
    }

    pub fn push(&mut self, route: Route) {
        if self.current() != &route {
            self.stack.push(route);
        }
    }

    pub fn replace_root(&mut self, route: Route) {
        self.stack.clear();
        self.stack.push(route);
    }

    pub fn pop(&mut self) -> bool {
        if self.stack.len() > 1 {
            self.stack.pop();
            true
        } else {
            false
        }
    }

    pub fn set_thread_tab(&mut self, tab: ThreadTab) -> bool {
        let Some(Route::Thread { tab: current, .. }) = self.stack.last_mut() else {
            return false;
        };
        if *current == tab {
            return false;
        }
        *current = tab;
        true
    }
}
