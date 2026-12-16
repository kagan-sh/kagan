// @ts-check
import { View } from "gpui-kit";
import { fail, next, reply } from "kagan/jobs";
import { log, toast } from "kagan/host";

let runs = 0;

function record(why) {
  runs += 1;
  log("info", `${why} run ${runs}`);
}

export default class Plugin extends View {
  init(_props, cx) {
    cx.spawn(async () => {
      for (;;) {
        const job = await next();
        try {
          if (job.kind === "schedule") {
            record(job.name);
            reply(job.id, null);
          } else if (job.kind === "command" && job.command === "run") {
            record("manual");
            await toast("Logged a line now");
            reply(job.id, null);
          } else {
            fail(job.id, "Unknown job");
          }
        } catch (error) {
          fail(job.id, String(error));
        }
      }
    });
  }
  render() {
    return "Schedule";
  }
}
