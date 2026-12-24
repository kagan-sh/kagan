use async_channel::Sender;
use gpui::{App, Global};
use kg_domain::PluginId;
#[cfg(target_os = "macos")]
use kg_plugins::StoreRemoveResult;

pub(crate) enum UiCommand {
    DropPages(PluginId),
    Refresh,
    OpenUrl(String),
    ClipboardPng(Vec<u8>),
    #[cfg(target_os = "macos")]
    RemoveStore {
        id: [u8; 16],
        done: Box<dyn FnOnce(StoreRemoveResult) + Send>,
    },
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
                UiCommand::Refresh => cx.refresh_windows(),
                UiCommand::OpenUrl(url) => cx.open_url(&url),
                UiCommand::ClipboardPng(bytes) => {
                    let image = gpui::Image::from_bytes(gpui::ImageFormat::Png, bytes);
                    cx.write_to_clipboard(gpui::ClipboardItem::new_image(&image));
                }
                #[cfg(target_os = "macos")]
                UiCommand::RemoveStore { id, done } => {
                    kg_webview::remove_data_store(&id, move |result| {
                        done(match result {
                            Ok(()) => StoreRemoveResult::Removed,
                            Err(kg_webview::Error::DataStoreInUse) => StoreRemoveResult::InUse,
                            Err(error) => StoreRemoveResult::Failed(error.to_string()),
                        });
                    });
                }
            });
        }
    })
    .detach();
    sender
}

pub(crate) fn send(dispatch: &Sender<UiCommand>, command: UiCommand) {
    let _ = dispatch.try_send(command);
}

#[cfg(target_os = "macos")]
pub(crate) fn dispatch_remove_store(
    dispatch: &Sender<UiCommand>,
    id: [u8; 16],
    done: Box<dyn FnOnce(StoreRemoveResult) + Send>,
) {
    send(dispatch, UiCommand::RemoveStore { id, done });
}
