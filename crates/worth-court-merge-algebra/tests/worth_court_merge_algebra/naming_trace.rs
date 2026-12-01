//! Exhaustive occurrence decisions consumed by the Lean conformance executable.
use std::fmt::Write as _;

use worth_merge_algebra::naming::{decide_naming, NamingVerdict};

#[test]
fn canonical_lineage_decisions_match_the_conformance_inputs() {
    let mut trace = String::new();
    for mask in 0..32 {
        let [target, source, same, target_amend, source_amend] =
            [1, 2, 4, 8, 16].map(|bit| (mask & bit) != 0);
        let verdict = decide_naming(target, source, same, target_amend, source_amend);
        let word = match verdict {
            NamingVerdict::Keep => "keep",
            NamingVerdict::Carry => "carry",
            NamingVerdict::ReconcileFields => "reconcile_fields",
            NamingVerdict::Conflict => "conflict",
        };
        writeln!(trace, r#"{{"mask":{mask},"verdict":"{word}"}}"#).unwrap();
    }
    assert_eq!(
        decide_naming(false, true, false, true, false),
        NamingVerdict::Conflict
    );
    assert_eq!(
        decide_naming(true, true, true, false, false),
        NamingVerdict::ReconcileFields
    );
    if let Some(dir) = std::env::var_os("WORTH_SEMANTIC_GIT_TRACE_DIR") {
        std::fs::write(std::path::Path::new(&dir).join("naming.ndjson"), trace).unwrap();
    }
}
