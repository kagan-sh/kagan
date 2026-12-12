use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use agent_client_protocol::v1::schema::{EnvVariable, McpServer, McpServerStdio};
use gpui_kit::{AppContext as _, AsyncApp, WeakEntity};
use kg_domain::{Conversation, OpError, ThreadId};

use crate::Workspace;
use crate::host::database::Result;
use crate::thread::agent::{self, Start};
use crate::thread::resolve_acp;
use crate::thread::terminal::utf8_locale;
use crate::workspace::closed;

use super::client::{Launch, Session};

pub(super) async fn launch(
    this: &WeakEntity<Workspace>,
    record: &kg_domain::Thread,
    folder: &Path,
    start: Start,
    resume: Option<Conversation>,
    cx: &mut AsyncApp,
) -> Result<Launch> {
    let environment = crate::host::program::program_environment_of(this, cx);
    let home = crate::host::program::program_home_of(this, cx);
    let mut program = resolve_acp(&record.provider, environment.as_ref(), home.as_deref())
        .map_err(|error| OpError::Invalid(error.to_string()))?;
    mount_worktree_git_dir(&record.provider, folder, &mut program.args);
    if !program.unmapped.is_empty() {
        let text = format!(
            "Some saved program flags are not forwarded in Chat (ACP) mode: {}",
            program.unmapped.join(" ")
        );
        let _ = Workspace::events(
            this,
            record.id.clone(),
            vec![kg_domain::EventKind::Notice {
                severity: kg_domain::NoticeSeverity::Warning,
                text,
            }],
            cx,
        )
        .await;
    }
    let integration = agent::integrate(this, record, folder, start, cx).await?;
    let (cli, socket) = this
        .update(cx, |workspace, _| {
            (workspace.cli.clone(), workspace.socket.clone())
        })
        .map_err(closed)?;
    let mut env = integration.env;
    if let Some(locale) = cx.background_spawn(async { utf8_locale() }).await {
        env.push(("LANG".into(), locale.into()));
    }
    Ok(Launch {
        program: program.path,
        args: program.args,
        cwd: folder.to_owned(),
        env,
        session: Session {
            resume,
            servers: mcp_servers(&record.id, &cli, socket.as_deref()),
            note: integration.note,
            plugin: integration.plugin,
            allow_native_subagents: integration.allow_native_subagents,
            forwarded: program.forwarded,
        },
    })
}

fn mcp_servers(id: &ThreadId, cli: &Path, socket: Option<&OsStr>) -> Vec<McpServer> {
    let mut server = McpServerStdio::new("kagan", cli).args(vec![
        "mcp".to_owned(),
        "--thread".to_owned(),
        id.0.clone(),
    ]);
    if let Some(socket) = socket {
        server = server.env(vec![EnvVariable::new(
            "KG_SOCKET",
            socket.to_string_lossy(),
        )]);
    }
    vec![McpServer::Stdio(server)]
}

fn mount_worktree_git_dir(line: &str, folder: &Path, args: &mut Vec<OsString>) {
    let is_agy = kg_domain::split_program(line).is_ok_and(|(name, _)| {
        Path::new(&name)
            .file_stem()
            .is_some_and(|stem| stem == "agy")
    });
    if !is_agy {
        return;
    }
    let Some(common) = worktree_common_dir(folder) else {
        return;
    };
    if has_add_dir(args, &common) {
        return;
    }
    args.push(OsString::from("--add-dir"));
    args.push(common.into_os_string());
}

fn worktree_common_dir(folder: &Path) -> Option<PathBuf> {
    let dotgit = folder.join(".git");
    if dotgit.is_dir() {
        return None;
    }
    let text = std::fs::read_to_string(&dotgit).ok()?;
    let gitdir = text
        .lines()
        .find_map(|line| line.strip_prefix("gitdir: "))?;
    let gitdir = gitdir.trim();
    if gitdir.is_empty() {
        return None;
    }
    let dir = Path::new(gitdir);
    let dir = if dir.is_absolute() {
        dir.to_path_buf()
    } else {
        folder.join(dir)
    };
    let common = std::fs::read_to_string(dir.join("commondir"))
        .ok()
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
        .map(|text| {
            let path = Path::new(&text);
            if path.is_absolute() {
                path.to_path_buf()
            } else {
                dir.join(path)
            }
        })
        .unwrap_or(dir);
    let common = dunce::canonicalize(&common).unwrap_or(common);
    let folder = dunce::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
    if !common.is_dir() || common.starts_with(&folder) {
        return None;
    }
    Some(common)
}

fn has_add_dir(args: &[OsString], dir: &Path) -> bool {
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if arg == "--add-dir" {
            if args.next().is_some_and(|value| Path::new(value) == dir) {
                return true;
            }
        } else if let Some(value) = arg
            .to_str()
            .and_then(|text| text.strip_prefix("--add-dir="))
            && Path::new(value) == dir
        {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo_with_worktree() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let git = root.path().join("repo").join(".git");
        let linked = git.join("worktrees").join("wt");
        std::fs::create_dir_all(&linked).unwrap();
        std::fs::write(linked.join("commondir"), "../..\n").unwrap();
        let folder = root.path().join("wt");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join(".git"),
            format!("gitdir: {}\n", linked.display()),
        )
        .unwrap();
        let common = dunce::canonicalize(&git).unwrap();
        (root, folder, common)
    }

    #[test]
    fn linked_worktree_mounts_its_common_dir() {
        let (_root, folder, common) = repo_with_worktree();
        assert_eq!(worktree_common_dir(&folder), Some(common.clone()));
        let mut args = vec![OsString::from("acp")];
        mount_worktree_git_dir("agy", &folder, &mut args);
        assert_eq!(
            args,
            vec![
                OsString::from("acp"),
                OsString::from("--add-dir"),
                common.into_os_string(),
            ]
        );
    }

    #[test]
    fn plain_repo_needs_no_mount() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("repo");
        std::fs::create_dir_all(folder.join(".git")).unwrap();
        assert_eq!(worktree_common_dir(&folder), None);
        let mut args = vec![OsString::from("acp")];
        mount_worktree_git_dir("agy", &folder, &mut args);
        assert_eq!(args, vec![OsString::from("acp")]);
    }

    #[test]
    fn folder_without_git_needs_no_mount() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(worktree_common_dir(root.path()), None);
        let mut args = vec![OsString::from("acp")];
        mount_worktree_git_dir("agy", root.path(), &mut args);
        assert_eq!(args, vec![OsString::from("acp")]);
    }

    #[test]
    fn other_agents_keep_their_args() {
        let (_root, folder, _common) = repo_with_worktree();
        let mut args = vec![OsString::from("acp")];
        mount_worktree_git_dir("claude --model opus", &folder, &mut args);
        assert_eq!(args, vec![OsString::from("acp")]);
    }

    #[test]
    fn a_personal_add_dir_is_not_repeated() {
        let (_root, folder, common) = repo_with_worktree();
        let mut spaced = vec![OsString::from("acp"), OsString::from("--add-dir")];
        spaced.push(common.clone().into_os_string());
        mount_worktree_git_dir("agy --add-dir", &folder, &mut spaced);
        assert_eq!(spaced.len(), 3);
        let mut joined = vec![
            OsString::from("acp"),
            OsString::from(format!("--add-dir={}", common.display())),
        ];
        mount_worktree_git_dir("agy", &folder, &mut joined);
        assert_eq!(joined.len(), 2);
    }

    #[test]
    fn a_gitdir_without_commondir_mounts_the_gitdir() {
        let root = tempfile::tempdir().unwrap();
        let gitdir = root
            .path()
            .join("repo")
            .join(".git")
            .join("worktrees")
            .join("wt");
        std::fs::create_dir_all(&gitdir).unwrap();
        let folder = root.path().join("wt");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join(".git"),
            format!("gitdir: {}\n", gitdir.display()),
        )
        .unwrap();
        let mounted = dunce::canonicalize(&gitdir).unwrap();
        assert_eq!(worktree_common_dir(&folder), Some(mounted.clone()));
        let mut args = vec![OsString::from("acp")];
        mount_worktree_git_dir("agy", &folder, &mut args);
        assert_eq!(
            args,
            vec![
                OsString::from("acp"),
                OsString::from("--add-dir"),
                mounted.into_os_string(),
            ]
        );
    }
}
