use std::path::PathBuf;
use std::sync::Arc;

use gpui::{
    AnyWindowHandle, App, AppContext as _, Context, FocusHandle, Image, ImageFormat,
    PathPromptOptions, ScrollHandle, SharedString, Task, Window,
};
use kg_core::Workspace;
use kg_domain::{
    Op, OpError, OpResult, PreviewFile, PreviewImageFormat, PreviewKind, PreviewOp, ThreadId,
};

use super::Kagan;
use super::ThreadKey;
use super::chat::prototype::Scripts;
use super::controls::picked_path;

mod render;

pub(super) struct Preview {
    key: Option<ThreadKey>,
    thread: Option<ThreadId>,
    path: String,
    content: Option<Content>,
    image: Option<Arc<Image>>,
    notice: Option<SharedString>,
    loading: bool,
    // Only the Preview tab can let a page's own script run, and only after the person's press.
    scripts: Scripts,
    generation: u64,
    load: Task<()>,
    read: Task<()>,
    focus: FocusHandle,
    scripts_focus: FocusHandle,
    scroll: ScrollHandle,
    window: AnyWindowHandle,
}

// What the tab shows: a file it read, or a prototype an agent wrote in a reply.
pub(super) enum Content {
    File(PreviewFile),
    Prototype(String),
}

struct Expect {
    generation: u64,
    thread: Option<ThreadId>,
    path: String,
}

impl Kagan {
    pub(super) fn preview_file(
        &mut self,
        _: &super::Preview,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.screen.review().is_some() {
            self.preview_review(window, cx);
            return;
        }
        if self.shown_thread(cx).is_none() {
            self.note = Some("Open a thread to preview a file.".into());
            cx.notify();
            return;
        }
        Self::pick_preview(window, cx);
    }

    pub(super) fn preview_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(review) = self.screen.review() {
            let (thread, path) = (Some(review.thread.clone()), review.path.clone());
            self.show_preview(thread, path, window, cx);
        }
    }

    fn pick_preview(window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Preview a file".into()),
        });
        let handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            if let Some(path) = picked_path(picked).await {
                _ = cx.update_window(handle, |_, window, cx| {
                    _ = this.update(cx, |this, cx| {
                        this.show_preview(None, path.display().to_string(), window, cx);
                    });
                });
            }
        })
        .detach();
    }

    pub(super) fn refresh_preview_folder(&mut self, cx: &mut Context<Self>) {
        let Some(preview) = self.tabs.preview.as_ref() else {
            return;
        };
        let Some(key) = preview.key.clone() else {
            return;
        };
        let current = self.shown_key(cx);
        if current.as_ref() == Some(&key) {
            return;
        }
        if current.as_ref().map(|current| &current.thread) != Some(&key.thread) {
            return;
        }
        let Some(current) = current else {
            return;
        };
        let Some(preview) = self.tabs.preview.as_mut() else {
            return;
        };
        preview.key = Some(current);
        if matches!(preview.content, Some(Content::Prototype(_))) {
            return;
        }
        preview.content = None;
        preview.image = None;
        preview.notice = None;
        self.load_preview(cx);
    }

    pub(crate) fn show_preview(
        &mut self,
        thread: Option<ThreadId>,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shown_thread(cx).is_none() {
            self.note = Some("Open a thread to preview a file.".into());
            cx.notify();
            return;
        }
        self.note = None;
        let key = self
            .shown_key(cx)
            .filter(|key| thread.as_ref() == Some(&key.thread));
        self.tabs.preview = Some(Preview::new(key, thread, path, None, window, cx));
        self.show_right_tab(super::right::Tab::Preview, window, cx);
        self.load_preview(cx);
    }

    // The Preview tab shows a page from a reply's `prototype` fence, with no file behind it.
    pub(crate) fn show_prototype(
        &mut self,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shown_thread(cx).is_none() {
            self.note = Some("Open a thread to preview a prototype.".into());
            cx.notify();
            return;
        }
        self.note = None;
        let key = self.shown_key(cx);
        self.tabs.preview = Some(Preview::new(
            key,
            self.shown_thread(cx),
            "Prototype".to_owned(),
            Some(Content::Prototype(text)),
            window,
            cx,
        ));
        self.show_right_tab(super::right::Tab::Preview, window, cx);
    }

    // The person's press: the next render rebuilds the page with its own inline script allowed,
    // and the header says `Runs script` instead of offering the press again.
    pub(super) fn run_preview_scripts(&mut self, cx: &mut Context<Self>) {
        let Some(preview) = self.tabs.preview.as_mut() else {
            return;
        };
        if preview.scripts == Scripts::Run {
            return;
        }
        preview.scripts = Scripts::Run;
        cx.notify();
    }

    pub(super) fn close_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tabs.preview = None;
        if self.right.tab.as_ref() == Some(&super::right::Tab::Preview) {
            self.right.tab = self.default_right_tab(cx);
        }
        self.focus_right_tab(window, cx);
        cx.notify();
    }

    fn load_preview(&mut self, cx: &mut Context<Self>) {
        let Some(preview) = self.tabs.preview.as_mut() else {
            return;
        };
        preview.loading = true;
        preview.generation = preview.generation.wrapping_add(1);
        let expect = Expect {
            generation: preview.generation,
            thread: preview.thread.clone(),
            path: preview.path.clone(),
        };
        let shown = Workspace::dispatch(
            Op::Preview(PreviewOp::Show {
                thread_id: expect.thread.clone(),
                path: expect.path.clone(),
            }),
            cx,
        );
        let handle = preview.window;
        let load = cx.spawn(async move |this, cx| {
            let shown = shown.await;
            _ = cx.update_window(handle, |_, _, cx| {
                _ = this.update(cx, |this, cx| {
                    this.apply_preview(&expect, shown, cx);
                });
            });
        });
        if let Some(preview) = self.tabs.preview.as_mut() {
            preview.load = load;
        }
    }

    fn apply_preview(
        &mut self,
        expect: &Expect,
        shown: Result<OpResult, OpError>,
        cx: &mut Context<Self>,
    ) {
        let Some(preview) = self.tabs.preview.as_mut() else {
            return;
        };
        if preview.generation != expect.generation
            || preview.thread != expect.thread
            || preview.path != expect.path
        {
            return;
        }
        preview.loading = false;
        preview.image = None;
        match shown {
            Ok(OpResult::Preview(file)) => {
                preview.path.clone_from(&file.path);
                preview.notice = None;
                preview.content = Some(Content::File(file));
                self.load_image(expect.generation, cx);
            }
            Ok(_) => {
                // Dispatch answers this Op with Preview, so any other result is a bug.
                preview.notice = Some("Could not read this file.".into());
            }
            Err(error) => {
                preview.notice = Some(format!("Could not read this file: {error}").into());
            }
        }
        cx.notify();
    }

    fn load_image(&mut self, generation: u64, cx: &mut Context<Self>) {
        let Some(preview) = self.tabs.preview.as_ref() else {
            return;
        };
        let Some(file) = preview.content.as_ref().and_then(|content| match content {
            Content::File(file) => Some(file),
            Content::Prototype(_) => None,
        }) else {
            return;
        };
        let PreviewKind::Image { format, .. } = &file.kind else {
            return;
        };
        let (format, absolute, handle) = (*format, file.absolute.clone(), preview.window);
        let root = match &preview.thread {
            Some(thread) => match environment_path(thread, cx) {
                Some(root) => Some(root),
                None => return self.apply_image(generation, None, cx),
            },
            None => None,
        };
        let read = cx.background_spawn(async move {
            kg_core::preview_image(root.as_deref(), &absolute)
                .map(|bytes| Arc::new(Image::from_bytes(image_format(format), bytes)))
        });
        let load = cx.spawn(async move |this, cx| {
            let image = read.await;
            _ = cx.update_window(handle, |_, _, cx| {
                _ = this.update(cx, |this, cx| {
                    this.apply_image(generation, image, cx);
                });
            });
        });
        if let Some(preview) = self.tabs.preview.as_mut() {
            preview.read = load;
        }
    }

    fn apply_image(&mut self, generation: u64, image: Option<Arc<Image>>, cx: &mut Context<Self>) {
        let Some(preview) = self.tabs.preview.as_mut() else {
            return;
        };
        if preview.generation != generation {
            return;
        }
        if image.is_none() {
            preview.notice = Some("Could not read this image.".into());
        }
        preview.image = image;
        cx.notify();
    }
}

fn environment_path(thread: &ThreadId, cx: &App) -> Option<PathBuf> {
    let workspace = Workspace::global(cx).read(cx);
    let id = workspace
        .thread(thread)?
        .read(cx)
        .record()
        .environment_id
        .clone()?;
    Some(workspace.environment(&id)?.read(cx).record().path.clone())
}

fn image_format(format: PreviewImageFormat) -> ImageFormat {
    match format {
        PreviewImageFormat::Png => ImageFormat::Png,
        PreviewImageFormat::Jpeg => ImageFormat::Jpeg,
    }
}

impl Preview {
    fn new(
        key: Option<ThreadKey>,
        thread: Option<ThreadId>,
        path: String,
        content: Option<Content>,
        window: &Window,
        cx: &App,
    ) -> Self {
        Self {
            key,
            thread,
            path,
            content,
            image: None,
            notice: None,
            loading: false,
            scripts: Scripts::Inert,
            generation: 0,
            load: Task::ready(()),
            read: Task::ready(()),
            focus: cx.focus_handle(),
            scripts_focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            window: window.window_handle(),
        }
    }

    pub(super) fn holds_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx)
    }

    pub(super) fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }
}
