use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use crate::socket::host_listener::{Advertise, Listen};

use super::{
    MACOS_LABEL, WINDOWS_TASK, config_directory, launch_agent_path, launch_agent_plist,
    service_args, systemd_unit, systemd_unit_path, windows_task_create_args,
};

#[test]
fn service_args_pass_listen_only_when_given() {
    assert_eq!(service_args(None, None).join(" "), "host run");
    assert_eq!(
        service_args(Some(Listen::Port(0)), None).join(" "),
        "host run --listen 0"
    );
    assert_eq!(
        service_args(Some(Listen::Port(4312)), None).join(" "),
        "host run --listen 4312"
    );
}

#[test]
fn launch_agent_plist_names_label_program_arguments_and_escapes_xml() {
    let plist = launch_agent_plist(
        MACOS_LABEL,
        Path::new("/Applications/kagan & co/kg"),
        &service_args(Some(Listen::Port(4312)), None),
    );
    assert!(plist.contains("<key>Label</key>\n    <string>sh.kagan.host</string>"));
    assert!(plist.contains("<string>/Applications/kagan &amp; co/kg</string>"));
    assert!(plist.contains("<string>host</string>"));
    assert!(plist.contains("<string>run</string>"));
    assert!(plist.contains("<string>--listen</string>"));
    assert!(plist.contains("<string>4312</string>"));
    assert!(plist.contains("<key>RunAtLoad</key>\n    <true/>"));
    assert!(plist.contains(
        "<key>KeepAlive</key>\n    <dict>\n        <key>SuccessfulExit</key>\n        <false/>\n    </dict>"
    ));
}

#[test]
fn systemd_unit_quotes_paths_and_names_exec_start() {
    let unit = systemd_unit(
        Path::new("/opt/kagan app/kg"),
        &service_args(Some(Listen::Port(4312)), None),
    );
    assert!(unit.contains("[Unit]\nDescription=kagan host\n"));
    assert!(unit.contains("ExecStart=\"/opt/kagan app/kg\" host run --listen 4312\n"));
    assert!(unit.contains("Restart=on-failure"));
    assert!(unit.contains("WantedBy=default.target"));
    let plain = systemd_unit(Path::new("/usr/bin/kg"), &service_args(None, None));
    assert!(plain.contains("ExecStart=/usr/bin/kg host run\n"));
}

#[test]
fn systemd_unit_escapes_variables_and_control_characters() {
    let unit = systemd_unit(
        Path::new("/opt/$VAR/a\nb\rc%"),
        &service_args(Some(Listen::Port(4312)), None),
    );
    assert!(
        unit.contains(r#"ExecStart="/opt/$$VAR/a\nb\rc%%" host run --listen 4312"#),
        "{unit}"
    );
}

#[test]
fn windows_task_create_uses_logon_and_quoted_command() {
    let args = windows_task_create_args(
        WINDOWS_TASK,
        Path::new(r"C:\Program Files\kagan\kg.exe"),
        &service_args(Some(Listen::Port(4312)), None),
    );
    let joined = args.join(" ");
    assert!(joined.contains("/Create /TN KaganHost /TR"));
    assert!(
        joined.contains(r#""C:\Program Files\kagan\kg.exe" "host" "run" "--listen" "4312""#),
        "{joined}"
    );
    assert!(joined.contains("/SC ONLOGON"));
    assert!(joined.contains("/RL LIMITED"));
    assert!(joined.ends_with("/F"));
}

#[test]
fn service_paths_follow_home_and_xdg_config() {
    assert_eq!(
        launch_agent_path(Path::new("/Users/al")),
        PathBuf::from("/Users/al/Library/LaunchAgents/sh.kagan.host.plist")
    );
    assert_eq!(
        systemd_unit_path(&config_directory(None, Path::new("/home/al"))),
        PathBuf::from("/home/al/.config/systemd/user/kagan-host.service")
    );
    assert_eq!(
        systemd_unit_path(&config_directory(
            Some(OsStr::new("/xdg/config")),
            Path::new("/home/al")
        )),
        PathBuf::from("/xdg/config/systemd/user/kagan-host.service")
    );
    assert_eq!(
        config_directory(Some(OsStr::new("")), Path::new("/home/al")),
        PathBuf::from("/home/al/.config")
    );
}

#[test]
fn service_args_pass_advertise_with_listen() {
    let advertise: Advertise = "192.168.1.20:4312".parse().unwrap();
    assert_eq!(
        service_args(Some(Listen::Port(4312)), Some(&advertise)).join(" "),
        "host run --listen 4312 --advertise 192.168.1.20:4312"
    );
}

#[test]
fn advertise_requires_a_reachable_host_and_port() {
    for good in [
        "192.168.1.20:4312",
        "host.example:4312",
        "my-host.local:4312",
        "[::1]:4312",
        "[2001:db8::1]:4312",
    ] {
        assert_eq!(good.parse::<Advertise>().unwrap().as_str(), good);
    }
    for bad in [
        "",
        "4312",
        "host",
        "0.0.0.0:4312",
        "[::]:4312",
        "[::0]:4312",
        "[0:0:0:0:0:0:0:0]:4312",
        "::1:4312",
        "host:0",
        "host:70000",
        "host name:4312",
        "host:4312\n",
        "host&x:4312",
        "host=x:4312",
        "host,x:4312",
        "host?x:4312",
        "host#x:4312",
        "host/x:4312",
        "user@host:4312",
        "host%20x:4312",
    ] {
        assert!(bad.parse::<Advertise>().is_err(), "accepted {bad:?}");
    }
}

#[test]
fn listen_parses_ports_and_explicit_addresses() {
    assert_eq!(Listen::from_str("4312").unwrap(), Listen::Port(4312));
    assert_eq!(
        Listen::from_str("0.0.0.0:4312").unwrap(),
        Listen::Addr("0.0.0.0:4312".parse().unwrap())
    );
    assert_eq!(
        Listen::from_str("192.168.1.5:4312").unwrap().to_string(),
        "192.168.1.5:4312"
    );
    assert!(Listen::from_str("not-an-address").is_err());
}
