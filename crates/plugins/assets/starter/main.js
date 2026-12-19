// @ts-check
import { log } from "kagan/host";
import { fail, next, reply } from "kagan/jobs";

for (;;) {
  const job = await next();
  handle(job).then(
    (value) => reply(job.id, value === undefined ? null : value),
    (error) => fail(job.id, error && error.message ? error.message : String(error)),
  );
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
