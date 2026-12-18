use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs};

use url::Url;

#[cfg(test)]
use std::cell::RefCell;

pub(crate) fn check_url(url: &Url) -> Result<(), String> {
    if url.scheme() != "https" {
        return Ok(());
    }
    let host = url.host_str().ok_or_else(|| "URL has no host".to_owned())?;
    check_public(host, url.port_or_known_default().unwrap_or(443))
}

pub(crate) fn check_public(host: &str, port: u16) -> Result<(), String> {
    let addresses = resolve(host, port)?;
    if addresses.is_empty() {
        return Err(format!("{host} did not resolve to an address"));
    }
    if let Some((address, reason)) = addresses
        .into_iter()
        .find_map(|address| blocked(address).map(|reason| (address, reason)))
    {
        return Err(format!(
            "{host} resolves to {address}, a {reason} address, and may not be contacted"
        ));
    }
    Ok(())
}

fn resolve(host: &str, port: u16) -> Result<Vec<IpAddr>, String> {
    #[cfg(test)]
    if let Some(result) =
        TEST_LOOKUP.with(|slot| slot.borrow().as_ref().map(|lookup| lookup(host, port)))
    {
        return result.map_err(|error| format!("cannot resolve {host}: {error}"));
    }
    (host, port)
        .to_socket_addrs()
        .map(|addresses| addresses.map(|address| address.ip()).collect())
        .map_err(|error| format!("cannot resolve {host}: {error}"))
}

fn blocked(ip: IpAddr) -> Option<&'static str> {
    match ip {
        IpAddr::V4(ip) => blocked_v4(ip),
        IpAddr::V6(ip) => blocked_v6(ip),
    }
}

fn blocked_v4(ip: Ipv4Addr) -> Option<&'static str> {
    let [first, second, _, _] = ip.octets();
    if ip.is_loopback() {
        Some("loopback")
    } else if ip.is_private() {
        Some("private")
    } else if ip.is_link_local() {
        Some("link-local")
    } else if ip.is_unspecified() || first == 0 {
        Some("unspecified")
    } else if ip.is_multicast() || ip.is_broadcast() {
        Some("non-unicast")
    } else if first == 100 && (64..=127).contains(&second) {
        Some("shared")
    } else if first == 198 && matches!(second, 18 | 19) {
        Some("benchmark")
    } else {
        None
    }
}

fn blocked_v6(ip: Ipv6Addr) -> Option<&'static str> {
    if let Some(mapped) = ip.to_ipv4_mapped() {
        return blocked_v4(mapped);
    }
    if ip.is_loopback() {
        Some("loopback")
    } else if ip.is_unspecified() {
        Some("unspecified")
    } else if ip.is_unique_local() {
        Some("private")
    } else if ip.is_unicast_link_local() {
        Some("link-local")
    } else if ip.is_multicast() {
        Some("non-unicast")
    } else {
        None
    }
}

#[cfg(test)]
type Lookup = Box<dyn Fn(&str, u16) -> std::io::Result<Vec<IpAddr>>>;

#[cfg(test)]
thread_local! {
    static TEST_LOOKUP: RefCell<Option<Lookup>> = const { RefCell::new(None) };
}

#[cfg(test)]
pub(crate) fn with_lookup<R>(
    lookup: impl Fn(&str, u16) -> std::io::Result<Vec<IpAddr>> + 'static,
    body: impl FnOnce() -> R,
) -> R {
    struct Reset(Option<Lookup>);
    impl Drop for Reset {
        fn drop(&mut self) {
            TEST_LOOKUP.with(|slot| *slot.borrow_mut() = self.0.take());
        }
    }
    let lookup: Lookup = Box::new(lookup);
    let previous = TEST_LOOKUP.with(|slot| slot.borrow_mut().replace(lookup));
    let _reset = Reset(previous);
    body()
}

#[cfg(test)]
#[path = "net_test.rs"]
mod net_test;
