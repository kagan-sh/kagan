use crate::design::{ROW_ONE_LINE, SpaceStep, fixed, geometry::review, space};
use crate::theme::{self, TypeScale as _};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, ElementId, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use kg_domain::{DiffFile, DiffStatus};
use kg_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex};
use kg_kit::icons::IconName;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
#[derive(Default)]
pub struct Folder<'a> {
    pub folders: BTreeMap<&'a str, Folder<'a>>,
    pub files: Vec<&'a DiffFile>,
    pub count: usize,
}
pub struct TreeRow {
    pub path: String,
    pub folder: bool,
    pub focus: FocusHandle,
    pub tab: bool,
}
pub struct TreeOrder<'a> {
    pub tree: bool,
    pub collapsed: &'a BTreeSet<String>,
    pub focus: Option<&'a String>,
    pub path: &'a str,
}
pub fn ordered_files(
    folder: &Folder<'_>,
    parent: &str,
    collapsed: &BTreeSet<String>,
    out: &mut Vec<(String, bool)>,
) {
    for (name, child) in &folder.folders {
        let (_, path, child) = compact_folder(name, child, parent);
        out.push((path.clone(), true));
        if !collapsed.contains(&path) {
            ordered_files(child, &path, collapsed, out);
        }
    }
    out.extend(folder.files.iter().map(|file| (file.path.clone(), false)));
}
#[must_use]
pub fn folder_tree<'a>(files: &[&'a DiffFile]) -> Folder<'a> {
    let mut root = Folder::default();
    for file in files {
        let mut folder = &mut root;
        folder.count += 1;
        let parts: Vec<_> = file.path.split('/').collect();
        for part in &parts[..parts.len().saturating_sub(1)] {
            folder = folder.folders.entry(part).or_default();
            folder.count += 1;
        }
        folder.files.push(file);
    }
    root
}
#[must_use]
pub fn compact_folder<'a>(
    name: &str,
    child: &'a Folder<'a>,
    parent: &str,
) -> (String, String, &'a Folder<'a>) {
    let mut name = name.to_owned();
    let mut path = if parent.is_empty() {
        name.clone()
    } else {
        format!("{parent}/{name}")
    };
    let mut child = child;
    while child.files.is_empty() && child.folders.len() == 1 {
        let Some((next, nested)) = child.folders.first_key_value() else {
            break;
        };
        name.push('/');
        name.push_str(next);
        path.push('/');
        path.push_str(next);
        child = nested;
    }
    (name, path, child)
}
#[must_use]
pub fn tree_order(
    root: &Folder<'_>,
    files: &[&DiffFile],
    order: &TreeOrder<'_>,
    window: &mut Window,
    cx: &mut App,
) -> Rc<Vec<TreeRow>> {
    let mut paths = Vec::new();
    if order.tree {
        ordered_files(root, "", order.collapsed, &mut paths);
    } else {
        paths.extend(files.iter().map(|file| (file.path.clone(), false)));
    }
    let active = order
        .focus
        .filter(|path| paths.iter().any(|(candidate, _)| candidate == *path))
        .or_else(|| {
            paths
                .iter()
                .find(|(path, _)| *path == order.path)
                .map(|(path, _)| path)
        })
        .or_else(|| paths.first().map(|(path, _)| path))
        .cloned();
    Rc::new(
        paths
            .into_iter()
            .map(|(path, folder)| {
                let focus =
                    crate::design::tab_stop(window, cx, format!("review-tree-focus-{path}"));
                TreeRow {
                    tab: active.as_ref() == Some(&path),
                    path,
                    folder,
                    focus,
                }
            })
            .collect(),
    )
}
pub type RowAction = Rc<dyn Fn(&mut Window, &mut App)>;

pub struct FolderRow<'a> {
    pub name: &'a str,
    pub path: &'a str,
    pub count: usize,
    pub depth: u16,
    pub collapsed: bool,
    pub focused: bool,
    pub tab: bool,
    pub focus: &'a FocusHandle,
    pub on_click: RowAction,
}
#[must_use]
pub fn folder_row(row: FolderRow<'_>, cx: &mut App) -> AnyElement {
    let FolderRow {
        name,
        path,
        count,
        depth,
        collapsed,
        focused,
        tab,
        focus,
        on_click,
    } = row;
    h_flex()
        .id(ElementId::Name(format!("review-folder-{path}").into()))
        .ui_observe_as(Facts {
            focus: Some(focus.clone()),
            ..Facts::button(path.to_owned())
        })
        .track_focus(focus)
        .tab_stop(tab)
        .border_1()
        .border_color(gpui::transparent_black())
        .when(focused, |row| row.border_color(cx.theme().ring))
        .pl(px(
            f32::from(depth) * review::TREE_DEPTH_STEP + review::TREE_FOLDER_INSET
        ))
        .pr(px(space(SpaceStep::Sm, cx)))
        .h(px(ROW_ONE_LINE))
        .gap(px(space(SpaceStep::Xs, cx)))
        .rounded(cx.theme().radius)
        .type_body(cx)
        .hover(|row| row.bg(cx.theme().list_hover))
        .child(
            Icon::new(if collapsed {
                IconName::ChevronRight
            } else {
                IconName::ChevronDown
            })
            .xsmall()
            .text_color(cx.theme().muted_foreground),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_ellipsis()
                .text_color(cx.theme().muted_foreground)
                .child(name.to_owned()),
        )
        .child(
            div()
                .text_color(cx.theme().muted_foreground)
                .child(count.to_string()),
        )
        .on_click(move |_, window, cx| on_click(window, cx))
        .into_any_element()
}
pub struct FileRow<'a> {
    pub file: &'a DiffFile,
    pub name: &'a str,
    pub path: &'a str,
    pub kind: &'static str,
    pub depth: u16,
    pub viewed: bool,
    pub selected: bool,
    pub tab: bool,
    pub annotations: usize,
    pub focus: &'a FocusHandle,
    pub on_click: RowAction,
}
#[must_use]
pub fn file_row(row: FileRow<'_>, window: &Window, cx: &mut App) -> AnyElement {
    let FileRow {
        file,
        name,
        path,
        kind,
        depth,
        viewed,
        selected,
        tab,
        annotations,
        focus,
        on_click,
    } = row;
    let focused = focus.is_focused(window);
    h_flex()
        .id(ElementId::Name(format!("review-file-{path}").into()))
        .ui_observe_as(Facts {
            focus: Some(focus.clone()),
            selected: Some(selected),
            ..Facts::button(path.to_owned())
        })
        .track_focus(focus)
        .tab_stop(tab)
        .border_1()
        .border_color(gpui::transparent_black())
        .when(focused, |row| row.border_color(cx.theme().ring))
        .pl(px(
            f32::from(depth) * review::TREE_DEPTH_STEP + review::TREE_FILE_INSET
        ))
        .pr(px(space(SpaceStep::Sm, cx)))
        .h(px(ROW_ONE_LINE))
        .gap(px(space(SpaceStep::Xs, cx)))
        .rounded(cx.theme().radius)
        .type_body(cx)
        .when(selected, |row| row.bg(cx.theme().list_active))
        .hover(|row| row.bg(cx.theme().list_hover))
        .child(
            div()
                .w(px(fixed::KIND_COLUMN))
                .type_caption(cx)
                .font_family(cx.theme().mono_font_family.clone())
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(cx.theme().muted_foreground)
                .child(kind),
        )
        .child(file_name(file, name, viewed, selected, cx))
        .when(viewed, |row| row.child("✓"))
        .when(annotations > 0, |row| {
            row.child(
                div()
                    .id(ElementId::Name(
                        format!("review-file-annotations-{path}").into(),
                    ))
                    .ui_observe_as(Facts::label("Agent annotations", annotations.to_string()))
                    .flex_none()
                    .type_caption(cx)
                    .text_color(cx.theme().info)
                    .child(annotations.to_string()),
            )
        })
        .when(file.added > 0, |row| {
            row.child(
                div()
                    .type_caption(cx)
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_color(theme::added(cx))
                    .child(format!("+{}", file.added)),
            )
        })
        .when(file.removed > 0, |row| {
            row.child(
                div()
                    .type_caption(cx)
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_color(cx.theme().danger)
                    .child(format!("−{}", file.removed)),
            )
        })
        .on_click(move |_, window, cx| on_click(window, cx))
        .into_any_element()
}
fn file_name(file: &DiffFile, name: &str, viewed: bool, selected: bool, cx: &App) -> AnyElement {
    let (folder, base) = name
        .rsplit_once('/')
        .map_or(("", name), |(directory, name)| (directory, name));
    h_flex()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .when(viewed && !selected, |name| {
                    name.text_color(cx.theme().muted_foreground)
                })
                .when(file.status == DiffStatus::Deleted, |name| {
                    name.line_through().text_color(cx.theme().muted_foreground)
                })
                .child(base.to_owned()),
        )
        .when(!folder.is_empty(), |row| {
            row.child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("  {folder}")),
            )
        })
        .into_any_element()
}
