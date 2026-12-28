use gpui::{Context, IntoElement, Render, Task, Window};
use kg_domain::{Op, OpResult, ThreadDetails, ThreadOp};
use kg_kit::component::ActiveTheme as _;

use super::ThreadKey;
use crate::kagan::controls::line;

pub(super) struct Details {
    key: Option<ThreadKey>,
    read: Option<Result<ThreadDetails, String>>,
    loading: bool,
    reload: bool,
    load: Task<()>,
}

impl Default for Details {
    fn default() -> Self {
        Self {
            key: None,
            read: None,
            loading: false,
            reload: false,
            load: Task::ready(()),
        }
    }
}

impl Details {
    pub(super) fn load(&mut self, key: Option<ThreadKey>, cx: &mut Context<Self>) {
        let Some(key) = key else {
            if self.key.is_some() || self.read.is_some() {
                *self = Self::default();
                cx.notify();
            }
            return;
        };
        if self.key.as_ref() != Some(&key) {
            self.key = Some(key.clone());
            self.read = None;
        }
        if self.loading {
            self.reload = true;
            return;
        }
        self.loading = true;
        let op = Op::Thread(ThreadOp::Details {
            id: key.thread.clone(),
        });
        let read = crate::kagan::dispatch::send(op, cx);
        self.load = cx.spawn(async move |this, cx| {
            let read = read.await;
            _ = this.update(cx, |this, cx| {
                this.loading = false;
                let mut changed = false;
                if this.key.as_ref() == Some(&key) {
                    let next = Some(match read {
                        Ok(OpResult::Details(details)) => Ok(details),
                        Ok(_) => Err("Could not read the details.".to_owned()),
                        Err(error) => Err(format!("Could not read the details: {error}")),
                    });
                    if this.read != next {
                        this.read = next;
                        changed = true;
                    }
                }
                if std::mem::take(&mut this.reload) {
                    let key = this.key.clone();
                    this.load(key, cx);
                }
                if changed {
                    cx.notify();
                }
            });
        });
    }

    #[cfg(all(test, unix))]
    pub(super) fn branch(&self) -> Option<String> {
        let details = self.read.as_ref()?.as_ref().ok()?;
        Some(
            details
                .git
                .as_ref()?
                .branch
                .clone()
                .unwrap_or_else(|| "Detached".to_owned()),
        )
    }
}

impl Render for Details {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        match &self.read {
            None => line("details-loading", "Reading…", muted, cx).into_any_element(),
            Some(Err(error)) => {
                line("details-error", error.clone(), cx.theme().danger, cx).into_any_element()
            }
            Some(Ok(details)) => kg_ui_shared::details::view(details, cx),
        }
    }
}
