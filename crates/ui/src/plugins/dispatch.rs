use async_channel::Sender;
use gpui::{App, AppContext as _, Global};
use kg_domain::PluginId;

pub(crate) enum UiCommand {
    DropPages(PluginId),
    OpenUrl(String),
    ClipboardPng(Vec<u8>),
}

struct PluginDispatch(Sender<UiCommand>);
impl Global for PluginDispatch {}

pub(super) fn dispatch_sender(cx: &mut App) -> Sender<UiCommand> {
    if let Some(dispatch) = cx.try_global::<PluginDispatch>() {
        return dispatch.0.clone();
    }
    install_dispatch(cx)
}

pub(crate) fn install_dispatch(cx: &mut App) -> Sender<UiCommand> {
    let (sender, receiver) = async_channel::unbounded::<UiCommand>();
    cx.set_global(PluginDispatch(sender.clone()));
    cx.spawn(async move |cx| {
        while let Ok(command) = receiver.recv().await {
            cx.update(|cx| match command {
                UiCommand::DropPages(plugin) => crate::kagan::drop_web_panel(&plugin, cx),
                UiCommand::OpenUrl(url) => open_url(&url, cx),
                UiCommand::ClipboardPng(bytes) => {
                    let image = gpui::Image::from_bytes(gpui::ImageFormat::Png, bytes);
                    cx.write_to_clipboard(gpui::ClipboardItem::new_image(&image));
                }
            });
        }
    })
    .detach();
    sender
}

fn open_url(url: &str, cx: &mut App) {
    let Some((handle, kagan)) = crate::kagan::front(cx) else {
        cx.open_url(url);
        return;
    };
    if cx
        .update_window(handle, |_, window, cx| {
            kagan.update(cx, |kagan, cx| kagan.open_link(url, true, window, cx));
        })
        .is_err()
    {
        cx.open_url(url);
    }
}

pub(crate) fn send(dispatch: &Sender<UiCommand>, command: UiCommand) {
    let _ = dispatch.try_send(command);
}
