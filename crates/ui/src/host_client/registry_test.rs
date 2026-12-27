use std::net::{SocketAddr, TcpListener};

use gpui::TestAppContext;
use kg_domain::OpError;
use kg_protocol::HostId;

use super::registry::{EndpointKind, HostBookmark, HostEndpoint};
use super::remote::RemoteConfig;
use super::support_test::spawn_server;
use super::{HostClient, RemoteTarget};

fn endpoint(kind: EndpointKind, addr: SocketAddr) -> HostEndpoint {
    HostEndpoint {
        kind,
        target: RemoteTarget::Loopback { addr, token: None },
    }
}

#[gpui::test]
fn host_registry_adds_switches_and_removes_hosts(cx: &mut TestAppContext) {
    let _data = crate::tests::kagan::theme_only(cx);
    let local = cx.update(|cx| HostClient::global(cx));
    let mut registry = local.registry();
    assert!(registry.active_host_id().is_none());
    let host_id = HostId::from_pubkey_bytes([7u8; 32]);
    registry.add_bookmark(HostBookmark {
        host_id,
        alias: "studio".into(),
        endpoints: Vec::new(),
    });
    assert_eq!(registry.bookmarks().len(), 1);
    assert_eq!(registry.bookmarks()[0].alias, "studio");
    registry.add_remote(host_id, local.clone());
    assert!(registry.lookup(&host_id).is_some());
    assert!(registry.lookup_alias("studio").is_some());
    assert!(registry.find(&host_id.to_string()).is_some());
    assert!(registry.find("studio").is_some());
    registry.select(Some(&host_id)).unwrap();
    assert_eq!(registry.active_host_id(), Some(&host_id));
    assert!(std::ptr::eq(
        registry.active_client(),
        registry.lookup(&host_id).unwrap()
    ));
    registry.select(None).unwrap();
    assert!(registry.active_host_id().is_none());
    assert!(std::ptr::eq(
        registry.active_client(),
        &raw const registry.local
    ));
    assert!(registry.remove_bookmark(&host_id).is_some());
    assert!(registry.bookmarks().is_empty());
    assert!(registry.lookup(&host_id).is_none());
    assert!(registry.select(Some(&host_id)).is_err());
}

#[test]
fn host_bookmark_orders_endpoints_local_lan_tailscale_relay() {
    let addr: SocketAddr = "127.0.0.1:4000".parse().unwrap();
    let bookmark = HostBookmark {
        host_id: HostId::from_pubkey_bytes([1u8; 32]),
        alias: "desk".into(),
        endpoints: vec![
            endpoint(EndpointKind::Relay, addr),
            endpoint(EndpointKind::Tailscale, addr),
            endpoint(EndpointKind::Lan, addr),
            endpoint(EndpointKind::Local, addr),
        ],
    };
    let kinds: Vec<EndpointKind> = bookmark
        .ordered_endpoints()
        .into_iter()
        .map(|endpoint| endpoint.kind)
        .collect();
    assert_eq!(
        kinds,
        vec![
            EndpointKind::Local,
            EndpointKind::Lan,
            EndpointKind::Tailscale,
            EndpointKind::Relay,
        ]
    );
}

#[gpui::test]
fn host_bookmark_falls_back_through_the_endpoint_waterfall(cx: &mut TestAppContext) {
    let _data = crate::tests::kagan::theme_only(cx);
    cx.executor().allow_parking();
    let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
    let (addr, server) = spawn_server(None, move |_, _| {
        let _ = done_rx.recv();
    });
    let dead_port = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let dead_addr: SocketAddr = format!("127.0.0.1:{dead_port}").parse().unwrap();
    let bookmark = HostBookmark {
        host_id: HostId::from_pubkey_bytes([9u8; 32]),
        alias: "lab".into(),
        endpoints: vec![
            endpoint(EndpointKind::Relay, dead_addr),
            endpoint(EndpointKind::Tailscale, dead_addr),
            endpoint(EndpointKind::Lan, addr),
            endpoint(EndpointKind::Local, dead_addr),
        ],
    };
    let remote = bookmark.connect(&RemoteConfig::default()).unwrap();
    assert!(remote.handshake_hash().is_none());
    done_tx.send(()).unwrap();
    server.join().unwrap();
    let empty = HostBookmark {
        host_id: HostId::from_pubkey_bytes([10u8; 32]),
        alias: "empty".into(),
        endpoints: Vec::new(),
    };
    let error = empty.connect(&RemoteConfig::default()).unwrap_err();
    assert!(matches!(error, OpError::Invalid(_)));
}
