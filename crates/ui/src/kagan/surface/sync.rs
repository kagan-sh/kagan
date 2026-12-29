#[cfg(feature = "desktop")]
use gpui::{Context, Window};
#[cfg(feature = "desktop")]
use kg_domain::SurfacePlacement;
#[cfg(feature = "desktop")]
use kg_plugins::PluginHost;

#[cfg(feature = "desktop")]
use super::mount::{holds_focus, mount};
use crate::kagan::Kagan;
use crate::kagan::screen::state::Center;
#[cfg(feature = "desktop")]
use crate::kagan::surface::slot::{find_declared, panels};

#[cfg(feature = "desktop")]
enum SlotSync {
    Keep,
    Replace(Box<super::Slot>),
    Clear,
}

impl Kagan {
    pub(in crate::kagan) fn in_settings(&self) -> bool {
        matches!(self.screen.current(), Center::Settings)
    }

    pub(in crate::kagan) fn flip_slot_details(&mut self, id: &str) {
        if let Some(slot) = self.slots.tool.as_mut().filter(|slot| slot.id == id) {
            slot.details = !slot.details;
        }
        if let Some(slot) = self.slots.footer.as_mut().filter(|slot| slot.id == id) {
            slot.details = !slot.details;
        }
        if let Some(slot) = self.screen.page_mut().filter(|slot| slot.id == id) {
            slot.details = !slot.details;
        }
        if let Some(slot) = self.right.slots.iter_mut().find(|slot| slot.id == id) {
            slot.details = !slot.details;
        }
    }

    #[cfg(feature = "desktop")]
    pub(in crate::kagan) fn sync_slots(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.right.panels = panels(cx)
            .into_iter()
            .filter(|item| item.placement == SurfacePlacement::Right)
            .collect();
        let tool_held = holds_focus(self.slots.tool.as_ref(), window, cx);
        let footer_held = holds_focus(self.slots.footer.as_ref(), window, cx);
        let page_held = holds_focus(self.screen.page(), window, cx);
        let right_held = self
            .right
            .slots
            .iter()
            .any(|slot| slot.focus.contains_focused(window, cx));
        let close_held = self.surface_close_focus.is_focused(window);
        let tool_changed = self.sync_one(true, window, cx);
        let footer_changed = self.sync_footer(window, cx);
        let page_changed = self.sync_one(false, window, cx);
        let right_changed = self.sync_right_slots(window, cx);
        if tool_changed || footer_changed || page_changed || right_changed {
            crate::kagan::surface::ops::supersede_surface(self);
        }
        self.restore_surface_focus(
            tool_held && tool_changed,
            page_held && page_changed,
            close_held && page_changed,
            window,
            cx,
        );
        if footer_held && footer_changed {
            if let Some(slot) = self.slots.footer.as_ref() {
                window.focus(&slot.focus, cx);
            } else {
                self.focus_work(window, cx);
            }
        }
        if right_held && right_changed {
            crate::kagan::right::tab::focus_right_tab(self, window, cx);
        }
    }

    #[cfg(feature = "desktop")]
    fn refresh_slot(
        slot: &super::Slot,
        expected: Option<SurfacePlacement>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> SlotSync {
        let declared = find_declared(&slot.plugin, &slot.contribution, cx)
            .filter(|item| expected.is_none_or(|placement| item.placement == placement));
        let stale = PluginHost::try_global(cx).is_none_or(|host| {
            host.read(cx)
                .mount_stale(&slot.plugin, slot.generation, slot.error.as_deref())
        });
        if declared.is_some() && !stale {
            return SlotSync::Keep;
        }
        match declared {
            Some(declared) => {
                SlotSync::Replace(Box::new(mount(&declared, slot.details, window, cx, None)))
            }
            None => SlotSync::Clear,
        }
    }

    #[cfg(feature = "desktop")]
    fn sync_one(&mut self, tool: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(slot) = (if tool {
            self.slots.tool.as_ref()
        } else {
            self.screen.page()
        }) else {
            return false;
        };
        let next = match Self::refresh_slot(slot, None, window, cx) {
            SlotSync::Keep => return false,
            SlotSync::Replace(next) => Some(*next),
            SlotSync::Clear => None,
        };
        if tool {
            self.slots.tool = next;
        } else if let Some(next) = next {
            if let Some(page) = self.screen.page_mut() {
                *page = next;
            }
        } else {
            self.close_center(cx);
            self.read_shown(cx);
        }
        true
    }

    #[cfg(feature = "desktop")]
    fn sync_footer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(slot) = self.slots.footer.as_ref() else {
            return false;
        };
        match Self::refresh_slot(slot, Some(SurfacePlacement::Footer), window, cx) {
            SlotSync::Keep => return false,
            SlotSync::Replace(next) => self.slots.footer = Some(*next),
            SlotSync::Clear => self.slots.footer = None,
        }
        true
    }

    #[cfg(feature = "desktop")]
    fn sync_right_slots(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let mut changed = false;
        let mut next = Vec::with_capacity(self.right.slots.len());
        for slot in std::mem::take(&mut self.right.slots) {
            let declared = find_declared(&slot.plugin, &slot.contribution, cx);
            let stale = PluginHost::try_global(cx).is_none_or(|host| {
                host.read(cx)
                    .mount_stale(&slot.plugin, slot.generation, slot.error.as_deref())
            });
            if declared
                .as_ref()
                .is_some_and(|declared| declared.placement == SurfacePlacement::Right)
                && !stale
            {
                next.push(slot);
                continue;
            }
            changed = true;
            if let Some(declared) =
                declared.filter(|item| item.placement == SurfacePlacement::Right)
            {
                next.push(mount(&declared, slot.details, window, cx, None));
            }
        }
        self.right.slots = next;
        if changed
            && self
                .right
                .tab
                .as_ref()
                .is_some_and(|id| !id.available(self, cx))
        {
            self.right.tab = crate::kagan::right::tab::default_right_tab(self, cx);
        }
        changed
    }
}
