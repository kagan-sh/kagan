// @ts-check
import { fail, next, reply } from "kagan/jobs";
import { setStatus } from "kagan/host";

let clicks = 0;

function show() {
  setStatus(`${clicks}`, { tone: "quiet", tooltip: "Click to count" });
}

show();

for (;;) {
  const job = await next();
  try {
    if (job.kind === "command" && job.command === "count") {
      clicks += 1;
      show();
      reply(job.id, null);
    } else {
      fail(job.id, "Unknown job");
    }
  } catch (error) {
    fail(job.id, String(error));
  }
}
