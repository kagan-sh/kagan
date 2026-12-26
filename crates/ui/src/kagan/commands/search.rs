use crate::kagan::commands::state::{CommandList, Mode};
use std::rc::Rc;
use std::time::Duration;

use crate::theme::{SpaceStep, TypeScale as _, space};
use gpui::{
    Context, ElementId, InteractiveElement as _, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, div, px, relative,
};
use kg_domain::{Found, Op, OpResult, SEARCH_DEFAULT, ThreadOp};
use kg_kit::component::command::{Command, CommandGroup, CommandItem};
use kg_kit::component::{ActiveTheme as _, IndexPath, h_flex, v_flex};

use crate::design::geometry::pages;
use crate::kagan::Kagan;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

pub(super) const SEARCH_DEBOUNCE: Duration = Duration::from_millis(120);

impl Kagan {
    fn open_found(&mut self, found: Found, window: &mut Window, cx: &mut Context<Self>) {
        if self.close_commands(window, cx).is_none() {
            return;
        }
        let id = found.thread_id;
        self.select(id.clone(), window, cx);
        let Some(snippet) = found.snippet else {
            return;
        };
        // The host keeps where a view was scrolled, so it goes to the bottom first.
        let op = Op::Thread(ThreadOp::Scroll {
            id: id.clone(),
            lines: -10_000,
            terminal: None,
        });
        let bottom = crate::kagan::dispatch::send(op, cx);
        cx.spawn(async move |_, cx| {
            if bottom.await.is_ok() {
                let lines = i32::try_from(snippet.scroll).unwrap_or(i32::MAX);
                let back = cx.update(|cx| {
                    let op = Op::Thread(ThreadOp::Scroll {
                        id,
                        lines,
                        terminal: None,
                    });
                    crate::kagan::dispatch::send(op, cx)
                });
                _ = back.await;
            }
        })
        .detach();
    }

    pub(super) fn find_threads(
        &mut self,
        query: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(list) = self.commands.as_mut() else {
            return;
        };
        list.found.clear();
        list.failed = None;
        list.state
            .update(cx, |state, cx| state.set_loading(true, window, cx));
        let op = Op::Thread(ThreadOp::Search {
            text: query.to_owned(),
            limit: Some(SEARCH_DEFAULT),
            archived: true,
        });
        let now = cx.background_executor().now();
        let rapid = !query.is_empty()
            && list.last_query.as_deref() != Some(query)
            && list
                .last_search
                .is_some_and(|at| now.saturating_duration_since(at) < SEARCH_DEBOUNCE);
        if !query.is_empty() {
            list.last_search = Some(now);
        }
        list.last_query = Some(query.to_owned());
        let wait = if rapid {
            SEARCH_DEBOUNCE
        } else {
            Duration::ZERO
        };
        // Replacing the task drops the search it waits on, so an older query stops there.
        list.search = cx.spawn_in(window, async move |this, cx| {
            if !wait.is_zero() {
                cx.background_executor().timer(wait).await;
            }
            let Ok(task) = cx.update(|_, cx| crate::kagan::dispatch::send(op, cx)) else {
                return;
            };
            let (found, failed) = match task.await {
                Ok(OpResult::Found(found)) => (found, None),
                Ok(_) => (
                    Vec::new(),
                    Some("Search gave an unexpected answer.".to_owned()),
                ),
                Err(error) => (Vec::new(), Some(format!("Search failed: {error}"))),
            };
            _ = this.update_in(cx, |this, window, cx| {
                if let Some(list) = this.commands.as_mut() {
                    list.found = found;
                    list.failed = failed.map(SharedString::from);
                    list.state
                        .update(cx, |state, cx| state.set_loading(false, window, cx));
                    cx.notify();
                }
            });
        });
        cx.notify();
    }
}

pub(super) fn threads(
    kagan: &Kagan,
    list: &CommandList,
    this: WeakEntity<Kagan>,
    cx: &mut Context<Kagan>,
) -> (Command, usize) {
    let (live, archived): (Vec<&Found>, Vec<&Found>) =
        list.found.iter().partition(|found| !found.archived);
    let opened: Rc<Vec<Vec<Found>>> = Rc::new(
        [&live, &archived]
            .into_iter()
            .map(|group| group.iter().map(|found| (*found).clone()).collect())
            .collect(),
    );
    // The folder a name collides on, in the same words the sidebar gives a project.
    let suffixes = {
        let sidebar = kagan.sidebar.read(cx);
        crate::kagan::sidebar::parent_suffixes(&sidebar.listing.projects)
    };
    let fade = crate::design::overlay::list_fade(
        2,
        list.found.iter().map(|found| {
            if found.snippet.is_some() {
                crate::design::ROW_TWO_LINE
            } else {
                crate::design::ROW_ONE_LINE
            }
        }),
    );
    let page = super::page_rows(list.found.iter().map(|found| {
        if found.snippet.is_some() {
            crate::design::ROW_TWO_LINE
        } else {
            crate::design::ROW_ONE_LINE
        }
    }));
    let empty = list
        .failed
        .clone()
        .unwrap_or_else(|| SharedString::from("No threads match."));
    let query = list.query.clone();
    let mut command = Command::new(&list.state)
        .searchable(false)
        .bordered(false)
        .max_h(px(pages::COMMAND_HEIGHT))
        .header(move |_, window, cx| super::search_row(Mode::Threads, &query, window, cx))
        .empty(move |_, _, cx| {
            div()
                .id("command-threads-empty")
                .ui_container()
                .aria_label(empty.clone())
                .p(px(space(SpaceStep::Md, cx)))
                .text_color(cx.theme().muted_foreground)
                .child(empty.clone())
        })
        .on_confirm(move |index: IndexPath, window, cx| {
            let Some(found) = opened
                .get(index.section)
                .and_then(|group| group.get(index.row))
                .cloned()
            else {
                return;
            };
            _ = this.update(cx, |this, cx| this.open_found(found, window, cx));
        })
        .footer(move |_, _, cx| crate::design::overlay::footer(None, fade, cx));
    for (title, group) in [("Threads", live), ("Archived", archived)] {
        let items: Vec<CommandItem> = group
            .into_iter()
            .cloned()
            .map(|found| {
                let suffix = suffixes.get(&found.project_id).cloned();
                found_item(found, suffix)
            })
            .collect();
        command = command.group(CommandGroup::new().label(title).items(items));
    }
    (command, page)
}

fn found_item(found: Found, suffix: Option<String>) -> CommandItem {
    CommandItem::new()
        .label(found.title.clone())
        .child(move |_, cx| {
            let muted = cx.theme().muted_foreground;
            let project = match &suffix {
                Some(suffix) => format!("{} · {suffix}", found.project),
                None => found.project.clone(),
            };
            v_flex()
                .id(ElementId::Name(
                    format!("found-{}", found.thread_id.0).into(),
                ))
                .ui_observe_as(Facts {
                    value: found
                        .snippet
                        .as_ref()
                        .map(|snippet| snippet.text.clone().into()),
                    ..Facts::button(found.title.clone())
                })
                .w_full()
                .min_w_0()
                .line_height(relative(1.2))
                .h(px(if found.snippet.is_some() {
                    pages::COMMAND_ROW_TWO_CONTENT
                } else {
                    pages::COMMAND_ROW_ONE_CONTENT
                }))
                .child(
                    h_flex()
                        .gap(px(space(SpaceStep::Sm, cx)))
                        .items_center()
                        .child(div().min_w_0().text_ellipsis().child(found.title.clone()))
                        .child(
                            div()
                                .flex_shrink_0()
                                .type_caption(cx)
                                .text_color(muted)
                                .child(project),
                        ),
                )
                .children(found.snippet.as_ref().map(|snippet| {
                    div()
                        .type_caption(cx)
                        .text_color(muted)
                        .text_ellipsis()
                        .child(snippet.text.clone())
                }))
        })
}

#[cfg(test)]
#[cfg(unix)]
pub(crate) fn found(kagan: &Kagan) -> Option<Vec<(kg_domain::ThreadId, bool)>> {
    kagan.commands.as_ref().map(|list| {
        list.found
            .iter()
            .map(|found| (found.thread_id.clone(), found.archived))
            .collect()
    })
}
