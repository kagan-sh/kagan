use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use super::*;

#[test]
fn loopback_private_link_local_and_mapped_addresses_are_refused() {
    let ips = [
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)),
        IpAddr::V4(Ipv4Addr::new(172, 16, 0, 1)),
        IpAddr::V4(Ipv4Addr::new(192, 168, 1, 1)),
        IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254)),
        IpAddr::V4(Ipv4Addr::new(100, 64, 0, 1)),
        IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        IpAddr::V4(Ipv4Addr::new(224, 0, 0, 1)),
        IpAddr::V4(Ipv4Addr::new(192, 0, 0, 1)),
        IpAddr::V4(Ipv4Addr::new(240, 0, 0, 1)),
        IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)),
        IpAddr::V4(Ipv4Addr::new(198, 51, 100, 1)),
        IpAddr::V4(Ipv4Addr::new(203, 0, 113, 1)),
        IpAddr::V6(Ipv6Addr::LOCALHOST),
        IpAddr::V6(Ipv6Addr::UNSPECIFIED),
        "fe80::1".parse().unwrap(),
        "fd00::1".parse().unwrap(),
        "::ffff:127.0.0.1".parse().unwrap(),
        "::ffff:10.0.0.1".parse().unwrap(),
        "::ffff:169.254.169.254".parse().unwrap(),
        "::ffff:192.168.1.1".parse().unwrap(),
        "64:ff9b::a9fe:a9fe".parse().unwrap(),
        "2002::1".parse().unwrap(),
        "fec0::1".parse().unwrap(),
        "::127.0.0.1".parse().unwrap(),
        "::169.254.169.254".parse().unwrap(),
    ];
    for ip in ips {
        assert!(blocked(ip).is_some(), "{ip} was allowed");
    }
}

#[test]
fn public_addresses_are_allowed() {
    for ip in [
        IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34)),
        IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)),
        "2606:2800:220:1:248:1893:25c8:1946".parse().unwrap(),
        "::ffff:93.184.216.34".parse().unwrap(),
    ] {
        assert!(blocked(ip).is_none(), "{ip} was refused");
    }
}

#[test]
fn check_public_refuses_a_host_that_resolves_to_a_blocked_address() {
    let error = with_lookup(
        |_, _| Ok(vec![IpAddr::V4(Ipv4Addr::LOCALHOST)]),
        || check_public("api.example.test", 443),
    )
    .unwrap_err();
    assert!(error.contains("api.example.test"), "{error}");
    assert!(error.contains("127.0.0.1"), "{error}");
    assert!(error.contains("loopback"), "{error}");
}

#[test]
fn check_public_refuses_a_private_address_among_public_ones() {
    let error = with_lookup(
        |_, _| {
            Ok(vec![
                IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34)),
                IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)),
            ])
        },
        || check_public("api.example.test", 443),
    )
    .unwrap_err();
    assert!(error.contains("10.0.0.1"), "{error}");
    assert!(error.contains("private"), "{error}");
}

#[test]
fn check_public_allows_a_host_that_resolves_only_to_public_addresses() {
    with_lookup(
        |_, _| Ok(vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))]),
        || check_public("api.example.test", 443),
    )
    .unwrap();
}

#[test]
fn check_public_refuses_a_host_that_does_not_resolve() {
    let error = with_lookup(
        |_, _| Err(io::Error::other("no dns")),
        || check_public("api.example.test", 443),
    )
    .unwrap_err();
    assert!(error.contains("cannot resolve api.example.test"), "{error}");
}

#[test]
fn check_public_refuses_a_host_that_resolves_to_no_address() {
    let error =
        with_lookup(|_, _| Ok(vec![]), || check_public("api.example.test", 443)).unwrap_err();
    assert!(error.contains("did not resolve"), "{error}");
}

#[test]
fn loopback_policy_only_accepts_127_0_0_1() {
    let allowed = Url::parse("http://127.0.0.1:8080/x").unwrap();
    assert_eq!(
        check(&allowed, Policy::Loopback).unwrap(),
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 8080)
    );
    let refused = Url::parse("http://example.test:8080/x").unwrap();
    assert!(check(&refused, Policy::Loopback).is_err());
}
