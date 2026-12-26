use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use crate::Process;
#[cfg(unix)]
use crate::{kill_tree, pid_of};

#[cfg(unix)]
#[test]
fn pids_that_are_not_ours_are_refused() {
    assert!(pid_of(0).is_none());
    assert!(pid_of(1).is_none());
    assert!(pid_of(u32::MAX).is_none());
    assert!(pid_of(2).is_some());
}

#[cfg(unix)]
#[test]
fn killing_a_tree_walks_every_process_and_spares_the_rest() {
    let mut running = std::process::Command::new("sleep")
        .arg("30")
        .spawn()
        .unwrap();
    kill_tree(running.id());
    assert!(
        running.try_wait().unwrap().is_none(),
        "the sleep leads no sid of its own"
    );
    running.kill().unwrap();
    running.wait().unwrap();
}

#[cfg(unix)]
#[test]
fn wait_within_kills_background_children_before_reaping() -> std::io::Result<()> {
    let path = TempPath::new("wait-before-reap");
    let mut command = std::process::Command::new("sh");
    command
        .args(["-c", "sleep 30 & echo $! > \"$1\"", "sh"])
        .arg(&path.0);
    let mut process = Process::spawn(command, Stdio::null(), Stdio::null(), Stdio::null())?;
    let status = process
        .wait_within(Duration::from_secs(5), || false)?
        .expect("the leader exits at once");
    assert!(status.success());
    let child = read_pid(&path.0)?;
    let _reap = Reap(child);
    let deadline = Instant::now() + Duration::from_secs(2);
    while alive(child) {
        if Instant::now() >= deadline {
            return Err(std::io::Error::other(
                "a background child survived wait_within",
            ));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn has_exited_leaves_the_exit_status_reapable() -> std::io::Result<()> {
    let command = {
        let mut command = std::process::Command::new("sh");
        command.args(["-c", "exit 7"]);
        command
    };
    let mut process = Process::spawn(command, Stdio::null(), Stdio::null(), Stdio::null())?;
    let deadline = Instant::now() + Duration::from_secs(5);
    while !process.has_exited()? {
        if Instant::now() >= deadline {
            return Err(std::io::Error::other("the child did not exit"));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let status = process
        .child()
        .try_status()?
        .expect("the zombie is still reapable");
    assert_eq!(status.code(), Some(7));
    Ok(())
}

#[cfg(unix)]
#[test]
fn killing_a_tree_ends_a_background_job_of_its_leader() -> std::io::Result<()> {
    use std::os::unix::process::CommandExt as _;
    let path = TempPath::new("tree-leader");
    let mut command = tree_command(&path.0);
    // SAFETY: setsid touches no memory of ours; it only makes the child the leader of its own group.
    unsafe {
        command.pre_exec(|| {
            rustix::process::setsid()
                .map(drop)
                .map_err(std::io::Error::from)
        });
    }
    let mut leader = command.spawn()?;
    let pid = read_pid(&path.0)?;
    let _reap = Reap(pid);
    if !alive(pid) {
        return Err(std::io::Error::other("background job was not alive"));
    }
    kill_tree(leader.id());
    let deadline = Instant::now() + Duration::from_secs(2);
    while alive(pid) {
        if Instant::now() >= deadline {
            return Err(std::io::Error::other(format!(
                "background job {pid} survived kill_tree"
            )));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    leader.wait()?;
    Ok(())
}

#[cfg(unix)]
#[test]
fn killing_a_tree_ends_a_grandchild_that_called_setsid() -> std::io::Result<()> {
    let path = TempPath::new("tree-setsid");
    let script = "my $child = fork();\n\
         if ($child == 0) {\n\
             POSIX::setsid() > 0 or die $!;\n\
             open my $file, q(>), $ARGV[0] or die $!;\n\
             print $file $$;\n\
             close $file;\n\
             sleep 300;\n\
         }\n\
         sleep 300;\n";
    let (mut leader, pid, _reap) = spawn_setsid_perl(script, &path.0)?;
    kill_tree(leader.id());
    wait_gone(pid, "setsid grandchild")?;
    leader.wait()?;
    Ok(())
}

#[cfg(unix)]
fn spawn_setsid_perl(
    script: &str,
    argument: &Path,
) -> std::io::Result<(std::process::Child, u32, Reap)> {
    use std::os::unix::process::CommandExt as _;
    let mut command = std::process::Command::new("perl");
    command.args(["-MPOSIX=setsid", "-e", script]);
    command.arg(argument);
    // SAFETY: setsid touches no memory of ours; it makes perl the leader of its own session.
    unsafe {
        command.pre_exec(|| {
            rustix::process::setsid()
                .map(drop)
                .map_err(std::io::Error::from)
        });
    }
    let leader = command.spawn()?;
    let pid = read_pid(argument)?;
    let reap = Reap(pid);
    if !alive(pid) {
        return Err(std::io::Error::other("setsid descendant was not alive"));
    }
    Ok((leader, pid, reap))
}

#[cfg(unix)]
fn wait_gone(pid: u32, label: &str) -> std::io::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(2);
    while alive(pid) {
        if Instant::now() >= deadline {
            return Err(std::io::Error::other(format!(
                "{label} {pid} survived kill_tree"
            )));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn killing_a_tree_ends_a_setsid_descendant_under_an_exited_session_child() -> std::io::Result<()> {
    let path = TempPath::new("tree-exited-child-setsid");
    let script = "pipe(my $read, $write) or die $!;\n\
         my $b = fork();\n\
         if ($b == 0) {\n\
             my $c = fork();\n\
             exit 0 if $c > 0;\n\
             close $write;\n\
             sysread($read, my $wake, 1);\n\
             my $d = fork();\n\
             if ($d == 0) {\n\
                 POSIX::setsid() > 0 or die $!;\n\
                 open my $file, q(>), $ARGV[0] or die $!;\n\
                 print $file $$;\n\
                 close $file;\n\
                 sleep 300;\n\
             }\n\
             sleep 300;\n\
         }\n\
         waitpid($b, 0);\n\
         close $read;\n\
         syswrite($write, q(x));\n\
         sleep 300;\n";
    let (mut leader, pid, _reap) = spawn_setsid_perl(script, &path.0)?;
    kill_tree(leader.id());
    wait_gone(pid, "orphaned setsid descendant")?;
    leader.wait()?;
    Ok(())
}

#[cfg(unix)]
#[test]
fn killing_the_leader_ends_the_process() -> std::io::Result<()> {
    let mut child = std::process::Command::new("sleep").arg("30").spawn()?;
    crate::kill_leader(child.id());
    let deadline = Instant::now() + Duration::from_secs(5);
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            return Err(std::io::Error::other("the leader survived kill_leader"));
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(!status.success());
    Ok(())
}

#[test]
fn spawn_keeps_the_stdio_the_caller_set() -> std::io::Result<()> {
    let path = TempPath::new("stdio");
    let mut process = Process::spawn(
        echo_hello(),
        Stdio::null(),
        std::fs::File::create(&path.0)?.into(),
        Stdio::null(),
    )?;
    let status = wait(&mut process)?;
    if !status.success() {
        return Err(std::io::Error::other(format!("echo exited {status}")));
    }
    let mut output = String::new();
    std::fs::File::open(&path.0)?.read_to_string(&mut output)?;
    if !output.contains("hello") {
        return Err(std::io::Error::other(format!("stdout file was {output:?}")));
    }
    Ok(())
}

#[test]
fn killing_the_process_kills_a_background_grandchild() -> std::io::Result<()> {
    let (path, mut process) = spawn_tree("grandchild")?;
    let pid = read_pid(&path.0)?;
    let _reap = Reap(pid);
    if !alive(pid) {
        return Err(std::io::Error::other("grandchild was not alive"));
    }
    process.kill();
    let deadline = Instant::now() + Duration::from_secs(2);
    while alive(pid) {
        if Instant::now() >= deadline {
            return Err(std::io::Error::other(format!(
                "grandchild {pid} survived kill"
            )));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

#[test]
fn waiting_past_the_limit_kills_the_child() -> std::io::Result<()> {
    let mut process = Process::spawn(long_command(), Stdio::null(), Stdio::null(), Stdio::null())?;
    assert!(
        process
            .wait_within(Duration::from_millis(50), || false)?
            .is_none()
    );
    assert!(!wait(&mut process)?.success());
    Ok(())
}

#[cfg(unix)]
fn long_command() -> std::process::Command {
    let mut command = std::process::Command::new("sh");
    command.args(["-c", "sleep 30"]);
    command
}

#[cfg(windows)]
fn long_command() -> std::process::Command {
    let mut command = std::process::Command::new("cmd");
    command.args(["/C", "ping -n 30 127.0.0.1 >NUL"]);
    command
}

#[cfg(unix)]
fn echo_hello() -> std::process::Command {
    let mut command = std::process::Command::new("sh");
    command.args(["-c", "printf hello"]);
    command
}

#[cfg(windows)]
fn echo_hello() -> std::process::Command {
    let mut command = std::process::Command::new("cmd");
    command.args(["/C", "echo hello"]);
    command
}

fn spawn_tree(name: &str) -> std::io::Result<(TempPath, Process)> {
    let path = TempPath::new(name);
    let process = Process::spawn(
        tree_command(&path.0),
        Stdio::null(),
        Stdio::null(),
        Stdio::null(),
    )?;
    Ok((path, process))
}

#[cfg(unix)]
fn tree_command(pid_file: &Path) -> std::process::Command {
    let mut command = std::process::Command::new("sh");
    command.args(["-c", "sleep 300 & echo $! > \"$1\"; wait", "sh"]);
    command.arg(pid_file);
    command
}

// `WScript.Shell.Exec` inherits the parent's job. A second PowerShell does not
// finish starting on a busy Windows runner before the pid file is due.
#[cfg(windows)]
fn tree_command(pid_file: &Path) -> std::process::Command {
    let script = pid_file.with_extension("js");
    std::fs::write(
        &script,
        "var child = new ActiveXObject('WScript.Shell').Exec('ping.exe -n 300 127.0.0.1');\
         var file = new ActiveXObject('Scripting.FileSystemObject').CreateTextFile(WScript.Arguments(0), true);\
         file.Write(child.ProcessID);\
         file.Close();\
         while (child.Status == 0) WScript.Sleep(200);\n",
    )
    .unwrap();
    let mut command = std::process::Command::new("cscript.exe");
    command.args(["//Nologo", "//E:jscript"]);
    command.arg(&script);
    command.arg(pid_file);
    command
}

fn wait(process: &mut Process) -> std::io::Result<std::process::ExitStatus> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(status) = process.child().try_status()? {
            return Ok(status);
        }
        if Instant::now() >= deadline {
            return Err(std::io::Error::other("child did not exit"));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn read_pid(path: &Path) -> std::io::Result<u32> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(text) = std::fs::read_to_string(path)
            && let Ok(pid) = text.trim().parse::<u32>()
            && pid > 0
        {
            return Ok(pid);
        }
        if Instant::now() >= deadline {
            return Err(std::io::Error::other("grandchild did not report its pid"));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    }
    #[cfg(windows)]
    {
        std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH"])
            .output()
            .is_ok_and(|output| {
                String::from_utf8_lossy(&output.stdout)
                    .split_whitespace()
                    .any(|word| word == pid.to_string())
            })
    }
}

struct TempPath(PathBuf);

impl TempPath {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "kg-process-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |duration| duration.as_nanos())
        ));
        Self(path)
    }
}

impl Drop for TempPath {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        let _ = std::fs::remove_file(self.0.with_extension("js"));
    }
}

struct Reap(u32);

impl Drop for Reap {
    fn drop(&mut self) {
        if !alive(self.0) {
            return;
        }
        #[cfg(unix)]
        {
            let _ = std::process::Command::new("kill")
                .args(["-9", &self.0.to_string()])
                .status();
        }
        #[cfg(windows)]
        {
            let _ = std::process::Command::new("taskkill")
                .args(["/F", "/PID", &self.0.to_string()])
                .status();
        }
    }
}

#[test]
fn dropping_the_process_kills_a_background_grandchild() -> std::io::Result<()> {
    let (path, process) = spawn_tree("drop-grandchild")?;
    let pid = read_pid(&path.0)?;
    let _reap = Reap(pid);
    drop(process);
    let deadline = Instant::now() + Duration::from_secs(2);
    while alive(pid) {
        if Instant::now() >= deadline {
            return Err(std::io::Error::other(format!(
                "grandchild {pid} survived drop"
            )));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn capture_closes_descendant_output_after_the_parent_exits() -> std::io::Result<()> {
    let path = TempPath::new("capture-grandchild");
    let mut command = std::process::Command::new("sh");
    command.args([
        "-c",
        "sleep 3 & echo $! > \"$1\"; printf out; printf err >&2; exit 7",
        "sh",
    ]);
    command.arg(&path.0);
    let started = Instant::now();
    let output = crate::capture(command, Duration::from_secs(1), || false)?;
    let pid = read_pid(&path.0)?;
    let _reap = Reap(pid);
    assert!(started.elapsed() < Duration::from_secs(2));
    assert_eq!(output.code, 7);
    assert_eq!(output.stdout, b"out");
    assert_eq!(output.stderr, "err");
    let deadline = Instant::now() + Duration::from_secs(2);
    while alive(pid) {
        assert!(Instant::now() < deadline, "captured descendant survived");
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

#[test]
fn capture_timeout_kills_the_entire_tree() -> std::io::Result<()> {
    let path = TempPath::new("capture-timeout");
    // `cscript` can take well over fifteen seconds to start and write its pid on a busy Windows
    // runner (CI showed it), and the pid must exist before the capture times out. The tree never
    // exits, so the capture still has to time out.
    #[cfg(windows)]
    let limit = Duration::from_secs(60);
    #[cfg(not(windows))]
    let limit = Duration::from_secs(1);
    let error = crate::capture(tree_command(&path.0), limit, || false)
        .expect_err("the tree waits for its child");
    let pid = read_pid(&path.0)?;
    let _reap = Reap(pid);
    assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
    let deadline = Instant::now() + Duration::from_secs(2);
    while alive(pid) {
        assert!(Instant::now() < deadline, "timed out descendant survived");
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

// Plain `cargo test` skips this; under nextest a missing seal would let a test read the machine.
#[cfg(unix)]
#[test]
fn nextest_runs_every_test_through_the_seal() {
    if std::env::var_os("NEXTEST_RUN_ID").is_none() {
        return;
    }
    for (name, sealed) in [
        ("GIT_CONFIG_NOSYSTEM", "1"),
        ("TZ", "UTC"),
        ("TMPDIR", "/tmp"),
    ] {
        assert_eq!(
            std::env::var(name).as_deref(),
            Ok(sealed),
            "{name}: scripts/test-seal.sh did not run"
        );
    }
}
