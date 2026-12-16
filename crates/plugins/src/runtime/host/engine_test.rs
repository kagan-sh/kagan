use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::TestAppContext;
use kg_script::{CallId, HostModule, HostModules, Limits, Script};

use super::*;

#[gpui_kit::test]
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
