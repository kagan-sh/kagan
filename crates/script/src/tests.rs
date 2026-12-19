mod globals;
mod host_api;
mod limits;
mod resolver;
mod standard_runtime;
mod stdlib;
mod support;
mod timers;
mod value_bridge;

use support::{Probe, load};

#[test]
fn a_top_level_job_loop_reports_loaded_when_it_first_suspends() {
    let (probe, records) = Probe::new();
    let calls = support::CallLog::default();
    let modules = probe.modules().module(support::job_module(calls.clone()));
    let (_root, mut script) = load(
        &[(
            "main.js",
            r#"
import { next } from "jobs";
import { record } from "probe";

for (;;) {
  const job = await next();
  record(`job:${job.id}`);
}
"#,
        )],
        modules,
        support::limits(),
    )
    .expect("load");
    let first = calls.take();
    assert_eq!(
        first.len(),
        1,
        "the entry called next() once before suspending"
    );
    script
        .resolve(first[0], Ok(support::json("{\"id\":1}")))
        .expect("resolve");
    script.run_pending().expect("run pending");
    let second = calls.take();
    assert_eq!(second.len(), 1, "the loop asked for the next job");
    script
        .resolve(second[0], Ok(support::json("{\"id\":2}")))
        .expect("resolve");
    script.run_pending().expect("run pending");
    assert_eq!(&*records.borrow(), &["job:1", "job:2"]);
}
