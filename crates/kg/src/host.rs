#![expect(
    clippy::disallowed_types,
    reason = "temporary W0-B allowlist: std::process::Command call sites are cleaned up in W1 and W2"
)]
use std::{
    ffi::OsStr,
    fs, io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use clap::Subcommand;
use kg_domain::OpError;
use serde::Serialize;

use crate::{
    app, out,
    socket::{
        host_listener::{Advertise, Listen},
        host_token::HostToken,
    },
};

const MACOS_LABEL: &str = "sh.kagan.host";
const LINUX_UNIT: &str = "kagan-host.service";
const WINDOWS_TASK: &str = "KaganHost";

#[derive(Debug, Subcommand)]
pub(crate) enum HostCommand {
    #[command(about = "Run the headless host")]
    Run {
        #[arg(
            long,
            value_name = "ADDR",
            help = "Listen on 127.0.0.1:<port> or <ip>:<port> (0 picks a free port)"
        )]
        listen: Option<Listen>,
        #[arg(
            long,
            value_name = "HOST:PORT",
            requires = "listen",
            help = "Advertise this endpoint in pairing URIs instead of the bound address"
        )]
        advertise: Option<Advertise>,
    },
    #[command(about = "Install the user-level host service")]
    Install {
        #[arg(
            long,
            value_name = "ADDR",
            help = "Pass --listen <port|ip:port> to the installed host"
        )]
        listen: Option<Listen>,
        #[arg(
            long,
            value_name = "HOST:PORT",
            requires = "listen",
            help = "Pass --advertise <host:port> to the installed host"
        )]
        advertise: Option<Advertise>,
    },
    #[command(about = "Stop and remove the user-level host service")]
    Uninstall,
    #[command(about = "Start the installed host service")]
    Start,
    #[command(about = "Stop the installed host service")]
    Stop,
    #[command(about = "Show whether the local host socket and service are available")]
    Status,
    #[command(about = "Print the host token, or rotate it")]
    Token {
        #[arg(long, help = "Replace the token with a new one")]
        rotate: bool,
    },
    #[command(about = "Create a pairing URI for a new device")]
    Pair {
        #[arg(long, value_name = "NAME", help = "Label for the paired device")]
        label: Option<String>,
        #[arg(long, help = "Also print a 6-digit pairing code")]
        code: bool,
        #[arg(
            long,
            value_name = "HOST:PORT",
            help = "Put this endpoint in the pairing URI"
        )]
        advertise: Option<Advertise>,
        #[arg(
            long,
            help = "Confirm the device automatically when it redeems the ticket"
        )]
        auto_confirm: bool,
    },
    #[command(about = "Confirm a redeemed device waiting for approval")]
    Confirm {
        #[arg(
            value_name = "CODE_OR_DEVICE_ID",
            help = "Pending pairing code or device id shown by `kg connect`"
        )]
        target: String,
    },
    #[command(about = "List paired devices")]
    Devices,
    #[command(about = "Revoke a paired device and disconnect its sessions")]
    Revoke {
        #[arg(
            value_name = "DEVICE_ID",
            help = "Device id shown by `kg host devices`"
        )]
        device_id: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Platform {
    MacOs,
    Linux,
    Windows,
    Other,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct HostStatus {
    running: bool,
    service_installed: bool,
    service_unit: Option<String>,
    socket: String,
    token: bool,
    data_dir: String,
}

pub(crate) fn run(command: &HostCommand, json: bool, safe_mode: bool) -> Result<(), OpError> {
    match command {
        HostCommand::Run { listen, advertise } => run_host(*listen, advertise.as_ref(), safe_mode),
        HostCommand::Install { listen, advertise } => install(*listen, advertise.as_ref()),
        HostCommand::Uninstall => uninstall(),
        HostCommand::Start => start(),
        HostCommand::Stop => stop(),
        HostCommand::Status => status(json),
        HostCommand::Token { rotate } => token(*rotate, json),
        HostCommand::Pair {
            label,
            code,
            advertise,
            auto_confirm,
        } => pair(PairOptions {
            label: label.as_deref(),
            advertise: advertise.as_ref(),
            output: if *code {
                PairOutput::UriAndCode
            } else {
                PairOutput::Uri
            },
            auto_confirm: *auto_confirm,
            json,
            safe_mode,
        }),
        HostCommand::Confirm { target } => confirm(target, json, safe_mode),
        HostCommand::Devices => devices(json, safe_mode),
        HostCommand::Revoke { device_id } => revoke(device_id, json, safe_mode),
    }
}

#[derive(Clone, Copy)]
enum PairOutput {
    Uri,
    UriAndCode,
}

#[derive(Clone, Copy)]
struct PairOptions<'a> {
    label: Option<&'a str>,
    advertise: Option<&'a Advertise>,
    output: PairOutput,
    auto_confirm: bool,
    json: bool,
    safe_mode: bool,
}

fn pair(options: PairOptions<'_>) -> Result<(), OpError> {
    let label = options.label.unwrap_or("device");
    let mut client = crate::socket::Client::connect_cli(options.safe_mode, None)?;
    let challenge = client.pair_start(label, options.advertise, options.auto_confirm)?;
    let uri = challenge["uri"]
        .as_str()
        .ok_or_else(|| OpError::Failed("the host returned no pairing URI".into()))?;
    let pairing_code = challenge["code"].as_str();
    if options.json {
        out::line(match (options.output, pairing_code) {
            (PairOutput::UriAndCode, Some(pairing_code)) => serde_json::json!({
                "uri": uri,
                "code": pairing_code,
            }),
            _ => serde_json::json!({ "uri": uri }),
        })?;
    } else {
        out::line(uri)?;
        if matches!(options.output, PairOutput::UriAndCode)
            && let Some(pairing_code) = pairing_code
        {
            out::line(pairing_code)?;
        }
    }
    Ok(())
}

fn confirm(target: &str, json: bool, safe_mode: bool) -> Result<(), OpError> {
    let mut client = crate::socket::Client::connect_cli(safe_mode, None)?;
    let confirmed = client.pair_confirm(target)?;
    if json {
        out::line(serde_json::to_string(&confirmed)?)?;
        return Ok(());
    }
    let id = confirmed["id"].as_str().unwrap_or_default();
    let label = confirmed["label"].as_str().unwrap_or_default();
    let scope = confirmed["scope"].as_str().unwrap_or_default();
    out::line(format!("confirmed {id} ({label}, {scope})"))?;
    if let Some(token) = confirmed["token"]
        .as_str()
        .filter(|token| !token.is_empty())
    {
        out::line(token)?;
    }
    Ok(())
}

fn devices(json: bool, safe_mode: bool) -> Result<(), OpError> {
    let mut client = crate::socket::Client::connect_cli(safe_mode, None)?;
    let listed = client.pair_list()?;
    if json {
        out::line(serde_json::to_string(&listed)?)?;
        return Ok(());
    }
    let devices = listed
        .as_array()
        .ok_or_else(|| OpError::Failed("the host returned no device list".into()))?;
    if devices.is_empty() {
        out::line("no paired devices")?;
        return Ok(());
    }
    for device in devices {
        let id = device["id"].as_str().unwrap_or_default();
        let label = device["label"].as_str().unwrap_or_default();
        let scope = device["scope"].as_str().unwrap_or_default();
        let state = if device["revoked_at"].is_null() {
            "active"
        } else {
            "revoked"
        };
        out::line(format!("{id}\t{label}\t{scope}\t{state}"))?;
    }
    Ok(())
}

fn revoke(device_id: &str, json: bool, safe_mode: bool) -> Result<(), OpError> {
    let mut client = crate::socket::Client::connect_cli(safe_mode, None)?;
    let result = client.pair_revoke(device_id)?;
    if json {
        out::line(serde_json::to_string(&result)?)?;
        return Ok(());
    }
    if result["revoked"].as_bool().unwrap_or(false) {
        out::line(format!("revoked {device_id}"))?;
    } else {
        out::line(format!("no active paired device {device_id}"))?;
    }
    Ok(())
}

fn run_host(
    listen: Option<Listen>,
    advertise: Option<&Advertise>,
    safe_mode: bool,
) -> Result<(), OpError> {
    app::run_headless(safe_mode, listen, advertise.cloned())
        .map_err(|error| OpError::Failed(format!("{error:#}")))
}

fn token(rotate: bool, json: bool) -> Result<(), OpError> {
    let data_dir = data_dir()?;
    let action = if rotate { "rotate" } else { "read" };
    let result = if rotate {
        HostToken::rotate(&data_dir)
    } else {
        HostToken::load_or_create(&data_dir)
    };
    let token = result.map_err(|error| {
        OpError::Failed(format!(
            "cannot {action} host token in {}: {error}",
            data_dir.display()
        ))
    })?;
    if json {
        out::line(serde_json::json!({ "token": token.as_str() }))?;
    } else {
        out::line(token.as_str())?;
    }
    Ok(())
}

fn status(json: bool) -> Result<(), OpError> {
    let status = host_status()?;
    if json {
        out::line(serde_json::to_string(&status)?)?;
        return Ok(());
    }
    let running = if status.running { "running" } else { "stopped" };
    let service = if status.service_installed {
        "installed"
    } else {
        "not installed"
    };
    let service = match &status.service_unit {
        Some(path) => format!("{service} ({path})"),
        None => service.to_owned(),
    };
    let token = if status.token { "present" } else { "missing" };
    out::line(format!(
        "host: {running}\nservice: {service}\nsocket: {}\nhost token: {token}\ndata: {}",
        status.socket, status.data_dir
    ))?;
    Ok(())
}

fn host_status() -> Result<HostStatus, OpError> {
    let data_dir = data_dir()?;
    let location = crate::socket::location()?;
    let running = crate::socket::Client::probe(&location);
    let unit = service_unit_path()?;
    let service_installed = match &unit {
        Some(path) => path.is_file(),
        None => platform_service_installed(),
    };
    let token_path = data_dir.join("host.token");
    let token = fs::symlink_metadata(&token_path)
        .is_ok_and(|meta| meta.is_file() && !meta.file_type().is_symlink());
    Ok(HostStatus {
        running,
        service_installed,
        service_unit: unit.map(|path| path.display().to_string()),
        socket: Path::new(&location).display().to_string(),
        token,
        data_dir: data_dir.display().to_string(),
    })
}

fn data_dir() -> Result<PathBuf, OpError> {
    crate::data_folder::data_dir_from_env().map_err(|error| OpError::Failed(format!("{error:#}")))
}

fn platform() -> Platform {
    if cfg!(target_os = "macos") {
        Platform::MacOs
    } else if cfg!(target_os = "linux") {
        Platform::Linux
    } else if cfg!(windows) {
        Platform::Windows
    } else {
        Platform::Other
    }
}

#[cfg(unix)]
fn user_id() -> u32 {
    crate::socket::effective_uid()
}

#[cfg(not(unix))]
fn user_id() -> u32 {
    0
}

fn home_dir() -> Result<PathBuf, OpError> {
    let home = crate::data_folder::non_empty(std::env::var_os("HOME"))
        .or_else(|| crate::data_folder::non_empty(std::env::var_os("USERPROFILE")))
        .ok_or_else(|| OpError::Failed("HOME or USERPROFILE is not set".into()))?;
    Ok(PathBuf::from(home))
}

fn launch_agent_path(home: &Path) -> PathBuf {
    home.join("Library/LaunchAgents")
        .join(format!("{MACOS_LABEL}.plist"))
}

fn config_directory(xdg: Option<&OsStr>, home: &Path) -> PathBuf {
    match xdg.filter(|value| !value.is_empty()) {
        Some(value) => PathBuf::from(value),
        None => home.join(".config"),
    }
}

fn systemd_unit_path(config: &Path) -> PathBuf {
    config.join("systemd/user").join(LINUX_UNIT)
}

fn service_unit_path() -> Result<Option<PathBuf>, OpError> {
    match platform() {
        Platform::MacOs => Ok(Some(launch_agent_path(&home_dir()?))),
        Platform::Linux => {
            let home = home_dir()?;
            let config = config_directory(std::env::var_os("XDG_CONFIG_HOME").as_deref(), &home);
            Ok(Some(systemd_unit_path(&config)))
        }
        Platform::Windows | Platform::Other => Ok(None),
    }
}

fn platform_service_installed() -> bool {
    if cfg!(windows) {
        Command::new("schtasks")
            .args(["/Query", "/TN", WINDOWS_TASK])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    } else {
        false
    }
}

fn service_args(listen: Option<Listen>, advertise: Option<&Advertise>) -> Vec<String> {
    let mut args = vec!["host".into(), "run".into()];
    if let Some(listen) = listen {
        args.push("--listen".into());
        args.push(listen.to_string());
    }
    if let Some(advertise) = advertise {
        args.push("--advertise".into());
        args.push(advertise.to_string());
    }
    args
}

fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn launch_agent_plist(label: &str, program: &Path, args: &[String]) -> String {
    let mut values = vec![program.to_string_lossy().into_owned()];
    values.extend(args.iter().cloned());
    let mut arguments = String::new();
    for value in values {
        arguments.push_str("        <string>");
        arguments.push_str(&xml_escape(&value));
        arguments.push_str("</string>\n");
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n    <key>Label</key>\n    <string>{}</string>\n    <key>ProgramArguments</key>\n    <array>\n{}    </array>\n    <key>RunAtLoad</key>\n    <true/>\n    <key>KeepAlive</key>\n    <dict>\n        <key>SuccessfulExit</key>\n        <false/>\n    </dict>\n</dict>\n</plist>\n",
        xml_escape(label),
        arguments
    )
}

fn systemd_quote(text: &str) -> String {
    let plain = !text.is_empty()
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"/._-:=@+".contains(&byte));
    if plain {
        text.to_owned()
    } else {
        let escaped = text
            .replace('\\', "\\\\")
            .replace('\n', "\\n")
            .replace('\r', "\\r")
            .replace('"', "\\\"")
            .replace('%', "%%")
            .replace('$', "$$");
        format!("\"{escaped}\"")
    }
}

fn systemd_exec_start(program: &Path, args: &[String]) -> String {
    let program = program.to_string_lossy();
    let mut parts = vec![systemd_quote(program.as_ref())];
    parts.extend(args.iter().map(|arg| systemd_quote(arg)));
    parts.join(" ")
}

fn systemd_unit(program: &Path, args: &[String]) -> String {
    format!(
        "[Unit]\nDescription=kagan host\n\n[Service]\nExecStart={}\nRestart=on-failure\n\n[Install]\nWantedBy=default.target\n",
        systemd_exec_start(program, args)
    )
}

fn windows_task_command(program: &Path, args: &[String]) -> String {
    let program = program.to_string_lossy();
    let mut parts = vec![format!("\"{}\"", program.replace('"', "\\\""))];
    for arg in args {
        parts.push(format!("\"{}\"", arg.replace('"', "\\\"")));
    }
    parts.join(" ")
}

fn windows_task_create_args(task: &str, program: &Path, args: &[String]) -> Vec<String> {
    vec![
        "/Create".into(),
        "/TN".into(),
        task.into(),
        "/TR".into(),
        windows_task_command(program, args),
        "/SC".into(),
        "ONLOGON".into(),
        "/RL".into(),
        "LIMITED".into(),
        "/F".into(),
    ]
}

fn command_args(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| (*arg).to_owned()).collect()
}

fn unsupported() -> OpError {
    OpError::Failed("no user service manager is supported on this platform".into())
}

fn write_unit(path: &Path, body: &str) -> Result<(), OpError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| {
            OpError::Failed(format!("cannot create {}: {error}", parent.display()))
        })?;
    }
    fs::write(path, body)
        .map_err(|error| OpError::Failed(format!("cannot write {}: {error}", path.display())))
}

fn remove_unit(path: &Path) -> Result<(), OpError> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(OpError::Failed(format!(
            "cannot remove {}: {error}",
            path.display()
        ))),
    }
}

fn run_service(program: &str, args: &[String]) -> Result<(), OpError> {
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| OpError::Failed(format!("cannot run {program}: {error}")))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let detail = if !stderr.is_empty() {
        stderr
    } else if !stdout.is_empty() {
        stdout
    } else {
        output.status.to_string()
    };
    Err(OpError::Failed(format!("{program} failed: {detail}")))
}

fn install(listen: Option<Listen>, advertise: Option<&Advertise>) -> Result<(), OpError> {
    let program = std::env::current_exe()
        .map_err(|error| OpError::Failed(format!("cannot find the kg program: {error}")))?;
    let args = service_args(listen, advertise);
    match platform() {
        Platform::MacOs => {
            let path = launch_agent_path(&home_dir()?);
            let target = format!("gui/{}/{}", user_id(), MACOS_LABEL);
            let _ = run_service("launchctl", &command_args(&["bootout", &target]));
            write_unit(&path, &launch_agent_plist(MACOS_LABEL, &program, &args))?;
            let domain = format!("gui/{}", user_id());
            let path_text = path.to_string_lossy().into_owned();
            run_service(
                "launchctl",
                &command_args(&["bootstrap", &domain, &path_text]),
            )?;
            out::line(format!("installed {MACOS_LABEL} at {}", path.display()))?;
        }
        Platform::Linux => {
            let home = home_dir()?;
            let config = config_directory(std::env::var_os("XDG_CONFIG_HOME").as_deref(), &home);
            let path = systemd_unit_path(&config);
            write_unit(&path, &systemd_unit(&program, &args))?;
            run_service("systemctl", &command_args(&["--user", "daemon-reload"]))?;
            run_service(
                "systemctl",
                &command_args(&["--user", "enable", "--now", LINUX_UNIT]),
            )?;
            out::line(format!("installed {LINUX_UNIT} at {}", path.display()))?;
        }
        Platform::Windows => {
            let args = windows_task_create_args(WINDOWS_TASK, &program, &args);
            run_service("schtasks", &args)?;
            out::line(format!("installed scheduled task {WINDOWS_TASK}"))?;
        }
        Platform::Other => return Err(unsupported()),
    }
    Ok(())
}

fn uninstall() -> Result<(), OpError> {
    match platform() {
        Platform::MacOs => {
            let target = format!("gui/{}/{}", user_id(), MACOS_LABEL);
            let _ = run_service("launchctl", &command_args(&["bootout", &target]));
            let path = launch_agent_path(&home_dir()?);
            remove_unit(&path)?;
            out::line(format!("uninstalled {MACOS_LABEL}"))?;
        }
        Platform::Linux => {
            let _ = run_service(
                "systemctl",
                &command_args(&["--user", "disable", "--now", LINUX_UNIT]),
            );
            let home = home_dir()?;
            let config = config_directory(std::env::var_os("XDG_CONFIG_HOME").as_deref(), &home);
            let path = systemd_unit_path(&config);
            remove_unit(&path)?;
            run_service("systemctl", &command_args(&["--user", "daemon-reload"]))?;
            out::line(format!("uninstalled {LINUX_UNIT}"))?;
        }
        Platform::Windows => {
            let _ = run_service("schtasks", &command_args(&["/End", "/TN", WINDOWS_TASK]));
            run_service(
                "schtasks",
                &command_args(&["/Delete", "/TN", WINDOWS_TASK, "/F"]),
            )?;
            out::line(format!("uninstalled scheduled task {WINDOWS_TASK}"))?;
        }
        Platform::Other => return Err(unsupported()),
    }
    Ok(())
}

fn start() -> Result<(), OpError> {
    match platform() {
        Platform::MacOs => {
            let target = format!("gui/{}/{}", user_id(), MACOS_LABEL);
            run_service("launchctl", &command_args(&["kickstart", &target]))?;
        }
        Platform::Linux => {
            run_service("systemctl", &command_args(&["--user", "start", LINUX_UNIT]))?;
        }
        Platform::Windows => {
            run_service("schtasks", &command_args(&["/Run", "/TN", WINDOWS_TASK]))?;
        }
        Platform::Other => return Err(unsupported()),
    }
    out::line("host service started")?;
    Ok(())
}

fn stop() -> Result<(), OpError> {
    match platform() {
        Platform::MacOs => {
            let target = format!("gui/{}/{}", user_id(), MACOS_LABEL);
            run_service("launchctl", &command_args(&["stop", &target]))?;
        }
        Platform::Linux => {
            run_service("systemctl", &command_args(&["--user", "stop", LINUX_UNIT]))?;
        }
        Platform::Windows => {
            run_service("schtasks", &command_args(&["/End", "/TN", WINDOWS_TASK]))?;
        }
        Platform::Other => return Err(unsupported()),
    }
    out::line("host service stopped")?;
    Ok(())
}

#[cfg(test)]
#[path = "host_test.rs"]
mod tests;
