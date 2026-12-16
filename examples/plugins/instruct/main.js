// @ts-check
import { fail, next, reply } from "kagan/jobs";
import { log } from "kagan/host";

for (;;) {
  const job = await next();
  try {
    if (job.kind === "instruct") {
      log("info", `instruct for ${job.threadId}`);
      reply(job.id, { text: `Adopt the reviewer persona for thread ${job.threadId}.` });
    } else {
      fail(job.id, "Unknown job");
    }
  } catch (error) {
    fail(job.id, String(error));
  }
}
