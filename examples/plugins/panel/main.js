// @ts-check
import { next, reply } from "kagan/jobs";

for (;;) {
  const job = await next();
  reply(job.id, job.kind === "page" ? { echo: job.message } : null);
}
