use std::cell::RefCell;
use std::rc::Rc;

use gpui::TestAppContext;
use kg_script::{CallId, HostModule, HostModules, Limits, Script};

use super::*;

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

#[gpui::test]
fn one_poll_resolves_at_most_one_delivery(cx: &mut TestAppContext) {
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
    let (bridge, _wake) = Bridge::new();
    for call in calls.borrow().iter() {
        bridge.push(Delivery::Value(*call, Ok(HostValue::Null)));
    }
    let mut pending = false;
    cx.update(|app| {
        let step = step_once(app, &script, &bridge, &mut pending);
        assert!(step.more);
    });
    assert_eq!(
        bridge.state.borrow().deliveries.len(),
        1,
        "one poll drained more than one delivery"
    );
}
