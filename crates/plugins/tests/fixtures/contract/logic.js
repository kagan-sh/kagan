// @ts-check
import { next, reply, fail } from "kagan/jobs";
import { post } from "kagan/panel";
import * as threads from "kagan/threads";
import * as chat from "kagan/chat";
import * as database from "kagan/database";
import * as proc from "kagan/process";
import * as files from "kagan/files";
import * as host from "kagan/host";
import * as programs from "kagan/programs";
import { download } from "kagan/downloads";
import path from "path";
import os from "os";
import process from "process";
import { randomBytes, createHash } from "crypto";
import * as fs from "fs/promises";

let contextChanged = null;
let legacy = false;

export async function run(cx) {
  legacy = Boolean(cx && cx.timer && typeof cx.timer.after === "function");
  if (!legacy) requireNewSurface();
  for (;;) {
    const job = await next();
    handle(job, cx).then(
      (value) => reply(job.id, value === undefined ? null : value),
      (error) => fail(job.id, error && error.message ? error.message : String(error)),
    );
  }
}

function requireNewSurface() {
  for (const name of ["setTimeout", "clearTimeout", "setInterval", "clearInterval", "queueMicrotask"]) {
    if (typeof globalThis[name] !== "function") throw new Error(`missing required global ${name}`);
  }
  const arch = typeof os.arch === "function" ? os.arch() : null;
  if (typeof arch !== "string" || arch.length === 0) throw new Error("missing required os.arch");
  if (typeof os.tmpdir !== "function") throw new Error("missing required os.tmpdir");
  const tmpdir = os.tmpdir();
  if (typeof tmpdir !== "string" || tmpdir.length === 0) {
    throw new Error("missing required os.tmpdir");
  }
  if (typeof process.arch !== "string" || process.arch.length === 0) {
    throw new Error("missing required process.arch");
  }
  if (!globalThis.crypto || typeof crypto.randomUUID !== "function" || typeof crypto.getRandomValues !== "function") {
    throw new Error("missing required crypto randomUUID/getRandomValues");
  }
  if (typeof createHash !== "function") throw new Error("missing required crypto.createHash");
  if (!globalThis.console || typeof console.log !== "function") throw new Error("missing required console");
  if (typeof fs.exists !== "function") throw new Error("missing required fs/promises.exists");
  if (typeof programs.list !== "function" || typeof programs.save !== "function" || typeof programs.remove !== "function") {
    throw new Error("missing required kagan/programs exports");
  }
  if (typeof download !== "function") throw new Error("missing required kagan/downloads download");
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

// The current shell stubs timer globals and offers cx.timer; the script host moves to globals.
function setTimeoutCompat(callback, cx, ms) {
  if (legacy) {
    const task = cx.timer.after(ms, () => callback());
    return { cancel: () => task.cancel() };
  }
  const id = setTimeout(() => callback(), ms);
  return { cancel: () => clearTimeout(id) };
}

function setIntervalCompat(callback, cx, ms) {
  if (legacy) {
    const task = cx.timer.every(ms, () => callback());
    return { cancel: () => task.cancel() };
  }
  const id = setInterval(() => callback(), ms);
  return { cancel: () => clearInterval(id) };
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
  if (probe === "status") return { text: JSON.stringify(await statusProbe()), isError: false };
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
  if (probe === "programs") return { text: JSON.stringify(await programsProbe()), isError: false };
  if (probe === "downloads") return { text: JSON.stringify(await downloadsProbe()), isError: false };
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
  const fatalDecoder = new TextDecoder("utf-8", { fatal: true });
  const decoded = fatalDecoder.decode(encoded);
  let fatalRejected = false;
  try {
    fatalDecoder.decode(new Uint8Array([0xff]));
  } catch (_) {
    fatalRejected = true;
  }
  const timer = await new Promise((resolve) => {
    setTimeoutCompat(() => resolve("fired"), cx, 0);
  });
  let cancelledFired = false;
  const cancelled = setTimeoutCompat(() => {
    cancelledFired = true;
  }, cx, 0);
  cancelled.cancel();
  await new Promise((resolve) => setTimeoutCompat(() => resolve(), cx, 0));
  let ticks = 0;
  await new Promise((resolve) => {
    const interval = setIntervalCompat(() => {
      ticks += 1;
      if (ticks === 2) {
        interval.cancel();
        resolve();
      }
    }, cx, 0);
  });
  const intervalTicks = ticks;
  await new Promise((resolve) => setTimeoutCompat(() => resolve(), cx, 0));
  const microtaskOrder = ["sync"];
  await new Promise((resolve) => {
    queueMicrotask(() => {
      microtaskOrder.push("microtask");
      resolve();
    });
  });
  const consoleReady = ["log", "debug", "info", "warn", "error"].every(
    (name) => typeof console[name] === "function",
  );
  if (consoleReady) console.debug("contract console");
  const uuid = crypto.randomUUID();
  const uuidAgain = crypto.randomUUID();
  const randomValues = new Uint8Array(16);
  crypto.getRandomValues(randomValues);
  const sha256 = createHash("sha256").update("abc").digest("hex");
  const random = randomBytes(16);
  const randomHex = randomBytes(8).toString("hex");
  await attempt(() => host.log("info", "contract log"));
  return {
    pluginId: host.pluginId(),
    legacy,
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
      arch: typeof os.arch === "function" ? os.arch() : null,
      homedir: os.homedir(),
      tmpdir: typeof os.tmpdir === "function" ? os.tmpdir() : null,
      eol: os.EOL,
    },
    crypto: {
      length: random.length,
      bytes: Array.from(random),
      randomHex,
      uuid,
      uuidAgain,
      randomValues: Array.from(randomValues),
      sha256,
    },
    env: Object.keys(process.env),
    process: {
      platform: process.platform,
      arch: process.arch,
      dataDir: process.dataDir,
    },
    encoding: {
      bytes: Array.from(encoded),
      text: decoded,
      fatalRejected,
    },
    url: {
      hostname: url.hostname,
      pathname: url.pathname,
      param: url.searchParams.get("b"),
      params: params.get("c"),
    },
    timer,
    cancelledFired,
    intervalTicks,
    ticksAfterStop: ticks,
    microtaskOrder,
    consoleReady,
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
    "openNewThread",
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
    openNewThread: await attempt(() => host.openNewThread()),
    openNewThreadMissing: await attempt(() => host.openNewThread({ projectId: "prj_missing" })),
    openPanel: await attempt(() => host.openPanel("board", { contract: true })),
    openUrl: await attempt(() => host.openUrl("https://example.test/contract")),
    toast: await attempt(() => host.toast("contract toast")),
    addComment: await attempt(() =>
      host.addComment({ path: "note.txt", start: 1, end: 1, text: "note" }),
    ),
    writeClipboardPng: await attempt(() => host.writeClipboardPng("iVBORw0KGgo=")),
    setStatus: await attempt(() => host.setStatus("working", { tone: "busy", tooltip: "contract" })),
    setStatusHide: await attempt(() => host.setStatus(null)),
    call: await attempt(() => host.call("dev.test.caller", "echo", { probe: "call" })),
  };
}

async function statusProbe() {
  return {
    set: await attempt(() => host.setStatus("working", { tone: "busy", tooltip: "contract" })),
    hide: await attempt(() => host.setStatus(null)),
  };
}

async function fsProbe(input) {
  checkExports(fs, ["readFile", "writeFile", "mkdir", "readdir", "stat", "unlink", "rename", "exists"]);
  const data = process.dataDir;
  const results = {};
  const notes = path.join(data, "notes.txt");
  const moved = path.join(data, "moved.txt");
  results.existsBefore = await attempt(() => fs.exists(notes));
  results.writeFile = await attempt(() => fs.writeFile(notes, "written"));
  results.existsAfter = await attempt(() => fs.exists(notes));
  results.readFile = await attempt(() => fs.readFile(notes, "utf8"));
  results.stat = await attempt(async () => {
    const info = await fs.stat(notes);
    return {
      isFile: info.isFile(),
      isDirectory: info.isDirectory(),
      size: info.size,
      mtimeMs: info.mtimeMs,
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

async function programsProbe() {
  checkExports(programs, ["list", "save", "remove"]);
  const icons = path.join(process.dataDir, "icons");
  await fs.mkdir(icons, { recursive: true });
  await fs.writeFile(path.join(icons, "contract.svg"), "<svg></svg>");
  const results = {};
  results.list = await attempt(() => programs.list());
  results.save = await attempt(() =>
    programs.save({
      name: "Contract Agent",
      line: "contract-agent --acp",
      acp: true,
      icon: "icons/contract.svg",
    }),
  );
  results.afterSave = await attempt(async () => {
    const list = await programs.list();
    return list.find((entry) => entry.label === "Contract Agent") || null;
  });
  results.remove = await attempt(() => programs.remove("Contract Agent"));
  results.afterRemove = await attempt(async () => {
    const list = await programs.list();
    return list.some((entry) => entry.label === "Contract Agent");
  });
  return results;
}

async function downloadsProbe() {
  checkExports({ download }, ["download"]);
  return {
    invalidDestination: await attempt(() =>
      download("https://example.test/contract.bin", "../escape.bin", { sha256: "0".repeat(64) }),
    ),
    invalidSha: await attempt(() =>
      download("https://example.test/contract.bin", "contract.bin", {
        sha256: "bad",
        maxBytes: 1024,
      }),
    ),
  };
}

function readHeader(headers, name) {
  if (!headers) return null;
  if (typeof headers.get === "function") return headers.get(name);
  const lower = name.toLowerCase();
  for (const key of Object.keys(headers)) {
    if (key.toLowerCase() === lower) {
      const value = headers[key];
      return typeof value === "string" ? value : null;
    }
  }
  return null;
}

async function fetchProbe(input) {
  const results = {};
  results.granted = await attempt(async () => {
    const response = await fetch(input.granted, { headers: { "X-Contract": "request" } });
    const buffer = await response.arrayBuffer();
    const bytes = new Uint8Array(buffer);
    const header = readHeader(response.headers, "x-contract");
    if (!legacy) {
      if (!response.headers) throw new Error("response.headers is missing");
      if (header !== "contract") throw new Error(`unexpected x-contract header: ${header}`);
    }
    return {
      status: response.status,
      ok: response.ok,
      text: new TextDecoder().decode(bytes),
      bytes: Array.from(bytes),
      header,
      headerType: response.headers == null ? "missing" : typeof response.headers,
    };
  });
  results.other = await attempt(() =>
    fetch(input.other || "https://other.example.test/contract"),
  );
  results.ip = await attempt(() =>
    fetch(input.ip || "https://192.0.2.1/contract"),
  );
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
  const storageFile = legacy ? "store.json" : ".local-storage.json";
  const filePresent = await fs.exists(path.join(process.dataDir, storageFile));
  if (!filePresent) throw new Error(`localStorage file ${storageFile} was not written`);
  let overValueRejected = false;
  try {
    localStorage.setItem("contract.over", "x".repeat(1024 * 1024 + 16));
  } catch (_) {
    overValueRejected = true;
  }
  localStorage.removeItem("contract.over");
  if (!overValueRejected) throw new Error("localStorage accepted a value over 1 MiB");
  if (!legacy) {
    localStorage.setItem("contract.total-a", "a".repeat(600 * 1024));
    let overTotalRejected = false;
    try {
      localStorage.setItem("contract.total-b", "b".repeat(600 * 1024));
    } catch (_) {
      overTotalRejected = true;
    }
    localStorage.removeItem("contract.total-a");
    localStorage.removeItem("contract.total-b");
    if (!overTotalRejected) throw new Error("localStorage accepted more than 1 MiB");
  }
  await mark("storage", { written: value });
  return { removed, cleared, value: localStorage.getItem("contract.persist"), overValueRejected, filePresent };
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
    return {
      projects: Array.isArray(value.projects),
      threads: Array.isArray(value.threads),
      indicators: value.threads.every(
        (thread) => typeof thread.indicator === "string" && typeof thread.indicatorLabel === "string",
      ),
    };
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
    run: await attempt(() =>
      proc.run(input.program, input.args, {
        cwd: process.dataDir,
        timeoutMs: 60000,
        env: { CONTRACT_ENV: "contract-env" },
      }),
    ),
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
  if (job.command === "error") {
    await mark("error-started", {});
    try {
      throw new Error("contract command error");
    } catch (error) {
      await mark("error-caught", { message: String(error) });
      throw error;
    }
  }
  if (job.command === "loop") {
    await mark("loop-started", {});
    try {
      for (;;) {}
    } catch (error) {
      await mark("loop-caught", { message: String(error) });
      throw error;
    }
  }
  if (job.command === "timer-loop") {
    await new Promise(() => {
      setTimeoutCompat(async () => {
        await mark("timer-started", {});
        try {
          for (;;) {}
        } catch (error) {
          await mark("timer-caught", { message: String(error) });
        }
      }, cx, 0);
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
