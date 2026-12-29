use super::{CONTEXT, Down, End, Home, Left, Open, Right, TreeKey, Up};
use crate::design::{SpaceScale as _, SpaceStep, fixed, geometry::review, space};
use crate::kagan::Kagan;
use crate::kagan::actions::NAV_CONTEXT;
use crate::kagan::changes::counts;
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    Action, AnyElement, App, Context, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, Styled as _, Window, div,
};
use kg_domain::DiffFile;
use kg_kit::component::input::Input;
use kg_kit::component::scroll::ScrollableElement as _;
use kg_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use kg_ui_shared::review::tree::{
    FileRow, Folder, FolderRow, TreeOrder, TreeRow, compact_folder, file_row, folder_row,
    folder_tree, ordered_files, tree_order,
};
use std::collections::BTreeMap;
use std::rc::Rc;
impl Kagan {
    fn tree_key(
        &mut self,
        path: &str,
        rows: &[TreeRow],
        key: TreeKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = rows.iter().position(|row| row.path == path) else {
            return;
        };
        let row = &rows[index];
        let target = match key {
            TreeKey::Up => Some(index.saturating_sub(1)),
            TreeKey::Down => Some((index + 1).min(rows.len() - 1)),
            TreeKey::Home => Some(0),
            TreeKey::End => Some(rows.len() - 1),
            TreeKey::Left
                if row.folder
                    && self
                        .screen
                        .review()
                        .is_some_and(|review| !review.collapsed.contains(path)) =>
            {
                if let Some(review) = self.screen.review_mut() {
                    review.collapsed.insert(path.to_owned());
                }
                cx.notify();
                None
            }
            TreeKey::Left => rows[..index].iter().rposition(|candidate| {
                candidate.folder
                    && path
                        .strip_prefix(&candidate.path)
                        .is_some_and(|suffix| suffix.starts_with('/'))
            }),
            TreeKey::Right
                if row.folder
                    && self
                        .screen
                        .review()
                        .is_some_and(|review| review.collapsed.contains(path)) =>
            {
                if let Some(review) = self.screen.review_mut() {
                    review.collapsed.remove(path);
                }
                cx.notify();
                None
            }
            TreeKey::Right if row.folder && index + 1 < rows.len() => Some(index + 1),
            TreeKey::Open if row.folder => {
                if let Some(review) = self.screen.review_mut()
                    && !review.collapsed.remove(path)
                {
                    review.collapsed.insert(path.to_owned());
                }
                cx.notify();
                None
            }
            TreeKey::Open => {
                self.select_review_file(path, cx);
                None
            }
            TreeKey::Right => None,
        };
        if let Some(target) = target {
            if let Some(review) = self.screen.review_mut() {
                review.tree_focus = Some(rows[target].path.clone());
            }
            window.focus(&rows[target].focus, cx);
            cx.notify();
        }
    }
    pub(in crate::kagan) fn review_files(&self, visible: bool, cx: &Context<Self>) -> Vec<String> {
        let Some(review) = self.screen.review() else {
            return Vec::new();
        };
        let query = review.filter.read(cx).value().to_lowercase();
        let files: Vec<_> = self
            .changes
            .files(review.repo.as_deref())
            .iter()
            .filter(|file| !visible || file.path.to_lowercase().contains(&query))
            .collect();
        if !review.tree {
            return files.iter().map(|file| file.path.clone()).collect();
        }
        let root = folder_tree(&files);
        let mut order = Vec::new();
        let expanded = std::collections::BTreeSet::new();
        ordered_files(
            &root,
            "",
            if visible {
                &review.collapsed
            } else {
                &expanded
            },
            &mut order,
        );
        order
            .into_iter()
            .filter_map(|(path, folder)| (!folder).then_some(path))
            .collect()
    }
    pub(in crate::kagan) fn review_tree(
        &self,
        narrow: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(review) = self.screen.review() else {
            return div().into_any_element();
        };
        let query = review.filter.read(cx).value().to_lowercase();
        let files: Vec<&DiffFile> = self
            .changes
            .files(review.repo.as_deref())
            .iter()
            .filter(|file| file.path.to_lowercase().contains(&query))
            .collect();
        let root = folder_tree(&files);
        let order = tree_order(
            &root,
            &files,
            &TreeOrder {
                tree: review.tree,
                collapsed: &review.collapsed,
                focus: review.tree_focus.as_ref(),
                path: &review.path,
            },
            window,
            cx,
        );
        let lookup: BTreeMap<_, _> = order.iter().map(|row| (row.path.clone(), row)).collect();
        let rows = if review.tree {
            self.tree_rows(&root, "", 0, &lookup, window, cx)
        } else {
            files
                .iter()
                .map(|file| self.tree_file(file, &file.path, 0, &lookup, window, cx))
                .collect()
        };
        v_flex()
            .h_full()
            .w(gpui::px(review::TREE_WIDTH))
            .flex_shrink_0()
            .min_h_0()
            .border_l_1()
            .border_color(cx.theme().border)
            .child(Self::review_tree_header(review, narrow, window, cx))
            .child(Self::tree_list(rows, &order, &query, files.is_empty(), cx))
            .into_any_element()
    }
    fn review_tree_header(
        review: &crate::kagan::review::model::Review,
        narrow: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let focus = review.filter.focus_handle(cx);
        h_flex()
            .id("review-tree-bar")
            .ui_container()
            .h(gpui::px(fixed::BAR_HEIGHT))
            .flex_none()
            .px_sm(cx)
            .gap_sm(cx)
            .items_center()
            .border_b_1()
            .border_color(cx.theme().border)
            .when(narrow, |bar| {
                bar.child(Self::review_pane_toggle(review, cx))
            })
            .child(
                div()
                    .id("review-filter")
                    .flex_1()
                    .min_w_0()
                    .ui_observe_as(Facts::input("Filter files", &review.filter, cx))
                    .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                        window.focus(&focus, cx);
                    })
                    .child(
                        Input::new(&review.filter)
                            .text_size(gpui::px(crate::theme::type_body(cx)))
                            .small(),
                    ),
            )
            .child({
                let kagan = cx.entity();
                let mut group = crate::design::Segmented::new("review-tree-mode", "File list");
                for target in [true, false] {
                    let label = if target { "Tree" } else { "Path" };
                    let id = if target { "review-tree" } else { "review-path" };
                    let icon = if target {
                        kg_kit::icons::IconName::ListTree
                    } else {
                        kg_kit::icons::IconName::List
                    };
                    let kagan = kagan.clone();
                    group = group.segment(
                        crate::design::Segment::new(
                            id,
                            label,
                            review.tree == target,
                            move |_, window, cx| {
                                kagan.update(cx, |this, cx| {
                                    if let Some(review) = this.screen.review_mut() {
                                        review.tree = target;
                                    }
                                    this.focus_review(window, cx);
                                    cx.notify();
                                });
                            },
                        )
                        .icon(icon),
                    );
                }
                div().flex_none().child(group.render(window, cx))
            })
            .into_any_element()
    }
    fn tree_list(
        rows: Vec<AnyElement>,
        order: &std::rc::Rc<Vec<TreeRow>>,
        query: &str,
        empty: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .key_context(NAV_CONTEXT)
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .key_context(CONTEXT)
                    .flex_1()
                    .min_h_0()
                    .px_sm(cx)
                    .py(gpui::px(space(SpaceStep::Xs, cx)))
                    .ui_container()
                    .overflow_y_scrollbar()
                    .id("review-tree-list")
                    .on_action(Self::on_tree::<Up>(order, TreeKey::Up, cx))
                    .on_action(Self::on_tree::<Down>(order, TreeKey::Down, cx))
                    .on_action(Self::on_tree::<Left>(order, TreeKey::Left, cx))
                    .on_action(Self::on_tree::<Right>(order, TreeKey::Right, cx))
                    .on_action(Self::on_tree::<Home>(order, TreeKey::Home, cx))
                    .on_action(Self::on_tree::<End>(order, TreeKey::End, cx))
                    .on_action(Self::on_tree::<Open>(order, TreeKey::Open, cx))
                    .children(rows)
                    .when(empty, |list| {
                        list.child(
                            div()
                                .p(gpui::px(space(SpaceStep::Sm, cx)))
                                .type_body(cx)
                                .text_color(cx.theme().muted_foreground)
                                .child(format!("No files match “{query}”.")),
                        )
                    }),
            )
            .into_any_element()
    }
    fn on_tree<A: Action>(
        order: &std::rc::Rc<Vec<TreeRow>>,
        key: TreeKey,
        cx: &Context<Self>,
    ) -> impl Fn(&A, &mut Window, &mut App) + 'static {
        let order = order.clone();
        cx.listener(move |this, _: &A, window, cx| {
            if let Some(row) = order.iter().find(|row| row.focus.is_focused(window)) {
                this.tree_key(&row.path, &order, key, window, cx);
            }
        })
    }
    fn tree_rows(
        &self,
        folder: &Folder<'_>,
        parent: &str,
        depth: u16,
        lookup: &BTreeMap<String, &TreeRow>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        for (name, child) in &folder.folders {
            let (name, path, child) = compact_folder(name, child, parent);
            let collapsed = self
                .screen
                .review()
                .is_some_and(|review| review.collapsed.contains(&path));
            let Some(item) = lookup.get(&path) else {
                continue;
            };
            let focus = item.focus.clone();
            let focused = focus.is_focused(window);
            let entity = cx.entity();
            let click_key = path.clone();
            let click_focus = focus.clone();
            let on_click = Rc::new(move |window: &mut Window, cx: &mut App| {
                entity.update(cx, |this, cx| {
                    if let Some(review) = this.screen.review_mut()
                        && !review.collapsed.remove(&click_key)
                    {
                        review.collapsed.insert(click_key.clone());
                    }
                    if let Some(review) = this.screen.review_mut() {
                        review.tree_focus = Some(click_key.clone());
                    }
                    window.focus(&click_focus, cx);
                    cx.notify();
                });
            });
            rows.push(folder_row(
                FolderRow {
                    name: &name,
                    path: &path,
                    count: child.count,
                    depth,
                    collapsed,
                    focused,
                    tab: item.tab,
                    focus: &focus,
                    on_click,
                },
                cx,
            ));
            if !collapsed {
                rows.extend(self.tree_rows(child, &path, depth + 1, lookup, window, cx));
            }
        }
        for file in &folder.files {
            let name = file.path.rsplit('/').next().unwrap_or(&file.path);
            rows.push(self.tree_file(file, name, depth, lookup, window, cx));
        }
        rows
    }
    fn tree_file(
        &self,
        file: &DiffFile,
        name: &str,
        depth: u16,
        lookup: &BTreeMap<String, &TreeRow>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let path = file.path.clone();
        let Some(item) = lookup.get(&path) else {
            return div().into_any_element();
        };
        let focus = item.focus.clone();
        let selected = self.screen.review().map(|review| &review.path) == Some(&path);
        let annotations = self.screen.review().map_or(0, |review| {
            self.agent_annotations
                .count(&review.thread, review.scope, &path)
        });
        let viewed = self.is_viewed(&file.path, cx);
        let entity = cx.entity();
        let click_path = path.clone();
        let click_focus = focus.clone();
        let on_click = Rc::new(move |window: &mut Window, cx: &mut App| {
            entity.update(cx, |this, cx| {
                if let Some(review) = this.screen.review_mut() {
                    review.tree_focus = Some(click_path.clone());
                }
                this.select_review_file(&click_path, cx);
                window.focus(&click_focus, cx);
            });
        });
        file_row(
            FileRow {
                file,
                name,
                path: &path,
                kind: counts::kind(file.status),
                depth,
                viewed,
                selected,
                tab: item.tab,
                annotations,
                focus: &focus,
                on_click,
            },
            window,
            cx,
        )
    }
}
