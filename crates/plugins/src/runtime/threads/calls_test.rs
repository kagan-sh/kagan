use crate::module::HostArguments;
use kg_domain::{Op, PluginId, ThreadOp};
use serde_json::json;

use super::calls::CALLS;

fn try_build(name: &str, args: Vec<serde_json::Value>) -> Result<Op, crate::module::HostError> {
    let (_, build) = CALLS.iter().find(|(call, _)| *call == name).unwrap();
    let args = HostArguments::new(args.into_iter().map(super::to_host));
    build(&args, &PluginId("dev.test".into()))
}

fn build(name: &str, args: Vec<serde_json::Value>) -> Op {
    try_build(name, args).unwrap()
}

#[test]
fn queue_and_unqueue_name_the_thread_and_message() {
    let queued = build("queue", vec!["thr_1".into()]);
    assert!(matches!(queued, Op::Thread(ThreadOp::Queue { id }) if id.0 == "thr_1"));
    let removed = build("unqueue", vec!["thr_1".into(), "7".into()]);
    assert!(
        matches!(removed, Op::Thread(ThreadOp::Unqueue { id, message }) if id.0 == "thr_1" && message == 7)
    );
    let removed = build("unqueue", vec!["thr_1".into(), json!("12")]);
    assert!(
        matches!(removed, Op::Thread(ThreadOp::Unqueue { id, message }) if id.0 == "thr_1" && message == 12)
    );
}

#[test]
fn unqueue_refuses_a_missing_or_malformed_message_id() {
    for bad in ["", "seven", "-1", "1.5"] {
        let error =
            try_build("unqueue", vec!["thr_1".into(), bad.into()]).expect_err("bad messageId");
        assert!(error.message().contains("messageId"), "{bad}: {error}");
    }
    assert!(try_build("unqueue", vec!["thr_1".into()]).is_err());
    assert!(try_build("queue", vec![]).is_err());
}
