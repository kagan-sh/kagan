use std::path::PathBuf;
use std::sync::Arc;

use kg_domain::{
    Event, EventKind, HostProjection, InteractionOption, Link, PendingInteraction,
    PendingInteractionId, Project, ProjectId, ProjectKind, Role, Thread, ThreadId, ThreadIndicator,
    ThreadMark, ThreadNotify, ThreadStatus, Timestamp, Visibility,
};
use kg_protocol::{DeviceScope, PairingUri, SigningKeypair};
use kg_ui_shared::approval::{Fill, answers};
use kg_ui_shared::chat::rail::Step;
use kg_ui_shared::terminal::soft_keys::SoftKey;

use crate::navigation::{Navigation, Route, ThreadTab};
use crate::pairing::{DeviceCredentials, PairingError, PairingRequest};
use crate::state::PhoneModel;

fn sample_projection() -> Arc<HostProjection> {
    let project_id = ProjectId("prj_1".into());
    let chat_id = ThreadId("thr_chat".into());
    let term_id = ThreadId("thr_term".into());
    let project = Project {
        id: project_id.clone(),
        name: "kagan".into(),
        path: PathBuf::from("/tmp/kagan"),
        kind: ProjectKind::Standard,
        git_remote_url: None,
        sort: 0,
        program: None,
    };
    let chat = Thread {
        id: chat_id.clone(),
        project_id,
        environment_id: None,
        parent_thread_id: None,
        lifecycle_owner_thread_id: None,
        section_id: None,
        title: "Chat thread".into(),
        title_locked: false,
        provider: "claude".into(),
        link: Link::Acp,
        status: ThreadStatus::Active,
        visibility: Visibility::Visible,
        quiet: false,
        notify: ThreadNotify::Default,
        pinned: false,
        created_at: Timestamp(1),
        updated_at: Timestamp(10),
        last_read_at: Some(Timestamp(5)),
        latest_attention_at: Timestamp(10),
        mark: ThreadMark::default(),
        archived_at: None,
    };
    let term = Thread {
        id: term_id,
        title: "Shell".into(),
        link: Link::Terminal,
        status: ThreadStatus::Idle,
        last_read_at: Some(Timestamp(10)),
        latest_attention_at: Timestamp(5),
        ..chat.clone()
    };
    let pending = PendingInteraction {
        id: PendingInteractionId("ask_1".into()),
        thread_id: chat_id,
        title: "Approve write?".into(),
        options: vec![
            InteractionOption {
                id: "approve".into(),
                label: "Approve".into(),
                description: None,
                role: None,
            },
            InteractionOption {
                id: "cancel".into(),
                label: "Cancel".into(),
                description: None,
                role: None,
            },
        ],
        detail: None,
        fields: None,
        other: false,
        created_at: Timestamp(11),
    };
    Arc::new(HostProjection {
        generation: 1,
        projects: vec![project],
        threads: vec![chat, term],
        pending_interactions: vec![pending],
        ..HostProjection::default()
    })
}

fn msg(seq: u64, role: Role, text: &str) -> Event {
    Event {
        seq,
        thread_id: ThreadId("thr_chat".into()),
        at: Timestamp(seq.cast_signed() * 1000),
        kind: EventKind::Message {
            role,
            text: text.to_owned(),
            message_id: None,
            attachments: Vec::new(),
            origin: None,
        },
    }
}

#[test]
fn pairing_request_validates_uri_and_label_and_builds_credentials() {
    assert!(matches!(
        PairingRequest::parse("   ", "Phone"),
        Err(PairingError::EmptyUri)
    ));
    assert!(matches!(
        PairingRequest::parse("not-a-uri", "Phone"),
        Err(PairingError::InvalidUri(_))
    ));

    let host = SigningKeypair::generate();
    let uri = PairingUri {
        host_id: host.verifying_key().host_id(),
        endpoints: vec!["127.0.0.1:4242".into()],
        ticket: "0123456789abcdef0123456789abcdef".into(),
    };
    let encoded = uri.encode();
    assert!(matches!(
        PairingRequest::parse(&encoded, "  "),
        Err(PairingError::EmptyLabel)
    ));
    let parsed = PairingRequest::parse(&encoded, " iPhone ")
        .unwrap()
        .with_alias(" Work Mac ");
    assert_eq!(parsed.label, "iPhone");
    assert_eq!(parsed.host_alias.as_deref(), Some("Work Mac"));
    assert_eq!(parsed.uri.endpoints, vec!["127.0.0.1:4242"]);

    let device = SigningKeypair::generate();
    let outcome = kg_client::PairOutcome {
        host_id: uri.host_id.to_string(),
        device_id: device.verifying_key().device_id().to_string(),
        scope: DeviceScope::Owner,
        endpoint: "127.0.0.1:4242".into(),
    };
    let creds = DeviceCredentials::from_pairing(
        &parsed.uri,
        &outcome,
        &device,
        parsed.label.clone(),
        parsed.host_alias.clone(),
    );
    assert_eq!(creds.host_display_name(), "Work Mac");
    assert_eq!(creds.device_label, "iPhone");
    let config = creds.noise_config("kg-phone/test");
    assert_eq!(config.endpoint, "127.0.0.1:4242");
    assert_eq!(config.client_name, "kg-phone/test");
}

#[test]
fn navigation_stack_and_tabs_push_switch_and_pop() {
    let mut nav = Navigation::default();
    assert_eq!(nav.current(), &Route::Pair);
    assert!(!nav.can_go_back());

    nav.replace_root(Route::Threads);
    assert_eq!(nav.current(), &Route::Threads);
    assert!(!nav.can_go_back());

    let id = ThreadId("thr_1".into());
    nav.push(Route::Thread {
        id: id.clone(),
        tab: ThreadTab::Chat,
    });
    assert!(nav.can_go_back());
    assert!(nav.set_thread_tab(ThreadTab::Approvals));
    assert_eq!(
        nav.current(),
        &Route::Thread {
            id,
            tab: ThreadTab::Approvals
        }
    );
    assert!(nav.pop());
    assert_eq!(nav.current(), &Route::Threads);
}

#[test]
fn phone_model_tracks_indicators_dedupes_events_and_searches_chat() {
    let mut model = PhoneModel::new();
    model.apply_snapshot(sample_projection());
    model.navigation.replace_root(Route::Threads);

    let indicators = model.indicators();
    assert_eq!(
        indicators.get(&ThreadId("thr_chat".into())),
        Some(&ThreadIndicator::Needs)
    );
    assert_eq!(
        indicators.get(&ThreadId("thr_term".into())),
        Some(&ThreadIndicator::Ended)
    );
    assert_eq!(model.visible_rows().len(), 3);

    model.toggle_project(ProjectId("prj_1".into()));
    assert_eq!(model.visible_rows().len(), 1);
    model.toggle_project(ProjectId("prj_1".into()));

    let chat_id = ThreadId("thr_chat".into());
    model.open_thread(chat_id.clone());
    assert_eq!(
        model.navigation.current(),
        &Route::Thread {
            id: chat_id.clone(),
            tab: ThreadTab::Chat
        }
    );

    model.seed_events(
        &chat_id,
        &[
            msg(1, Role::User, "Deploy alpha service"),
            msg(2, Role::Agent, "Deployed ALPHA to staging"),
        ],
    );
    assert!(!model.absorb_event(&chat_id, &msg(2, Role::Agent, "duplicate")));
    assert!(model.absorb_event(&chat_id, &msg(3, Role::User, "Check beta")));

    model.open_search();
    let first = model.set_search_query("alpha".into()).unwrap();
    assert_eq!(first.row_id, 1);
    assert_eq!(model.search_matches().len(), 2);

    let second = model.step_search(Step::Next).unwrap();
    assert_eq!(second.row_id, 2);

    let narrowed = model.set_search_query("alpha to".into()).unwrap();
    assert_eq!(narrowed.row_id, 2);
    assert_eq!(model.search_matches().len(), 1);

    assert!(model.go_back());
    assert!(!model.search_open);
    assert_eq!(model.active_thread_id(), Some(&chat_id));
    assert!(model.go_back());
    assert_eq!(model.navigation.current(), &Route::Threads);
}

#[test]
fn phone_themes_cover_dark_and_light_modes() {
    use crate::theme::{PhoneThemeId, PhoneThemeSource, ThemeChoice};
    use kg_kit::component::ThemeMode;

    for id in PhoneThemeId::ALL {
        let dark = id.palette(ThemeMode::Dark);
        let light = id.palette(ThemeMode::Light);
        assert_ne!(dark.bg.rgb(), light.bg.rgb(), "{}", id.label());
    }
    let source = PhoneThemeSource::new(PhoneThemeId::Night, ThemeMode::Dark);
    assert_eq!(source.current(), (PhoneThemeId::Night, ThemeMode::Dark));
    source.set(
        PhoneThemeId::Fjord,
        ThemeChoice::Light.resolve(ThemeMode::Dark),
    );
    assert_eq!(source.current(), (PhoneThemeId::Fjord, ThemeMode::Light));
}

#[test]
fn ios_release_bundle_metadata_and_packaging_script_stay_in_step() {
    let plist = include_str!("../../../phone/ios/Info.plist");
    for needle in [
        "<key>CFBundleIdentifier</key>\n\t<string>sh.kagan.phone</string>",
        "<key>DTPlatformName</key>\n\t<string>iphoneos</string>",
        "<key>LSRequiresIPhoneOS</key>\n\t<true/>",
        "<key>UIDeviceFamily</key>",
        "<key>UIRequiredDeviceCapabilities</key>",
        "<key>NSCameraUsageDescription</key>",
    ] {
        assert!(plist.contains(needle), "Info.plist is missing {needle}");
    }

    let script = include_str!("../../../scripts/phone-ios.sh");
    for needle in [
        "aarch64-apple-ios",
        "KAGAN_IOS_SIGN_IDENTITY",
        "KAGAN_IOS_PROVISIONING_PROFILE",
        "KAGAN_IOS_BUILD_NUMBER",
        "KaganPhone.ipa",
        "Payload/KaganPhone.app",
        "Assets.xcassets",
        "--app-icon AppIcon",
    ] {
        assert!(script.contains(needle), "phone-ios.sh is missing {needle}");
    }
}

#[test]
fn permission_prompt_styles_approve_as_primary_and_cancel_or_deny_as_secondary() {
    let option = |id: &str, label: &str| InteractionOption {
        id: id.into(),
        label: label.into(),
        description: None,
        role: None,
    };
    let options = vec![
        option("approve", "Approve"),
        option("cancel", "Cancel"),
        option("deny", "Deny"),
    ];
    let styled = answers(&options, true);
    let fill = |id: &str| {
        styled
            .iter()
            .find(|(option, _)| option.id == id)
            .map(|(_, fill)| *fill)
    };
    assert_eq!(fill(InteractionOption::APPROVE), Some(Fill::Action));
    assert_eq!(fill("cancel"), Some(Fill::Quiet));
    assert_eq!(fill("deny"), Some(Fill::Quiet));
}

#[test]
fn ios_app_icon_asset_catalog_is_opaque_rgb_1024() {
    let catalog = include_str!("../../../phone/ios/Assets.xcassets/Contents.json");
    assert!(catalog.contains("\"author\" : \"xcode\""));
    let contents =
        include_str!("../../../phone/ios/Assets.xcassets/AppIcon.appiconset/Contents.json");
    for needle in [
        "\"filename\" : \"AppIcon-1024.png\"",
        "\"idiom\" : \"universal\"",
        "\"platform\" : \"ios\"",
        "\"size\" : \"1024x1024\"",
    ] {
        assert!(
            contents.contains(needle),
            "Contents.json is missing {needle}"
        );
    }

    let png =
        include_bytes!("../../../phone/ios/Assets.xcassets/AppIcon.appiconset/AppIcon-1024.png");
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(&png[12..16], b"IHDR");
    let width = u32::from_be_bytes(png[16..20].try_into().unwrap());
    let height = u32::from_be_bytes(png[20..24].try_into().unwrap());
    assert_eq!((width, height), (1024, 1024));
    assert_eq!(png[24], 8, "AppIcon-1024.png must be 8-bit");
    assert_eq!(
        png[25], 2,
        "AppIcon-1024.png must be RGB color type 2 without alpha"
    );
}

#[test]
fn paste_normalizes_clipboard_text_and_rejects_empty() {
    use crate::view::normalize_paste;

    assert_eq!(
        normalize_paste(Some("\r\n  kagan://pair?host=abc&ticket=123  \n")),
        Some("kagan://pair?host=abc&ticket=123".to_owned())
    );
    assert_eq!(
        normalize_paste(Some("  My iPhone \t")),
        Some("My iPhone".to_owned())
    );
    assert_eq!(normalize_paste(Some("   \n\t ")), None);
    assert_eq!(normalize_paste(Some("")), None);
    assert_eq!(normalize_paste(None), None);
}

#[test]
fn phone_model_latches_ctrl_soft_key_for_one_press() {
    let mut model = PhoneModel::new();
    assert_eq!(model.handle_soft_key(SoftKey::Ctrl, false), None);
    assert!(model.ctrl_active);
    assert_eq!(
        model.handle_soft_key(SoftKey::Up, false).as_deref(),
        Some("\x1b[1;5A")
    );
    assert!(!model.ctrl_active);
    assert_eq!(
        model.handle_soft_key(SoftKey::Esc, false).as_deref(),
        Some("\x1b")
    );
}

#[test]
fn awaiting_approval_classification_separates_pending_devices_from_transport_errors() {
    use crate::client::{PhoneError, is_awaiting_approval_error, scope_awaits_approval};
    use kg_client::ClientError;
    use kg_domain::OpError;

    let pending = PhoneError::Client(ClientError::Host(OpError::Invalid(
        "non-loopback sessions require noise ik with a paired device".into(),
    )));
    assert!(is_awaiting_approval_error(&pending));

    let loopback_pending = PhoneError::Client(ClientError::Host(OpError::Invalid(
        "the ui role requires a local ui nonce or a paired device key; window only".into(),
    )));
    assert!(is_awaiting_approval_error(&loopback_pending));

    let current_pending = PhoneError::Client(ClientError::Host(OpError::Invalid(
        "the ui role requires a paired device key; person approvals are answered only in the kagan window, never over a socket".into(),
    )));
    assert!(is_awaiting_approval_error(&current_pending));

    assert!(scope_awaits_approval(Some(DeviceScope::Viewer)));
    assert!(!scope_awaits_approval(Some(DeviceScope::Operator)));
    assert!(!scope_awaits_approval(Some(DeviceScope::Owner)));
    assert!(!scope_awaits_approval(None));

    let other_refusal = PhoneError::Client(ClientError::Host(OpError::Invalid(
        "invalid host token".into(),
    )));
    assert!(!is_awaiting_approval_error(&other_refusal));

    let failed = PhoneError::Client(ClientError::Host(OpError::Failed(
        "non-loopback sessions require noise ik with a paired device".into(),
    )));
    assert!(!is_awaiting_approval_error(&failed));

    let timeout = PhoneError::Client(ClientError::Timeout);
    assert!(!is_awaiting_approval_error(&timeout));

    let io = PhoneError::Client(ClientError::Io(std::io::Error::new(
        std::io::ErrorKind::ConnectionRefused,
        "refused",
    )));
    assert!(!is_awaiting_approval_error(&io));
}

#[test]
fn pairing_status_awaits_approval_and_cancels_cleanly() {
    use std::time::Duration;

    use crate::pairing::{
        PairingField, PairingStatus, approval_poll_delay, short_device_id, short_host_id,
        verification_code,
    };

    assert_eq!(PairingError::EmptyUri.field(), PairingField::Uri);
    assert_eq!(PairingError::NoEndpoints.field(), PairingField::Uri);
    assert_eq!(PairingError::EmptyLabel.field(), PairingField::Label);

    let host = SigningKeypair::generate();
    let device = SigningKeypair::generate();
    let uri = PairingUri {
        host_id: host.verifying_key().host_id(),
        endpoints: vec!["127.0.0.1:4242".into()],
        ticket: "0123456789abcdef0123456789abcdef".into(),
    };
    let outcome = kg_client::PairOutcome {
        host_id: uri.host_id.to_string(),
        device_id: device.verifying_key().device_id().to_string(),
        scope: DeviceScope::Viewer,
        endpoint: "127.0.0.1:4242".into(),
    };
    let credentials = DeviceCredentials::from_pairing(
        &uri,
        &outcome,
        &device,
        "My iPhone",
        Some("Studio".into()),
    );

    let mut status = PairingStatus::awaiting_approval(&credentials);
    assert!(status.is_awaiting_approval());
    assert_eq!(
        status,
        PairingStatus::AwaitingApproval {
            device_id: credentials.device_id.clone(),
            host_id: credentials.host_id.clone(),
            device_name: "My iPhone".into(),
            host_name: "Studio".into(),
            unreachable: None,
        }
    );
    status.set_unreachable(Some("Can't reach host — check Tailscale or Wi-Fi".into()));
    assert!(matches!(
        &status,
        PairingStatus::AwaitingApproval {
            unreachable: Some(msg),
            ..
        } if msg.contains("Tailscale")
    ));
    assert_eq!(
        short_device_id(&credentials.device_id),
        credentials.short_device_id()
    );
    assert!(credentials.short_device_id().ends_with('…'));
    assert!(credentials.verification_code().contains(" · "));

    status.cancel();
    assert_eq!(status, PairingStatus::Idle);
    assert!(!status.is_awaiting_approval());

    assert_eq!(short_device_id("kgd1_abcdefghijkl"), "kgd1_abcdefgh…");
    assert_eq!(short_device_id("short"), "short");
    assert_eq!(short_host_id("kg1_1234567890"), "kg1_12345678…");
    assert_eq!(verification_code("kgd1_abcdefghijkl"), "ABCD · EFGH");
    assert_eq!(approval_poll_delay(0), Duration::from_secs(2));
    assert_eq!(approval_poll_delay(1), Duration::from_secs(4));
    assert_eq!(approval_poll_delay(2), Duration::from_secs(8));
    assert_eq!(approval_poll_delay(3), Duration::from_secs(15));
    assert_eq!(approval_poll_delay(99), Duration::from_secs(15));
}

#[test]
fn unreachable_errors_map_to_plain_language_guidance() {
    use crate::client::{PhoneError, friendly_error, unreachable_host_message};
    use kg_client::ClientError;

    let timeout = PhoneError::Client(ClientError::Timeout);
    assert_eq!(
        unreachable_host_message(&timeout),
        Some("Can't reach host — check Tailscale or Wi-Fi")
    );
    assert_eq!(
        friendly_error(&timeout),
        "Can't reach host — check Tailscale or Wi-Fi"
    );

    let io = PhoneError::Client(ClientError::Io(std::io::Error::new(
        std::io::ErrorKind::ConnectionRefused,
        "refused",
    )));
    assert!(unreachable_host_message(&io).is_some());

    let host_err = PhoneError::Client(ClientError::HostMismatch);
    assert_eq!(unreachable_host_message(&host_err), None);
}

#[test]
fn thread_tabs_and_root_tabs_match_mobile_information_architecture() {
    use crate::navigation::RootTab;

    assert_eq!(RootTab::Settings.label(), "Settings");
    assert_eq!(
        ThreadTab::tabs_for(Link::Acp),
        &[ThreadTab::Chat, ThreadTab::Approvals]
    );
    assert_eq!(
        ThreadTab::tabs_for(Link::Terminal),
        &[ThreadTab::Terminal, ThreadTab::Chat, ThreadTab::Approvals]
    );
}

#[test]
fn thread_filters_and_expandable_rows_work_cleanly() {
    use crate::state::ThreadFilter;
    use kg_ui_shared::thread_list::Kind as ListKind;

    let mut projection = (*sample_projection()).clone();
    let mut working = projection.threads[0].clone();
    working.id = ThreadId("thr_work".into());
    working.title = "Working thread".into();
    working.status = ThreadStatus::Starting;
    let mut archived = projection.threads[1].clone();
    archived.id = ThreadId("thr_arch".into());
    archived.title = "Archived thread".into();
    archived.archived_at = Some(Timestamp(20));
    projection.threads.push(working);
    projection.threads.push(archived);

    let mut model = PhoneModel::new();
    model.apply_snapshot(Arc::new(projection));
    assert_eq!(model.needs_you_count(), 1);

    let thread_ids = |m: &PhoneModel| -> Vec<ThreadId> {
        m.visible_rows()
            .into_iter()
            .filter_map(|row| match row.kind {
                ListKind::Thread { id, .. } => Some(id),
                ListKind::Project { .. } => None,
            })
            .collect()
    };

    assert_eq!(thread_ids(&model).len(), 3);

    model.set_thread_filter(ThreadFilter::NeedsYou);
    assert_eq!(thread_ids(&model), vec![ThreadId("thr_chat".into())]);

    model.set_thread_filter(ThreadFilter::Working);
    assert_eq!(thread_ids(&model), vec![ThreadId("thr_work".into())]);

    model.set_thread_filter(ThreadFilter::Archived);
    assert_eq!(thread_ids(&model), vec![ThreadId("thr_arch".into())]);

    assert!(!model.is_row_expanded(7));
    model.toggle_row(7);
    assert!(model.is_row_expanded(7));
    model.toggle_row(7);
    assert!(!model.is_row_expanded(7));

    model.toggle_row(42);
    model.open_thread(ThreadId("thr_chat".into()));
    assert!(!model.is_row_expanded(42));
}

#[test]
fn deep_link_extraction_and_pairing_link_evaluation_handle_valid_and_invalid_urls() {
    use crate::pairing::{PairingLinkOutcome, evaluate_pairing_link, extract_pairing_url};

    let host = SigningKeypair::generate();
    let uri = PairingUri {
        host_id: host.verifying_key().host_id(),
        endpoints: vec!["100.64.0.2:4242".into()],
        ticket: "0123456789abcdef0123456789abcdef".into(),
    };
    let encoded = uri.encode();

    assert_eq!(extract_pairing_url(&[]), None);
    assert_eq!(
        extract_pairing_url(&["https://kagan.sh/docs".to_owned()]),
        None
    );
    assert_eq!(
        extract_pairing_url(&["https://kagan.sh".to_owned(), format!("  {encoded}  "),]),
        Some(encoded.as_str())
    );
    assert_eq!(
        extract_pairing_url(&["KAGAN://pair?bad=1".to_owned()]),
        Some("KAGAN://pair?bad=1")
    );

    assert_eq!(
        evaluate_pairing_link(&format!("  {encoded}\n")),
        PairingLinkOutcome::Ready {
            uri: encoded.clone(),
            host_id: uri.host_id.to_string(),
            endpoint: "100.64.0.2:4242".to_owned(),
        }
    );

    assert!(matches!(
        evaluate_pairing_link("   "),
        PairingLinkOutcome::Invalid { uri, error }
            if uri.is_empty() && error == PairingError::EmptyUri.to_string()
    ));
    assert!(matches!(
        evaluate_pairing_link("kagan://pair?invalid=1"),
        PairingLinkOutcome::Invalid { uri, error }
            if uri == "kagan://pair?invalid=1"
                && error.contains("valid kagan://pair link")
    ));

    let no_endpoints = PairingUri {
        host_id: host.verifying_key().host_id(),
        endpoints: Vec::new(),
        ticket: "0123456789abcdef0123456789abcdef".into(),
    }
    .encode();
    assert!(matches!(
        evaluate_pairing_link(&no_endpoints),
        PairingLinkOutcome::Invalid { error, .. }
            if error == PairingError::NoEndpoints.to_string()
    ));
}

#[test]
fn qr_scanner_reports_camera_unavailable_when_camera_is_absent() {
    use std::sync::mpsc;

    use crate::scanner::{CAMERA_UNAVAILABLE_MESSAGE, QrScanResult, present_qr_scanner};

    let (tx, rx) = mpsc::channel();
    present_qr_scanner(move |result| {
        let _ = tx.send(result);
    });
    assert_eq!(
        rx.recv().unwrap(),
        QrScanResult::Unavailable(CAMERA_UNAVAILABLE_MESSAGE.to_owned())
    );
}

#[test]
fn fjord_theme_label_and_per_thread_drafts_are_isolated() {
    use crate::theme::PhoneThemeId;

    assert_eq!(PhoneThemeId::Fjord.label(), "Fjord");

    let mut model = PhoneModel::new();
    let first = ThreadId("thr_1".into());
    let second = ThreadId("thr_2".into());

    assert_eq!(model.draft(&first), "");
    model.set_draft(&first, "Draft for first thread".into());
    assert_eq!(model.draft(&first), "Draft for first thread");
    assert_eq!(model.draft(&second), "");

    model.set_draft(&second, "Second draft".into());
    assert_eq!(model.draft(&first), "Draft for first thread");
    assert_eq!(model.draft(&second), "Second draft");

    model.clear_draft(&first);
    assert_eq!(model.draft(&first), "");
    assert_eq!(model.draft(&second), "Second draft");

    model.clear_drafts();
    assert_eq!(model.draft(&second), "");
}

#[test]
fn thread_filter_and_tab_labels_cover_every_variant() {
    use crate::navigation::{RootTab, ThreadTab};
    use crate::state::ThreadFilter;

    assert_eq!(
        ThreadFilter::ALL.map(ThreadFilter::label),
        ["All", "Needs you", "Working", "Archived"]
    );
    assert_eq!(RootTab::Threads.label(), "Threads");
    assert_eq!(RootTab::Approvals.label(), "Approvals");
    assert_eq!(RootTab::Settings.label(), "Settings");
    assert_eq!(ThreadTab::Chat.label(), "Chat");
    assert_eq!(ThreadTab::Terminal.label(), "Terminal");
    assert_eq!(ThreadTab::Approvals.label(), "Approvals");
}

#[test]
fn needs_you_count_tracks_zero_one_and_many_pending_threads() {
    let empty = PhoneModel::new();
    assert_eq!(empty.needs_you_count(), 0);

    let mut model = PhoneModel::new();
    model.apply_snapshot(sample_projection());
    assert_eq!(model.needs_you_count(), 1);

    let mut projection = (*sample_projection()).clone();
    let mut second = projection.threads[0].clone();
    second.id = ThreadId("thr_second".into());
    second.title = "Second chat".into();
    let mut pending = projection.pending_interactions[0].clone();
    pending.id = PendingInteractionId("ask_2".into());
    pending.thread_id = second.id.clone();
    projection.threads.push(second);
    projection.pending_interactions.push(pending);
    model.apply_snapshot(Arc::new(projection));
    assert_eq!(model.needs_you_count(), 2);
}

#[test]
fn archived_rows_keep_muted_and_selected_flags_for_each_thread() {
    use crate::state::ThreadFilter;
    use kg_ui_shared::thread_list::Kind as ListKind;

    let mut projection = (*sample_projection()).clone();
    let mut muted = projection.threads[0].clone();
    muted.id = ThreadId("thr_arch_muted".into());
    muted.title = "Archived muted".into();
    muted.archived_at = Some(Timestamp(20));
    muted.notify = ThreadNotify::Muted;
    let mut normal = projection.threads[1].clone();
    normal.id = ThreadId("thr_arch_normal".into());
    normal.title = "Archived normal".into();
    normal.archived_at = Some(Timestamp(20));
    normal.notify = ThreadNotify::Default;
    projection.threads.push(muted.clone());
    projection.threads.push(normal.clone());

    let mut model = PhoneModel::new();
    model.apply_snapshot(Arc::new(projection));
    model.set_thread_filter(ThreadFilter::Archived);
    let flags = |model: &PhoneModel| -> Vec<(ThreadId, bool, bool)> {
        model
            .visible_rows()
            .into_iter()
            .filter_map(|row| match row.kind {
                ListKind::Thread { id, muted, .. } => Some((id, row.selected, muted)),
                ListKind::Project { .. } => None,
            })
            .collect()
    };
    let before = flags(&model);
    let muted_row = before
        .iter()
        .find(|(id, _, _)| id == &muted.id)
        .expect("muted archived row");
    let normal_row = before
        .iter()
        .find(|(id, _, _)| id == &normal.id)
        .expect("normal archived row");
    assert!(muted_row.2);
    assert!(!normal_row.2);
    assert!(!muted_row.1);
    assert!(!normal_row.1);

    model.open_thread(muted.id.clone());
    let after = flags(&model);
    let muted_row = after
        .iter()
        .find(|(id, _, _)| id == &muted.id)
        .expect("muted archived row");
    let normal_row = after
        .iter()
        .find(|(id, _, _)| id == &normal.id)
        .expect("normal archived row");
    assert!(muted_row.1);
    assert!(!normal_row.1);
}

#[test]
fn device_credentials_debug_redacts_the_seed() {
    let host = SigningKeypair::from_seed([1; 32]);
    let device = SigningKeypair::from_seed([2; 32]);
    let uri = PairingUri {
        host_id: host.verifying_key().host_id(),
        endpoints: vec!["127.0.0.1:4242".into()],
        ticket: "0123456789abcdef0123456789abcdef".into(),
    };
    let outcome = kg_client::PairOutcome {
        host_id: uri.host_id.to_string(),
        device_id: device.verifying_key().device_id().to_string(),
        scope: DeviceScope::Owner,
        endpoint: "127.0.0.1:4242".into(),
    };
    let credentials =
        DeviceCredentials::from_pairing(&uri, &outcome, &device, "iPhone", Some("Studio".into()));
    let text = format!("{credentials:?}");
    assert!(text.starts_with("DeviceCredentials {"), "{text}");
    assert!(text.contains("endpoint: \"127.0.0.1:4242\""), "{text}");
    assert!(text.contains("host_alias: Some(\"Studio\")"), "{text}");
    assert!(text.contains("device_label: \"iPhone\""), "{text}");
    assert!(text.contains("device_seed: \"<redacted>\""), "{text}");
    assert!(!text.contains("2, 2, 2"), "{text}");
}

#[test]
fn mobile_look_sets_touch_sized_typography_and_controls() {
    let look = crate::theme::mobile_look();
    assert_eq!(look.radius.radius, 12);
    assert_eq!(look.type_sizes.caption, 13);
    assert_eq!(look.type_sizes.body, 15);
    assert_eq!(look.type_sizes.title, 18);
    assert_eq!(look.type_sizes.display, 28);
    assert_eq!(look.type_sizes.mono, 13);
    assert_eq!(look.row, 56);
    assert_eq!(look.control, 44);
}

#[test]
fn phone_view_text_helpers_format_counts_previews_blocks_and_recency() {
    use crate::view::{one_line_preview, recency, status_word, step_count_label, truncate_block};

    assert_eq!(step_count_label(0), "0 steps");
    assert_eq!(step_count_label(1), "1 step");
    assert_eq!(step_count_label(2), "2 steps");
    assert_eq!(step_count_label(11), "11 steps");

    assert_eq!(
        one_line_preview("  hello   world\n next  ", 20),
        "hello world next"
    );
    assert_eq!(one_line_preview("hello world", 5), "hello…");
    assert_eq!(one_line_preview("hello", 5), "hello");

    assert_eq!(truncate_block("  hello\nworld  ", 5), "hello…");
    assert_eq!(truncate_block("  hi  ", 5), "hi");

    assert_eq!(status_word(ThreadIndicator::Needs), "Needs you");
    assert_eq!(status_word(ThreadIndicator::Working), "Working");
    assert_eq!(status_word(ThreadIndicator::Failed), "Failed");
    assert_eq!(status_word(ThreadIndicator::Unread), "Unread");
    assert_eq!(status_word(ThreadIndicator::Idle), "Idle");
    assert_eq!(status_word(ThreadIndicator::Ended), "Ended");

    let now = 100_000_000;
    assert_eq!(recency(Timestamp(0), now), "");
    assert_eq!(recency(Timestamp(now - 59_999), now), "now");
    assert_eq!(recency(Timestamp(now - 60_000), now), "1m ago");
    assert_eq!(recency(Timestamp(now - 3_599_999), now), "59m ago");
    assert_eq!(recency(Timestamp(now - 3_600_000), now), "1h ago");
    assert_eq!(recency(Timestamp(now - 86_400_000), now), "1d ago");
}
