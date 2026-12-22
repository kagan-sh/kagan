use kg_domain::{Event, EventKind, Role};

pub(crate) const FALLBACK_CONTINUE_SUFFIX: &str =
    " This is a fresh session; the earlier conversation is replayed from the transcript.";

pub(crate) fn is_fallback_notice(text: &str) -> bool {
    text.ends_with(FALLBACK_CONTINUE_SUFFIX)
}

const HISTORY_MAX_MESSAGES: usize = 20;
const HISTORY_MAX_CHARS: usize = 8000;

pub(crate) fn bounded_history(events: Vec<Event>) -> String {
    let mut rows: Vec<(String, String)> = Vec::new();
    for event in events {
        if let EventKind::Message { role, text, .. } = event.kind {
            let who = match role {
                Role::User => "You",
                Role::Agent => "Agent",
            };
            let mut line = text.trim().to_owned();
            if line.len() > 1000 {
                line.truncate(line.floor_char_boundary(1000));
            }
            if !line.is_empty() {
                rows.push((who.to_owned(), line));
            }
        }
    }
    if rows.is_empty() {
        return String::new();
    }
    if rows.len() > HISTORY_MAX_MESSAGES {
        rows.drain(..rows.len() - HISTORY_MAX_MESSAGES);
    }
    let header = "Earlier conversation (most recent last):\n";
    let budget = HISTORY_MAX_CHARS.saturating_sub(header.len());
    let mut tail_first: Vec<&(String, String)> = Vec::new();
    let mut used = 0usize;
    for row in rows.iter().rev() {
        let entry_len = row.0.len() + 2 + row.1.len() + 1;
        if used + entry_len > budget {
            break;
        }
        used += entry_len;
        tail_first.push(row);
    }
    let mut out = String::from(header);
    for (who, line) in tail_first.iter().rev() {
        out.push_str(who);
        out.push_str(": ");
        out.push_str(line);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use kg_domain::{ThreadId, Timestamp};

    fn message(seq: u64, role: Role, text: &str) -> Event {
        Event {
            thread_id: ThreadId("thr_test".into()),
            seq,
            at: Timestamp(i64::try_from(seq).unwrap_or(i64::MAX)),
            kind: EventKind::Message {
                role,
                text: text.into(),
                message_id: None,
                origin: None,
                attachments: Vec::new(),
            },
        }
    }

    #[test]
    fn a_long_line_cuts_on_a_char_boundary_and_empty_rows_seed_nothing() {
        let text = format!("{}é", "a".repeat(999));
        let out = bounded_history(vec![message(1, Role::User, &text)]);
        assert!(out.starts_with("Earlier conversation"), "{out:?}");
        assert!(
            out.contains(&format!("You: {}", "a".repeat(999))),
            "{out:?}"
        );
        assert!(
            !out.contains('é'),
            "the split character is dropped, not kept half: {out:?}"
        );
        assert!(bounded_history(Vec::new()).is_empty());
        assert!(
            bounded_history(vec![message(1, Role::User, "   ")]).is_empty(),
            "blank rows seed nothing"
        );
    }

    #[test]
    fn a_budget_overrun_keeps_the_newest_turns_in_order() {
        let mut events: Vec<Event> = (0..9)
            .map(|i| {
                let role = if i % 2 == 0 { Role::User } else { Role::Agent };
                message(i, role, &format!("m{i} {}", "o".repeat(994)))
            })
            .collect();
        events.push(message(9, Role::Agent, "recent reply"));
        let out = bounded_history(events);
        assert!(out.contains("Agent: recent reply"), "{out:?}");
        assert!(out.contains("m8 "), "the newest old turn stays: {out:?}");
        assert!(
            !out.contains("m0 "),
            "the oldest turn gives way to the newest: {out:?}"
        );
        assert!(
            !out.contains("m1 "),
            "the next oldest gives way too: {out:?}"
        );
        assert!(
            out.find("m8 ").unwrap() < out.find("recent reply").unwrap(),
            "the kept turns stay chronological: {out:?}"
        );
        assert!(out.len() <= HISTORY_MAX_CHARS);
    }
}
