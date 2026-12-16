import { next, reply, fail } from "kagan/jobs";

for (;;) {
  const job = await next();
  if (job.kind === "cli" && job.command === "hi") {
    reply(job.id, { exitCode: 0, stdout: "Hello\n", stderr: "" });
  } else {
    fail(job.id, "Unknown job");
  }
}
