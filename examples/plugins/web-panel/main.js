import { next, reply, fail } from "kagan/jobs";
import { post } from "kagan/panel";

for (;;) {
  const job = await next();
  handle(job).then(
    (value) => reply(job.id, value),
    (error) => fail(job.id, String(error)),
  );
}

async function handle(job) {
  if (job.kind === "page") {
    await post(job.panelId, { from: "plugin", echo: job.message });
    return { from: "plugin", reply: job.message };
  }
  throw new Error(`Unknown job ${job.kind}`);
}
