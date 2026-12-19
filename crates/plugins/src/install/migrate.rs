use std::path::{Path, PathBuf};

use super::source::Source;

const MONOREPO: &str = "https://github.com/kagan-sh/plugins";
const REFERENCE: &str = "main";
const RETIRED: [&str; 6] = [
    "acp-registry",
    "auto-name",
    "canvas",
    "kanban",
    "timeline",
    "vscodium",
];

pub(crate) fn migrate(source: &Source) -> Option<(Source, PathBuf)> {
    let Source::Git { url, .. } = source else {
        return None;
    };
    let slug = retired(url)?;
    Some((
        Source::Git {
            url: monorepo(),
            reference: REFERENCE.to_owned(),
        },
        Path::new("plugins").join(slug),
    ))
}

fn retired(url: &str) -> Option<&'static str> {
    let path = [
        "https://github.com/kagan-sh/",
        "ssh://git@github.com/kagan-sh/",
        "git@github.com:kagan-sh/",
    ]
    .into_iter()
    .find_map(|prefix| url.strip_prefix(prefix))?;
    let path = path.trim_end_matches('/');
    let slug = path.strip_suffix(".git").unwrap_or(path);
    RETIRED.into_iter().find(|name| *name == slug)
}

fn monorepo() -> String {
    #[cfg(test)]
    if let Some(url) = TEST_MONOREPO.with(|slot| slot.borrow().clone()) {
        return url;
    }
    MONOREPO.to_owned()
}

#[cfg(test)]
thread_local! {
    static TEST_MONOREPO: std::cell::RefCell<Option<String>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(crate) struct MonorepoGuard(Option<String>);

#[cfg(test)]
impl Drop for MonorepoGuard {
    fn drop(&mut self) {
        TEST_MONOREPO.with(|slot| *slot.borrow_mut() = self.0.take());
    }
}

#[cfg(test)]
pub(crate) fn set_monorepo(url: &str) -> MonorepoGuard {
    MonorepoGuard(TEST_MONOREPO.with(|slot| slot.borrow_mut().replace(url.to_owned())))
}
