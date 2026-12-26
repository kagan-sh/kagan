use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use kg_script::{CallId, HostModule, HostModules, Limits, Script};

use super::*;
use crate::module::HostValue;
use crate::runtime::host::bridge::on_worker;

#[test]
fn tokio_runtime_runs_blocking_host_work_off_worker_threads() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("tokio runtime builds");
    let runtime = kg_core::Runtime::tokio(rt.handle().clone());
    let worker = std::thread::current().id();
    rt.block_on(async {
        let ran_on = tokio::spawn({
            let runtime = runtime.clone();
            async move { on_worker(&runtime, async { std::thread::current().id() }).await }
        })
        .await
        .expect("the host task finishes");
        assert_ne!(
            ran_on, worker,
            "blocking host work ran on a tokio worker thread"
        );
    });
}

#[test]
fn measure_counts_thread_cpu_time_instead_of_wall_time() {
    let ((), slept) = measure(|| std::thread::sleep(Duration::from_millis(80)));
    assert!(
        slept < Duration::from_millis(20),
        "off-CPU sleep counted as {slept:?}"
    );
    let ((), spun) = measure(|| {
        let Some(started) = thread_cpu_time() else {
            return;
        };
        while thread_cpu_time().is_some_and(|time| time < started + Duration::from_millis(30)) {}
    });
    assert!(
        spun >= Duration::from_millis(20),
        "CPU work counted as {spun:?}"
    );
}

#[test]
fn the_foreground_share_caps_cpu_time_and_slides_its_window() {
    let ((), slept) = measure(|| std::thread::sleep(Duration::from_millis(80)));
    let start = Instant::now();
    let mut foreground = Foreground::default();
    for step in 0..100_u64 {
        foreground.push(start + Duration::from_millis(step * 100), slept);
    }
    let finished = start + Duration::from_millis(9_900);
    let active = foreground.active(finished);
    assert!(
        active <= FOREGROUND_WINDOW.mul_f32(FOREGROUND_SHARE),
        "off-CPU wall time counted {active:?}"
    );
    foreground.push(
        finished,
        FOREGROUND_WINDOW.mul_f32(FOREGROUND_SHARE) + Duration::from_millis(1),
    );
    assert!(foreground.active(finished) > FOREGROUND_WINDOW.mul_f32(FOREGROUND_SHARE));
    let later = finished + FOREGROUND_WINDOW + Duration::from_millis(1);
    assert_eq!(foreground.active(later), Duration::ZERO);
}

#[test]
fn zero_duration_steps_do_not_grow_the_foreground_window() {
    let mut foreground = Foreground::default();
    let start = Instant::now();
    for _ in 0..10_000 {
        foreground.push(start, Duration::ZERO);
    }
    assert!(foreground.entries.is_empty());
    assert_eq!(foreground.active(start), Duration::ZERO);
}

#[test]
fn one_poll_resolves_at_most_one_delivery() {
    let calls: Rc<RefCell<Vec<CallId>>> = Rc::default();
    let recorded = calls.clone();
    let module = HostModule::new("probe").async_function("hold", move |_, call| {
        recorded.borrow_mut().push(call);
        Ok(())
    });
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("main.js"),
        "import { hold } from \"probe\";\nhold().then(() => {});\nhold().then(() => {});\n",
    )
    .unwrap();
    let script = Rc::new(RefCell::new(
        Script::load(
            dir.path(),
            "main.js",
            HostModules::new().module(module),
            Limits::default(),
        )
        .unwrap(),
    ));
    assert_eq!(calls.borrow().len(), 2);
    let (bridge, _wake) = Bridge::new(kg_domain::PluginId("probe".into()), 1);
    for call in calls.borrow().iter() {
        bridge.push(Delivery::Value(*call, Ok(HostValue::Null)));
    }
    let mut pending = false;
    let step = step_once(&script, &bridge, &mut pending);
    assert!(step.more);
    assert_eq!(
        bridge.state.borrow().deliveries.len(),
        1,
        "one poll drained more than one delivery"
    );
}
