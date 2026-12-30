//! Each observation covers an independent edit. Record transitions from
//! transfer callbacks and results through the public committed pin.
//! Counts are zero for tables absent from a scenario. Binding observes the
//! stud owner, surviving note target, or immediate receipt source edge.
use super::{claim_transfer, ranked_targets};
use std::fmt::Write;

pub(super) struct Observation {
    pub callbacks: Vec<&'static str>,
    pub changed: bool,
    pub contested: bool,
    pub holders: usize,
    pub position: u64,
    pub notes: usize,
    pub bookmarks: usize,
    pub bound: bool,
}

#[test]
fn ranked_cohort_close() {
    let (changed, bound) = crate::suite::keyed_outputs::immediate_links::issue_receipt();
    let receipt = Observation {
        callbacks: Vec::new(),
        changed,
        contested: false,
        holders: 0,
        position: 0,
        notes: 0,
        bookmarks: 0,
        bound,
    };
    let mut recorded = String::from(
        "{\n  \"#meta\": { \"format\": \"ITF\" },\n  \"vars\": [\"trace\"],\n  \"states\": [\n    { \"#meta\": { \"index\": 0 } }",
    );
    for (i, (op, input, o)) in [
        ("raise", 4, claim_transfer::move_peg(4)),
        ("raise", 5, claim_transfer::move_peg(5)),
        ("scout", 4, ranked_targets::scout_tag(4)),
        ("scout", 5, ranked_targets::scout_tag(5)),
        ("withdraw", 0, ranked_targets::withdraw(false)),
        ("withdraw", 1, ranked_targets::withdraw(true)),
        ("receipt", 0, receipt),
    ]
    .into_iter()
    .enumerate()
    {
        write!(
            recorded,
            r##",
    {{ "#meta": {{ "index": {} }}, "op": "{op}", "input": {{ "#bigint": "{input}" }},
      "callbacks": {:?}, "changed": {}, "contested": {},
      "holders": {{ "#bigint": "{}" }}, "position": {{ "#bigint": "{}" }},
      "notes": {{ "#bigint": "{}" }}, "bookmarks": {{ "#bigint": "{}" }}, "bound": {} }}"##,
            i + 1,
            o.callbacks,
            o.changed,
            o.contested,
            o.holders,
            o.position,
            o.notes,
            o.bookmarks,
            o.bound
        )
        .unwrap();
    }
    recorded.push_str("\n  ]\n}\n");
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../proofs/quint/relational/ranked_cohort_close.itf.json"
    );
    if std::env::var("WORTH_BLESS_TRACES").as_deref() == Ok("1") {
        std::fs::write(path, &recorded).unwrap();
    }
    assert_eq!(recorded, std::fs::read_to_string(path).unwrap());
}
