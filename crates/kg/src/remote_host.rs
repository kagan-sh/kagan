use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use kg_protocol::{DeviceScope, PairingUri, SigningKeypair};
use kg_ui::{RemoteControl, RemoteDevice, RemoteHostEntry, RemoteStatus};
use sha2::{Digest as _, Sha256};
use zeroize::Zeroizing;

use crate::socket::host_listener::{self, Listen, ListenerHandle};
use crate::socket::hosts::{self, HostAlias};
use crate::socket::identity::DeviceIdentity;
use crate::socket::pairing::PairedDevice;
use crate::socket::v1;

const DEFAULT_PORT: u16 = 8766;

struct Inner {
    handle: Option<ListenerHandle>,
    endpoint: Option<String>,
    pairing_uri: Option<String>,
    pairing_code: Option<String>,
    error: Option<String>,
    remote_pairing: Option<String>,
    remote_error: Option<String>,
}

pub(crate) struct LiveRemoteHost {
    host: Arc<dyn v1::Host>,
    auth: Arc<v1::HostAuth>,
    data_dir: PathBuf,
    inner: Arc<Mutex<Inner>>,
}

impl LiveRemoteHost {
    pub(crate) fn new(
        host: Arc<dyn v1::Host>,
        auth: Arc<v1::HostAuth>,
        initial: Option<ListenerHandle>,
    ) -> Self {
        let data_dir = auth.data_dir().to_path_buf();
        let endpoint = initial
            .as_ref()
            .map(|handle| format_endpoint(handle.addr()));
        Self {
            host,
            auth,
            data_dir,
            inner: Arc::new(Mutex::new(Inner {
                handle: initial,
                endpoint,
                pairing_uri: None,
                pairing_code: None,
                error: None,
                remote_pairing: None,
                remote_error: None,
            })),
        }
    }

    fn snapshot(&self, inner: &Inner) -> RemoteStatus {
        let pending = inner
            .pairing_code
            .as_deref()
            .and_then(|code| self.auth.pending_device(code));
        let devices = self
            .auth
            .paired_devices()
            .into_iter()
            .filter(PairedDevice::is_active)
            .map(|device| RemoteDevice {
                fingerprint: fingerprint(&device.pubkey),
                id: device.id.to_string(),
                label: device.label,
                scope: scope_name(device.scope),
            })
            .collect();
        let (remote_hosts, load_error) = match hosts::load(&self.data_dir) {
            Ok(aliases) => (
                aliases
                    .into_iter()
                    .map(|(alias, record)| RemoteHostEntry {
                        alias,
                        host_id: record.host_id,
                        endpoint: record.endpoint,
                    })
                    .collect(),
                None,
            ),
            Err(error) => (Vec::new(), Some(error.to_string())),
        };
        RemoteStatus {
            enabled: inner.handle.is_some(),
            endpoint: inner.endpoint.clone(),
            pairing_uri: inner.pairing_uri.clone(),
            pairing_code: inner.pairing_code.clone(),
            pending_device_id: pending.as_ref().map(|device| device.id.to_string()),
            pending_fingerprint: pending.as_ref().map(|device| fingerprint(&device.pubkey)),
            devices,
            error: inner.error.clone(),
            remote_hosts,
            remote_pairing: inner.remote_pairing.clone(),
            remote_error: inner.remote_error.clone().or(load_error),
        }
    }

    fn mint_pairing(&self, inner: &mut Inner) {
        let Some(endpoint) = inner.endpoint.clone() else {
            inner.pairing_uri = None;
            inner.pairing_code = None;
            return;
        };
        match self.auth.start_pairing_with("Remote device", false) {
            Ok(challenge) => {
                let mut endpoints = vec![endpoint.clone()];
                let port = inner
                    .handle
                    .as_ref()
                    .map_or(DEFAULT_PORT, |h| h.addr().port());
                let loopback = format!("127.0.0.1:{port}");
                if !endpoints.contains(&loopback) {
                    endpoints.push(loopback);
                }
                let uri = PairingUri {
                    host_id: self.auth.host_id(),
                    endpoints,
                    ticket: challenge.ticket,
                };
                inner.pairing_uri = Some(uri.encode());
                inner.pairing_code = Some(challenge.code);
                inner.error = None;
            }
            Err(error) => {
                inner.error = Some(error.to_string());
            }
        }
    }
}

impl RemoteControl for LiveRemoteHost {
    fn status(&self) -> RemoteStatus {
        let inner = kg_process::lock(&self.inner);
        self.snapshot(&inner)
    }

    fn set_enabled(&self, enabled: bool) -> RemoteStatus {
        let mut inner = kg_process::lock(&self.inner);
        if !enabled {
            if let Some(handle) = inner.handle.take() {
                handle.stop();
            }
            self.auth.active_sessions().disconnect_all();
            self.auth.clear_endpoints();
            self.auth.clear_pending_pairings();
            inner.endpoint = None;
            inner.pairing_uri = None;
            inner.pairing_code = None;
            inner.error = None;
            return self.snapshot(&inner);
        }
        if inner.handle.is_some() {
            return self.snapshot(&inner);
        }
        let lan = host_listener::detect_lan_ipv4();
        let bind_primary = Listen::Addr(SocketAddr::from((Ipv4Addr::UNSPECIFIED, DEFAULT_PORT)));
        let bind_fallback = Listen::Addr(SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)));
        let started = host_listener::start_stoppable(
            bind_primary,
            Arc::clone(&self.host),
            Arc::clone(&self.auth),
            Some(format!("{lan}:{DEFAULT_PORT}")),
        )
        .or_else(|_| {
            host_listener::start_stoppable(
                bind_fallback,
                Arc::clone(&self.host),
                Arc::clone(&self.auth),
                None,
            )
        });
        match started {
            Ok(handle) => {
                let port = handle.addr().port();
                let endpoint = format!("{lan}:{port}");
                self.auth.clear_endpoints();
                self.auth.set_endpoint(endpoint.clone());
                inner.endpoint = Some(endpoint);
                inner.handle = Some(handle);
                inner.error = None;
            }
            Err(error) => {
                inner.error = Some(error.to_string());
            }
        }
        self.snapshot(&inner)
    }

    fn refresh_pairing(&self) -> RemoteStatus {
        let mut inner = kg_process::lock(&self.inner);
        if inner.handle.is_some() {
            self.mint_pairing(&mut inner);
        }
        self.snapshot(&inner)
    }

    fn confirm_pairing(&self) -> RemoteStatus {
        let mut inner = kg_process::lock(&self.inner);
        if let Some(code) = inner.pairing_code.clone() {
            match self.auth.confirm_pending(&code) {
                Ok(_) => {
                    inner.pairing_uri = None;
                    inner.pairing_code = None;
                    inner.error = None;
                }
                Err(error) => {
                    inner.error = Some(error.to_string());
                }
            }
        }
        self.snapshot(&inner)
    }

    fn revoke_device(&self, device_id: &str) -> RemoteStatus {
        let mut inner = kg_process::lock(&self.inner);
        match self.auth.revoke_pairing(device_id) {
            Ok(true) => inner.error = None,
            Ok(false) => inner.error = Some(format!("no active paired device {device_id}")),
            Err(error) => inner.error = Some(error.to_string()),
        }
        self.snapshot(&inner)
    }

    fn pair_remote(&self, uri_text: &str, alias: &str) -> RemoteStatus {
        let uri_text = uri_text.trim();
        let alias = alias.trim();
        let mut inner = kg_process::lock(&self.inner);
        if inner.remote_pairing.is_some() {
            return self.snapshot(&inner);
        }
        if uri_text.is_empty() || alias.is_empty() {
            inner.remote_error = Some("enter a pairing link and a host alias".into());
            return self.snapshot(&inner);
        }
        let uri = match PairingUri::parse(uri_text) {
            Ok(uri) => uri,
            Err(error) => {
                inner.remote_error = Some(format!("invalid pairing link: {error}"));
                return self.snapshot(&inner);
            }
        };
        inner.remote_error = None;
        inner.remote_pairing = Some(alias.to_owned());
        let state = Arc::clone(&self.inner);
        let data_dir = self.data_dir.clone();
        let alias = alias.to_owned();
        drop(inner);
        kg_core::tokio_runtime()
            .spawn(async move {
                let result = pair_and_save(&data_dir, &uri, &alias).await;
                let mut inner = kg_process::lock(&state);
                inner.remote_pairing = None;
                inner.remote_error = result.err();
            })
            .detach();
        let inner = kg_process::lock(&self.inner);
        self.snapshot(&inner)
    }

    fn remove_remote(&self, alias: &str) -> RemoteStatus {
        let mut inner = kg_process::lock(&self.inner);
        match hosts::remove_alias(&self.data_dir, alias) {
            Ok(true) => inner.remote_error = None,
            Ok(false) => inner.remote_error = Some(format!("no paired host is named {alias}")),
            Err(error) => inner.remote_error = Some(error.to_string()),
        }
        self.snapshot(&inner)
    }

    fn connect_remote(&self, alias: &str) -> Result<(), String> {
        hosts::load_alias(&self.data_dir, alias).map_err(|error| error.to_string())?;
        crate::socket::start::open_remote_window(alias)
            .map_err(|error| format!("cannot open a remote window: {error}"))
    }
}

async fn pair_and_save(data_dir: &Path, uri: &PairingUri, alias: &str) -> Result<(), String> {
    let device = DeviceIdentity::load_or_create(data_dir)
        .map_err(|error| format!("cannot load device identity: {error}"))?;
    let seed = Zeroizing::new(*device.keypair().seed());
    let keypair = SigningKeypair::from_seed(*seed);
    let outcome = kg_client::NoiseClient::pair(uri, &keypair, "kg-desktop")
        .await
        .map_err(|error| match error {
            kg_client::ClientError::Host(error) => error.to_string(),
            kg_client::ClientError::NoEndpoint => {
                "the pairing link has no network endpoint".to_owned()
            }
            error => error.to_string(),
        })?;
    hosts::save_alias(
        data_dir,
        alias,
        HostAlias {
            host_id: outcome.host_id,
            endpoint: outcome.endpoint,
            token: None,
        },
    )
    .map_err(|error| format!("cannot save host alias: {error}"))
}

fn fingerprint(pubkey: &kg_protocol::VerifyingPubkey) -> String {
    let digest = Sha256::digest(pubkey.as_bytes());
    kg_domain::hex::encode(&digest[..8])
}

fn scope_name(scope: DeviceScope) -> String {
    match scope {
        DeviceScope::Viewer => "viewer",
        DeviceScope::Operator => "operator",
        DeviceScope::Owner => "owner",
    }
    .to_owned()
}

fn format_endpoint(addr: SocketAddr) -> String {
    if addr.ip().is_unspecified() {
        format!("{}:{}", host_listener::detect_lan_ipv4(), addr.port())
    } else {
        addr.to_string()
    }
}
