use super::{Kagan, Toast};

use gpui::{Context, Window};
use kg_domain::{Op, OpResult};

use crate::HostClient;

// Git paths use `/`. A `\` stays in the name.
pub(super) fn directory_and_name(path: &str) -> (&str, &str) {
    path.rsplit_once('/')
        .map_or(("", path), |(directory, name)| (directory, name))
}

impl Kagan {
    pub(super) fn open_answer(op: Op, window: &mut Window, cx: &mut Context<Self>) {
        let task = HostClient::global(cx).dispatch(op, cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            _ = this.update(cx, |this, cx| match result {
                Ok(OpResult::Files(paths)) => {
                    for url in paths
                        .iter()
                        .filter_map(|path| url::Url::from_file_path(path).ok())
                    {
                        cx.open_url(url.as_str());
                    }
                }
                Ok(_) => {}
                Err(error) => this.show_toast(Toast::said(error.to_string()), cx),
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests;
