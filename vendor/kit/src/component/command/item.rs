use std::rc::Rc;

use gpui::{Action, AnyElement, App, IntoElement, SharedString, Window};

use crate::component::{Disableable, Icon};

pub struct CommandItem {
    label: Option<SharedString>,
    keywords: Vec<SharedString>,
    pub(crate) icon: Option<Box<Icon>>,
    pub(crate) action: Option<Box<dyn Action>>,
    pub(crate) checked: bool,
    disabled: bool,
    pub(crate) content: Option<Rc<CommandItemContent>>,
}

impl Clone for CommandItem {
    fn clone(&self) -> Self {
        Self {
            label: self.label.clone(),
            keywords: self.keywords.clone(),
            icon: self.icon.clone(),
            action: self.action.as_ref().map(|action| action.boxed_clone()),
            checked: self.checked,
            disabled: self.disabled,
            content: self.content.clone(),
        }
    }
}

impl CommandItem {
    pub fn new() -> Self {
        Self {
            label: None,
            keywords: Vec::new(),
            icon: None,
            action: None,
            checked: false,
            disabled: false,
            content: None,
        }
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn icon(mut self, icon: impl Into<Icon>) -> Self {
        self.icon = Some(Box::new(icon.into()));
        self
    }

    pub fn action(mut self, action: Box<dyn Action>) -> Self {
        self.action = Some(action);
        self
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    pub fn keywords<I, S>(mut self, keywords: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<SharedString>,
    {
        self.keywords
            .extend(keywords.into_iter().map(|keyword| keyword.into()));
        self
    }

    pub fn child<F, E>(mut self, builder: F) -> Self
    where
        F: Fn(&mut Window, &mut App) -> E + 'static,
        E: IntoElement,
    {
        self.content = Some(Rc::new(move |window, cx| {
            builder(window, cx).into_any_element()
        }));
        self
    }

    pub(crate) fn is_disabled(&self) -> bool {
        self.disabled
    }

    pub(crate) fn matches_lowercase(&self, query_lower: &str) -> bool {
        if query_lower.is_empty() {
            return true;
        }

        self.label
            .as_ref()
            .is_some_and(|label| contains_ignore_case(label, query_lower))
            || self
                .keywords
                .iter()
                .any(|keyword| contains_ignore_case(keyword, query_lower))
    }

    pub(crate) fn label_text(&self) -> Option<&SharedString> {
        self.label.as_ref()
    }

    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.content.is_none()
            && other.content.is_none()
            && self.label == other.label
            && self.keywords == other.keywords
            && match (&self.icon, &other.icon) {
                (Some(icon), Some(other)) => icon.same_layout(other),
                (None, None) => true,
                _ => false,
            }
            && self.checked == other.checked
            && self.disabled == other.disabled
            && match (&self.action, &other.action) {
                (Some(action), Some(other)) => action.partial_eq(other.as_ref()),
                (None, None) => true,
                _ => false,
            }
    }
}

impl Default for CommandItem {
    fn default() -> Self {
        Self::new()
    }
}

pub(crate) type CommandItemContent = dyn Fn(&mut Window, &mut App) -> AnyElement;

fn contains_ignore_case(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    if haystack.is_ascii() && needle_lower.is_ascii() {
        let needle = needle_lower.as_bytes();
        haystack
            .as_bytes()
            .windows(needle.len())
            .any(|window| window.eq_ignore_ascii_case(needle))
    } else {
        haystack.to_lowercase().contains(needle_lower)
    }
}

impl Disableable for CommandItem {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

pub struct CommandGroup {
    heading: Option<SharedString>,
    pub(crate) items: Vec<CommandItem>,
}

impl Clone for CommandGroup {
    fn clone(&self) -> Self {
        Self {
            heading: self.heading.clone(),
            items: self.items.clone(),
        }
    }
}

impl CommandGroup {
    pub fn new() -> Self {
        Self {
            heading: None,
            items: Vec::new(),
        }
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.heading = Some(label.into());
        self
    }

    pub fn item(mut self, item: CommandItem) -> Self {
        self.items.push(item);
        self
    }

    pub fn items(mut self, items: impl IntoIterator<Item = CommandItem>) -> Self {
        self.items.extend(items);
        self
    }

    pub fn heading(&self) -> Option<&SharedString> {
        self.heading.as_ref()
    }

    fn same_layout(&self, other: &Self) -> bool {
        self.heading == other.heading
            && self.items.len() == other.items.len()
            && self
                .items
                .iter()
                .zip(&other.items)
                .all(|(item, other)| item.same_layout(other))
    }
}

pub enum CommandEntry {
    Item(CommandItem),
    Group(CommandGroup),
    Separator,
}

impl CommandEntry {
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Item(item), Self::Item(other)) => item.same_layout(other),
            (Self::Group(group), Self::Group(other)) => group.same_layout(other),
            (Self::Separator, Self::Separator) => true,
            _ => false,
        }
    }
}

impl Clone for CommandEntry {
    fn clone(&self) -> Self {
        match self {
            Self::Item(item) => Self::Item(item.clone()),
            Self::Group(group) => Self::Group(group.clone()),
            Self::Separator => Self::Separator,
        }
    }
}

impl From<CommandItem> for CommandEntry {
    fn from(item: CommandItem) -> Self {
        Self::Item(item)
    }
}

impl From<CommandGroup> for CommandEntry {
    fn from(group: CommandGroup) -> Self {
        Self::Group(group)
    }
}
