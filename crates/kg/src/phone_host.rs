use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use kg_protocol::PairingUri;
use kg_ui::{PhoneHostControl, PhoneHostStatus};
use sha2::{Digest as _, Sha256};

use crate::socket::host_listener::{self, Listen, ListenerHandle};
use crate::socket::pairing::PairedDevice;
use crate::socket::v1;

const DEFAULT_PORT: u16 = 8766;

struct Inner {
    handle: Option<ListenerHandle>,
    endpoint: Option<String>,
    pairing_uri: Option<String>,
    pairing_code: Option<String>,
    error: Option<String>,
}

pub(crate) struct LivePhoneHost {
    host: Arc<dyn v1::Host>,
    auth: Arc<v1::HostAuth>,
    inner: Mutex<Inner>,
}

impl LivePhoneHost {
    pub(crate) fn new(
        host: Arc<dyn v1::Host>,
        auth: Arc<v1::HostAuth>,
        initial: Option<ListenerHandle>,
    ) -> Self {
        let endpoint = initial
            .as_ref()
            .map(|handle| format_endpoint(handle.addr()));
        Self {
            host,
            auth,
            inner: Mutex::new(Inner {
                handle: initial,
                endpoint,
                pairing_uri: None,
                pairing_code: None,
                error: None,
            }),
        }
    }

    fn snapshot(&self, inner: &Inner) -> PhoneHostStatus {
        let pending = inner
            .pairing_code
            .as_deref()
            .and_then(|code| self.auth.pending_device(code));
        PhoneHostStatus {
            enabled: inner.handle.is_some(),
            endpoint: inner.endpoint.clone(),
            pairing_uri: inner.pairing_uri.clone(),
            pairing_code: inner.pairing_code.clone(),
            pending_device_id: pending.as_ref().map(|device| device.id.to_string()),
            pending_fingerprint: pending.as_ref().map(pending_fingerprint),
            error: inner.error.clone(),
        }
    }

    fn mint_pairing(&self, inner: &mut Inner) {
        let Some(endpoint) = inner.endpoint.clone() else {
            inner.pairing_uri = None;
            inner.pairing_code = None;
            return;
        };
        match self.auth.start_pairing_with("Phone", false) {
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

impl PhoneHostControl for LivePhoneHost {
    fn status(&self) -> PhoneHostStatus {
        let inner = kg_process::lock(&self.inner);
        self.snapshot(&inner)
    }

    fn set_enabled(&self, enabled: bool) -> PhoneHostStatus {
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

    fn refresh_pairing(&self) -> PhoneHostStatus {
        let mut inner = kg_process::lock(&self.inner);
        if inner.handle.is_some() {
            self.mint_pairing(&mut inner);
        }
        self.snapshot(&inner)
    }

    fn confirm_pairing(&self) -> PhoneHostStatus {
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
}

fn pending_fingerprint(device: &PairedDevice) -> String {
    let digest = Sha256::digest(device.pubkey.as_bytes());
    kg_domain::hex::encode(&digest[..8])
}

fn format_endpoint(addr: SocketAddr) -> String {
    if addr.ip().is_unspecified() {
        format!("{}:{}", host_listener::detect_lan_ipv4(), addr.port())
    } else {
        addr.to_string()
    }
}
