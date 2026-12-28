use std::cmp::Ordering;

use super::{Version, VersionReq};

fn version(text: &str) -> Version {
    Version::parse(text).expect("a version")
}

#[test]
fn parses_and_displays_full_versions() {
    let parsed = version("0.25.0-alpha.1+build.7");
    assert_eq!(parsed.major, 0);
    assert_eq!(parsed.minor, 25);
    assert_eq!(parsed.patch, 0);
    assert!(parsed.is_prerelease());
    assert_eq!(parsed.to_string(), "0.25.0-alpha.1+build.7");
    assert_eq!(Version::new(1, 2, 3).to_string(), "1.2.3");
    assert!(!version("1.2.3").is_prerelease());
    assert_eq!(Version::parse("1.2.3"), "1.2.3".parse());
}

#[test]
fn rejects_invalid_versions() {
    for text in [
        "",
        "1",
        "1.2",
        "1.2.3.4",
        "1.2.-3",
        "1.2.03",
        "01.2.3",
        "1.2.3-",
        "1.2.3+",
        "1.2.3-alpha..1",
        "1.2.3-alpha_1",
        "1.2.3-01",
        "1.2.3+bad..build",
        "1.2.3 ",
        "v1.2.3",
        "1.2.3-alpha+",
        "99999999999999999999.0.0",
    ] {
        assert!(Version::parse(text).is_err(), "{text:?}");
    }
}

#[test]
fn prerelease_precedence_follows_the_semver_spec() {
    let ordered = [
        "0.25.0-alpha",
        "0.25.0-alpha.1",
        "0.25.0-alpha.beta",
        "0.25.0-beta",
        "0.25.0-beta.2",
        "0.25.0-beta.11",
        "0.25.0-rc.1",
        "0.25.0",
    ];
    for pair in ordered.windows(2) {
        let left = version(pair[0]);
        let right = version(pair[1]);
        assert_eq!(
            left.cmp(&right),
            Ordering::Less,
            "{} < {}",
            pair[0],
            pair[1]
        );
        assert_eq!(
            right.cmp(&left),
            Ordering::Greater,
            "{} > {}",
            pair[1],
            pair[0]
        );
    }
    assert!(version("0.25.0-alpha.1") < version("0.25.0-alpha.2"));
    assert!(version("0.25.0-alpha.2") < version("0.25.0-beta.1"));
    assert!(version("0.25.0-beta.1") < version("0.25.0"));
    assert!(version("1.0.0-1") < version("1.0.0-alpha"));
    assert!(version("1.0.0-9") < version("1.0.0-10"));
    assert!(version("1.0.0-alpha") < version("1.0.0-alpha.1"));
    assert!(version("1.0.0") < version("1.0.1"));
    assert!(version("1.0.0") < version("1.1.0"));
    assert!(version("1.0.0") < version("2.0.0"));
}

#[test]
fn build_metadata_does_not_change_precedence() {
    assert_eq!(
        version("1.2.3+a").precedence(&version("1.2.3+b")),
        Ordering::Equal
    );
    assert_eq!(
        version("1.2.3-rc.1+x").cmp(&version("1.2.3")),
        Ordering::Less
    );
    assert_eq!(version("1.2.3+a").to_string(), "1.2.3+a");
}

fn check(req: &str, yes: &[&str], no: &[&str]) {
    let req = VersionReq::parse(req).expect("req");
    for version in yes {
        assert!(req.matches(&version_of(version)), "{req} matches {version}");
    }
    for version in no {
        assert!(
            !req.matches(&version_of(version)),
            "{req} rejects {version}"
        );
    }
}

fn version_of(text: &str) -> Version {
    Version::parse(text).expect("a version")
}

#[test]
fn requirements_match_minimums_and_ranges() {
    let req = VersionReq::parse(">=0.1.0").expect("req");
    assert_eq!(req.to_string(), ">=0.1.0");
    check(">=0.1.0", &["0.1.0", "0.27.0"], &["0.0.9"]);
    check(">=1.2.3, <2.0.0", &["1.2.3", "1.9.9"], &["1.2.2", "2.0.0"]);
    check("^1.2.3", &["1.2.3", "1.9.0"], &["2.0.0", "1.2.2"]);
    check("^0.2.3", &["0.2.3", "0.2.9"], &["0.3.0"]);
    check("^0.0.3", &["0.0.3"], &["0.0.4"]);
    check("~1.2.3", &["1.2.3", "1.2.9"], &["1.3.0"]);
    check("=1.2", &["1.2.0", "1.2.9"], &["1.3.0"]);
    let wildcard = VersionReq::parse("1.2.*").expect("req");
    assert_eq!(wildcard.to_string(), "1.2.*");
    check("1.2.*", &["1.2.5"], &["1.3.0"]);
    check("*", &["9.9.9"], &["1.0.0-alpha"]);
}

#[test]
fn prerelease_requirement_only_admits_its_own_line() {
    let req = VersionReq::parse(">=1.0.0-alpha.1").expect("req");
    assert!(req.matches(&version("1.0.0-alpha.2")));
    assert!(!req.matches(&version("1.0.1-alpha.1")));
    assert!(!req.matches(&version("0.9.0")));
    assert!(req.matches(&version("1.0.0")));
}

#[test]
fn prerelease_floor_admits_later_prereleases_and_the_release() {
    check(">=0.27.0-rc.1", &["0.27.0-rc.2", "0.27.0"], &[]);
    check(">=0.27.0", &["0.27.0"], &["0.27.0-rc.2"]);
}

#[test]
fn rejects_invalid_requirements() {
    for text in [
        "",
        ">=",
        "1.2.3.4",
        ">= 1.2.x.y",
        "1.*.2",
        ">=1.2.3 junk",
        "01.2.3",
        ",",
        ">=1.0.0,",
        "1.2.3-",
        "1.2.3+",
        "1.2.3-01",
    ] {
        assert!(VersionReq::parse(text).is_err(), "{text:?}");
    }
}
