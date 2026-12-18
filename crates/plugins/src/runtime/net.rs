use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs};

use url::Url;

#[cfg(test)]
use std::cell::RefCell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Policy {
    Loopback,
    Public,
}

pub(crate) fn check(url: &Url, policy: Policy) -> Result<SocketAddr, String> {
    let host = url.host_str().ok_or_else(|| "URL has no host".to_owned())?;
    match policy {
        Policy::Loopback => {
            if !host.eq_ignore_ascii_case("127.0.0.1") {
                return Err(format!("loopback fetch {host} must use 127.0.0.1"));
            }
            let port = url
                .port_or_known_default()
                .ok_or_else(|| format!("loopback URL {url} has no port"))?;
            Ok(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port))
        }
        Policy::Public => {
            let port = url.port_or_known_default().unwrap_or(443);
            check_public(host, port)
        }
    }
}

fn check_public(host: &str, port: u16) -> Result<SocketAddr, String> {
    let addresses = resolve(host, port)?;
    let Some(first) = addresses.first().copied() else {
        return Err(format!("{host} did not resolve to an address"));
    };
    if let Some((address, reason)) = addresses
        .into_iter()
        .find_map(|address| blocked(address).map(|reason| (address, reason)))
    {
        return Err(format!(
            "{host} resolves to {address}, a {reason} address, and may not be contacted"
        ));
    }
    Ok(SocketAddr::new(first, port))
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
    let [first, second, third, _] = ip.octets();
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
    } else if first == 192 && second == 0 && third == 0 {
        Some("reserved")
    } else if (first == 192 && second == 0 && third == 2)
        || (first == 198 && second == 51 && third == 100)
        || (first == 203 && second == 0 && third == 113)
    {
        Some("documentation")
    } else if first == 198 && matches!(second, 18 | 19) {
        Some("benchmark")
    } else if first >= 240 {
        Some("reserved")
    } else {
        None
    }
}

fn blocked_v6(ip: Ipv6Addr) -> Option<&'static str> {
    if let Some(mapped) = ip.to_ipv4_mapped() {
        return blocked_v4(mapped);
    }
    let seg = ip.segments();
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
    } else if seg[..6] == [0x64, 0xff9b, 0, 0, 0, 0] || seg[0] == 0x2002 || seg[..6] == [0; 6] {
        Some("non-public")
    } else if (seg[0] & 0xffc0) == 0xfec0 {
        Some("private")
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
