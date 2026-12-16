// @ts-check
import { View } from "gpui-kit";
import { log } from "kagan/host";
import { next, reply, fail } from "kagan/jobs";

export default class Plugin extends View {
  init(_props, cx) {
    cx.spawn(async () => {
      while (true) {
        const job = await next();
        try {
          reply(job.id, await handle(job));
        } catch (error) {
          fail(job.id, String(error));
        }
      }
    });
  }

  render() {
    return "";
  }
}

async function handle(job) {
  if (job.kind === "command" && job.command === "hello") {
    log("info", "hello from the starter plugin");
    return null;
  }
  if (job.kind === "page") {
    return { echo: job.message };
  }
  throw new Error(`Unknown job ${job.kind}: ${job.name ?? ""}`);
}
