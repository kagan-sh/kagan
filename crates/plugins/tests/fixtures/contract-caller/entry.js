// @ts-check
import { View } from "gpui-kit";
import { next, reply, fail } from "kagan/jobs";
import { call } from "kagan/host";

export default class Plugin extends View {
  init(_props, cx) {
    cx.spawn(async () => {
      for (;;) {
        const job = await next();
        try {
          const value = await call("dev.test.contract", "echo", job.input);
          reply(job.id, { text: JSON.stringify(value) });
        } catch (error) {
          fail(job.id, String(error));
        }
      }
    });
  }
  render() { return ""; }
}
