#[derive(Debug, PartialEq, Eq)]
pub(crate) enum LinkTarget {
    Blocked,
    System,
    Tab(url::Url),
}

pub(crate) fn link_target(link: &str, in_tab: bool) -> LinkTarget {
    let Ok(url) = url::Url::parse(link) else {
        return LinkTarget::Blocked;
    };
    match (kg_domain::link_scheme(link), in_tab) {
        (kg_domain::LinkScheme::Web, true) => LinkTarget::Tab(url),
        (kg_domain::LinkScheme::Blocked, _) => LinkTarget::Blocked,
        _ => LinkTarget::System,
    }
}

pub(in crate::kagan) fn local_host(link: &str) -> Option<&str> {
    let (_, rest) = link.split_once("://")?;
    let host = rest.split(['/', '?', '#']).next()?;
    let name = match host.strip_prefix('[') {
        Some(inner) => &host[..inner.find(']')? + 2],
        None => host.split(':').next()?,
    };
    matches!(
        name,
        "localhost" | "127.0.0.1" | "0.0.0.0" | "[::1]" | "[::]"
    )
    .then_some(host)
}

pub(in crate::kagan) fn page_url(typed: &str) -> Option<url::Url> {
    let typed = typed.trim();
    let text = if typed.contains("://") {
        typed.to_owned()
    } else if local_host(&format!("http://{typed}")).is_some() {
        format!("http://{typed}")
    } else {
        format!("https://{typed}")
    };
    url::Url::parse(&text)
        .ok()
        .filter(|url| is_web(url.as_str()))
}

pub(in crate::kagan) fn is_web(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|url| matches!(url.scheme(), "http" | "https"))
}
