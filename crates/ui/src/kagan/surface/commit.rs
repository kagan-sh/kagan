use crate::kagan::right::state::{Fill, Tab};
use gpui::{Context, Window};
use kg_domain::{OpError, OpResult, SurfaceOp, SurfacePlacement};
use serde_json::Value;

use super::mount::{expect_of, matching_slot, painted};
use super::{Commit, mount, reuse, row_id, schedule_settle};
use crate::kagan::Kagan;
use crate::kagan::screen::state::Center;
use crate::kagan::surface::slot::{Declared, find_declared};
use crate::kagan::surface::state::{Check, Expect, Focus, Hold};

impl Kagan {
    pub(crate) fn commit(
        &mut self,
        mut op: SurfaceOp,
        props: Option<Value>,
        window: &mut Window,
        cx: &mut Context<Self>,
        warm: Option<Result<(), String>>,
    ) -> Result<Commit, OpError> {
        if matches!(op, SurfaceOp::List) {
            return Ok(Commit::Ready(Box::new(OpResult::Surfaces(
                crate::kagan::surface::ops::surface_list(self, window, cx),
            ))));
        }
        if self.slots.surface_check.is_some() && matches!(op, SurfaceOp::Threads) {
            crate::kagan::surface::ops::supersede_surface(self);
            self.slots.tool = None;
            self.show_left(window, cx);
            cx.notify();
            return Ok(Commit::Ready(Box::new(OpResult::Done)));
        }
        if self.slots.surface_check.as_ref().is_some_and(|check| {
            matches!(check.expect.focus, Focus::Footer | Focus::FooterClose(_))
        }) && matches!(
            &op,
            SurfaceOp::Open { plugin, id } | SurfaceOp::Close { plugin, id }
                if find_declared(plugin, id, cx)
                    .is_some_and(|item| item.placement == SurfacePlacement::Footer)
        ) {
            crate::kagan::surface::ops::supersede_surface(self);
            self.slots.surface_check = None;
            self.slots.surface_hold = false;
            self.screen.commit();
        }
        if self.slots.surface_check.is_some() {
            return Err(OpError::Failed(
                "a surface change is already waiting for its frame".into(),
            ));
        }
        if matches!(op, SurfaceOp::Threads) {
            if self.in_settings() {
                let work = self.screen.shown().clone();
                self.open_center(Center::Work(work), window, cx);
            }
            self.show_left(window, cx);
            let Some(slot) = self.slots.tool.as_ref() else {
                cx.notify();
                return Ok(Commit::Ready(Box::new(OpResult::Done)));
            };
            op = SurfaceOp::Close {
                plugin: slot.plugin.clone(),
                id: slot.contribution.clone(),
            };
        }
        self.viewport = window.viewport_size().width;
        let hold = Hold {
            tool: self.slots.tool.clone(),
            footer: self.slots.footer.clone(),
            slots: self.right.slots.clone(),
            tab: self.right.tab.clone(),
            open: self.right.open,
            layout: self.layout,
        };
        self.screen.begin();
        if let SurfaceOp::Open { plugin, id } = &op
            && find_declared(plugin, id, cx).is_some_and(|item| {
                item.placement == SurfacePlacement::Center && !self.is_open(&item)
            })
        {
            self.screen.remember_center(window, cx);
        }
        self.slots.surface_hold = true;
        let expect = match self.apply(op, props, window, cx, warm) {
            Ok(expect) => expect,
            Err(error) => {
                self.rollback_center(cx);
                self.slots.surface_hold = false;
                return Err(error);
            }
        };
        self.slots.surface_check = Some(Check {
            hold,
            expect,
            epoch: self.slots.surface_epoch,
        });
        Ok(Commit::Paint)
    }

    pub(crate) fn settle(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<OpResult, OpError> {
        let Some(Check {
            hold,
            expect,
            epoch,
        }) = self.slots.surface_check.take()
        else {
            return Err(OpError::Failed("no surface is waiting for a frame".into()));
        };
        if epoch != self.slots.surface_epoch {
            self.screen.commit();
            self.slots.surface_hold = false;
            return Err(OpError::Failed(
                "a newer change replaced this surface request before its frame".into(),
            ));
        }
        if painted(window, &expect.id) == expect.present {
            self.screen.commit();
            self.save_open_change(hold.layout, cx);
            self.slots.surface_hold = false;
            match expect.focus {
                Focus::Page => window.focus(&self.surface_close_focus, cx),
                Focus::Tool => self.focus_tool_or_work(window, cx),
                Focus::Footer => {
                    if let Some(slot) = self.slots.footer.as_ref() {
                        window.focus(&slot.focus, cx);
                    }
                }
                Focus::FooterClose(door_id) => {
                    let handle = self.sidebar.read(cx).row_focus(&door_id).cloned();
                    if self.panes.left
                        && !self.in_settings()
                        && let Some(handle) = handle
                    {
                        window.focus(&handle, cx);
                    } else {
                        self.focus_work(window, cx);
                    }
                }
                Focus::Right => crate::kagan::right::tab::focus_right_tab(self, window, cx),
                Focus::Work => {
                    self.return_focus(crate::kagan::screen::FocusReturn::Center, window, cx);
                }
            }
            #[cfg(feature = "desktop")]
            if let Some(plugin) = &expect.plugin
                && let Some(props) = expect.props.clone()
                && let Some(host) = kg_plugins::HostUi::global(cx)
            {
                let window = crate::plugins::host_window(window.window_handle().window_id());
                host.update(&mut (), |host, _| host.deliver(window, plugin, props));
            }
            self.tell_host(window, cx);
            Ok(OpResult::Done)
        } else {
            let id = expect.id;
            self.sidebar
                .update(cx, |sidebar, _| sidebar.set_return_tool(None));
            self.rollback_center(cx);
            self.slots.tool = hold.tool;
            self.slots.footer = hold.footer;
            self.right.slots = hold.slots;
            self.right.tab = hold.tab;
            self.right.open = hold.open;
            if self.layout.left_open != hold.layout.left_open {
                self.force_sidebar(true, hold.layout.left_open, window, cx);
            }
            self.sync_panels_keeping_widths(window, cx);
            cx.notify();
            self.slots.surface_hold = false;
            Err(OpError::Failed(format!("{id} is not on screen")))
        }
    }

    pub(super) fn after_commit(
        &mut self,
        step: Result<Commit, OpError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match step {
            Ok(Commit::Ready(result)) => {
                let _ = result;
            }
            Ok(Commit::Paint) => {
                let kagan = cx.entity();
                schedule_settle(kagan, window, cx, |_| {});
            }
            Err(error) => {
                self.note = Some(error.to_string().into());
                cx.notify();
            }
        }
    }

    fn apply(
        &mut self,
        op: SurfaceOp,
        props: Option<Value>,
        window: &mut Window,
        cx: &mut Context<Self>,
        warm: Option<Result<(), String>>,
    ) -> Result<Expect, OpError> {
        let (plugin, id, open) = match op {
            SurfaceOp::List | SurfaceOp::Threads => unreachable!(),
            SurfaceOp::Open { plugin, id } => (plugin, id, true),
            SurfaceOp::Close { plugin, id } => (plugin, id, false),
            _ => unreachable!("a page-driving surface op runs in the web panel's own path"),
        };
        let declared = find_declared(&plugin, &id, cx).ok_or_else(|| {
            OpError::NotFound(format!("{plugin} has no panel {id} in this window"))
        })?;
        if !open {
            return self.close_declared(&declared, cx);
        }
        if matches!(
            declared.placement,
            SurfacePlacement::Left | SurfacePlacement::Center
        ) {
            self.right.fill = Fill::Column;
        }
        if declared.placement == SurfacePlacement::Left && self.in_settings() {
            let work = self.screen.shown().clone();
            self.open_center(Center::Work(work), window, cx);
        }
        if matches!(
            declared.placement,
            SurfacePlacement::Left | SurfacePlacement::Footer
        ) {
            self.show_left(window, cx);
        }
        if declared.placement == SurfacePlacement::Right {
            self.show_right(window, cx);
        }
        self.sync_panels_keeping_widths(window, cx);
        match declared.placement {
            SurfacePlacement::Center => {
                if !self
                    .screen
                    .page()
                    .is_some_and(|slot| reuse(slot, &declared, cx))
                {
                    let page = mount(&declared, false, window, cx, warm);
                    self.open_center(Center::Page(Box::new(page)), window, cx);
                }
            }
            SurfacePlacement::Left => {
                if !self
                    .slots
                    .tool
                    .as_ref()
                    .is_some_and(|slot| reuse(slot, &declared, cx))
                {
                    if let Some(prev) = &self.slots.tool {
                        #[cfg(feature = "desktop")]
                        crate::kagan::web_panel::panel_closed(&prev.plugin, &prev.contribution, cx);
                    }
                    self.slots.tool = Some(mount(&declared, false, window, cx, warm));
                }
            }
            SurfacePlacement::Footer => {
                if !self
                    .slots
                    .footer
                    .as_ref()
                    .is_some_and(|slot| reuse(slot, &declared, cx))
                {
                    self.slots.footer = Some(mount(&declared, false, window, cx, warm));
                }
            }
            SurfacePlacement::Right => {
                if let Some(ix) = self.right.slots.iter().position(|slot| slot.is(&declared)) {
                    if !reuse(&self.right.slots[ix], &declared, cx) {
                        let details = self.right.slots[ix].details;
                        self.right.slots[ix] = mount(&declared, details, window, cx, warm);
                    }
                    self.right.tab = Some(Tab::Plugin(self.right.slots[ix].id.clone()));
                } else {
                    let slot = mount(&declared, false, window, cx, warm);
                    self.right.tab = Some(Tab::Plugin(slot.id.clone()));
                    self.right.slots.push(slot);
                }
            }
        }
        Ok(expect_of(&declared, true, Some(plugin), props))
    }

    fn close_declared(
        &mut self,
        declared: &Declared,
        cx: &mut Context<Self>,
    ) -> Result<Expect, OpError> {
        if !self.is_open(declared) {
            return Err(OpError::Invalid(format!("{} is not open", declared.id)));
        }
        self.drop_page(declared, cx);
        #[cfg(feature = "desktop")]
        crate::kagan::web_panel::panel_closed(&declared.plugin, &declared.id, cx);
        match declared.placement {
            SurfacePlacement::Right => {
                let surface = declared.surface_id();
                self.right.slots.retain(|slot| !slot.is(declared));
                if self.right.tab.as_ref() == Some(&Tab::Plugin(surface)) {
                    self.right.tab = crate::kagan::right::tab::default_right_tab(self, cx);
                }
            }
            SurfacePlacement::Left => {
                let row = row_id(&declared.plugin, &declared.id);
                self.sidebar
                    .update(cx, |sidebar, _| sidebar.set_return_tool(Some(row)));
                self.slots.tool = None;
            }
            SurfacePlacement::Footer => {
                self.slots.footer = None;
            }
            SurfacePlacement::Center => {
                self.close_center(cx);
                self.read_shown(cx);
            }
        }
        cx.notify();
        Ok(expect_of(declared, false, None, None))
    }

    fn drop_page(&mut self, declared: &Declared, cx: &mut Context<Self>) {
        #[cfg(feature = "desktop")]
        self.panel_snapshots
            .remove(&(declared.plugin.clone(), declared.id.clone()));
        let id = match declared.placement {
            SurfacePlacement::Right => Some(declared.surface_id()),
            SurfacePlacement::Left => self.slots.tool.as_ref().map(|slot| slot.id.clone()),
            SurfacePlacement::Footer => None,
            SurfacePlacement::Center => self.screen.page().map(|slot| slot.id.clone()),
        };
        if let Some(id) = id {
            #[cfg(feature = "desktop")]
            crate::kagan::web_panel::forget(&id, cx);
            #[cfg(not(feature = "desktop"))]
            let _ = (id, cx);
        }
    }

    fn is_open(&self, declared: &Declared) -> bool {
        matching_slot(
            self.slots.tool.as_ref(),
            self.slots.footer.as_ref(),
            self.screen.page(),
            &self.right.slots,
            declared,
        )
        .is_some()
    }
}
