// @ts-check
import { View } from "gpui-kit";
import { context, onContextChanged, openThread } from "kagan/host";
import { sidebar } from "kagan/threads";
import { post } from "kagan/panel";
import { fail, next, reply } from "kagan/jobs";

export default class Plugin extends View {
  init(_props, cx) {
    cx.spawn(async () => {
      for (;;) {
        const job = await next();
        if (job.kind !== "page") {
          fail(job.id, `Unknown job ${job.kind}`);
          continue;
        }
        const message = job.message || {};
        const work =
          message.type === "open" ? openThread(message.threadId) : post("list", snapshot());
        Promise.resolve()
          .then(() => work)
          .then(
            () => reply(job.id, null),
            (error) => fail(job.id, String(error)),
          );
      }
    });
    cx.spawn(async () => {
      for (;;) {
        const value = await onContextChanged();
        post("list", snapshot(value)).catch(() => {});
      }
    });
  }

  render() {
    return "";
  }
}

function snapshot(value) {
  const listing = sidebar();
  const shown = (value && value.threadId) || context().threadId;
  return {
    projects: listing.projects.map((project) => ({ id: project.id, name: project.name })),
    threads: listing.threads.map((thread) => {
      const unread = thread.lastReadAt === null || thread.latestAttentionAt > thread.lastReadAt;
      return {
        id: thread.id,
        projectId: thread.projectId,
        title: thread.title,
        status: thread.status,
        unread,
        shown: thread.id === shown,
      };
    }),
  };
}
