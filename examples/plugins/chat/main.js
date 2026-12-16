// @ts-check
import { View } from "gpui-kit";
import { context, onContextChanged } from "kagan/host";
import { approvals, draft, items, setDraft } from "kagan/chat";
import { post } from "kagan/panel";
import { fail, next, reply } from "kagan/jobs";

export default class Plugin extends View {
  init(_props, cx) {
    cx.spawn(async () => {
      while (true) {
        const job = await next();
        try {
          const answer = await handle(job);
          reply(job.id, answer);
        } catch (error) {
          fail(job.id, String(error));
        }
      }
    });
    cx.spawn(async () => {
      for (;;) {
        const value = await onContextChanged();
        if (value.threadId) await refresh(value.threadId).catch(() => {});
      }
    });
  }
  render() {
    return "";
  }
}

async function handle(job) {
  if (job.kind === "command" && job.command === "improve") {
    const text = await draft(job.threadId);
    await setDraft(job.threadId, `Improve this, keep it short:\n\n${text}`);
    return null;
  }
  if (job.kind !== "page") throw new Error(`Unknown job ${job.kind}`);
  const message = job.message || {};
  if (message.type === "send" && message.threadId) {
    await setDraft(message.threadId, message.text || "");
    return null;
  }
  if (message.type === "items") {
    const threadId = message.threadId || context().threadId;
    if (!threadId) return { rows: [], asked: [] };
    return await transcript(threadId, message.afterSeq || 0);
  }
  throw new Error(`Unknown page message ${message.type}`);
}

async function transcript(threadId, afterSeq) {
  const [rows, asked] = await Promise.all([
    items(threadId, { afterSeq }),
    approvals(threadId),
  ]);
  return { rows, asked };
}

async function refresh(threadId) {
  await post("transcript", await transcript(threadId, 0));
}
