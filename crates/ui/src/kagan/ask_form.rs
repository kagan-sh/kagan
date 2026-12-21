use std::collections::{BTreeMap, BTreeSet};

use gpui::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, FocusHandle,
    InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, Toggled, Window, div, px,
};
use kg_domain::{
    ASK_TEXT_MAX_CHARS, AskField, InteractionOption, PendingInteraction, PendingInteractionId,
    ThreadId,
};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::input::{Input, InputState};
use kg_kit::component::menu::PopupMenuItem;
use kg_kit::component::{h_flex, v_flex};
use serde_json::{Value, json};

use super::{Kagan, Shown, controls::control, screen::Center};
use crate::design::geometry::pages;
use crate::theme::{SpaceScale as _, SpaceStep, TypeScale as _, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

#[derive(Clone)]
pub(super) struct Draft {
    texts: BTreeMap<String, Entity<InputState>>,
    flags: BTreeMap<String, bool>,
    picks: BTreeMap<String, Option<String>>,
    errors: BTreeMap<String, String>,
    error: Option<String>,
    pub(super) choice: Option<String>,
    pub(super) other: Option<Entity<InputState>>,
}

#[derive(Default)]
pub(super) struct Asks {
    pub(super) drafts: BTreeMap<PendingInteractionId, Draft>,
    pub(super) collapsed: BTreeSet<PendingInteractionId>,
    pub(super) card: Option<FocusHandle>,
    pub(super) shown: Option<PendingInteractionId>,
}

struct AsksGlobal(Entity<Asks>);
impl gpui::Global for AsksGlobal {}

pub(super) fn init(cx: &mut App) {
    let asks = cx.new(|_| Asks::default());
    cx.set_global(AsksGlobal(asks));
}

pub(super) fn global(cx: &App) -> Entity<Asks> {
    cx.global::<AsksGlobal>().0.clone()
}

impl Kagan {
    pub(super) fn sync_ask_drafts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let live: BTreeMap<PendingInteractionId, (Vec<AskField>, bool)> = self
            .questions
            .read(cx)
            .questions
            .iter()
            .filter_map(|asked| {
                asked
                    .fields
                    .as_ref()
                    .map(|fields| (asked.id.clone(), (fields.clone(), asked.other)))
            })
            .collect();
        let shown_ask = self.terminal_thread(cx).and_then(|id| {
            self.questions
                .read(cx)
                .questions
                .iter()
                .find(|asked| asked.thread_id == id && asked.fields.is_some())
                .map(|asked| asked.id.clone())
        });
        let open = self.docked_ask(cx).map(|asked| asked.id.0.clone());
        let thread = self.terminal_thread(cx);
        let terminal = matches!(self.screen.current(), Center::Work(Shown::Thread(_)));
        let asks = global(cx);
        let was = asks.read(cx).shown.clone();
        let had_card = asks.read(cx).card.is_some();
        asks.update(cx, |asks, cx| {
            asks.drafts.retain(|id, _| live.contains_key(id));
            asks.collapsed.retain(|id| live.contains_key(id));
            for (id, (fields, other)) in live {
                let draft = asks
                    .drafts
                    .entry(id)
                    .or_insert_with(|| Draft::new(&fields, other, window, cx));
                if other && draft.other.is_none() {
                    draft.other = Some(other_input(window, cx));
                }
            }
            asks.shown = shown_ask;
            match open {
                Some(id) => {
                    if asks.card.is_none() {
                        let focus = crate::kagan::tab_stop(
                            window,
                            cx,
                            ElementId::Name(super::ask_card::body_id(&id).into()),
                        );
                        asks.card = Some(focus.clone());
                        cx.defer_in(window, move |_, window, cx| {
                            window.focus(&focus, cx);
                        });
                    }
                }
                None => asks.card = None,
            }
        });
        if thread.is_none() {
            return;
        }
        let closed = global(cx).read(cx).shown.is_none();
        let card_closed = had_card && global(cx).read(cx).card.is_none();
        if (terminal && was.is_some() && closed) || card_closed {
            self.focus_work(window, cx);
        }
    }

    pub(super) fn docked_ask<'a>(&'a self, cx: &'a App) -> Option<&'a PendingInteraction> {
        if !self.center_drawn() {
            return None;
        }
        let Center::Work(Shown::Chat(view)) = self.screen.current() else {
            return None;
        };
        let shown = view.read(cx).thread().clone();
        self.questions
            .read(cx)
            .questions
            .iter()
            .find(|asked| asked.thread_id == shown && asked.fields.is_some())
    }

    pub(super) fn terminal_thread(&self, cx: &App) -> Option<kg_domain::ThreadId> {
        match self.screen.current() {
            Center::Work(Shown::Thread(view)) => Some(view.read(cx).thread().clone()),
            Center::Work(Shown::Chat(view)) => Some(view.read(cx).thread().clone()),
            _ => None,
        }
    }
}

fn other_input(window: &mut Window, cx: &mut Context<Asks>) -> Entity<InputState> {
    cx.new(|cx| InputState::new(window, cx).placeholder("Type your own answer…"))
}

pub(super) fn other_text(draft: &Draft, cx: &App) -> String {
    draft
        .other
        .as_ref()
        .map_or_default(|input| input.read(cx).value().to_string())
}

impl Draft {
    fn new(fields: &[AskField], other: bool, window: &mut Window, cx: &mut Context<Asks>) -> Self {
        let mut texts = BTreeMap::new();
        let mut flags = BTreeMap::new();
        let mut picks = BTreeMap::new();
        for field in fields {
            match field {
                AskField::String {
                    id,
                    default,
                    placeholder,
                    ..
                } => {
                    let default = default.clone();
                    let placeholder = placeholder.clone();
                    texts.insert(
                        id.clone(),
                        cx.new(|cx| {
                            let mut state = InputState::new(window, cx);
                            if let Some(default) = default {
                                state = state.default_value(default);
                            }
                            if let Some(placeholder) = placeholder {
                                state = state.placeholder(placeholder);
                            }
                            state
                        }),
                    );
                }
                AskField::Number { id, default, .. } => {
                    let default = *default;
                    texts.insert(
                        id.clone(),
                        cx.new(|cx| {
                            let mut state = InputState::new(window, cx);
                            if let Some(default) = default {
                                state = state.default_value(default.to_string());
                            }
                            state
                        }),
                    );
                }
                AskField::Boolean { id, default, .. } => {
                    flags.insert(id.clone(), default.unwrap_or(false));
                }
                AskField::Select {
                    id,
                    choices,
                    default,
                    required,
                    ..
                } => {
                    let pick = match default {
                        Some(default) => Some(default.clone()),
                        None if *required => choices.first().map(|choice| choice.id.clone()),
                        None => None,
                    };
                    picks.insert(id.clone(), pick);
                }
            }
        }
        Self {
            texts,
            flags,
            picks,
            errors: BTreeMap::new(),
            error: None,
            choice: None,
            other: other.then(|| other_input(window, cx)),
        }
    }

    pub(super) fn clear_errors(&mut self) {
        self.errors.clear();
        self.error = None;
    }

    fn values(
        &self,
        fields: &[AskField],
        cx: &App,
    ) -> Result<BTreeMap<String, Value>, (String, String)> {
        let mut values = BTreeMap::new();
        for field in fields {
            let value = match field {
                AskField::String { id, label, .. } => {
                    let text = self
                        .texts
                        .get(id)
                        .map_or_default(|input| input.read(cx).value().to_string());
                    if text.chars().count() > ASK_TEXT_MAX_CHARS {
                        return Err((
                            id.clone(),
                            format!("{label} is at most {ASK_TEXT_MAX_CHARS} characters"),
                        ));
                    }
                    Value::String(text)
                }
                AskField::Number { id, .. } => {
                    let text = self
                        .texts
                        .get(id)
                        .map_or_default(|input| input.read(cx).value().to_string());
                    let text = text.trim();
                    let number: i64 = text.parse().map_err(|_| {
                        (
                            field.id().to_owned(),
                            format!("{} needs a whole number", field.label()),
                        )
                    })?;
                    json!(number)
                }
                AskField::Boolean { id, .. } => {
                    Value::Bool(self.flags.get(id).copied().unwrap_or(false))
                }
                AskField::Select { id, .. } => self
                    .picks
                    .get(id)
                    .cloned()
                    .flatten()
                    .map_or(Value::Null, Value::String),
            };
            values.insert(field.id().to_owned(), value);
        }
        Ok(values)
    }
}

pub(super) fn fields(
    asked: &PendingInteraction,
    draft: &Draft,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let fields = asked.fields.as_deref().unwrap_or(&[]);
    let error = draft.error.clone();
    v_flex()
        .gap_sm(cx)
        .children(fields.iter().map(|field| {
            let control = match field {
                AskField::String { id, label, .. } | AskField::Number { id, label, .. } => {
                    text_field(asked, draft, id, label, cx)
                }
                AskField::Boolean { id, label, .. } => {
                    flag_field(asked, draft, id, label, window, cx)
                }
                AskField::Select { .. } => select_field(asked, draft, field, cx),
            };
            v_flex()
                .gap(px(space(SpaceStep::Xs, cx)))
                .child(control)
                .children(draft.errors.get(field.id()).map(|message| {
                    error_caption(
                        format!("ask-field-error-{}-{}", asked.id.0, field.id()),
                        message,
                        cx,
                    )
                }))
                .into_any_element()
        }))
        .children(
            error.map(|message| error_caption(format!("ask-error-{}", asked.id.0), &message, cx)),
        )
}

fn error_caption(id: String, message: &str, cx: &App) -> AnyElement {
    div()
        .id(ElementId::Name(id.into()))
        .ui_container()
        .type_caption(cx)
        .text_color(cx.theme().danger)
        .child(message.to_owned())
        .into_any_element()
}

fn field_label(label: &str, cx: &App) -> AnyElement {
    div()
        .type_caption(cx)
        .text_color(cx.theme().muted_foreground)
        .child(label.to_owned())
        .into_any_element()
}

fn text_field(
    asked: &PendingInteraction,
    draft: &Draft,
    id: &str,
    label: &str,
    cx: &App,
) -> AnyElement {
    let input = draft.texts.get(id).cloned();
    let scope = format!("ask-field-{}-{}", asked.id.0, id);
    v_flex()
        .gap(px(space(SpaceStep::Xs, cx)))
        .child(field_label(label, cx))
        .children(input.map(|input| {
            div()
                .id(ElementId::Name(scope.clone().into()))
                .ui_observe_as(Facts::input(label.to_owned(), &input, cx))
                .child(
                    Input::new(&input)
                        .text_size(px(crate::theme::type_body(cx)))
                        .into_any_element(),
                )
                .into_any_element()
        }))
        .into_any_element()
}

fn flag_field(
    asked: &PendingInteraction,
    draft: &Draft,
    id: &str,
    label: &str,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let on = draft.flags.get(id).copied().unwrap_or(false);
    let field_id = id.to_owned();
    let ask_id = asked.id.clone();
    let scope = format!("ask-field-{}-{}", asked.id.0, id);
    let switch_id = ElementId::Name(format!("ask-switch-{}-{}", asked.id.0, id).into());
    let focus = crate::kagan::tab_stop(window, cx, switch_id.clone());
    let toggle = std::rc::Rc::new(move |cx: &mut App| {
        global(cx).update(cx, |asks, cx| {
            if let Some(draft) = asks.drafts.get_mut(&ask_id) {
                draft.flags.insert(field_id.clone(), !on);
                draft.clear_errors();
                cx.notify();
            }
        });
    });
    let click = toggle.clone();
    h_flex()
        .gap_sm(cx)
        .items_center()
        .child(
            div()
                .id(ElementId::Name(scope.into()))
                .ui_observe_as(Facts {
                    selected: Some(on),
                    ..Facts::button(label.to_owned())
                })
                .child(
                    div()
                        .id(switch_id)
                        .track_focus(&focus)
                        .tab_stop(true)
                        .role(Role::Switch)
                        .aria_toggled(if on { Toggled::True } else { Toggled::False })
                        .aria_label(label.to_owned())
                        .border_1()
                        .border_color(cx.theme().transparent)
                        .rounded_full()
                        .cursor_pointer()
                        .focus_visible(|line| line.border_color(cx.theme().ring))
                        .on_click(move |event, _, cx| {
                            if !matches!(event, gpui::ClickEvent::Keyboard(_)) {
                                click(cx);
                            }
                        })
                        .on_key_down(move |event, _, cx| {
                            if crate::design::activation_key(&event.keystroke) {
                                cx.stop_propagation();
                                toggle(cx);
                            }
                        })
                        .child(crate::design::popover::switch(
                            if on {
                                crate::design::popover::Switch::On
                            } else {
                                crate::design::popover::Switch::Off
                            },
                            cx,
                        )),
                ),
        )
        .child(div().type_body(cx).child(label.to_owned()))
        .into_any_element()
}

fn select_field(
    asked: &PendingInteraction,
    draft: &Draft,
    field: &AskField,
    cx: &App,
) -> AnyElement {
    let AskField::Select {
        id,
        label,
        choices,
        required,
        ..
    } = field
    else {
        return div().into_any_element();
    };
    let picked = draft.picks.get(id).cloned().flatten();
    let shown = choices
        .iter()
        .find(|choice| Some(&choice.id) == picked.as_ref())
        .map_or_else(|| "None".to_owned(), |choice| choice.label.clone());
    let none = (!*required).then(|| (None, "None".to_owned()));
    let options: Vec<(Option<String>, String)> = none
        .into_iter()
        .chain(
            choices
                .iter()
                .map(|choice| (Some(choice.id.clone()), choice.label.clone())),
        )
        .collect();
    let ask_id = asked.id.clone();
    let field_id = id.to_owned();
    let button = crate::design::Button::secondary(
        format!("ask-select-btn-{}-{}", asked.id.0, id),
        shown.clone(),
    )
    .fill()
    .tooltip(shown.clone())
    .menu(move |menu, _, _| {
        options.iter().fold(
            menu.scrollable(true).max_w(px(pages::ASK_MENU_WIDTH)),
            |menu, (pick, name)| {
                let selected = *pick == picked;
                let item = match pick {
                    Some(choice) => format!("ask-choice-{}-{field_id}-{choice}", ask_id.0),
                    None => format!("ask-none-{}-{field_id}", ask_id.0),
                };
                let ask_id = ask_id.clone();
                let field_id = field_id.clone();
                let pick = pick.clone();
                let name = name.clone();
                menu.item(
                    PopupMenuItem::element(move |_, _| {
                        div()
                            .id(ElementId::Name(item.clone().into()))
                            .ui_observe_as(Facts {
                                selected: Some(selected),
                                ..Facts::button(name.clone())
                            })
                            .w_full()
                            .max_w(px(pages::ASK_MENU_WIDTH))
                            .child(name.clone())
                    })
                    .on_click(move |_, _, cx| {
                        let asks = global(cx);
                        asks.update(cx, |asks, cx| {
                            if let Some(draft) = asks.drafts.get_mut(&ask_id) {
                                draft.picks.insert(field_id.clone(), pick.clone());
                                draft.clear_errors();
                                cx.notify();
                            }
                        });
                    }),
                )
            },
        )
    });
    v_flex()
        .gap(px(space(SpaceStep::Xs, cx)))
        .child(field_label(label, cx))
        .child(div().w_full().min_w_0().child(control(
            format!("ask-select-{}-{}", asked.id.0, id),
            Facts {
                value: Some(shown.into()),
                ..Facts::button(label.to_owned())
            },
            button,
        )))
        .into_any_element()
}

pub(super) fn collect(
    asked: &PendingInteraction,
    draft: &Draft,
    cx: &App,
) -> Result<BTreeMap<String, Value>, (String, String)> {
    let fields = asked.fields.as_deref().unwrap_or(&[]);
    let mut values = draft.values(fields, cx)?;
    if asked.other && draft.choice.as_deref() == Some(InteractionOption::OTHER) {
        let text = other_text(draft, cx);
        if text.trim().is_empty() {
            return Err((
                InteractionOption::OTHER.to_owned(),
                "Type your answer.".to_owned(),
            ));
        }
        if text.chars().count() > ASK_TEXT_MAX_CHARS {
            return Err((
                InteractionOption::OTHER.to_owned(),
                format!("Other is at most {ASK_TEXT_MAX_CHARS} characters"),
            ));
        }
        values.insert(InteractionOption::OTHER.to_owned(), Value::String(text));
    }
    Ok(values)
}

pub(super) fn answer_with_fields(
    thread: &ThreadId,
    asked: &PendingInteraction,
    option: String,
    draft: &Draft,
    cx: &mut App,
) {
    if crate::synthetic::refuse_for_person() {
        return;
    }
    let asks = global(cx);
    let ask_id = asked.id.clone();
    let fields = match collect(asked, draft, cx) {
        Ok(fields) => fields,
        Err((field, message)) => {
            asks.update(cx, |asks, cx| {
                if let Some(draft) = asks.drafts.get_mut(&ask_id) {
                    draft.clear_errors();
                    draft.errors.insert(field, message);
                    cx.notify();
                }
            });
            return;
        }
    };
    asks.update(cx, |asks, _| {
        if let Some(draft) = asks.drafts.get_mut(&ask_id) {
            draft.clear_errors();
        }
    });
    let answered = match crate::HostClient::try_global(cx) {
        Some(client) => client.answer(thread, asked.id.clone(), option, fields, cx),
        None => kg_core::Workspace::answer_fields(thread, asked.id.clone(), option, fields, cx),
    };
    cx.spawn(async move |cx| {
        if let Err(error) = answered.await {
            cx.update(|cx| {
                let asks = global(cx);
                asks.update(cx, |asks, cx| {
                    if let Some(draft) = asks.drafts.get_mut(&ask_id) {
                        draft.error = Some(error.to_string());
                        cx.notify();
                    }
                });
            });
        }
    })
    .detach();
}
