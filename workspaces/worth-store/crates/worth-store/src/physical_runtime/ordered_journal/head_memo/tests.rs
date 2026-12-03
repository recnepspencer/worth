//! Replays the decided trace of `specs/lean/journal_head_memo`
//! (`vectorTrace_reads`, `vectorTrace_out`) on the real memo.
use worth_store_physical_format::PersistedRecordIdentity;

use super::super::frame::JournalRecordHeader;
use super::FramedHead;
use crate::physical_runtime::ordered_journal::{OrderedJournalName, OrderedJournalState};

enum Step {
    Commit(u64),
    Plan(u64),
    Reopen,
}

fn record(ordinal: u64) -> PersistedRecordIdentity {
    PersistedRecordIdentity::new([5; 16], ordinal).expect("nonzero ordinal")
}

#[test]
fn head_memo_reproduces_the_lean_model_vectors() {
    use Step::{Commit, Plan, Reopen};
    let journal = OrderedJournalName::relational_canonical_commits();
    let trace = [
        Commit(1),
        Plan(1),
        Plan(1),
        Commit(2),
        Plan(1),
        Plan(2),
        Reopen,
        Plan(2),
    ];
    let mut state = OrderedJournalState::default();
    let mut remembered = Vec::new();
    let mut answers = Vec::new();
    for step in trace {
        match step {
            Commit(ordinal) => {
                let framed = JournalRecordHeader::successor(journal, None, &[ordinal as u8; 9])
                    .expect("first entry frames");
                remembered.push((ordinal, framed.decoded_as(record(ordinal))));
                let head = FramedHead {
                    journal,
                    record_index: 0,
                    header: framed,
                };
                state.remember_heads(vec![head], &[record(ordinal)]);
            }
            Plan(ordinal) => {
                answers.push((ordinal, state.take_head_header(journal, record(ordinal))))
            }
            Reopen => state = OrderedJournalState::default(),
        }
    }
    let reads = answers
        .iter()
        .filter(|(_, header)| header.is_none())
        .count();
    assert_eq!(reads, 3, "vectorTrace_reads");
    let hits: Vec<_> = answers
        .iter()
        .map(|(ordinal, header)| header.is_some().then_some(*ordinal))
        .collect();
    assert_eq!(hits, [Some(1), None, None, Some(2), None]);
    for (ordinal, header) in answers.into_iter().filter(|(_, header)| header.is_some()) {
        let (_, expected) = remembered
            .iter()
            .find(|(committed, _)| *committed == ordinal)
            .expect("a hit answers a committed head");
        assert!(
            header == *expected,
            "a hit answers the decoded head {ordinal}"
        );
    }
}
