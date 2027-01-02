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

fn visible_thread_ids(model: &PhoneModel) -> Vec<ThreadId> {
    use kg_ui_shared::thread_list::Kind as ListKind;
    model
        .visible_rows()
        .into_iter()
        .filter_map(|row| match row.kind {
            ListKind::Thread { id, .. } => Some(id),
            ListKind::Project { .. } => None,
        })
        .collect()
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
    assert_eq!(
        model.absorb_event(&chat_id, &msg(2, Role::Agent, "duplicate")),
        crate::state::AbsorbResult::Duplicate
    );
    assert_eq!(
        model.absorb_event(&chat_id, &msg(3, Role::User, "Check beta")),
        crate::state::AbsorbResult::Applied { dirty: Some(2..3) }
    );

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
        &[ThreadTab::Chat, ThreadTab::Changes, ThreadTab::Approvals]
    );
    assert_eq!(
        ThreadTab::tabs_for(Link::Terminal),
        &[
            ThreadTab::Terminal,
            ThreadTab::Chat,
            ThreadTab::Changes,
            ThreadTab::Approvals,
        ]
    );
}

#[test]
fn thread_filters_and_expandable_rows_work_cleanly() {
    use crate::state::ThreadFilter;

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

    assert_eq!(visible_thread_ids(&model).len(), 3);

    model.set_thread_filter(ThreadFilter::NeedsYou);
    assert_eq!(
        visible_thread_ids(&model),
        vec![ThreadId("thr_chat".into())]
    );

    model.set_thread_filter(ThreadFilter::Working);
    assert_eq!(
        visible_thread_ids(&model),
        vec![ThreadId("thr_work".into())]
    );

    model.set_thread_filter(ThreadFilter::Archived);
    assert_eq!(
        visible_thread_ids(&model),
        vec![ThreadId("thr_arch".into())]
    );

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
    assert_eq!(ThreadTab::Changes.label(), "Changes");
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

#[test]
fn empty_projects_hidden_by_default_and_active_projects_sort_first() {
    use kg_ui_shared::thread_list::Kind as ListKind;

    let mut projection = (*sample_projection()).clone();
    let empty_project = Project {
        id: ProjectId("prj_empty".into()),
        name: "aaa-empty".into(),
        path: PathBuf::from("/tmp/empty"),
        kind: ProjectKind::Standard,
        git_remote_url: None,
        sort: -10,
        program: None,
    };
    let active_project = Project {
        id: ProjectId("prj_active".into()),
        name: "zzz-active".into(),
        path: PathBuf::from("/tmp/active"),
        kind: ProjectKind::Standard,
        git_remote_url: None,
        sort: 100,
        program: None,
    };
    let mut urgent = projection.threads[0].clone();
    urgent.id = ThreadId("thr_urgent".into());
    urgent.project_id = active_project.id.clone();
    urgent.title = "Urgent fix".into();
    urgent.latest_attention_at = Timestamp(500);
    let mut ask = projection.pending_interactions[0].clone();
    ask.id = PendingInteractionId("ask_urgent".into());
    ask.thread_id = urgent.id.clone();
    projection.projects.insert(0, empty_project);
    projection.projects.push(active_project);
    projection.threads.push(urgent);
    projection.pending_interactions.push(ask);

    let mut model = PhoneModel::new();
    model.apply_snapshot(Arc::new(projection));

    assert!(model.list_options.hide_empty_projects);
    assert_eq!(model.empty_project_count(), 1);
    let project_ids = |m: &PhoneModel| -> Vec<ProjectId> {
        m.visible_rows()
            .into_iter()
            .filter_map(|row| match row.kind {
                ListKind::Project { id, .. } => Some(id),
                ListKind::Thread { .. } => None,
            })
            .collect()
    };
    assert_eq!(
        project_ids(&model),
        vec![ProjectId("prj_active".into()), ProjectId("prj_1".into())]
    );

    assert!(!model.toggle_hide_empty_projects());
    assert_eq!(
        project_ids(&model),
        vec![
            ProjectId("prj_active".into()),
            ProjectId("prj_1".into()),
            ProjectId("prj_empty".into()),
        ]
    );
}

#[test]
fn global_threads_search_matches_projects_and_thread_titles_and_expands_collapsed() {
    use kg_ui_shared::thread_list::Kind as ListKind;

    let mut model = PhoneModel::new();
    model.apply_snapshot(sample_projection());
    model.toggle_project(ProjectId("prj_1".into()));
    assert_eq!(model.visible_rows().len(), 1);

    model.set_threads_search_query("shell".into());
    let rows = model.visible_rows();
    assert_eq!(rows.len(), 2);
    assert!(
        matches!(&rows[1].kind, ListKind::Thread { id, .. } if id == &ThreadId("thr_term".into()))
    );

    model.set_threads_search_query("kagan".into());
    assert_eq!(model.visible_rows().len(), 3);

    model.set_threads_search_query("nonexistent".into());
    assert!(model.visible_rows().is_empty());
}

#[test]
fn archived_filter_hides_internal_workers_by_default_with_toggle() {
    use crate::state::ThreadFilter;

    let mut projection = (*sample_projection()).clone();
    let mut user_archived = projection.threads[0].clone();
    user_archived.id = ThreadId("thr_user_arch".into());
    user_archived.title = "Release checklist".into();
    user_archived.archived_at = Some(Timestamp(30));

    let mut auto_name = projection.threads[0].clone();
    auto_name.id = ThreadId("thr_auto_name".into());
    auto_name.title = "Auto Name worker".into();
    auto_name.archived_at = Some(Timestamp(31));

    let mut hidden_worker = projection.threads[0].clone();
    hidden_worker.id = ThreadId("thr_hidden".into());
    hidden_worker.title = "Background task".into();
    hidden_worker.visibility = Visibility::Hidden;
    hidden_worker.archived_at = Some(Timestamp(32));

    projection
        .threads
        .extend([user_archived, auto_name, hidden_worker]);

    let mut model = PhoneModel::new();
    model.apply_snapshot(Arc::new(projection));
    model.set_thread_filter(ThreadFilter::Archived);

    assert_eq!(model.hidden_archived_count(), 2);
    assert_eq!(
        visible_thread_ids(&model),
        vec![ThreadId("thr_user_arch".into())]
    );

    assert!(model.toggle_internal_archived());
    assert_eq!(visible_thread_ids(&model).len(), 3);
}

#[test]
fn queued_messages_working_status_and_search_match_index_resolve_cleanly() {
    use kg_domain::QueuedMessage;

    let mut projection = (*sample_projection()).clone();
    let chat_id = ThreadId("thr_chat".into());
    projection.queued.insert(
        chat_id.clone(),
        vec![QueuedMessage {
            id: 9,
            text: "Follow up on tests".into(),
            attachments: Vec::new(),
            origin: None,
        }],
    );
    projection.thread_runtimes.insert(
        chat_id.clone(),
        kg_domain::ThreadRuntime {
            busy: true,
            ..Default::default()
        },
    );

    let mut model = PhoneModel::new();
    model.apply_snapshot(Arc::new(projection));
    assert_eq!(model.queued_for(&chat_id).len(), 1);
    assert_eq!(model.queued_for(&chat_id)[0].id, 9);
    assert!(model.is_thread_working(&chat_id));
    assert!(!model.is_thread_archived(&chat_id));

    model.open_thread(chat_id.clone());
    model.seed_events(
        &chat_id,
        &[
            msg(1, Role::User, "First message"),
            msg(2, Role::Agent, "Second response with needle"),
        ],
    );
    model.open_search();
    let _ = model.set_search_query("needle".into());
    assert_eq!(model.current_match_row_index(&chat_id), Some((1, None)));
}

#[test]
fn swipe_actions_and_back_swipe_gestures_enforce_axis_lock_and_thresholds() {
    use crate::view::gestures::{BackSwipe, BackSwipeOutcome, SWIPE_ACTION_WIDTH, SwipeActions};
    use gpui::{BackGestureEvent, BackGesturePhase, TouchPhase};

    let mut swipe = SwipeActions::new();
    let row = ThreadId("thr_1".into());
    assert!(!swipe.handle_horizontal_scroll(&row, 2.0, 24.0, TouchPhase::Started));
    assert!(!swipe.handle_horizontal_scroll(&row, -80.0, 1.0, TouchPhase::Moved));
    assert_eq!(swipe.offset_for(&row), 0.0);
    assert!(!swipe.handle_horizontal_scroll(&row, 0.0, 0.0, TouchPhase::Ended));

    assert!(swipe.handle_horizontal_scroll(&row, -64.0, 2.0, TouchPhase::Started));
    assert_eq!(swipe.offset_for(&row), 64.0);
    assert!(swipe.handle_horizontal_scroll(&row, -4.0, 28.0, TouchPhase::Moved));
    assert_eq!(swipe.offset_for(&row), 68.0);
    assert!(swipe.handle_horizontal_scroll(&row, 0.0, 0.0, TouchPhase::Ended));
    assert_eq!(swipe.offset_for(&row), SWIPE_ACTION_WIDTH);
    assert_eq!(swipe.open_row(), Some(&row));

    assert!(swipe.handle_horizontal_scroll(&row, 160.0, 0.0, TouchPhase::Started));
    assert_eq!(swipe.open_row(), None);
    assert!(swipe.handle_horizontal_scroll(&row, 0.0, 0.0, TouchPhase::Ended));

    let mut back = BackSwipe::new();
    let started = BackGestureEvent {
        phase: BackGesturePhase::Started,
        progress: 0.0,
        ..Default::default()
    };
    assert_eq!(
        back.handle_back_gesture(&started, false),
        BackSwipeOutcome::Ignored
    );
    assert_eq!(
        back.handle_back_gesture(&started, true),
        BackSwipeOutcome::Claimed
    );
    let progressed = BackGestureEvent {
        phase: BackGesturePhase::Progressed,
        progress: 0.4,
        ..Default::default()
    };
    assert_eq!(
        back.handle_back_gesture(&progressed, true),
        BackSwipeOutcome::Updated
    );
    assert_eq!(back.progress(), Some(0.4));
    let committed = BackGestureEvent {
        phase: BackGesturePhase::Committed,
        progress: 0.6,
        ..Default::default()
    };
    assert_eq!(
        back.handle_back_gesture(&committed, true),
        BackSwipeOutcome::Committed
    );
    assert_eq!(back.progress(), None);

    assert_eq!(
        back.handle_edge_scroll(120.0, 80.0, 0.0, TouchPhase::Started, true),
        BackSwipeOutcome::Ignored
    );
    assert_eq!(
        back.handle_edge_scroll(12.0, 40.0, 2.0, TouchPhase::Started, true),
        BackSwipeOutcome::Claimed
    );
    assert_eq!(
        back.handle_edge_scroll(12.0, 45.0, 1.0, TouchPhase::Moved, true),
        BackSwipeOutcome::Updated
    );
    assert_eq!(
        back.handle_edge_scroll(12.0, 0.0, 0.0, TouchPhase::Ended, true),
        BackSwipeOutcome::Committed
    );
}

#[test]
fn markdown_parser_extracts_headings_code_lists_and_inline_styles() {
    use crate::view::markdown::{InlineStyle, MdBlock, parse_blocks, parse_inline};

    let sample = "# Title\n\n- First item\n1. Step one\n\n```rust\nlet x = 1;\n```\n\nUse **bold** and `code` with *emphasis*.";
    let blocks = parse_blocks(sample);
    assert_eq!(
        blocks,
        vec![
            MdBlock::Heading {
                level: 1,
                text: "Title".into(),
            },
            MdBlock::Bullet("First item".into()),
            MdBlock::Numbered {
                marker: "1.".into(),
                text: "Step one".into(),
            },
            MdBlock::CodeBlock {
                lang: Some("rust".into()),
                code: "let x = 1;".into(),
            },
            MdBlock::Paragraph("Use **bold** and `code` with *emphasis*.".into()),
        ]
    );

    let (plain, spans) = parse_inline("Use **bold** and `code` with *emphasis*.");
    assert_eq!(plain, "Use bold and code with emphasis.");
    assert_eq!(spans.len(), 3);
    assert_eq!(
        (&plain[spans[0].0.clone()], spans[0].1),
        ("bold", InlineStyle::Bold)
    );
    assert_eq!(
        (&plain[spans[1].0.clone()], spans[1].1),
        ("code", InlineStyle::Code)
    );
    assert_eq!(
        (&plain[spans[2].0.clone()], spans[2].1),
        ("emphasis", InlineStyle::Italic)
    );
}

#[test]
fn disabled_send_contrast_meets_wcag_aa_and_status_icons_are_distinct() {
    use std::collections::BTreeSet;

    use crate::theme::{PhoneThemeId, disabled_send_colors};
    use crate::view::status_icon_name;
    use kg_domain::Color;
    use kg_kit::component::ThemeMode;

    fn linear(channel: u32) -> f64 {
        let s = f64::from(channel) / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    }

    fn luminance(color: Color) -> f64 {
        let rgb = color.rgb();
        0.2126 * linear((rgb >> 16) & 0xff)
            + 0.7152 * linear((rgb >> 8) & 0xff)
            + 0.0722 * linear(rgb & 0xff)
    }

    fn contrast(a: Color, b: Color) -> f64 {
        let l1 = luminance(a).max(luminance(b));
        let l2 = luminance(a).min(luminance(b));
        (l1 + 0.05) / (l2 + 0.05)
    }

    for id in PhoneThemeId::ALL {
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let palette = id.palette(mode);
            let (bg, fg, _) = disabled_send_colors(&palette);
            let ratio = contrast(bg, fg);
            assert!(
                ratio >= 4.5,
                "{id:?} {mode:?} disabled send contrast {ratio:.2} < 4.5",
            );
        }
    }

    let icons: BTreeSet<_> = [
        ThreadIndicator::Needs,
        ThreadIndicator::Working,
        ThreadIndicator::Failed,
        ThreadIndicator::Unread,
        ThreadIndicator::Idle,
        ThreadIndicator::Ended,
    ]
    .into_iter()
    .map(|indicator| format!("{:?}", status_icon_name(indicator)))
    .collect();
    assert_eq!(
        icons.len(),
        6,
        "each ThreadIndicator must have a distinct icon"
    );
}

#[test]
fn absorb_event_propagates_dirty_range_for_in_place_streaming_mutation() {
    use crate::state::AbsorbResult;

    let mut model = PhoneModel::new();
    let id = ThreadId("thr_chat".into());
    let first = msg(1, Role::Agent, "Hello");
    let second = msg(2, Role::Agent, " world");
    assert_eq!(
        model.absorb_event(&id, &first),
        AbsorbResult::Applied { dirty: Some(0..1) }
    );
    assert_eq!(model.transcript(&id).unwrap().rows.len(), 1);
    assert_eq!(
        model.absorb_event(&id, &second),
        AbsorbResult::Applied { dirty: Some(0..1) }
    );
    assert_eq!(model.transcript(&id).unwrap().rows.len(), 1);
    assert_eq!(model.absorb_event(&id, &second), AbsorbResult::Duplicate);
}

#[test]
fn global_search_bypasses_closed_parent_threads_to_match_children() {
    let mut projection = (*sample_projection()).clone();
    let mut child = projection.threads[0].clone();
    child.id = ThreadId("thr_child".into());
    child.title = "Hidden child needle".into();
    child.parent_thread_id = Some(ThreadId("thr_chat".into()));
    projection.threads.push(child.clone());

    let mut model = PhoneModel::new();
    model.apply_snapshot(Arc::new(projection));
    model.closed_threads.insert(ThreadId("thr_chat".into()));

    assert!(!visible_thread_ids(&model).contains(&child.id));

    model.set_threads_search_query("needle".into());
    assert_eq!(visible_thread_ids(&model), vec![child.id]);
}

#[test]
fn credentials_keychain_roundtrip_and_validation() {
    let host = SigningKeypair::generate();
    let device = SigningKeypair::generate();
    let uri = PairingUri {
        host_id: host.verifying_key().host_id(),
        endpoints: vec!["10.0.0.2:4242".into()],
        ticket: "fedcba9876543210fedcba9876543210".into(),
    };
    let outcome = kg_client::PairOutcome {
        host_id: uri.host_id.to_string(),
        device_id: device.verifying_key().device_id().to_string(),
        scope: DeviceScope::Owner,
        endpoint: "10.0.0.2:4242".into(),
    };
    let creds = DeviceCredentials::from_pairing(
        &uri,
        &outcome,
        &device,
        "iPhone 18 Pro",
        Some("Studio Mac".into()),
    );
    let bytes = creds.to_keychain_bytes().unwrap();
    let restored = DeviceCredentials::from_keychain_bytes(&bytes).unwrap();
    assert_eq!(restored, creds);
    assert_eq!(restored.host_display_name(), "Studio Mac");
    let debug = format!("{restored:?}");
    assert!(debug.contains("<redacted>"));

    assert!(DeviceCredentials::from_keychain_bytes(b"not-json").is_none());
    assert!(DeviceCredentials::from_keychain_bytes(b"{}").is_none());
    let empty_endpoint = serde_json::json!({
        "endpoint": " ",
        "host_id": creds.host_id,
        "device_label": "iPhone",
        "device_id": creds.device_id,
        "host_pubkey": kg_domain::base64::encode(&creds.host_pubkey),
        "device_seed": kg_domain::base64::encode(&[7u8; 32]),
    });
    assert!(
        DeviceCredentials::from_keychain_bytes(&serde_json::to_vec(&empty_endpoint).unwrap())
            .is_none()
    );
}

#[test]
fn threads_cache_tracks_index_counts_and_invalidates_on_mutations() {
    use crate::state::ThreadFilter;

    let mut model = PhoneModel::new();
    model.apply_snapshot(sample_projection());

    let chat_id = ThreadId("thr_chat".into());
    let term_id = ThreadId("thr_term".into());
    assert_eq!(model.thread(&chat_id).unwrap().title, "Chat thread");
    assert_eq!(model.thread(&term_id).unwrap().title, "Shell");
    assert_eq!(model.needs_you_count(), 1);
    assert!(!model.is_thread_ended(&chat_id));
    assert!(model.is_thread_ended(&term_id));
    assert_eq!(model.threads_cache().rows.len(), 3);

    model.set_thread_filter(ThreadFilter::NeedsYou);
    assert_eq!(visible_thread_ids(&model), vec![chat_id.clone()]);
    assert_eq!(
        model
            .project_thread_counts()
            .get(&ProjectId("prj_1".into())),
        Some(&1)
    );

    model.set_thread_filter(ThreadFilter::All);
    model.toggle_project(ProjectId("prj_1".into()));
    assert_eq!(model.threads_cache().rows.len(), 1);
    model.toggle_project(ProjectId("prj_1".into()));
    assert_eq!(model.threads_cache().rows.len(), 3);
}

#[test]
fn paginated_events_seed_options_commands_and_prepend_older_pages() {
    use kg_domain::{ThreadCommand, ThreadOption, ThreadOptionValue};

    let mut model = PhoneModel::new();
    let id = ThreadId("thr_chat".into());
    let options = vec![ThreadOption {
        id: "model".into(),
        name: "Model".into(),
        category: Some("model".into()),
        description: None,
        value: "opus".into(),
        values: vec![ThreadOptionValue {
            value: "opus".into(),
            name: "Opus 4".into(),
            description: None,
        }],
    }];
    let commands = vec![ThreadCommand {
        name: "review".into(),
        description: "Review diff".into(),
        hint: None,
    }];

    model.seed_events_page(
        &id,
        &[
            msg(10, Role::User, "Recent question"),
            msg(11, Role::Agent, "Recent answer"),
        ],
        Some((1, options.clone())),
        Some((2, commands.clone())),
        true,
    );
    assert_eq!(model.oldest_seq(&id), Some(10));
    assert!(model.has_older_events(&id));
    assert_eq!(model.transcript(&id).unwrap().rows.len(), 2);
    assert_eq!(model.transcript(&id).unwrap().options, options);
    assert_eq!(model.transcript(&id).unwrap().commands, commands);

    let added = model.prepend_older_events(
        &id,
        &[
            msg(1, Role::User, "Older question"),
            msg(2, Role::Agent, "Older answer"),
        ],
        false,
    );
    assert_eq!(added, 2);
    assert_eq!(model.oldest_seq(&id), Some(1));
    assert!(!model.has_older_events(&id));
    assert_eq!(model.transcript(&id).unwrap().rows.len(), 4);
}

#[test]
fn markdown_links_cache_and_tool_input_formatting() {
    use crate::view::markdown::{
        InlineStyle, cached_markdown, format_tool_input, format_tool_input_cached,
        parse_inline_links,
    };

    let parsed = parse_inline_links(
        "Check [Kagan docs](https://kagan.sh/docs) and https://example.com/a(b). Done!",
    );
    assert_eq!(
        parsed.plain,
        "Check Kagan docs and https://example.com/a(b). Done!"
    );
    assert_eq!(parsed.links.len(), 2);
    assert_eq!(
        (
            &parsed.plain[parsed.links[0].0.clone()],
            parsed.links[0].1.as_str()
        ),
        ("Kagan docs", "https://kagan.sh/docs")
    );
    assert_eq!(
        (
            &parsed.plain[parsed.links[1].0.clone()],
            parsed.links[1].1.as_str()
        ),
        ("https://example.com/a(b)", "https://example.com/a(b)")
    );
    assert!(parsed.spans.iter().all(|(_, s)| *s == InlineStyle::Link));

    let first = cached_markdown(42, "Hello **world**");
    let second = cached_markdown(42, "Hello **world**");
    assert!(Arc::ptr_eq(&first, &second));
    let changed = cached_markdown(42, "Hello **earth**");
    assert!(!Arc::ptr_eq(&first, &changed));

    let cmd_input = serde_json::json!({
        "CommandLine": "cargo test -p kg-phone",
        "Cwd": "/repo",
        "TargetFile": "crates/phone/src/state.rs"
    });
    let entries = format_tool_input(&cmd_input);
    assert_eq!(
        entries,
        vec![
            ("$".to_owned(), "cargo test -p kg-phone".to_owned()),
            ("cwd".to_owned(), "/repo".to_owned()),
            ("path".to_owned(), "crates/phone/src/state.rs".to_owned()),
        ]
    );
    let cached_a = format_tool_input_cached(99, &cmd_input);
    let cached_b = format_tool_input_cached(99, &cmd_input);
    assert!(Arc::ptr_eq(&cached_a, &cached_b));
}

#[test]
fn composer_helpers_parse_tokens_and_filter_items() {
    use crate::view::composer::{
        PickerItemKind, PickerTrigger, attachment_from_workspace_file, detect_picker_token,
        filter_command_items, filter_mention_items, replace_token_range,
    };
    use kg_domain::{Attachment, ThreadCommand};

    let (trigger, range, query) = detect_picker_token("/rev", 4).unwrap();
    assert_eq!(trigger, PickerTrigger::Command);
    assert_eq!(range, 0..4);
    assert_eq!(query, "rev");
    assert!(detect_picker_token("hello /rev", 10).is_none());

    let (trigger, range, query) = detect_picker_token("fix @src/st", 11).unwrap();
    assert_eq!(trigger, PickerTrigger::Mention);
    assert_eq!(range, 4..11);
    assert_eq!(query, "src/st");
    assert_eq!(replace_token_range("fix @src/st now", 4..11, ""), "fix now");
    assert_eq!(replace_token_range("/rev", 0..4, "/review "), "/review ");

    let cmds = vec![
        ThreadCommand {
            name: "review".into(),
            description: "Review changes".into(),
            hint: None,
        },
        ThreadCommand {
            name: "compact".into(),
            description: "Compact context".into(),
            hint: None,
        },
    ];
    let matched_cmds = filter_command_items(&cmds, "rev");
    assert_eq!(matched_cmds.len(), 1);
    assert_eq!(matched_cmds[0].label, "/review");

    let files = vec!["crates/phone/src/state.rs".into(), "README.md".into()];
    let threads = vec![(
        ThreadId("thr_1".into()),
        "Perf overhaul".into(),
        Some("kagan".into()),
    )];
    let projects = vec![(ProjectId("prj_1".into()), "kagan".into())];
    let mentions = filter_mention_items(&files, &threads, &projects, "state");
    assert_eq!(mentions.len(), 1);
    assert_eq!(mentions[0].kind, PickerItemKind::File);
    assert_eq!(
        mentions[0].attachment,
        Some(attachment_from_workspace_file("crates/phone/src/state.rs"))
    );
    assert_eq!(
        attachment_from_workspace_file("crates/phone/src/state.rs"),
        Attachment::File {
            name: "state.rs".into(),
            uri: "crates/phone/src/state.rs".into(),
            mime_type: None,
            size: 0,
        }
    );
}

#[test]
fn composer_helpers_select_and_format_option_pills() {
    use crate::view::composer::{
        effort_option, mode_option, model_effort_pill_label, model_option, toggle_options,
    };
    use kg_domain::{ThreadOption, ThreadOptionValue};

    let options = vec![
        ThreadOption {
            id: "mode".into(),
            name: "Mode".into(),
            category: Some("mode".into()),
            description: None,
            value: "ask".into(),
            values: vec![ThreadOptionValue {
                value: "ask".into(),
                name: "Ask".into(),
                description: None,
            }],
        },
        ThreadOption {
            id: "model".into(),
            name: "Model".into(),
            category: Some("model".into()),
            description: None,
            value: "opus-4".into(),
            values: vec![ThreadOptionValue {
                value: "opus-4".into(),
                name: "Opus 4".into(),
                description: None,
            }],
        },
        ThreadOption {
            id: "thought_level".into(),
            name: "Effort".into(),
            category: Some("thought_level".into()),
            description: None,
            value: "high".into(),
            values: vec![ThreadOptionValue {
                value: "high".into(),
                name: "High".into(),
                description: None,
            }],
        },
        ThreadOption {
            id: "web_search".into(),
            name: "Web search".into(),
            category: None,
            description: None,
            value: "on".into(),
            values: vec![
                ThreadOptionValue {
                    value: "on".into(),
                    name: "On".into(),
                    description: None,
                },
                ThreadOptionValue {
                    value: "off".into(),
                    name: "Off".into(),
                    description: None,
                },
            ],
        },
    ];
    assert!(mode_option(&options).is_some());
    assert!(model_option(&options).is_some());
    assert!(effort_option(&options).is_some());
    assert_eq!(toggle_options(&options).len(), 1);
    assert_eq!(
        model_effort_pill_label(&options).as_deref(),
        Some("Opus 4 · High")
    );
}

#[test]
fn swipe_is_dragging_and_destructive_fill_contrast() {
    use crate::theme::swipe_destructive_colors;
    use crate::view::gestures::SwipeActions;
    use gpui::TouchPhase;
    use kg_kit::component::ThemeMode;

    let mut swipe = SwipeActions::new();
    let id = ThreadId("thr_drag".into());
    assert!(!swipe.is_dragging(&id));
    assert!(swipe.handle_horizontal_scroll(&id, -30.0, 1.0, TouchPhase::Started));
    assert!(swipe.is_dragging(&id));
    assert!(swipe.handle_horizontal_scroll(&id, 0.0, 0.0, TouchPhase::Ended));
    assert!(!swipe.is_dragging(&id));
    assert_eq!(swipe.offset_for(&id), 0.0);

    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        let (fill, ink) = swipe_destructive_colors(mode);
        assert_eq!(ink.rgb(), 0xff_ffff);
        assert_ne!(fill.rgb(), ink.rgb());
    }
}
