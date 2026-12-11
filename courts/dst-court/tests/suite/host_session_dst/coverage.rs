//! What the matrix exercised: how each operation answered. Every operation
//! must land at least once, a retirement must retire a keyed run, a tick
//! must fire a schedule and a faulted write must both survive and be lost,
//! so no oracle judges only refusals or no-ops.

use std::collections::BTreeMap;

use super::ops::{Answer, Op};

/// Every operation the matrix must land, by name.
const LANDS: [&str; 24] = [
    "Insert",
    "Edit",
    "Refile",
    "Flag",
    "Delete",
    "Grant",
    "Revoke",
    "Join",
    "Leave",
    "GroupGrant",
    "Delegate",
    "RevokeParent",
    "Advance",
    "Fork",
    "ForkWrite",
    "Merge",
    "Undo",
    "Revert",
    "Protect",
    "Keyed",
    "Notify",
    "Drive",
    "Crash",
    "Fault",
];

/// Operations answered by a note that the matrix must see do something.
const NOTES: [&str; 3] = ["Retire", "Tick", "Fault"];

#[derive(Debug, Default)]
pub struct Tally(BTreeMap<String, u64>);

impl Tally {
    pub fn note(&mut self, op: &Op, answer: &Answer) {
        let name = format!("{op:?}");
        let name = name.split([' ', '(', '{']).next().unwrap_or_default();
        let outcome = match answer {
            Answer::Refused(_) => "refused",
            Answer::Note(note) if note.ends_with(" 0") => "idle",
            Answer::Note(_) => "noted",
            _ => "landed",
        };
        *self.0.entry(format!("{name} {outcome}")).or_default() += 1;
    }

    /// Asserts every floor; a replay of one seed (`WORTH_DST_SEED`) is not
    /// held to them.
    pub fn floors(&self) {
        eprintln!("host_session_dst coverage: {:?}", self.0);
        if std::env::var("WORTH_DST_SEED").is_ok() {
            return;
        }
        let floors = (LANDS.iter().map(|op| format!("{op} landed")))
            .chain(NOTES.iter().map(|op| format!("{op} noted")));
        for floor in floors {
            assert!(
                self.0.get(&floor).is_some_and(|n| *n > 0),
                "coverage: the matrix never reached `{floor}`: {:?}",
                self.0
            );
        }
    }
}
