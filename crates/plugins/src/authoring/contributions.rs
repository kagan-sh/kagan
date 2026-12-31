use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct Contributions {
    /// The panels this plugin declares, in manifest order.
    pub panels: Vec<PanelContribution>,
    /// One plain line in the activity strip.
    pub status: Option<StatusContribution>,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum Error {
    #[error("panel {0} needs a plain title")]
    PlainTitle(String),
    #[error(
        "ui.status needs a title of 1 to 40 characters, with no control or bidi/format characters"
    )]
    StatusTitle,
    #[error("UI contribution id {0:?} is blank, repeated or contains control or bidi characters")]
    BlankId(String),
    #[error("panel {0} needs a web page")]
    Body(String),
    #[error("web {0:?} must be an .html file inside the plugin")]
    WebShape(String),
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatusContribution {
    /// The label shown before the line, and the screen-reader name.
    pub title: String,
    /// One of this plugin's commands, run when the person clicks the line. It must be `always`.
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PanelContribution {
    /// The `ui` key this panel is declared under.
    pub id: String,
    /// The title the window shows for the panel.
    pub title: String,
    /// The HTML file this panel shows.
    #[serde(default)]
    pub web: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    /// Where the panel is placed.
    pub placement: Placement,
    /// Whether the panel follows the shown thread.
    pub follows: Option<Follows>,
    #[serde(default, rename = "store")]
    _store: bool,
    /// Legacy replacement target, kept so older manifests load without showing as standalone tools.
    #[serde(default)]
    pub replaces: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Placement {
    Left,
    Right,
    Center,
    Footer,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Follows {
    Thread,
}

impl Contributions {
    pub(crate) fn check(&self) -> Result<(), Error> {
        self.check_status()?;
        self.check_panels()
    }

    fn check_status(&self) -> Result<(), Error> {
        if let Some(status) = &self.status
            && (status.title.trim().is_empty()
                || status.title.chars().count() > 40
                || status.title.chars().any(forbidden_status_char))
        {
            return Err(Error::StatusTitle);
        }
        Ok(())
    }

    fn check_panels(&self) -> Result<(), Error> {
        let mut ids = BTreeSet::new();
        for panel in &self.panels {
            check_id(&panel.id, &mut ids)?;
            check_body(panel)?;
            if panel.title.trim().is_empty() || panel.title.chars().any(kg_domain::unsafe_char) {
                return Err(Error::PlainTitle(panel.id.clone()));
            }
        }
        Ok(())
    }
}

pub(crate) fn forbidden_status_char(ch: char) -> bool {
    ch.is_control()
        || matches!(
            ch,
            '\u{061C}'
                | '\u{200B}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2060}'..='\u{2064}'
                | '\u{2066}'..='\u{2069}'
                | '\u{FEFF}'
        )
}

fn check_id<'a>(id: &'a str, ids: &mut BTreeSet<&'a str>) -> Result<(), Error> {
    if id.trim().is_empty() || id.chars().any(kg_domain::unsafe_char) || !ids.insert(id) {
        return Err(Error::BlankId(id.to_owned()));
    }
    Ok(())
}

fn check_body(panel: &PanelContribution) -> Result<(), Error> {
    let web = panel
        .web
        .as_deref()
        .ok_or_else(|| Error::Body(panel.id.clone()))?;
    if crate::page::is_page_path(web) {
        Ok(())
    } else {
        Err(Error::WebShape(web.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::Contributions;

    #[test]
    fn a_panel_needs_a_web_page() {
        let contributions: Contributions =
            serde_json::from_str(r#"{"panels":[{"id":"p","title":"P","placement":"left"}]}"#)
                .unwrap();
        let error = contributions.check().unwrap_err();
        assert!(error.to_string().contains("needs a web page"), "{error}");
    }

    #[test]
    fn legacy_panel_store_and_replaces_fields_are_accepted() {
        let contributions: Contributions = serde_json::from_str(
            r#"{"panels":[
                {"id":"ed","title":"Editor","web":"ui/open.html","placement":"right","store":true},
                {"id":"board","title":"Board","web":"ui/board.html","placement":"left","replaces":"threads"}
            ]}"#,
        )
        .unwrap();
        contributions.check().unwrap();
        assert_eq!(contributions.panels.len(), 2);
        assert_eq!(contributions.panels[0].replaces, None);
        assert_eq!(contributions.panels[1].replaces.as_deref(), Some("threads"));
    }
}
