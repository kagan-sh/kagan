#![cfg_attr(
    feature = "desktop",
    expect(
        clippy::disallowed_types,
        reason = "temporary W0-B allowlist: UI filesystem and process call sites are cleaned up in W5"
    )
)]
#![cfg_attr(
    feature = "desktop",
    expect(
        clippy::disallowed_methods,
        reason = "temporary W0-B allowlist: UI filesystem and process call sites are cleaned up in W5"
    )
)]
use crate::theme::state::{
    CatalogEntry, Density, Families, FontPrefs, Notice, Source, ThemeOwner, ThemeState,
};
use std::path::PathBuf;
use std::time::Duration;

use gpui::SharedString;
use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, FontFallbacks, Global, Hsla, Subscription,
    Task, Window, px,
};
use kg_core::{Look, Space, ThemeFile};
use kg_domain::{
    Appearance, DEFAULT_THEME, Op, OpError, OpResult, PreferenceOp, ThemeOp, ThemeSettings, prefs,
};
use kg_kit::component::ThemeMode;
#[cfg(feature = "desktop")]
use kg_plugins::{PluginHost, PluginHostHandle};

use kg_core::WorkspaceEvent;

use super::colors::apply;
#[cfg(feature = "desktop")]
use super::palette::reserved;
use super::palette::{builtins, default_theme, palette};
use crate::HostClient;
use crate::theme::palette::token_color;

const HOVER_INTENT: Duration = Duration::from_millis(120);

impl EventEmitter<Notice> for ThemeState {}

impl Global for ThemeOwner {}

impl Density {
    pub(crate) fn parse(text: &str) -> Self {
        match text {
            "compact" => Self::Compact,
            "roomy" => Self::Roomy,
            _ => Self::Default,
        }
    }

    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Default => "default",
            Self::Roomy => "roomy",
        }
    }

    fn scale(self, mut look: Look) -> Look {
        let percent = match self {
            Self::Compact => 75,
            Self::Default => return look,
            Self::Roomy => 125,
        };
        let by = |value: u16| u16::try_from(u32::from(value) * percent / 100).unwrap_or(u16::MAX);
        look.space = Space {
            xs: by(look.space.xs),
            sm: by(look.space.sm),
            md: by(look.space.md),
            lg: by(look.space.lg),
            xl: by(look.space.xl),
            xxl: by(look.space.xxl),
        };
        look.row = by(look.row);
        look.control = by(look.control);
        look
    }
}

#[cfg(test)]
pub(crate) fn set_look_for_test(look: Look, cx: &mut App) {
    ThemeState::global(cx).update(cx, |state, cx| {
        state.applied.look = look;
        state.paint(cx);
    });
}

impl ThemeState {
    pub(crate) fn global(cx: &App) -> Entity<Self> {
        cx.global::<ThemeOwner>().0.clone()
    }

    /// The file behind one of the person's own themes, when the theme is theirs.
    pub(crate) fn file_of(&self, id: &str) -> Option<PathBuf> {
        self.catalog
            .iter()
            .any(|entry| entry.id == id && entry.source == Source::User)
            .then(|| self.dir.join(format!("{id}.json")))
    }

    fn new(dir: PathBuf, cx: &mut Context<Self>) -> Self {
        let settings = ThemeSettings::default();
        let file = default_theme();
        let applied_id = Some(DEFAULT_THEME.into());
        let system = ThemeMode::Dark;
        let mode = resolve(settings.mode, system);
        let palette = palette(&file, mode).clone();
        apply(&file, mode, &Families::default(), cx);
        let watch = super::watch::spawn(dir.clone(), cx);
        let changed = HostClient::global(cx).subscribe_workspace(cx, |this, event, cx| {
            if matches!(event, WorkspaceEvent::Changed) {
                this.load_settings(cx);
            }
        });
        let builtin_themes = builtins();
        let mut state = Self {
            catalog: builtin_themes.clone(),
            builtins: builtin_themes,
            density: Density::default(),
            installed_fonts: Vec::new(),
            monospace_fonts: Vec::new(),
            all_fonts: Vec::new(),
            icon_fonts: None,
            font_prefs: FontPrefs::default(),
            preview: None,
            focus_preview: false,
            hover: None,
            hover_task: None,
            settings,
            palette,
            error: None,
            dir,
            user: Vec::new(),
            plugins: Vec::new(),
            applied: file,
            applied_id,
            system,
            mode,
            _watch: watch,
            _changed: changed,
            #[cfg(feature = "desktop")]
            plugins_changed: None,
            load: Task::ready(()),
            fonts_load: Task::ready(()),
            loading: false,
            reload_after_load: false,
        };
        let text = cx.text_system().clone();
        state.fonts_load = cx.spawn(async move |this, cx| {
            let (names, faces) = cx
                .background_spawn(async move {
                    let names = text.all_font_names();
                    let faces = names
                        .iter()
                        .filter_map(|name| {
                            let id = text.resolve_font(&gpui::font(name.clone()));
                            let kind = face_kind(|ch| {
                                text.advance(id, px(16.), ch)
                                    .ok()
                                    .map(|size| size.width.as_f32())
                            })?;
                            Some((name.clone(), kind))
                        })
                        .collect::<Vec<_>>();
                    (names, faces)
                })
                .await;
            _ = this.update(cx, |this, cx| {
                // A list a test put in place is kept; the platform's list fills an empty one.
                if this.installed_fonts.is_empty() {
                    this.installed_fonts =
                        sorted_families(faces.iter().map(|(name, _)| name.clone()).collect());
                    this.monospace_fonts = sorted_families(
                        faces
                            .iter()
                            .filter(|(_, monospace)| *monospace)
                            .map(|(name, _)| name.clone())
                            .collect(),
                    );
                    this.all_fonts = names;
                    this.update_icon_fonts();
                    this.paint(cx);
                }
            });
        });
        state.load_settings(cx);
        state
    }

    // A font the person picked wins over the theme's, when the system has it; otherwise the default.
    pub(crate) fn families(&self) -> Families {
        let pick_mono = |chosen: &str, fallback: &str| {
            if self.monospace_fonts.iter().any(|font| font == chosen) {
                SharedString::from(chosen.to_owned())
            } else {
                SharedString::from(fallback.to_owned())
            }
        };
        let pick = |chosen: &str, fallback: &str| {
            if self.installed_fonts.iter().any(|font| font == chosen) {
                SharedString::from(chosen.to_owned())
            } else {
                SharedString::from(fallback.to_owned())
            }
        };
        let default = Families::default();
        Families {
            ui: pick(&self.font_prefs.ui, &default.ui),
            mono: pick_mono(&self.font_prefs.terminal, &default.mono),
        }
    }

    /// The fallbacks that draw glyphs the monospace face lacks, such as the icons a shell prints.
    pub(crate) fn icon_fonts(&self) -> Option<&FontFallbacks> {
        self.icon_fonts.as_ref()
    }

    fn update_icon_fonts(&mut self) {
        let icons = icon_fonts(&self.all_fonts, &self.families().mono);
        self.icon_fonts = (!icons.is_empty()).then(|| FontFallbacks::from_fonts(icons));
    }

    pub(super) fn load_settings(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            self.reload_after_load = true;
            return;
        }
        self.loading = true;
        let task = HostClient::global(cx).dispatch(Op::Theme(ThemeOp::Get), cx);
        let [ui, terminal] = [prefs::FONT_UI, prefs::FONT_TERMINAL].map(|key| {
            HostClient::global(cx)
                .dispatch(Op::Preference(PreferenceOp::Get { key: key.into() }), cx)
        });
        let density = HostClient::global(cx).dispatch(
            Op::Preference(PreferenceOp::Get {
                key: prefs::DENSITY.into(),
            }),
            cx,
        );
        self.load = cx.spawn(async move |this, cx| {
            let density = match density.await {
                Ok(OpResult::Setting(value)) => Density::parse(value.as_str().unwrap_or_default()),
                _ => Density::default(),
            };
            let fonts = FontPrefs {
                ui: text_of(ui.await),
                terminal: text_of(terminal.await),
            };
            let theme = task.await;
            let again = this
                .update(cx, |this, cx| {
                    this.loading = false;
                    let fonts_changed = this.font_prefs != fonts;
                    if this.density != density || fonts_changed {
                        this.density = density;
                        this.font_prefs = fonts;
                        if fonts_changed {
                            this.update_icon_fonts();
                        }
                        this.paint(cx);
                    }
                    if let Ok(OpResult::Theme(settings)) = theme {
                        this.refresh(settings, cx);
                    }
                    std::mem::take(&mut this.reload_after_load)
                })
                .unwrap_or(false);
            if again {
                _ = this.update(cx, ThemeState::load_settings);
            }
        });
    }

    #[cfg(feature = "desktop")]
    fn take_plugins(&mut self, host: &PluginHostHandle, cx: &mut Context<Self>) {
        let plugins: Vec<CatalogEntry> = host
            .read(cx)
            .themes()
            .map(|theme| CatalogEntry {
                id: theme.id.to_owned(),
                source: Source::Plugin(theme.plugin.to_owned()),
                file: Ok(theme.file.clone()),
            })
            .collect();
        if plugins != self.plugins {
            self.plugins = plugins;
            self.refresh(self.settings.clone(), cx);
        }
    }

    pub(super) fn set_user(&mut self, user: Vec<CatalogEntry>, cx: &mut Context<Self>) {
        self.user = user;
        self.refresh(self.settings.clone(), cx);
    }

    fn refresh(&mut self, settings: ThemeSettings, cx: &mut Context<Self>) {
        let id = &settings.theme;
        let held = self.applied_id.as_ref() == Some(id);
        let chosen = self
            .builtins
            .iter()
            .chain(self.user.iter())
            .chain(self.plugins.iter())
            .find(|entry| &entry.id == id)
            .map(|entry| &entry.file);
        let went_away = held && chosen.is_none();
        let fallback = default_theme();
        // A file that breaks keeps its last good colors; a theme that goes away leaves the default.
        let (file, applied_id, error) = match chosen {
            Some(Ok(file)) => (file.clone(), Some(id.clone()), None),
            Some(Err(_)) if held => (self.applied.clone(), Some(id.clone()), None),
            Some(Err(_)) => (fallback, Some(DEFAULT_THEME.into()), None),
            None => (
                fallback.clone(),
                Some(DEFAULT_THEME.into()),
                Some(format!(
                    "Theme {id} is missing. Using {} until it returns.",
                    fallback.name
                )),
            ),
        };
        let notice =
            went_away.then(|| format!("Theme {id} went away, so the window uses {}.", file.name));
        let catalog_unchanged = self.catalog.len()
            == self.builtins.len() + self.user.len() + self.plugins.len()
            && self.catalog.iter().eq(self
                .builtins
                .iter()
                .chain(self.user.iter())
                .chain(self.plugins.iter()));
        if catalog_unchanged
            && self.settings == settings
            && self.applied == file
            && self.applied_id == applied_id
            && self.error == error
        {
            return;
        }
        if !catalog_unchanged {
            self.catalog = self
                .builtins
                .iter()
                .chain(self.user.iter())
                .chain(self.plugins.iter())
                .cloned()
                .collect();
        }
        self.applied = file;
        self.applied_id = applied_id;
        self.settings = settings;
        self.error = error;
        self.paint(cx);
        if let Some(notice) = notice {
            cx.emit(Notice(notice));
        }
    }

    fn set_system(&mut self, system: ThemeMode, cx: &mut Context<Self>) {
        if self.system != system {
            self.system = system;
            self.paint(cx);
        }
    }

    fn paint(&mut self, cx: &mut Context<Self>) {
        self.mode = resolve(self.settings.mode, self.system);
        // A preview is what the window shows; the store refresh only changes `applied`.
        let shown = self
            .preview
            .as_ref()
            .map_or_else(|| self.applied.clone(), |(_, file)| file.clone());
        self.palette = palette(&shown, self.mode).clone();
        apply(&shown, self.mode, &self.families(), cx);
        #[cfg(feature = "desktop")]
        if let Some(ui) = kg_plugins::HostUi::global(cx) {
            let theme = crate::web::workbench_theme_of(self);
            ui.update(&mut (), |ui, cx| ui.set_theme(theme, cx));
        }
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn set_installed_fonts_for_test(&mut self, fonts: Vec<String>) {
        self.all_fonts = fonts.clone();
        self.monospace_fonts = fonts.clone();
        self.installed_fonts = fonts;
        self.update_icon_fonts();
    }

    // Shows a card's theme without saving it.
    pub(crate) fn preview(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.preview.as_ref().is_some_and(|(shown, _)| shown == id) {
            return;
        }
        let Some(Ok(file)) = self
            .catalog
            .iter()
            .find(|entry| entry.id == id)
            .map(|entry| entry.file.clone())
        else {
            return;
        };
        self.preview = Some((id.to_owned(), file));
        self.paint(cx);
    }

    pub(crate) fn hover_preview(&mut self, id: &str, cx: &mut Context<Self>) {
        let id = id.to_owned();
        self.hover = Some(id.clone());
        self.hover_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HOVER_INTENT).await;
            _ = this.update(cx, |state, cx| {
                if state.hover.as_deref() == Some(id.as_str()) {
                    state.hover = None;
                    state.preview(&id, cx);
                }
            });
        }));
    }

    pub(crate) fn end_preview(&mut self, cx: &mut Context<Self>) {
        self.hover = None;
        self.hover_task = None;
        if self.preview.take().is_some() {
            self.paint(cx);
        }
    }

    // A click keeps the previewed theme on screen; the save that follows makes it the saved one.
    pub(crate) fn commit_preview(&mut self, cx: &mut Context<Self>) {
        self.hover = None;
        self.hover_task = None;
        if let Some((id, file)) = self.preview.take() {
            self.applied = file;
            self.applied_id = Some(id);
            self.paint(cx);
        }
    }

    // A card with keyboard focus previews its theme; losing focus puts the saved one back.
    pub(crate) fn follow_focus(&mut self, focused: Option<&str>, cx: &mut Context<Self>) {
        match focused {
            Some(id) => {
                self.hover = None;
                self.hover_task = None;
                self.preview(id, cx);
            }
            None if self.focus_preview => self.end_preview(cx),
            None => {}
        }
        self.focus_preview = focused.is_some();
    }

    pub(crate) fn look(&self) -> Look {
        self.density.scale(self.applied.look)
    }

    pub(crate) fn applied_name(&self) -> &str {
        &self.applied.name
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn theme_id(&self) -> &str {
        self.preview.as_ref().map_or(
            self.applied_id.as_deref().unwrap_or(DEFAULT_THEME),
            |(id, _)| id,
        )
    }

    #[cfg(feature = "desktop")]
    fn copy(&self, id: &str, from: Option<&str>) -> Result<ThemeFile, OpError> {
        if reserved(id) {
            return Err(OpError::Invalid(format!(
                "theme {id} is built in; choose another id"
            )));
        }
        let from = from.unwrap_or(&self.settings.theme);
        let entry = self
            .catalog
            .iter()
            .find(|entry| entry.id == from)
            .ok_or_else(|| OpError::NotFound(format!("theme {from}")))?;
        let mut file = entry
            .file
            .clone()
            .map_err(|error| OpError::Invalid(format!("theme {from} has an error: {error}")))?;
        file.name = format!("{} copy", file.name);
        Ok(file)
    }
}

fn text_of(result: Result<OpResult, OpError>) -> String {
    match result {
        Ok(OpResult::Setting(value)) => value.as_str().unwrap_or_default().to_owned(),
        _ => String::new(),
    }
}

pub(super) fn icon_fonts(installed: &[String], mono: &str) -> Vec<String> {
    let mono = bare(mono);
    let mut fonts: Vec<String> = installed
        .iter()
        .filter(|name| name.contains("Nerd Font"))
        .cloned()
        .collect();
    fonts.sort_by_cached_key(|name| {
        let name = bare(name);
        let patched = strip_patch(&name) == mono;
        let monospaced = name.ends_with("nerdfontmono");
        (!patched, !monospaced, name)
    });
    fonts
}

fn bare(name: &str) -> String {
    name.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|ch| ch.to_ascii_lowercase())
        .collect()
}

fn strip_patch(name: &str) -> &str {
    ["nerdfontmono", "nerdfontpropo", "nerdfont"]
        .into_iter()
        .find_map(|suffix| name.strip_suffix(suffix))
        .unwrap_or(name)
}

fn face_kind(advance: impl Fn(char) -> Option<f32>) -> Option<bool> {
    for ch in "aeinostAE".chars() {
        advance(ch)?;
    }
    let widths = "ilmwW"
        .chars()
        .map(&advance)
        .collect::<Option<Vec<f32>>>()?;
    Some(widths.iter().all(|width| (width - widths[0]).abs() < 0.5))
}

// The families the system has, without the hidden system faces (their names start with a dot).
fn sorted_families(all: Vec<String>) -> Vec<String> {
    let mut names: Vec<String> = all
        .into_iter()
        .filter(|name| !name.starts_with('.'))
        .collect();
    names.sort();
    names.dedup();
    names
}

fn resolve(mode: Appearance, system: ThemeMode) -> ThemeMode {
    match mode {
        Appearance::Light => ThemeMode::Light,
        Appearance::Dark => ThemeMode::Dark,
        Appearance::System => system,
    }
}

pub(crate) fn watch_system(window: &mut Window, cx: &mut App) -> Subscription {
    follow_system(ThemeMode::from(window.appearance()), cx);
    window.observe_window_appearance(|window, cx| {
        follow_system(ThemeMode::from(window.appearance()), cx);
    })
}

pub(crate) fn swatches(file: &ThemeFile, mode: ThemeMode) -> [Hsla; 3] {
    let palette = palette(file, mode);
    [palette.bg, palette.accent, palette.ink].map(token_color)
}

pub(crate) fn follow_system(system: ThemeMode, cx: &mut App) {
    ThemeState::global(cx).update(cx, |state, cx| state.set_system(system, cx));
}

#[cfg(feature = "desktop")]
pub(crate) fn follow_plugins(cx: &mut App) {
    let Some(owner) = cx.try_global::<ThemeOwner>().map(|owner| owner.0.clone()) else {
        return;
    };
    if PluginHost::try_global(cx).is_none() {
        return;
    }
    let notify = crate::plugin_notify::notify_entity(cx);
    owner.update(cx, |state, cx| {
        if state.plugins_changed.is_none() {
            state.plugins_changed = Some(cx.observe(&notify, |state, _, cx| {
                let host = PluginHost::global(cx);
                state.take_plugins(&host, cx);
            }));
            let host = PluginHost::global(cx);
            state.take_plugins(&host, cx);
        }
    });
}

#[cfg(feature = "desktop")]
pub(crate) fn new_theme(
    id: &str,
    from: Option<&str>,
    cx: &mut App,
) -> Task<Result<OpResult, OpError>> {
    let state = ThemeState::global(cx).read(cx);
    let dir = state.dir.clone();
    let path = dir.join(format!("{id}.json"));
    let file = match state.copy(id, from) {
        Ok(file) => file,
        Err(error) => return Task::ready(Err(error)),
    };
    cx.background_spawn(async move {
        let mut text = serde_json::to_vec_pretty(&file)?;
        text.push(b'\n');
        std::fs::create_dir_all(&dir)?;
        let mut out = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|error| match error.kind() {
                std::io::ErrorKind::AlreadyExists => {
                    OpError::Invalid(format!("{} already exists", path.display()))
                }
                _ => error.into(),
            })?;
        std::io::Write::write_all(&mut out, &text)?;
        Ok(OpResult::Files(vec![path]))
    })
}

pub(crate) fn copy_id(cx: &App) -> String {
    let state = ThemeState::global(cx).read(cx);
    let chosen = &state.settings.theme;
    let base = chosen.rsplit('/').next().unwrap_or(chosen);
    let first = format!("{base}-copy");
    // One more candidate than the catalog has themes, so one is free.
    std::iter::once(first.clone())
        .chain((2..=state.catalog.len() + 1).map(|n| format!("{first}-{n}")))
        .find(|id| state.catalog.iter().all(|entry| &entry.id != id))
        .unwrap_or(first)
}

pub(crate) fn init_in(dir: PathBuf, cx: &mut App) {
    let state = cx.new(|cx| ThemeState::new(dir, cx));
    kg_ui_shared::theme::install(
        cx,
        std::rc::Rc::new(crate::theme::state::UiThemeSource(state.downgrade())),
    );
    cx.set_global(ThemeOwner(state));
}

#[cfg(test)]
mod icon_font_tests {
    use super::icon_fonts;

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn the_nerd_font_patched_from_the_mono_face_comes_first() {
        let installed = names(&[
            "Inter",
            "FiraCode Nerd Font",
            "JetBrains Mono",
            "JetBrainsMono Nerd Font",
            "JetBrainsMono Nerd Font Mono",
            "Symbols Nerd Font Mono",
        ]);
        assert_eq!(
            icon_fonts(&installed, "JetBrains Mono"),
            names(&[
                "JetBrainsMono Nerd Font Mono",
                "JetBrainsMono Nerd Font",
                "Symbols Nerd Font Mono",
                "FiraCode Nerd Font",
            ])
        );
    }

    #[test]
    fn a_machine_with_no_nerd_font_has_no_icon_fallbacks() {
        let installed = names(&["Inter", "Menlo", "JetBrains Mono"]);
        assert!(icon_fonts(&installed, "JetBrains Mono").is_empty());
    }
}

#[cfg(test)]
mod face_kind_tests {
    use super::face_kind;

    fn letters(width: impl Fn(char) -> f32 + 'static) -> impl Fn(char) -> Option<f32> {
        move |ch| Some(width(ch))
    }

    #[test]
    fn a_face_without_latin_letters_is_not_a_text_face() {
        let braille = |ch: char| {
            if ch.is_ascii_alphabetic() {
                None
            } else {
                Some(8.0)
            }
        };
        assert_eq!(face_kind(braille), None);
    }

    #[test]
    fn equal_letter_widths_are_monospace_and_mixed_ones_are_not() {
        assert_eq!(face_kind(letters(|_| 9.0)), Some(true));
        assert_eq!(
            face_kind(letters(|ch| if ch == 'i' { 3.0 } else { 9.0 })),
            Some(false)
        );
    }
}
