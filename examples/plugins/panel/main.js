// @ts-check
import { View } from "gpui-kit";
import { next, reply, fail } from "kagan/jobs";

export default class Plugin extends View {
  init(_props, cx) {
    cx.spawn(async () => {
      for (;;) {
        const job = await next();
        reply(job.id, job.kind === "page" ? { echo: job.message } : null);
      }
    });
  }
  render() {
    return "";
  }
}
