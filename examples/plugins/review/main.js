// @ts-check
import { View } from "gpui-kit";
import { addComment, context, onContextChanged } from "kagan/host";
import { post } from "kagan/panel";
import { diff } from "kagan/threads";
import { fail, next, reply } from "kagan/jobs";

let props = null;

export default class Plugin extends View {
  init(_props, cx) {
    props = context().props || null;
    cx.spawn(async () => {
      for (;;) {
        const value = await onContextChanged();
        const nextProps = value.props || null;
        if (JSON.stringify(nextProps) !== JSON.stringify(props)) {
          props = nextProps;
          await refresh().catch(() => {});
        }
      }
    });
    cx.spawn(async () => {
      for (;;) {
        const job = await next();
        try {
          reply(job.id, await handle(job));
        } catch (error) {
          fail(job.id, String(error));
        }
      }
    });
  }
  render() { return ""; }
}

async function refresh() {
  if (!props || !props.threadId) return;
  const shown = await diff(props.threadId, props.scope, props.path);
  const lines = shown.hunks.flatMap((hunk) => [
    { text: `@@ -${hunk.oldStart} +${hunk.newStart} @@`, line: null },
    ...hunk.lines.map((line) => ({
      text: `${line.kind === "add" ? "+" : line.kind === "remove" ? "-" : " "}${line.text}`,
      line: line.new,
    })),
  ]);
  await post("diff", { path: props.path, lines });
}

async function handle(job) {
  if (job.kind !== "page") throw new Error(`Unknown job ${job.kind}`);
  const message = job.message || {};
  if (message.type === "refresh") {
    await refresh();
    return null;
  }
  if (message.type === "comment" && props) {
    await addComment({ path: props.path, start: message.line, end: message.line, text: message.text });
    return null;
  }
  throw new Error(`Unknown page message ${message.type}`);
}
