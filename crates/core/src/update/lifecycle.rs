use kg_domain::{InstallKind, OpError, UpdateState};

use crate::host::database::Result;
use crate::runtime::RuntimeTask;

#[cfg(any(test, feature = "test"))]
use super::Target;
use super::fetch::{UpdateError, get, verify};
use super::{Download, DownloadContext, DownloadStart, InstallWhen, UpdaterInner};
#[cfg(any(test, feature = "test"))]
use crate::update::notes;

impl UpdaterInner {
    pub(super) fn begin_download(&mut self, when: InstallWhen) -> DownloadStart {
        let at_quit = matches!(when, InstallWhen::AtQuit);
        if let UpdateState::Ready {
            at_quit: chosen, ..
        } = &mut self.state
        {
            *chosen = at_quit;
            return DownloadStart::Changed;
        }
        let UpdateState::Available {
            version,
            notes,
            notes_markdown,
        } = self.state.clone()
        else {
            return DownloadStart::Error(OpError::Invalid("no update is waiting".into()));
        };
        let Some(asset) = self.asset.clone() else {
            return DownloadStart::Error(OpError::Invalid("no update is waiting".into()));
        };
        if !self.target.install.replaces_itself() {
            return DownloadStart::Error(OpError::Invalid(
                "this copy of kagan is updated outside kagan".into(),
            ));
        }
        self.state = UpdateState::Downloading {
            version: version.clone(),
        };
        let key = self.key.clone();
        let mut target = self.target.clone();
        let task = self.runtime.spawn(async move {
            let staged = crate::blocking::off_thread(move || {
                target
                    .prepare()
                    .map_err(|error| UpdateError::Step(error.to_string()))?;
                let bytes = get(&asset.url)?;
                verify(&bytes, &asset.signature, &key)?;
                let staged = target
                    .stage(&bytes)
                    .map_err(|error| UpdateError::Step(error.to_string()))?;
                Ok::<_, UpdateError>((target, staged))
            })
            .await;
            staged.map_err(|error| error.to_string())
        });
        DownloadStart::Started(Download {
            context: DownloadContext {
                version,
                notes,
                notes_markdown,
                at_quit,
            },
            task,
        })
    }

    pub(super) fn begin_replace(&mut self) -> Result<RuntimeTask<std::result::Result<(), String>>> {
        let Some(staged) = self.staged.clone() else {
            return Err(OpError::Invalid("no update is downloaded".into()));
        };
        let target = self.target.clone();
        Ok(self.runtime.spawn_blocking(move || {
            if target.install == InstallKind::Installer {
                return Ok(());
            }
            target.replace(&staged).map_err(|error| error.to_string())
        }))
    }

    pub(super) fn finish_replace(
        &mut self,
        replaced: std::result::Result<(), String>,
    ) -> Result<()> {
        replaced.map_err(OpError::Failed)?;
        self.staged = None;
        self.restart = true;
        Ok(())
    }

    pub(super) fn quit_work(&mut self) -> RuntimeTask<()> {
        let target = self.target.clone();
        let at_quit = matches!(self.state, UpdateState::Ready { at_quit: true, .. });
        let staged = self.staged.take().filter(|_| at_quit);
        let restart = self.restart;
        self.runtime.spawn_blocking(move || {
            if let Some(staged) = staged
                && let Err(error) = target.replace(&staged)
            {
                crate::log::error(format_args!("could not install the update: {error}"));
            }
            if restart && let Err(error) = target.relaunch() {
                crate::log::error(format_args!("could not start kagan again: {error}"));
            }
        })
    }

    #[cfg(any(test, feature = "test"))]
    pub(super) fn set_for_test(&mut self, state: UpdateState, target: Target) {
        self.target = target;
        self.state = state;
    }

    #[cfg(any(test, feature = "test"))]
    pub(super) fn set_whats_new(&mut self, markdown: Option<String>, seen: Option<String>) {
        let version = self.version.to_string();
        self.notes = markdown.map(|markdown| notes::CachedNotes { version, markdown });
        self.seen = seen;
    }
}
