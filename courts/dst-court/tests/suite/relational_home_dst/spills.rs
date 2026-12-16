//! Long fields: notes of 16 KiB to 128 KiB, which a row stores outside
//! itself, and which commits a blob sweep may have left without them.

use std::collections::BTreeSet;

use worth_id::CommitId;
use worth_value::{InlineBytes, Value};

use super::model::Model;
use super::Sim;

/// A long note, bytes or text, so every branch movement, checkpoint, cold
/// open and blob sweep of the run carries long fields beside short ones.
pub(super) fn long_note(sim: &mut Sim) -> Vec<Value> {
    let length = (16 << 10) + sim.rng.range(0, 112 << 10) as usize;
    let fill = b'a' + sim.rng.range(0, 25) as u8;
    let note = vec![fill; length];
    vec![if sim.rng.chance(1, 2) {
        Value::Bytes(InlineBytes::try_new(note).expect("a note within the stored limit"))
    } else {
        Value::text(String::from_utf8(note).expect("letters"))
    }]
}

/// Whether no branch still reaches `commit`: neither a head nor a redo
/// line has it in its history. A sweep keeps the long fields of every
/// commit a branch reaches, so only such a commit may have lost its own,
/// and replaying it is then refused, never landed without them.
pub(super) fn unreached(model: &Model, commit: CommitId) -> bool {
    let mut tips: Vec<CommitId> = (model.branches.values())
        .flat_map(|branch| [Some(branch.head), branch.redo])
        .flatten()
        .collect();
    let mut seen = BTreeSet::new();
    while let Some(id) = tips.pop() {
        if id == commit {
            return false;
        }
        if seen.insert(id) {
            tips.extend(
                model
                    .commits
                    .get(&id)
                    .into_iter()
                    .flat_map(|node| &node.parents),
            );
        }
    }
    true
}
