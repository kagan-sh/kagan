#![expect(
    clippy::disallowed_types,
    reason = "temporary W0-B allowlist: std::process::Command call sites are cleaned up in W1 and W2"
)]
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::TestContext as TestAppContext;
use kg_domain::{Op, OpError, OpResult, ThreadOp};
#[cfg(unix)]
use kg_domain::{PluginId, PluginOp};
use serde_json::{Value, json};
use tempfile::TempDir;

#[cfg(unix)]
use crate::PluginHostGlobal;
use crate::manifest::Sidecar as SidecarGrant;
#[cfg(unix)]
use crate::module::HostArguments;
use crate::sidecar::{Restart, StartOptions, bind_port, plan_start, restart_policy};

#[cfg(unix)]
use super::loaded_plugin;
#[cfg(unix)]
use super::plugin_disable;
#[cfg(unix)]
use super::run;
use super::{
    Port, dispatched, free_port, installed_at, listen, open, sample_manifest, settled, thread,
    write_plugin,
};
#[cfg(unix)]
use super::{real_host, real_script_plugin};

const ID: &str = "dev.test.echo";

const PROBE: &str = r#"
import { next, reply } from "kagan/jobs";
import * as sidecar from "kagan/sidecar";

(async () => {
  for (;;) {
    const job = await next();
    if (job.kind !== "tool" || job.name !== "probe") { reply(job.id, null); continue; }
    try {
      const value = await sidecar[job.input.call](...job.input.args);
      reply(job.id, { text: JSON.stringify(value === undefined ? null : value) });
    } catch (error) {
      reply(job.id, { text: JSON.stringify({ message: String(error), kind: error.kind ?? null }), isError: true });
    }
  }
})();
"#;

fn sidecar_grant(program: &str, port: u16, allow_env: &[&str]) -> Vec<SidecarGrant> {
    vec![SidecarGrant {
        program: program.to_owned(),
        ports: BTreeSet::from([port]),
        allow_env: allow_env.iter().map(|name| (*name).to_owned()).collect(),
    }]
}

fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect()
}

fn sidecar_plugin(entries: &[(&str, u16, &[&str])]) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let mut value = sample_manifest();
    let fetch: Vec<Value> = entries
        .iter()
        .map(|(_, port, _)| {
            json!({ "host": format!("http://127.0.0.1:{port}"), "methods": ["GET"] })
        })
        .collect();
    let sidecar: Vec<Value> = entries
        .iter()
        .map(|(program, port, allow_env)| {
            json!({ "program": program, "ports": [port], "allowEnv": allow_env })
        })
        .collect();
    value["powers"] = json!({ "fetch": fetch, "sidecar": sidecar });
    value["tools"].as_array_mut().unwrap().push(json!({
        "name": "probe",
        "description": "Probe the sidecar",
        "input": "schemas/any.json",
        "scope": "all"
    }));
    write_plugin(dir.path(), &value);
    std::fs::write(dir.path().join("main.js"), PROBE).unwrap();
    dir
}

fn probe_op(call: &str, args: impl Into<Value>) -> Op {
    let args = args.into();
    Op::Thread(ThreadOp::CallTool {
        id: thread(),
        name: "probe".into(),
        input: json!({ "call": call, "args": args }),
    })
}

fn decode(reply: Result<OpResult, OpError>) -> Result<Value, Value> {
    let OpResult::ToolReply { text, is_error } = reply.expect("tool reply") else {
        panic!("not a tool reply");
    };
    let value: Value = serde_json::from_str(&text).unwrap_or(Value::String(text));
    if is_error { Err(value) } else { Ok(value) }
}

fn sidecar_call(cx: &mut TestAppContext, call: &str, args: Value) -> Result<Value, Value> {
    sidecar_call_tick(cx, call, args, Duration::ZERO)
}

fn sidecar_call_tick(
    cx: &mut TestAppContext,
    call: &str,
    args: Value,
    tick: Duration,
) -> Result<Value, Value> {
    let receive = dispatched(cx, probe_op(call, args));
    decode(settled(cx, &receive, tick))
}

fn start_with(
    cx: &mut TestAppContext,
    port: &mut Port,
    program: &str,
    env: Option<Value>,
) -> Result<Value, Value> {
    let number = port.number();
    port.release();
    let mut options = json!({ "port": number });
    if let Some(env) = env {
        options["env"] = env;
    }
    let args = json!([program, [], options]);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let outcome = sidecar_call(cx, "start", args.clone());
        match outcome {
            Err(error) if error["kind"] == "port-busy" && Instant::now() < deadline => {
                cx.run_until_parked();
                std::thread::sleep(Duration::from_millis(5));
            }
            other => return other,
        }
    }
}

fn start(cx: &mut TestAppContext, port: &mut Port, program: &str) -> Value {
    start_with(cx, port, program, None).unwrap()
}

fn data_dir(cx: &mut TestAppContext) -> PathBuf {
    let data = cx.read(|cx| {
        kg_core::Workspace::global(cx)
            .read(cx)
            .data_dir()
            .to_owned()
    });
    data.join("plugins").join(ID).join("data")
}

fn install_script(cx: &mut TestAppContext, name: &str, body: &str) -> PathBuf {
    let path = data_dir(cx).join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, body).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    path
}

#[cfg(unix)]
fn wait_file(path: &PathBuf) -> String {
    for _ in 0..2000 {
        if let Ok(text) = std::fs::read_to_string(path)
            && !text.trim().is_empty()
        {
            return text;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("{} was never written", path.display());
}

#[cfg(unix)]
fn close_processes(cx: &mut TestAppContext) -> Vec<async_channel::Receiver<()>> {
    loaded_plugin(cx, |loaded| loaded.processes.close()).expect("the sidecar plugin is loaded")
}

#[cfg(unix)]
fn loaded_sidecar(cx: &mut TestAppContext) -> crate::sidecar::Sidecar {
    loaded_plugin(cx, |loaded| loaded.sidecar.clone()).expect("the sidecar plugin is loaded")
}

#[cfg(unix)]
fn backoff_deadline(cx: &mut TestAppContext) -> Option<Instant> {
    loaded_plugin(cx, |loaded| loaded.sidecar.backoff_deadline()).flatten()
}

#[cfg(unix)]
fn wait_closed(cx: &mut TestAppContext, finished: &[async_channel::Receiver<()>]) {
    for _ in 0..2000 {
        if finished.iter().all(async_channel::Receiver::is_closed) {
            break;
        }
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(finished.iter().all(async_channel::Receiver::is_closed));
}

#[cfg(unix)]
fn running_server(cx: &mut TestAppContext) -> (TempDir, Port, Value) {
    cx.executor().allow_parking();
    let mut port = free_port();
    let number = port.number();
    let plugin = sidecar_plugin(&[("server.sh", number, &[])]);
    open(cx, &[installed_at(plugin.path())]);
    install_script(cx, "server.sh", "#!/bin/sh\necho run >> runs\nsleep 30\n");
    let started = start(cx, &mut port, "server.sh");
    (plugin, port, started)
}

#[cfg(unix)]
fn listed(cx: &mut TestAppContext) -> kg_domain::Plugin {
    let OpResult::Plugins(plugins) = run(cx, Op::Plugin(PluginOp::List)).expect("plugin list")
    else {
        panic!("not a plugin list");
    };
    plugins
        .into_iter()
        .find(|plugin| plugin.id == PluginId(ID.into()))
        .expect("the plugin")
}

#[test]
fn restart_policy_waits_one_second_then_five_then_gives_up() {
    let base = Instant::now();
    let at = |ms: u64| base + Duration::from_millis(ms);
    assert_eq!(
        restart_policy(&[at(0)], at(0)),
        Restart::After(Duration::from_secs(1))
    );
    assert_eq!(
        restart_policy(&[at(0), at(2_000)], at(2_000)),
        Restart::After(Duration::from_secs(5))
    );
    assert_eq!(
        restart_policy(&[at(0), at(2_000), at(8_000)], at(8_000)),
        Restart::GiveUp
    );
}

#[test]
fn restart_policy_never_gives_up_for_crashes_eleven_minutes_apart() {
    let base = Instant::now();
    let gap = Duration::from_mins(11);
    let times: Vec<Instant> = (0..4).map(|index| base + gap * index).collect();
    for end in 1..=times.len() {
        assert_eq!(
            restart_policy(&times[..end], times[end - 1]),
            Restart::After(Duration::from_secs(1)),
            "crash {end}"
        );
    }
}

#[test]
fn start_checks_refuse_bad_program_port_env_and_busy_port() {
    let data = tempfile::tempdir().unwrap();
    std::fs::write(data.path().join("tool"), "#!/bin/sh\nexit 0\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(
            data.path().join("tool"),
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();
    }
    let mut port = free_port();
    let number = port.number();
    let grant = sidecar_grant("tool", number, &["NAME"]);
    let check = |program: &str, port: u16, pairs: &[(&str, &str)]| {
        plan_start(
            program,
            Vec::new(),
            StartOptions::new(port, env(pairs)),
            &grant,
            data.path(),
        )
        .map(|_| ())
    };
    assert!(check("tool", number, &[]).is_ok());
    assert_eq!(
        check("other", number, &[]).unwrap_err().kind(),
        Some("not-granted")
    );
    assert_eq!(
        check("tool", free_port().number(), &[]).unwrap_err().kind(),
        Some("port-not-declared")
    );
    assert_eq!(
        check("tool", number, &[("OTHER", "1")]).unwrap_err().kind(),
        Some("not-granted")
    );
    assert_eq!(
        check("tool", number, &[("NAME", "a\0b")])
            .unwrap_err()
            .kind(),
        Some("invalid")
    );
    assert!(check("missing", number, &[]).is_err());
    assert_eq!(bind_port(number).unwrap_err().kind(), Some("port-busy"));
    port.release();
    let _listening = listen(number);
}

#[test]
fn bind_port_refuses_a_squatter_on_ipv6_loopback() {
    use std::net::{Ipv6Addr, TcpListener};

    for _ in 0..32 {
        let Ok(v6) = TcpListener::bind((Ipv6Addr::LOCALHOST, 0)) else {
            return;
        };
        let port = v6.local_addr().unwrap().port();
        let Ok(v4) = TcpListener::bind(("127.0.0.1", port)) else {
            continue;
        };
        drop(v4);
        assert_eq!(bind_port(port).unwrap_err().kind(), Some("port-busy"));
        drop(v6);
        return;
    }
    panic!("no port free on 127.0.0.1 for the IPv6 squatter test");
}

#[cfg(unix)]
#[test]
fn sidecar_start_reports_running_and_stop_kills_the_tree() {
    TestAppContext::run(|cx| {
        let (_plugin, mut port, started) = running_server(cx);
        let number = port.number();
        assert_eq!(started["state"], "running");
        assert_eq!(started["reason"], Value::Null);
        assert_eq!(started["program"], "server.sh");
        assert_eq!(started["port"], number);
        let pid = started["pid"].as_u64().expect("pid");
        assert!(super::alive(&pid.to_string()));
        assert_eq!(
            listed(cx).note,
            Some(format!("Keeps server.sh running on port {number}."))
        );
        assert_eq!(
            serde_json::to_value(listed(cx)).unwrap()["note"],
            format!("Keeps server.sh running on port {number}.")
        );
        let kept = cx.read(|cx| {
            cx.global::<PluginHostGlobal>()
                .0
                .read(cx)
                .status()
                .into_iter()
                .find(|status| status.id == PluginId(ID.into()))
                .and_then(|status| status.kept)
        });
        assert_eq!(
            kept.as_deref(),
            Some(format!("Keeps server.sh running on port {number}.").as_str())
        );
        let again = start(cx, &mut port, "server.sh");
        assert_eq!(again["pid"], started["pid"]);
        wait_file(&data_dir(cx).join("runs"));
        let stopped = sidecar_call(cx, "stop", json!([])).unwrap();
        assert_eq!(stopped, Value::Null);
        assert!(super::gone(&pid.to_string()));
        let status = sidecar_call(cx, "status", json!([])).unwrap();
        assert_eq!(status["state"], "stopped");
        assert_eq!(status["reason"], Value::Null);
        assert_eq!(status["pid"], Value::Null);
        assert_eq!(listed(cx).note, None);
        let runs = std::fs::read_to_string(data_dir(cx).join("runs")).unwrap();
        assert_eq!(
            runs.lines().count(),
            1,
            "a repeated start did not spawn again"
        );
    });
}

#[cfg(unix)]
#[test]
fn a_listening_sidecar_returns_its_status_on_a_repeated_start() {
    TestAppContext::run(|cx| {
        let (_plugin, mut port, started) = running_server(cx);
        let number = port.number();
        assert_eq!(started["state"], "running");
        let pid = started["pid"].as_u64().expect("pid");
        assert!(super::alive(&pid.to_string()));
        let _listening = listen(number);
        let again = start(cx, &mut port, "server.sh");
        assert_eq!(again["pid"], started["pid"]);
        assert_eq!(again["seq"], started["seq"]);
        assert_eq!(again["state"], "running");
        let other = sidecar_call(
            cx,
            "start",
            json!(["server.sh", ["--other"], { "port": number }]),
        )
        .unwrap_err();
        assert_eq!(other["kind"], "program-running", "{other}");
        wait_file(&data_dir(cx).join("runs"));
        sidecar_call(cx, "stop", json!([])).unwrap();
        assert!(super::gone(&pid.to_string()));
        let runs = std::fs::read_to_string(data_dir(cx).join("runs")).unwrap();
        assert_eq!(runs.lines().count(), 1);
    });
}

#[cfg(unix)]
#[test]
fn closing_processes_before_the_first_poll_spawns_nothing() {
    TestAppContext::run(|cx| {
        cx.executor().allow_parking();
        let mut port = free_port();
        let number = port.number();
        let plugin = sidecar_plugin(&[("late.sh", number, &[])]);
        open(cx, &[installed_at(plugin.path())]);
        install_script(cx, "late.sh", "#!/bin/sh\ntouch spawned\nsleep 30\n");
        port.release();
        let receive = dispatched(
            cx,
            probe_op("start", json!(["late.sh", [], { "port": number }])),
        );
        let mut launched = false;
        for _ in 0..2000 {
            if let Some(sidecar) = loaded_plugin(cx, |loaded| loaded.sidecar.clone())
                && sidecar.kept().is_some()
            {
                launched = true;
                break;
            }
            if !cx.executor().tick() {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        assert!(launched, "the start reached launch");
        let finished = close_processes(cx);
        let refused = decode(settled(cx, &receive, Duration::ZERO))
            .expect_err("start is refused after processes close");
        assert_eq!(refused["kind"], "unloaded", "{refused}");
        assert!(!data_dir(cx).join("spawned").exists());
        wait_closed(cx, &finished);
    });
}

#[cfg(unix)]
#[test]
fn sidecar_crash_restarts_with_exit_code_tail_and_a_new_pid() {
    TestAppContext::run(|cx| {
        cx.executor().allow_parking();
        let mut port = free_port();
        let number = port.number();
        let plugin = sidecar_plugin(&[("crash.sh", number, &[])]);
        open(cx, &[installed_at(plugin.path())]);
        install_script(
            cx,
            "crash.sh",
            "#!/bin/sh\nn=0\n[ -f runs ] && n=$(cat runs)\necho $((n + 1)) > runs\necho \"run $n\" >&2\nif [ \"$n\" = \"0\" ]; then\n  while [ ! -f crash ]; do sleep 0.01; done\n  exit 3\nfi\nsleep 30\n",
        );
        let started = start(cx, &mut port, "crash.sh");
        assert_eq!(started["state"], "running");
        assert_eq!(
            backoff_deadline(cx),
            None,
            "a running sidecar holds no backoff timer"
        );
        std::fs::write(data_dir(cx).join("crash"), "now").unwrap();
        let first_pid = started["pid"].as_u64().expect("first pid");
        let first_seq = started["seq"].as_u64().expect("first seq");
        let receive = dispatched(cx, probe_op("changed", json!([first_seq])));
        let restarting = decode(settled(cx, &receive, Duration::ZERO)).expect("restarting");
        assert_eq!(restarting["state"], "restarting");
        assert_eq!(restarting["reason"], "crashed");
        assert_eq!(restarting["exitCode"], 3);
        assert!(
            restarting["tail"]
                .as_str()
                .unwrap_or_default()
                .contains("run 0"),
            "{restarting}"
        );
        assert_eq!(restarting["pid"], Value::Null);
        assert!(
            backoff_deadline(cx).is_some(),
            "restarting holds the backoff timer"
        );
        let restart_seq = restarting["seq"].as_u64().expect("restart seq");
        let running =
            sidecar_call_tick(cx, "changed", json!([restart_seq]), Duration::from_secs(1)).unwrap();
        assert_eq!(running["state"], "running");
        let second_pid = running["pid"].as_u64().expect("second pid");
        assert_ne!(second_pid, first_pid);
        assert!(super::alive(&second_pid.to_string()));
        assert_eq!(
            backoff_deadline(cx),
            None,
            "the backoff timer clears once running"
        );
        sidecar_call(cx, "stop", json!([])).unwrap();
        assert!(super::gone(&second_pid.to_string()));
    });
}

#[cfg(unix)]
const ESCAPED_PIPE_HOLDER: &str = r#"python3 -c '
import os, time
os.setsid()
open("held", "w").write(str(os.getpid()))
while not os.path.exists("release"):
    time.sleep(0.01)
' &
  while [ ! -f held ]; do sleep 0.01; done"#;

#[cfg(unix)]
#[test]
fn stopping_around_the_third_fast_crash_resolves_stopped() {
    TestAppContext::run(|cx| {
        cx.executor().allow_parking();
        let mut port = free_port();
        let number = port.number();
        let plugin = sidecar_plugin(&[("third.sh", number, &[])]);
        open(cx, &[installed_at(plugin.path())]);
        install_script(
            cx,
            "third.sh",
            &format!(
                r#"#!/bin/sh
n=0
[ -f runs ] && n=$(cat runs)
echo $((n + 1)) > runs
if [ "$n" = "2" ]; then
  {ESCAPED_PIPE_HOLDER}
fi
while [ ! -f "crash-$((n + 1))" ]; do sleep 0.01; done
exit 2
"#
            ),
        );
        let started = start(cx, &mut port, "third.sh");
        let seq = started["seq"].as_u64().expect("seq");
        std::fs::write(data_dir(cx).join("crash-1"), "go").unwrap();
        let restarting = sidecar_call(cx, "changed", json!([seq])).unwrap();
        assert_eq!(restarting["state"], "restarting");
        let seq = restarting["seq"].as_u64().expect("seq");
        let running =
            sidecar_call_tick(cx, "changed", json!([seq]), Duration::from_secs(1)).unwrap();
        assert_eq!(running["state"], "running");
        let seq = running["seq"].as_u64().expect("seq");
        std::fs::write(data_dir(cx).join("crash-2"), "go").unwrap();
        let restarting = sidecar_call(cx, "changed", json!([seq])).unwrap();
        assert_eq!(restarting["state"], "restarting");
        let seq = restarting["seq"].as_u64().expect("seq");
        let third = sidecar_call_tick(cx, "changed", json!([seq]), Duration::from_secs(1)).unwrap();
        assert_eq!(third["state"], "running");
        let held = wait_file(&data_dir(cx).join("held"));
        assert!(!held.trim().is_empty());
        std::fs::write(data_dir(cx).join("crash-3"), "go").unwrap();
        let third_pid = third["pid"].as_u64().expect("third pid").to_string();
        let deadline = Instant::now() + Duration::from_secs(5);
        while super::alive(&third_pid) && Instant::now() < deadline {
            cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!super::alive(&third_pid), "the third run must exit");
        for _ in 0..20 {
            cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(5));
        }
        let module = crate::sidecar::module(&loaded_sidecar(cx));
        let stop = module
            .begin("stop", &HostArguments::new(std::iter::empty()))
            .unwrap();
        let (sender, receiver) = async_channel::bounded(1);
        cx.foreground_executor()
            .spawn(async move {
                let _ = sender.send(stop.await).await;
            })
            .detach();
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
        std::fs::write(data_dir(cx).join("release"), "go").unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let outcome = loop {
            cx.run_until_parked();
            if let Ok(result) = receiver.try_recv() {
                break result;
            }
            assert!(
                Instant::now() < deadline,
                "stop() did not resolve after the third crash"
            );
            std::thread::sleep(Duration::from_millis(5));
        };
        outcome.expect("stop succeeds");
        let status = sidecar_call(cx, "status", json!([])).unwrap();
        assert_eq!(status["state"], "stopped");
        assert_eq!(status["pid"], Value::Null);
    });
}

#[cfg(unix)]
#[test]
fn three_fast_crashes_fail_and_stop_spawning() {
    TestAppContext::run(|cx| {
        cx.executor().allow_parking();
        let mut port = free_port();
        let number = port.number();
        let plugin = sidecar_plugin(&[("fail.sh", number, &[])]);
        open(cx, &[installed_at(plugin.path())]);
        install_script(
            cx,
            "fail.sh",
            "#!/bin/sh\nn=0\n[ -f runs ] && n=$(wc -l < runs)\necho run >> runs\necho boom >&2\nwhile [ ! -f \"crash-$((n + 1))\" ]; do sleep 0.01; done\nexit 2\n",
        );
        let mut current = start(cx, &mut port, "fail.sh");
        for run in 1..=2 {
            let seq = current["seq"].as_u64().expect("seq");
            std::fs::write(data_dir(cx).join(format!("crash-{run}")), "go").unwrap();
            current = sidecar_call(cx, "changed", json!([seq])).expect("restarting");
            assert_eq!(current["state"], "restarting");
            assert_eq!(current["reason"], "crashed");
            assert_eq!(current["exitCode"], 2);
            let seq = current["seq"].as_u64().expect("seq");
            current =
                sidecar_call_tick(cx, "changed", json!([seq]), Duration::from_secs(1)).unwrap();
            assert_eq!(current["state"], "running");
        }
        let seq = current["seq"].as_u64().expect("seq");
        std::fs::write(data_dir(cx).join("crash-3"), "go").unwrap();
        let failed = sidecar_call(cx, "changed", json!([seq])).expect("failed");
        assert_eq!(failed["state"], "failed");
        assert_eq!(failed["reason"], "crashed");
        assert_eq!(failed["exitCode"], 2);
        assert!(failed["tail"].as_str().unwrap_or_default().contains("boom"));
        let runs = data_dir(cx).join("runs");
        assert_eq!(std::fs::read_to_string(&runs).unwrap().lines().count(), 3);
        cx.executor().advance_clock(Duration::from_secs(10));
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(std::fs::read_to_string(&runs).unwrap().lines().count(), 3);
        let status = sidecar_call(cx, "status", json!([])).unwrap();
        assert_eq!(status["state"], "failed");
        let row = listed(cx);
        assert_eq!(
            row.error.as_deref(),
            Some(
                "fail.sh stopped 3 times in 10 minutes. Turn the plugin off and on, or reload it, to try again."
            )
        );
        assert_eq!(row.note, None);
    });
}

#[cfg(unix)]
#[test]
fn a_sidecar_crash_log_hides_a_connection_token() {
    TestAppContext::run(|cx| {
        const TOKEN: &str = "0123456789abcdef0123456789abcdef";
        cx.executor().allow_parking();
        let mut port = free_port();
        let number = port.number();
        let plugin = sidecar_plugin(&[("token.sh", number, &[])]);
        open(cx, &[installed_at(plugin.path())]);
        install_script(
            cx,
            "token.sh",
            &format!(
                "#!/bin/sh\necho \"Web UI available at http://127.0.0.1:{number}?tkn={TOKEN}\" >&2\nwhile [ ! -f crash ]; do sleep 0.01; done\nexit 3\n"
            ),
        );
        let started = start(cx, &mut port, "token.sh");
        let seq = started["seq"].as_u64().expect("seq");
        std::fs::write(data_dir(cx).join("crash"), "now").unwrap();
        let restarting = sidecar_call(cx, "changed", json!([seq])).expect("restarting");
        assert_eq!(restarting["state"], "restarting");
        let OpResult::Logs { text, .. } = run(
            cx,
            Op::Plugin(PluginOp::Logs {
                id: PluginId(ID.into()),
                follow: false,
                after: None,
            }),
        )
        .unwrap() else {
            panic!("logs");
        };
        assert!(text.contains("token.sh exited with code 3"), "{text}");
        assert!(!text.contains(TOKEN), "{text}");
        assert!(text.contains("tkn=***"), "{text}");
        sidecar_call(cx, "stop", json!([])).unwrap();
    });
}

#[cfg(unix)]
fn tree_sidecar(cx: &mut TestAppContext) -> (TempDir, String, String) {
    cx.executor().allow_parking();
    let mut port = free_port();
    let number = port.number();
    let plugin = sidecar_plugin(&[("tree.sh", number, &[])]);
    open(cx, &[installed_at(plugin.path())]);
    install_script(
        cx,
        "tree.sh",
        "#!/bin/sh\nsleep 1000 &\necho $! > grandchild.pid\nsleep 1000\n",
    );
    let started = start(cx, &mut port, "tree.sh");
    let parent = started["pid"].as_u64().expect("pid").to_string();
    let grandchild = wait_file(&data_dir(cx).join("grandchild.pid"));
    (plugin, parent, grandchild.trim().to_owned())
}

#[cfg(unix)]
#[test]
fn closing_processes_kills_the_sidecar_tree_and_closes_finished() {
    TestAppContext::run(|cx| {
        let (_plugin, parent, grandchild) = tree_sidecar(cx);
        assert!(super::alive(&parent));
        assert!(super::alive(&grandchild));
        let finished = close_processes(cx);
        assert!(!finished.is_empty());
        wait_closed(cx, &finished);
        assert!(super::gone(&parent));
        assert!(super::gone(&grandchild));
    });
}

#[cfg(unix)]
fn wait_dead(cx: &mut TestAppContext, pids: &[&str]) {
    for _ in 0..2000 {
        cx.run_until_parked();
        if pids.iter().all(|pid| !super::alive(pid)) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    for pid in pids {
        assert!(super::gone(pid), "{pid} outlived its plugin");
    }
}

#[cfg(unix)]
#[test]
fn disabling_the_plugin_kills_its_sidecar_tree() {
    TestAppContext::run(|cx| {
        let (_plugin, parent, grandchild) = tree_sidecar(cx);
        run(cx, Op::Plugin(plugin_disable(ID))).unwrap();
        wait_dead(cx, &[&parent, &grandchild]);
    });
}

#[cfg(unix)]
#[test]
fn quitting_the_app_kills_a_running_sidecar_tree() {
    TestAppContext::run(|cx| {
        let (_plugin, parent, grandchild) = tree_sidecar(cx);
        cx.quit();
        wait_dead(cx, &[&parent, &grandchild]);
    });
}

#[cfg(unix)]
#[test]
fn stop_programs_kills_a_running_sidecar() {
    TestAppContext::run(|cx| {
        cx.executor().allow_parking();
        let mut port = free_port();
        let number = port.number();
        let plugin = sidecar_plugin(&[("quit.sh", number, &[])]);
        open(cx, &[installed_at(plugin.path())]);
        install_script(cx, "quit.sh", "#!/bin/sh\nsleep 30\n");
        let started = start(cx, &mut port, "quit.sh");
        let pid = started["pid"].as_u64().expect("pid").to_string();
        assert!(super::alive(&pid));
        let wait = cx.update(|cx| {
            let host = cx.global::<PluginHostGlobal>().0.clone();
            host.update(cx, |host, _| host.stop_programs())
        });
        cx.foreground_executor().block_test(wait);
        assert!(super::gone(&pid));
    });
}

#[cfg(unix)]
#[test]
fn a_normal_exit_is_reported_even_when_a_descendant_keeps_the_pipes_open() {
    TestAppContext::run(|cx| {
        cx.executor().allow_parking();
        let mut port = free_port();
        let number = port.number();
        let plugin = sidecar_plugin(&[("holder.sh", number, &[])]);
        open(cx, &[installed_at(plugin.path())]);
        install_script(
            cx,
            "holder.sh",
            &format!(
                r"#!/bin/sh
if [ ! -f runs ]; then
  echo run > runs
  {ESCAPED_PIPE_HOLDER}
  echo ready
  exit 0
fi
sleep 30
"
            ),
        );
        let started = start(cx, &mut port, "holder.sh");
        assert_eq!(started["state"], "running");
        let seq = started["seq"].as_u64().expect("seq");
        let receive = dispatched(cx, probe_op("changed", json!([seq])));
        let restarting = decode(settled(cx, &receive, Duration::ZERO)).expect("restarting");
        assert_eq!(restarting["state"], "restarting");
        assert_eq!(restarting["reason"], "crashed");
        assert_eq!(restarting["exitCode"], 0);
        let tail = restarting["tail"].as_str().unwrap_or_default();
        assert!(tail.contains("ready"), "{restarting}");
        std::fs::write(data_dir(cx).join("release"), "go").unwrap();
        sidecar_call(cx, "stop", json!([])).unwrap();
        let held = wait_file(&data_dir(cx).join("held"));
        let held = held.trim().to_owned();
        assert!(super::gone(&held));
    });
}

#[cfg(unix)]
#[test]
fn closing_processes_while_restarting_spawns_nothing_after() {
    TestAppContext::run(|cx| {
        cx.executor().allow_parking();
        let mut port = free_port();
        let number = port.number();
        let plugin = sidecar_plugin(&[("restart.sh", number, &[])]);
        open(cx, &[installed_at(plugin.path())]);
        install_script(cx, "restart.sh", "#!/bin/sh\necho run >> runs\nexit 5\n");
        let started = start(cx, &mut port, "restart.sh");
        let seq = started["seq"].as_u64().expect("seq");
        let restarting = sidecar_call(cx, "changed", json!([seq])).expect("restarting");
        assert_eq!(restarting["state"], "restarting");
        let finished = close_processes(cx);
        let closed_at = Instant::now();
        wait_closed(cx, &finished);
        assert!(closed_at.elapsed() < Duration::from_secs(2));
        cx.executor().advance_clock(Duration::from_secs(10));
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(50));
        let runs = data_dir(cx).join("runs");
        assert_eq!(std::fs::read_to_string(&runs).unwrap().lines().count(), 1);
    });
}

#[cfg(unix)]
#[test]
fn a_busy_port_refuses_start_and_spawns_nothing() {
    TestAppContext::run(|cx| {
        cx.executor().allow_parking();
        let mut port = free_port();
        let number = port.number();
        let plugin = sidecar_plugin(&[("busy.sh", number, &[])]);
        open(cx, &[installed_at(plugin.path())]);
        install_script(cx, "busy.sh", "#!/bin/sh\necho spawned > spawned\nexit 0\n");
        let refused =
            sidecar_call(cx, "start", json!(["busy.sh", [], { "port": number }])).unwrap_err();
        assert_eq!(refused["kind"], "port-busy", "{refused}");
        assert_eq!(sidecar_call(cx, "status", json!([])).unwrap(), Value::Null);
        assert!(!data_dir(cx).join("spawned").exists());
        port.release();
    });
}

#[cfg(unix)]
#[test]
fn a_bind_failure_during_restart_reports_port_busy_reason() {
    TestAppContext::run(|cx| {
        cx.executor().allow_parking();
        let mut port = free_port();
        let number = port.number();
        let plugin = sidecar_plugin(&[("busy-restart.sh", number, &[])]);
        open(cx, &[installed_at(plugin.path())]);
        install_script(cx, "busy-restart.sh", "#!/bin/sh\necho first >&2\nexit 3\n");
        let started = start(cx, &mut port, "busy-restart.sh");
        let seq = started["seq"].as_u64().expect("seq");
        let crashed = sidecar_call(cx, "changed", json!([seq])).expect("restarting");
        assert_eq!(crashed["state"], "restarting");
        let listener = listen(number);
        let seq = crashed["seq"].as_u64().expect("seq");
        let busy = sidecar_call_tick(cx, "changed", json!([seq]), Duration::from_secs(1)).unwrap();
        assert_eq!(busy["state"], "restarting");
        assert_eq!(busy["reason"], "port-busy");
        assert_eq!(busy["exitCode"], Value::Null);
        assert_eq!(busy["tail"], "");
        drop(listener);
        sidecar_call(cx, "stop", json!([])).unwrap();
        let status = sidecar_call(cx, "status", json!([])).unwrap();
        assert_eq!(status["state"], "stopped");
        assert_eq!(status["reason"], Value::Null);
    });
}

#[cfg(unix)]
#[test]
fn start_refuses_undeclared_port_ungranted_program_and_second_program_by_kind() {
    TestAppContext::run(|cx| {
        cx.executor().allow_parking();
        let (mut p1, mut p2) = (free_port(), free_port());
        let (n1, n2) = (p1.number(), p2.number());
        let plugin = sidecar_plugin(&[("one.sh", n1, &[]), ("two.sh", n2, &[])]);
        open(cx, &[installed_at(plugin.path())]);
        install_script(cx, "one.sh", "#!/bin/sh\ntouch ran-one\nsleep 30\n");
        install_script(cx, "two.sh", "#!/bin/sh\ntouch ran-two\nsleep 30\n");
        start(cx, &mut p1, "one.sh");
        let undeclared =
            sidecar_call(cx, "start", json!(["one.sh", [], { "port": n2 }])).unwrap_err();
        assert_eq!(undeclared["kind"], "port-not-declared", "{undeclared}");
        let ungranted =
            sidecar_call(cx, "start", json!(["ghost.sh", [], { "port": n1 }])).unwrap_err();
        assert_eq!(ungranted["kind"], "not-granted", "{ungranted}");
        let second = sidecar_call(cx, "start", json!(["two.sh", [], { "port": n2 }])).unwrap_err();
        assert_eq!(second["kind"], "program-running", "{second}");
        assert!(!data_dir(cx).join("ran-two").exists());
        let ungranted_env = sidecar_call(
            cx,
            "start",
            json!(["one.sh", [], { "port": n1, "env": { "NOPE": "1" } }]),
        )
        .unwrap_err();
        assert_eq!(ungranted_env["kind"], "not-granted", "{ungranted_env}");
        sidecar_call(cx, "stop", json!([])).unwrap();
        let two = start(cx, &mut p2, "two.sh");
        assert_eq!(two["state"], "running");
        sidecar_call(cx, "stop", json!([])).unwrap();
    });
}

#[cfg(unix)]
#[test]
fn sidecar_env_drops_host_names_and_tokens() {
    TestAppContext::run(|cx| {
        cx.executor().allow_parking();
        let mut port = free_port();
        let number = port.number();
        let plugin = sidecar_plugin(&[("env.sh", number, &["ALLOWED"])]);
        open(cx, &[installed_at(plugin.path())]);
        install_script(cx, "env.sh", "#!/bin/sh\nenv\nexit 0\n");
        let started =
            start_with(cx, &mut port, "env.sh", Some(json!({ "ALLOWED": "yes" }))).unwrap();
        let seq = started["seq"].as_u64().expect("seq");
        let restarting = sidecar_call(cx, "changed", json!([seq])).expect("restarting");
        let tail = restarting["tail"].as_str().unwrap_or_default();
        assert!(tail.contains("ALLOWED=yes"), "{tail}");
        for name in ["GH_TOKEN=", "SSH_AUTH_SOCK=", "KG_", "KAGAN_"] {
            assert!(!tail.contains(name), "{name} leaked: {tail}");
        }
        sidecar_call(cx, "stop", json!([])).unwrap();
    });
}

#[cfg(unix)]
#[test]
fn changed_returns_the_newest_state_after_skipped_changes() {
    TestAppContext::run(|cx| {
        cx.executor().allow_parking();
        let mut port = free_port();
        let number = port.number();
        let plugin = sidecar_plugin(&[("skip.sh", number, &[])]);
        open(cx, &[installed_at(plugin.path())]);
        install_script(
            cx,
            "skip.sh",
            "#!/bin/sh\nn=0\n[ -f runs ] && n=$(cat runs)\necho $((n + 1)) > runs\nif [ \"$n\" = \"0\" ]; then exit 1; fi\nsleep 30\n",
        );
        let started = start(cx, &mut port, "skip.sh");
        let old_seq = started["seq"].as_u64().expect("seq");
        let runs = data_dir(cx).join("runs");
        let mut latest = started;
        for _ in 0..2000 {
            cx.executor().advance_clock(Duration::from_millis(50));
            cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(5));
            if std::fs::read_to_string(&runs).is_ok_and(|text| text.trim() == "2") {
                let status = sidecar_call(cx, "status", json!([])).unwrap();
                if status["state"] == "running" {
                    latest = status;
                    break;
                }
            }
        }
        assert_eq!(latest["state"], "running");
        assert!(latest["seq"].as_u64().unwrap() >= old_seq + 2, "{latest}");
        let changed = sidecar_call(cx, "changed", json!([old_seq])).unwrap();
        assert_eq!(changed["seq"], latest["seq"]);
        assert_eq!(changed["state"], "running");
        sidecar_call(cx, "stop", json!([])).unwrap();
    });
}

#[cfg(unix)]
#[test]
fn changed_rejects_when_the_plugin_unloads() {
    TestAppContext::run(|cx| {
        cx.executor().allow_parking();
        let mut port = free_port();
        let number = port.number();
        let plugin = sidecar_plugin(&[("wait.sh", number, &[])]);
        open(cx, &[installed_at(plugin.path())]);
        install_script(cx, "wait.sh", "#!/bin/sh\nsleep 30\n");
        let started = start(cx, &mut port, "wait.sh");
        let seq = started["seq"].as_u64().expect("seq");
        let sidecar = loaded_sidecar(cx);
        let task = cx
            .foreground_executor()
            .spawn(async move { sidecar.changed_after(seq).await });
        cx.run_until_parked();
        run(cx, Op::Plugin(super::plugin_disable(ID))).unwrap();
        let error = cx.foreground_executor().block_test(task).unwrap_err();
        assert_eq!(error.kind(), Some("unloaded"));
        assert!(error.to_string().contains("the plugin was unloaded"));
    });
}

#[cfg(windows)]
#[test]
fn windows_sidecar_starts_a_cmd_and_kills_it() {
    TestAppContext::run(|cx| {
        cx.executor().allow_parking();
        let mut port = free_port();
        let number = port.number();
        let plugin = sidecar_plugin(&[("server.cmd", number, &[])]);
        open(cx, &[installed_at(plugin.path())]);
        install_script(cx, "server.cmd", "@echo off\r\nping -t 127.0.0.1 > nul\r\n");
        let started = start(cx, &mut port, "server.cmd");
        assert_eq!(started["state"], "running");
        let pid = started["pid"].as_u64().expect("pid");
        sidecar_call(cx, "stop", json!([])).unwrap();
        let stopped = sidecar_call(cx, "status", json!([])).unwrap();
        assert_eq!(stopped["state"], "stopped");
        let output = std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH"])
            .output();
        assert!(output.is_ok_and(|output| {
            !String::from_utf8_lossy(&output.stdout).contains(&pid.to_string())
        }));
    });
}

#[cfg(unix)]
#[test]
fn quitting_during_a_load_kills_the_sidecar_it_started() {
    use std::os::unix::fs::PermissionsExt as _;

    struct Kill(String);
    impl Drop for Kill {
        fn drop(&mut self) {
            let _ = std::process::Command::new("kill")
                .args(["-9", &self.0])
                .stderr(std::process::Stdio::null())
                .status();
        }
    }

    let mut port = free_port();
    let number = port.number();
    let script = format!(
        r#"
import * as sidecar from "kagan/sidecar";
sidecar.start("tree.sh", [], {{ port: {number} }}).catch(() => {{}});
const end = Date.now() + 2500; while (Date.now() < end) {{}}
"#
    );
    let dir = real_script_plugin(
        "dev.test.quit",
        &json!({ "powers": {
            "fetch": [{ "host": format!("http://127.0.0.1:{number}"), "methods": ["GET"] }],
            "sidecar": [{ "program": "tree.sh", "ports": [number], "allowEnv": [] }] } }),
        &script,
    );
    let live = real_host(&[installed_at(dir.path())]);
    let id = PluginId("dev.test.quit".into());
    let data = live.host.read(&()).plugin_data(&id);
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(
        data.join("tree.sh"),
        "#!/bin/sh\necho $$ > pid\nexec sleep 60\n",
    )
    .unwrap();
    std::fs::set_permissions(data.join("tree.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
    port.release();
    let load = live.host.update(&mut (), |host, cx| host.load(&id, cx));
    let deadline = Instant::now() + Duration::from_secs(5);
    let pid = loop {
        if let Ok(text) = std::fs::read_to_string(data.join("pid"))
            && !text.trim().is_empty()
        {
            break text.trim().to_owned();
        }
        assert!(Instant::now() < deadline, "the sidecar never wrote its pid");
        std::thread::sleep(Duration::from_millis(10));
    };
    let _kill = Kill(pid.clone());
    futures::executor::block_on(live.host.quit());
    let deadline = Instant::now() + Duration::from_millis(500);
    while super::alive(&pid) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    let alive_after_quit = super::alive(&pid);
    drop(load);
    let reloaded = live.host.update(&mut (), |host, cx| host.load(&id, cx));
    assert!(
        futures::executor::block_on(reloaded).is_err(),
        "a load was accepted after quit"
    );
    assert!(!alive_after_quit, "sidecar {pid} outlived quit during load");
}
