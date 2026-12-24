use async_channel::Sender;

use super::{HostUi, HostUiEvent};
use crate::module::{HostError, HostValue};

pub(super) fn ui() -> Result<HostUi, HostError> {
    HostUi::global(&()).ok_or_else(|| HostError::new("the plugin UI host is unavailable"))
}

pub(crate) fn emit(event: HostUiEvent) -> Result<(), HostError> {
    let ui = ui()?;
    ui.emit(event);
    Ok(())
}

pub(super) fn emit_ui<T>(
    build: impl FnOnce(Sender<Result<T, String>>) -> Result<HostUiEvent, HostError>,
) -> Result<async_channel::Receiver<Result<T, String>>, HostError> {
    let (reply, replied) = async_channel::bounded(1);
    let event = build(reply)?;
    emit(event)?;
    Ok(replied)
}

pub(super) async fn receive_ui<T>(
    receiver: async_channel::Receiver<Result<T, String>>,
) -> Result<T, HostError> {
    receiver
        .recv()
        .await
        .map_err(|_| HostError::new("no kagan window is open"))?
        .map_err(HostError::new)
}

pub(crate) async fn accepted(
    receiver: async_channel::Receiver<Result<(), String>>,
) -> Result<HostValue, HostError> {
    receive_ui(receiver).await?;
    Ok(HostValue::Null)
}
