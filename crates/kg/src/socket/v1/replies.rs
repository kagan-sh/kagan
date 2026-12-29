use kg_domain::OpError;
use kg_protocol::{FrameResult, HostFrame};

use crate::socket::v1::session::Session;

pub(super) const WINDOW_ONLY: &str =
    "person approvals are answered only in the kagan window, never over a socket";

pub(super) fn allow_person(session: &Session, id: u64) -> bool {
    if session.can_answer() {
        return true;
    }
    let _ = session.send(&error_reply(id, OpError::Invalid(WINDOW_ONLY.into())));
    false
}

pub(super) fn allow_pair(session: &Session, id: u64) -> bool {
    if session.can_pair() {
        return true;
    }
    let _ = session.send(&error_reply(id, OpError::Invalid(WINDOW_ONLY.into())));
    false
}

pub(super) fn allow_pair_manage(session: &Session, id: u64) -> bool {
    if session.can_manage_pair() {
        return true;
    }
    let _ = session.send(&error_reply(id, OpError::Invalid(WINDOW_ONLY.into())));
    false
}

pub(super) fn allow_pair_confirm(session: &Session, id: u64) -> bool {
    if session.can_confirm_pair() {
        return true;
    }
    let _ = session.send(&error_reply(id, OpError::Invalid(WINDOW_ONLY.into())));
    false
}

pub(super) fn error_reply(id: u64, error: OpError) -> HostFrame {
    HostFrame::Reply {
        id,
        result: FrameResult::Err(error),
    }
}
