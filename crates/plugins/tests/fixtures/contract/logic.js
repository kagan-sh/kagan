// @ts-check
import { next, reply, fail } from "kagan/jobs";
import { post } from "kagan/panel";
import * as threads from "kagan/threads";
import * as chat from "kagan/chat";
import * as database from "kagan/database";
import * as proc from "kagan/process";
import * as files from "kagan/files";
import * as host from "kagan/host";
import path from "path";
import os from "os";
import process from "process";
import { randomBytes } from "crypto";
import * as fs from "fs/promises";

let contextChanged = null;

export async function run(cx) {
  for (;;) {
    const job = await next();
    handle(job, cx).then(
      (value) => reply(job.id, value === undefined ? null : value),
      (error) => fail(job.id, error && error.message ? error.message : String(error)),
    );
  }
}

function ok(value) {
  return { status: "ok", value: value === undefined ? null : value };
}

async function attempt(action) {
  try {
    return ok(await action());
  } catch (error) {
    return { status: "error", error: String(error) };
  }
}

function checkExports(moduleObject, names) {
  for (const name of names) {
    if (typeof moduleObject[name] !== "function") {
      throw new Error(`missing export ${name}`);
    }
  }
}

// The current shell stubs setTimeout and offers cx.timer; the script host moves to setTimeout.
function schedule(callback, cx) {
  if (typeof setTimeout === "function") {
    try {
      return setTimeout(callback, 0);
    } catch (_) {}
  }
  if (cx && cx.timer && typeof cx.timer.after === "function") {
    return cx.timer.after(0, callback);
  }
  throw new Error("no timer available");
}

function markerPath(name) {
  return path.join(process.dataDir, "markers", `${name}.json`);
}

async function mark(name, value) {
  await fs.mkdir(path.join(process.dataDir, "markers"), { recursive: true });
  await fs.writeFile(markerPath(name), JSON.stringify(value));
}

async function handle(job, cx) {
  switch (job.kind) {
    case "tool":
      if (job.name !== "contract") throw new Error(`unexpected tool ${job.name}`);
      return await tool(job, cx);
    case "cli":
      return {
        exitCode: 0,
        stdout: JSON.stringify({ command: job.command, argv: job.argv, cwd: job.cwd }),
        stderr: "",
      };
    case "command":
      return await command(job, cx);
    case "event":
      return await event(job);
    case "page":
      return await page(job);
    case "instruct":
      return { text: "contract instruct" };
    case "schedule":
      return await scheduled(job);
    case "call":
      return await called(job);
    default:
      throw new Error(`unknown job kind ${job.kind}`);
  }
}

async function tool(job, cx) {
  const input = job.input && typeof job.input === "object" ? job.input : {};
  const probe = input.probe;
  if (probe === "fail") throw new Error("contract fail");
  if (probe === "runtime") return { text: JSON.stringify(await runtimeProbe(job, cx)), isError: false };
  if (probe === "host") return { text: JSON.stringify(await hostProbe(job)), isError: false };
  if (probe === "context-wait") {
    host.onContextChanged().then(
      (value) => {
        contextChanged = value;
      },
      (error) => {
        contextChanged = { error: String(error) };
      },
    );
    return { text: JSON.stringify({ started: true }), isError: false };
  }
  if (probe === "context-check") {
    return { text: JSON.stringify({ value: contextChanged }), isError: false };
  }
  if (probe === "fs") return { text: JSON.stringify(await fsProbe(input)), isError: false };
  if (probe === "fetch") return { text: JSON.stringify(await fetchProbe(input)), isError: false };
  if (probe === "storage-write") {
    return { text: JSON.stringify(await storageWrite(input.value)), isError: false };
  }
  if (probe === "storage-read") {
    return { text: JSON.stringify({ value: localStorage.getItem("contract.persist") }), isError: false };
  }
  if (probe === "threads") return { text: JSON.stringify(await threadsProbe(job)), isError: false };
  if (probe === "ask") return { text: JSON.stringify(await askProbe(job)), isError: false };
  if (probe === "chat") return { text: JSON.stringify(await chatProbe(job)), isError: false };
  if (probe === "database") return { text: JSON.stringify(await databaseProbe()), isError: false };
  if (probe === "process") return { text: JSON.stringify(await processProbe(input)), isError: false };
  if (probe === "files") return { text: JSON.stringify(await filesProbe(input)), isError: false };
  throw new Error(`unknown probe ${probe}`);
}

async function runtimeProbe(job, cx) {
  const url = new URL("https://example.test/a?b=1");
  const params = new URLSearchParams("c=2");
  const encoded = new TextEncoder().encode("hé");
  const timer = await new Promise((resolve, reject) => {
    try {
      schedule(() => resolve("fired"), cx);
    } catch (error) {
      reject(error);
    }
  });
  await attempt(() => host.log("info", "contract log"));
  return {
    pluginId: host.pluginId(),
    settings: host.settings(),
    path: {
      join: path.join("a", "b"),
      resolve: path.resolve("a"),
      dirname: path.dirname("/a/b.txt"),
      basename: path.basename("/a/b.txt"),
      extname: path.extname("b.txt"),
      relative: path.relative("/a/b", "/a/b/c"),
      sep: path.sep,
    },
    os: {
      platform: os.platform(),
      homedir: os.homedir(),
      eol: os.EOL,
    },
    crypto: {
      length: randomBytes(16).length,
      bytes: Array.from(randomBytes(16)),
    },
    env: Object.keys(process.env),
    process: {
      platform: process.platform,
      dataDir: process.dataDir,
    },
    encoding: {
      bytes: Array.from(encoded),
      text: new TextDecoder().decode(encoded),
    },
    url: {
      hostname: url.hostname,
      pathname: url.pathname,
      param: url.searchParams.get("b"),
      params: params.get("c"),
    },
    timer,
    context: host.context(),
    theme: host.theme(),
    threadOnScreen: host.threadOnScreen(job.threadId),
  };
}

async function hostProbe(job) {
  checkExports(host, [
    "pluginId",
    "log",
    "settings",
    "call",
    "context",
    "onContextChanged",
    "theme",
    "threadOnScreen",
    "openThread",
    "openPanel",
    "openUrl",
    "toast",
    "addComment",
    "pasteIntoThread",
    "writeClipboardPng",
    "setStatus",
  ]);
  return {
    pluginId: host.pluginId(),
    settings: host.settings(),
    context: host.context(),
    theme: host.theme(),
    threadOnScreen: host.threadOnScreen(job.threadId),
    log: await attempt(() => host.log("info", "contract log")),
    openThread: await attempt(() => host.openThread(job.threadId)),
    openPanel: await attempt(() => host.openPanel("board", { contract: true })),
    openUrl: await attempt(() => host.openUrl("not a url")),
    toast: await attempt(() => host.toast("contract toast")),
    addComment: await attempt(() =>
      host.addComment({ path: "note.txt", start: 1, end: 1, text: "note" }),
    ),
    pasteIntoThread: await attempt(() => host.pasteIntoThread(job.threadId, "paste")),
    writeClipboardPng: await attempt(() => host.writeClipboardPng("not base64")),
    setStatus: await attempt(() => host.setStatus("working")),
    call: await attempt(() => host.call("dev.test.other", "echo", {})),
  };
}

async function fsProbe(input) {
  checkExports(fs, ["readFile", "writeFile", "mkdir", "readdir", "stat", "unlink", "rename"]);
  const data = process.dataDir;
  const results = {};
  const notes = path.join(data, "notes.txt");
  const moved = path.join(data, "moved.txt");
  results.writeFile = await attempt(() => fs.writeFile(notes, "written"));
  results.readFile = await attempt(() => fs.readFile(notes, "utf8"));
  results.stat = await attempt(async () => {
    const info = await fs.stat(notes);
    return {
      isFile: info.isFile(),
      isDirectory: info.isDirectory(),
      size: info.size,
    };
  });
  results.mkdir = await attempt(() =>
    fs.mkdir(path.join(data, "nested", "deeper"), { recursive: true }),
  );
  results.readdir = await attempt(async () => (await fs.readdir(data)).sort());
  results.rename = await attempt(() => fs.rename(notes, moved));
  results.readRenamed = await attempt(() => fs.readFile(moved, "utf8"));
  results.unlink = await attempt(() => fs.unlink(moved));
  results.readRoot = await attempt(() =>
    fs.readFile(path.join(input.readRoot, "read.txt"), "utf8"),
  );
  results.readPlugin = await attempt(() =>
    fs.readFile(path.join(input.pluginRoot, "ui", "index.html"), "utf8"),
  );
  results.writePlugin = await attempt(() =>
    fs.writeFile(path.join(input.pluginRoot, "should-not-exist.txt"), "nope"),
  );
  results.dotdotRead = await attempt(() => fs.readFile(input.escapeReadPath, "utf8"));
  results.dotdotWrite = await attempt(() => fs.writeFile(input.escapeWritePath, "nope"));
  results.symlinkRead = await attempt(() => fs.readFile(input.symlinkPath, "utf8"));
  return results;
}

async function fetchProbe(input) {
  const results = {};
  results.granted = await attempt(async () => {
    const response = await fetch(input.granted);
    return { status: response.status, ok: response.ok, text: await response.text() };
  });
  results.other = await attempt(() => fetch("https://other.example.test/contract"));
  results.ip = await attempt(() => fetch("https://192.0.2.1/contract"));
  return results;
}

async function storageWrite(value) {
  localStorage.setItem("contract.scratch", "x");
  localStorage.removeItem("contract.scratch");
  const removed = localStorage.getItem("contract.scratch");
  localStorage.setItem("contract.clear", "y");
  localStorage.clear();
  const cleared = localStorage.getItem("contract.clear");
  localStorage.setItem("contract.persist", value);
  if (typeof localStorage.flush === "function") await localStorage.flush();
  await mark("storage", { written: value });
  return { removed, cleared, value: localStorage.getItem("contract.persist") };
}

async function threadsProbe(job) {
  checkExports(threads, [
    "get",
    "list",
    "spawn",
    "stop",
    "startAgain",
    "send",
    "output",
    "archive",
    "unarchive",
    "remove",
    "setPinned",
    "rename",
    "markRead",
    "metadata",
    "setMetadata",
    "events",
    "waitEvent",
    "wait",
    "sidebar",
    "changes",
    "diff",
    "projects",
    "project",
    "environment",
    "restoreEnvironment",
  ]);
  const id = job.threadId;
  let projectId = null;
  const results = {};
  results.sidebar = await attempt(() => {
    const value = threads.sidebar();
    return { projects: Array.isArray(value.projects), threads: Array.isArray(value.threads) };
  });
  results.list = await attempt(() => threads.list());
  results.get = await attempt(() => threads.get(id));
  results.projects = await attempt(async () => {
    const list = await threads.projects();
    projectId = list.length > 0 ? list[0].id : null;
    return list;
  });
  results.project = await attempt(() => threads.project(projectId));
  results.setMetadata = await attempt(() => threads.setMetadata(id, { contract: true }));
  results.metadata = await attempt(() => threads.metadata(id));
  results.setPinned = await attempt(() => threads.setPinned(id, false));
  results.markRead = await attempt(() => threads.markRead(id));
  results.rename = await attempt(() => threads.rename(id, "Contract renamed"));
  results.events = await attempt(() => threads.events(id, { afterSeq: 0, limit: 1 }));
  results.waitEvent = await attempt(() =>
    threads.waitEvent(id, { type: "thread.idle", afterSeq: 0, timeoutMs: 1000 }),
  );
  results.wait = await attempt(() => threads.wait(id, { timeoutMs: 1 }));
  results.changes = await attempt(() => threads.changes(id, "uncommitted"));
  results.diff = await attempt(() => threads.diff(id, "uncommitted", "file.txt"));
  results.environment = await attempt(() => threads.environment("env_missing"));
  results.restoreEnvironment = await attempt(() => threads.restoreEnvironment(id));
  results.spawn = await attempt(() =>
    threads.spawn({
      projectId,
      program: "missing-contract-program",
      environment: { kind: "project-default" },
    }),
  );
  results.startAgain = await attempt(() => threads.startAgain(id));
  results.stop = await attempt(() => threads.stop(id));
  results.send = await attempt(() => threads.send(id, "hello"));
  results.output = await attempt(() => threads.output(id));
  results.archive = await attempt(() => threads.archive(id));
  results.unarchive = await attempt(() => threads.unarchive(id));
  results.remove = await attempt(() => threads.remove("thr_missing"));
  return results;
}

async function askProbe(job) {
  checkExports(threads, ["ask"]);
  const answer = await threads.ask(
    job.threadId,
    "Contract question?",
    [
      { id: "yes", label: "Yes" },
      { id: "no", label: "No" },
    ],
    null,
    false,
  );
  return { answer };
}

async function chatProbe(job) {
  checkExports(chat, ["items", "waitItem", "approvals", "send", "cancel", "draft", "setDraft"]);
  const id = job.threadId;
  return {
    items: await attempt(() => chat.items(id, { order: "asc" })),
    waitItem: await attempt(() => chat.waitItem(id, { afterSeq: 0, timeoutMs: 1 })),
    approvals: await attempt(() => chat.approvals(id)),
    send: await attempt(() => chat.send(id, "hello")),
    cancel: await attempt(() => chat.cancel(id)),
    draft: await attempt(() => chat.draft(id)),
    setDraft: await attempt(() => chat.setDraft(id, "draft")),
  };
}

async function databaseProbe() {
  checkExports(database, ["migrate", "query", "run", "transaction"]);
  const migrations = ["CREATE TABLE notes (id INTEGER PRIMARY KEY, text TEXT NOT NULL)"];
  return {
    migrate: await attempt(() => database.migrate(migrations)),
    migrateAgain: await attempt(() => database.migrate(migrations)),
    run: await attempt(() => database.run("INSERT INTO notes (text) VALUES (?)", ["kept"])),
    transaction: await attempt(() =>
      database.transaction([{ sql: "INSERT INTO notes (text) VALUES (?)", params: ["tx"] }]),
    ),
    query: await attempt(() => database.query("SELECT text FROM notes ORDER BY id", [])),
  };
}

async function processProbe(input) {
  checkExports(proc, ["run"]);
  return {
    run: await attempt(() => proc.run(input.program, input.args, { cwd: process.dataDir })),
  };
}

async function filesProbe(input) {
  checkExports(files, ["read", "list"]);
  return {
    read: await attempt(() =>
      files.read(path.join(input.readRoot, "read.txt"), { offset: 0, maxBytes: 64 }),
    ),
    list: await attempt(() => files.list(input.readRoot)),
  };
}

async function command(job, cx) {
  if (job.command === "ping") {
    await mark("command", { command: job.command });
    return null;
  }
  if (job.command === "loop") {
    await Promise.resolve();
    for (;;) {}
  }
  if (job.command === "timer-loop") {
    await new Promise(() => {
      schedule(() => {
        for (;;) {}
      }, cx);
    });
  }
  throw new Error(`unknown command ${job.command}`);
}

async function event(job) {
  await mark("event", {
    type: job.type,
    threadId: job.threadId,
    projectId: job.projectId,
    data: job.data,
  });
  return null;
}

async function page(job) {
  await mark("page", { panelId: job.panelId, message: job.message });
  await post(job.panelId, { from: "contract", echo: job.message });
  return null;
}

async function scheduled(job) {
  await mark("schedule", { name: job.name });
  return null;
}

async function called(job) {
  return { name: job.name, input: job.input, caller: job.caller };
}
