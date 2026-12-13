//! Every merge refusal is told to any caller, so each is ruled on in the
//! refusal model by the facts its check reads.

use std::collections::BTreeSet;

use worth_merge::Error;

const RULINGS: &str =
    include_str!("../../../../proofs/lean/HostSoundness/RefusalNonInterference.lean");

/// The codes of this crate that the refusal model rules safe to tell.
fn adjudicated() -> BTreeSet<&'static str> {
    let table = RULINGS.split_once("def adjudicated ").unwrap().1;
    let table = table.split_once(")]").unwrap().0;
    let codes = table.split('"').skip(1).step_by(2);
    codes.filter(|code| code.starts_with("MERGE_")).collect()
}

/// One sample of every variant, from the arms of an exhaustive match, so a
/// new variant does not compile here until it has a sample.
macro_rules! every_variant {
    ($($pattern:pat => $sample:expr,)*) => {
        fn every_variant() -> Vec<Error> {
            let samples = vec![$($sample),*];
            for sample in &samples {
                match sample {
                    $($pattern => (),)*
                }
            }
            samples
        }
    };
}

every_variant! {
    Error::CounterOutOfRange => Error::CounterOutOfRange,
    Error::ForeignCounterEvents => Error::ForeignCounterEvents,
    Error::UnionOnlyRemoval { .. } => Error::UnionOnlyRemoval { tag: 1 },
    Error::HistoryUnavailable { .. } => Error::HistoryUnavailable { missing: 1 },
    Error::WalkBudgetExhausted => Error::WalkBudgetExhausted,
    Error::EmptyIntersection => Error::EmptyIntersection,
    Error::DuplicatePlanSubject => Error::DuplicatePlanSubject,
    Error::MalformedPlanDigest => Error::MalformedPlanDigest,
}

#[test]
fn every_merge_refusal_is_safe_and_ruled_on() {
    let specs: Vec<_> = every_variant().iter().map(Error::spec).collect();
    assert!(specs.iter().all(|spec| spec.s8_oracle_safe));
    let codes: BTreeSet<&str> = specs.iter().map(|spec| spec.code).collect();
    assert_eq!(codes.len(), specs.len(), "two refusals share a code");
    assert_eq!(codes, adjudicated());
}
