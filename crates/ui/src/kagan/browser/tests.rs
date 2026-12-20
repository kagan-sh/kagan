use super::{Retry, ask, is_web, may_navigate, page_url, secure};

#[test]
fn a_linux_retry_asks_only_an_idle_page_of_its_own() {
    // Nothing arrived and nothing is on its way: the dropped navigation is asked for again.
    assert_eq!(ask(1, 1, false, false), Retry::Ask);
    // A navigation is on its way: a slow page is never restarted.
    assert_eq!(ask(1, 1, false, true), Retry::Wait);
    // The page committed: nothing is left to ask for.
    assert_eq!(ask(1, 1, true, true), Retry::Stop);
    assert_eq!(ask(1, 1, true, false), Retry::Stop);
    // A newer address replaced this one, in flight or not: the retry never takes it back.
    assert_eq!(ask(1, 2, false, false), Retry::Stop);
    assert_eq!(ask(1, 2, false, true), Retry::Stop);
}

#[test]
fn a_bare_name_opens_over_https() {
    let url = page_url(" example.com ").map(|url| url.to_string());
    assert_eq!(url.as_deref(), Some("https://example.com/"));
}

#[test]
fn a_local_host_opens_over_http() {
    let url = |typed| page_url(typed).map(|url| url.to_string());
    assert_eq!(
        url("localhost:3000").as_deref(),
        Some("http://localhost:3000/")
    );
    assert_eq!(
        url("127.0.0.1:5173/a").as_deref(),
        Some("http://127.0.0.1:5173/a")
    );
    assert_eq!(
        url("localhost.example.com").as_deref(),
        Some("https://localhost.example.com/")
    );
}

#[test]
fn only_web_addresses_open() {
    assert!(page_url("http://example.com/a").is_some());
    assert!(page_url("file:///etc/passwd").is_none());
    assert!(page_url("javascript:alert(1)").is_none());
    assert!(page_url("   ").is_none());
}

#[test]
fn an_https_address_is_marked_secure() {
    assert!(secure("https://example.com"));
    assert!(secure(" example.com "));
    assert!(!secure("http://example.com"));
    assert!(!secure("javascript:alert(1)"));
}

#[test]
fn only_web_pages_may_be_navigated_to() {
    assert!(is_web("https://example.com/next"));
    assert!(!is_web("file:///etc/passwd"));
    assert!(!is_web("about:blank"));
}

#[test]
fn web_origin_blob_and_blank_frames_may_navigate() {
    for url in [
        "https://example.com/doc",
        "http://localhost:3000",
        "blob:https://example.com/6a1b2c3d-4e5f-6789-abcd-ef0123456789",
        "blob:http://127.0.0.1:8080/abc",
        "about:blank",
        "about:srcdoc",
    ] {
        assert!(may_navigate(url), "{url}");
    }
}

#[test]
fn other_navigations_are_blocked() {
    for url in [
        "file:///etc/passwd",
        "blob:file:///etc/passwd",
        "blob:FILE:///etc/passwd",
        "BLOB:file:///etc/passwd",
        "blob:null/1234",
        "blob:javascript:alert(1)",
        "javascript:alert(1)",
        "data:text/html,<script>alert(1)</script>",
        "data:application/pdf;base64,JVBERi0=",
        "about:config",
        "mailto:a@b.com",
    ] {
        assert!(!may_navigate(url), "{url}");
    }
}

mod file_links {
    use super::super::links::file_link_path;

    #[test]
    fn a_file_link_decodes_spaces_and_drops_a_line_fragment() {
        let path = std::env::temp_dir().join("a b.md");
        let url = url::Url::from_file_path(&path).unwrap();
        assert!(url.as_str().contains("%20"), "{url}");
        let link = format!("{}#L10-L20", url.as_str());
        assert_eq!(file_link_path(&link), Some(path));
    }

    #[test]
    fn only_local_file_links_resolve_to_a_path() {
        for link in [
            "https://example.com/a",
            "mailto:someone@example.com",
            "javascript:alert(1)",
            "data:text/plain,x",
            "not a link",
            "file://relative",
            "file://example.com/share/notes.md",
        ] {
            assert_eq!(file_link_path(link), None, "{link}");
        }
        let path = std::env::temp_dir().join("plain.txt");
        let url = url::Url::from_file_path(&path).unwrap();
        assert_eq!(file_link_path(url.as_str()), Some(path));
    }
}

mod tabs {
    use gpui::EntityId;

    use super::super::page::BrowserPage;
    use super::super::tab::{BrowserTabs, LinkTab};

    #[test]
    fn browser_tabs_create_hostnames_switch_and_close_into_neighbors() {
        let mut tabs = BrowserTabs::default();
        let one = tabs.active_id();
        assert_eq!(tabs.tabs().len(), 1);
        assert_eq!(tabs.active().label(), "New tab");

        tabs.active_mut().url = "https://alpha.example/login".into();
        assert_eq!(tabs.active().label(), "alpha.example");
        let two = tabs.push_new();
        tabs.active_mut().url = "http://localhost:3000/x".into();
        assert_eq!(tabs.active().label(), "localhost:3000");
        let three = tabs.push_new();
        assert_eq!(tabs.active_id(), three);

        assert!(tabs.select(two));
        assert_eq!(tabs.active_id(), two);
        assert!(tabs.close(two));
        assert_eq!(tabs.active_id(), three);
        assert_eq!(tabs.tabs().len(), 2);

        assert!(tabs.close(one));
        assert_eq!(tabs.active_id(), three);
        assert_eq!(tabs.tabs().len(), 1);

        assert!(tabs.close(three));
        assert_eq!(tabs.tabs().len(), 1);
        assert_ne!(tabs.active_id(), one);
        assert_eq!(tabs.active().label(), "New tab");
    }

    #[test]
    fn a_link_selects_a_tab_with_the_same_url_whether_open_or_closed() {
        for page in [BrowserPage::Fake(EntityId::from(1)), BrowserPage::Closed] {
            let mut tabs = BrowserTabs::default();
            let one = tabs.active_id();
            tabs.active_mut().url = "https://alpha.example/".into();
            tabs.active_mut().page = page;
            tabs.push_new();
            assert_eq!(
                tabs.for_link("https://alpha.example/"),
                LinkTab::Matched(one)
            );
            assert_eq!(tabs.active_id(), one);
            assert_eq!(tabs.tabs().len(), 2);
        }
    }

    #[test]
    fn a_link_reuses_a_blank_active_tab() {
        let mut tabs = BrowserTabs::default();
        let one = tabs.active_id();
        assert_eq!(
            tabs.for_link("https://alpha.example/"),
            LinkTab::Reused(one)
        );
        assert_eq!(tabs.active_id(), one);
        assert_eq!(tabs.tabs().len(), 1);
    }

    #[test]
    fn a_link_opens_a_new_tab_when_the_active_tab_has_a_url() {
        let mut tabs = BrowserTabs::default();
        tabs.active_mut().url = "https://alpha.example/".into();
        let LinkTab::Created(id) = tabs.for_link("https://beta.example/") else {
            panic!("the link did not open a new tab");
        };
        assert_ne!(id, tabs.tabs()[0].id);
        assert_eq!(tabs.active_id(), id);
        assert_eq!(tabs.tabs().len(), 2);
    }

    #[test]
    fn a_link_at_the_cap_reuses_the_active_tab() {
        let mut tabs = BrowserTabs::default();
        for _ in 1..BrowserTabs::MAX_TABS {
            tabs.push_new();
        }
        let active = tabs.active_id();
        tabs.active_mut().url = "https://last.example/".into();
        assert_eq!(
            tabs.for_link("https://new.example/"),
            LinkTab::Reused(active)
        );
        assert_eq!(tabs.active_id(), active);
        assert_eq!(tabs.tabs().len(), BrowserTabs::MAX_TABS);
    }

    #[test]
    fn closing_an_inactive_tab_keeps_the_active_tab() {
        let mut tabs = BrowserTabs::default();
        let one = tabs.active_id();
        let two = tabs.push_new();
        assert!(tabs.close(one));
        assert_eq!(tabs.active_id(), two);
        assert_eq!(tabs.tabs().len(), 1);
        assert!(!tabs.close(99));
    }
}
