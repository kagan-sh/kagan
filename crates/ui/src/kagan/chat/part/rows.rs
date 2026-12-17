use std::rc::Rc;

use kg_domain::ToolStatus;

use super::{Row, RowKind};

pub(super) fn settles(row: &Row, id: u64) -> bool {
    if row.id == id && matches!(&row.kind, RowKind::Work(_) | RowKind::Thought(_)) {
        return true;
    }
    match &row.kind {
        RowKind::Turn(turn) => turn.members.iter().any(|member| settles(member, id)),
        RowKind::Bundle(members) => members.iter().any(|member| settles(member, id)),
        _ => false,
    }
}

fn open_call(row: &Row) -> bool {
    match &row.kind {
        RowKind::Work(tool) => matches!(
            tool.call.status,
            Some(ToolStatus::Pending | ToolStatus::InProgress)
        ),
        RowKind::Turn(turn) => turn.members.iter().any(|member| open_call(member)),
        RowKind::Bundle(members) => members.iter().any(|member| open_call(member)),
        _ => false,
    }
}

pub(super) fn interrupt_open_calls(rows: &mut [Rc<Row>]) -> bool {
    let mut changed = false;
    for row in rows {
        if !open_call(row) {
            continue;
        }
        changed = true;
        match &mut Rc::make_mut(row).kind {
            RowKind::Work(tool) => tool.call.status = Some(ToolStatus::Interrupted),
            RowKind::Turn(turn) => {
                interrupt_open_calls(&mut turn.members);
            }
            RowKind::Bundle(members) => {
                interrupt_open_calls(members);
            }
            _ => {}
        }
    }
    changed
}
