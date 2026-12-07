//! Review sessions under competing revisions and promotion keys under every
//! record sequence, folded through the real `CustodyLedger` and, with
//! `WORTH_SEMANTIC_GIT_TRACE_DIR`, written for the Lean conformance executable
//! (`proofs/lean/semantic_git`, `SessionDurableCompletesOnce`) to
//! `review_session.ndjson` and `promotion_fate.ndjson`.
use std::fmt::Write as _;

use super::ledger::CustodyLedger;
use super::ledger_tests::{opened, principal, record};
use super::occurrence_trace_tests::write_trace;
use super::record::CustodyRecord;
use super::vocabulary::*;
use super::HomeBranchCustodyDenial as Denial;

/// A small deterministic generator, so the trace is the same on every run.
struct Choices(u64);

impl Choices {
    fn below(&mut self, bound: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % bound
    }
}

fn phase_word(phase: HomeReviewPhase) -> &'static str {
    match phase {
        HomeReviewPhase::Open => "open",
        HomeReviewPhase::Sealed => "sealed",
        HomeReviewPhase::Proposed => "proposed",
        HomeReviewPhase::Settling => "settling",
        HomeReviewPhase::Settled => "settled",
        HomeReviewPhase::Cancelled => "cancelled",
    }
}

fn denial_word(result: &Result<u64, Denial>) -> String {
    match result {
        Ok(_) => "ok".to_owned(),
        Err(Denial::ReviewRevisionMoved { current }) => format!("moved {current}"),
        Err(Denial::ReviewPhase(phase)) => format!("phase {}", phase_word(*phase)),
        Err(Denial::ConflictUnknown) => "conflict_unknown".to_owned(),
        Err(Denial::ConflictsRemain) => "conflicts_remain".to_owned(),
        Err(Denial::Malformed) => "malformed".to_owned(),
        Err(Denial::PromotionSettled) => "promotion_settled".to_owned(),
        Err(other) => panic!("a custody record is refused only as the ledger names: {other:?}"),
    }
}

fn audit(revision: u64) -> HomeBranchAudit {
    HomeBranchAudit {
        principal: principal(),
        operation: "approve_merge".to_owned(),
        branch: "main".to_owned(),
        revision: Some(revision),
        refusal: None,
    }
}

/// One review record, as the trace names it and as the ledger takes it.
fn review_step(
    choices: &mut Choices,
    entry: &HomeReviewEntry,
    step: u64,
) -> (String, CustodyRecord) {
    let review = entry.id;
    let current = entry.revision;
    let revision = match choices.below(4) {
        0 => current.saturating_sub(1),
        1 => current + 1,
        _ => current,
    };
    match choices.below(9) {
        0 | 1 => {
            let conflict = choices.below(3) as u32;
            let choice = choices.below(2) as u8;
            (
                format!(r#"["resolve",{revision},{conflict},{choice}]"#),
                CustodyRecord::ReviewResolved {
                    review,
                    revision,
                    conflict,
                    choice: super::HomeReviewChoice::new(&[choice]).unwrap(),
                    author: principal(),
                },
            )
        }
        2 => {
            let digest = 3 + choices.below(2) as u8;
            (
                format!(r#"["seal",{revision},{digest}]"#),
                CustodyRecord::ReviewSealed {
                    review,
                    revision,
                    digest: [digest; 32],
                    author: principal(),
                },
            )
        }
        3 => (
            format!(r#"["submit",{revision}]"#),
            CustodyRecord::ReviewSubmitted {
                review,
                revision,
                author: principal(),
            },
        ),
        4 => (
            format!(r#"["cancel",{revision}]"#),
            CustodyRecord::ReviewCancelled { review, revision },
        ),
        5 => (
            format!(r#"["begin",{revision}]"#),
            CustodyRecord::SettlementBegun {
                review,
                revision,
                key: [5; 32],
                expected_revision: 4,
                approver: principal(),
            },
        ),
        6 => {
            let landed = 5 + choices.below(2);
            let commit = match entry.candidate {
                Some(candidate) if choices.below(2) == 0 => candidate.review_branch_head,
                _ => 100 + step,
            };
            (
                format!(r#"["land",{landed},{commit}]"#),
                CustodyRecord::SettlementLanded {
                    review,
                    revision: landed,
                    commit,
                    audit: audit(landed),
                },
            )
        }
        7 => (
            r#"["void"]"#.to_owned(),
            CustodyRecord::SettlementVoided { review },
        ),
        _ => {
            let candidate = 70 + step;
            let digest = 7 + choices.below(2) as u8;
            (
                format!(r#"["materialize",{revision},{candidate},{digest}]"#),
                CustodyRecord::ReviewMaterialized {
                    review,
                    revision,
                    candidate: HomeReviewCandidate {
                        review_branch: 3,
                        review_branch_head: candidate,
                        branch_revision: 6,
                        frontier_pin: worth_runtime_world::facade::PinId::from_retention_owner(257),
                    },
                    digest: [digest; 32],
                },
            )
        }
    }
}

fn review_state(entry: &HomeReviewEntry) -> String {
    let resolutions: Vec<String> = entry
        .resolutions
        .iter()
        .map(|(conflict, choice)| format!("[{conflict},{}]", choice.bytes()[0]))
        .collect();
    let digest = entry
        .digest
        .map_or("null".to_owned(), |digest| digest[0].to_string());
    let candidate = entry.candidate.map_or("null".to_owned(), |candidate| {
        candidate.review_branch_head.to_string()
    });
    let settlement = entry.settlement.as_ref();
    let landed = settlement
        .and_then(|settled| settled.landed)
        .map_or("null".to_owned(), |(revision, commit)| {
            format!("[{revision},{commit}]")
        });
    format!(
        r#"{{"phase":"{}","revision":{},"resolutions":[{}],"digest":{digest},"candidate":{candidate},"settling":{},"landed":{landed}}}"#,
        phase_word(entry.phase),
        entry.revision,
        resolutions.join(","),
        settlement.is_some()
    )
}

#[test]
fn review_sessions_compare_and_swap_their_revision() {
    let mut trace = String::new();
    let mut choices = Choices(0x5e55_1011);
    let mut outcomes = std::collections::BTreeSet::new();
    let mut bound_landings = std::collections::BTreeSet::new();
    for conflicts in 0..3u32 {
        for run in 0..1500u32 {
            let mut ledger = CustodyLedger::default();
            let opening = opened(conflicts, run as u8);
            let review = HomeReviewId(record(&mut ledger, opening).unwrap());
            let mut steps = Vec::new();
            for step in 0..9 {
                let entry = ledger.review(review).unwrap();
                let (word, taken) = review_step(&mut choices, entry, step);
                let lands_bound_review = entry.phase == HomeReviewPhase::Settling
                    && entry.candidate.is_some()
                    && matches!(taken, CustodyRecord::SettlementLanded { .. });
                let held = ledger.holds(&taken);
                let result = denial_word(&record(&mut ledger, taken));
                if lands_bound_review {
                    bound_landings.insert(result.clone());
                }
                outcomes.insert(result.split(' ').next().unwrap().to_owned());
                steps.push(format!(
                    r#"{{"step":{word},"held":{held},"result":"{result}"}}"#
                ));
            }
            writeln!(
                trace,
                r#"{{"conflicts":{conflicts},"steps":[{}],"final":{}}}"#,
                steps.join(","),
                review_state(ledger.review(review).unwrap())
            )
            .unwrap();
        }
    }
    for outcome in [
        "ok",
        "moved",
        "phase",
        "conflict_unknown",
        "conflicts_remain",
        "malformed",
    ] {
        assert!(outcomes.contains(outcome), "no step was {outcome}");
    }
    assert_eq!(
        bound_landings,
        ["malformed".to_owned(), "ok".to_owned()].into()
    );
    write_trace("review_session.ndjson", &trace);
}

fn fate_word(fate: HomePromotionFate) -> String {
    match fate {
        HomePromotionFate::Allocated => r#""allocated""#.to_owned(),
        HomePromotionFate::Settling => r#""settling""#.to_owned(),
        HomePromotionFate::Settled { revision, commit } => format!("[{revision},{commit}]"),
        HomePromotionFate::NotCommitted => r#""not_committed""#.to_owned(),
    }
}

#[test]
fn promotion_keys_settle_at_most_once() {
    let intent = HomePromotionIntent {
        fork: 3,
        fork_branch: 8,
        fork_revision: 2,
        fork_commit: 80,
        target_branch: 1,
        expected_revision: 4,
        options: [0; 32],
        principal: principal(),
    };
    let mut trace = String::new();
    let mut settled = 0;
    for length in 0..=5u32 {
        for code in 0..4u64.pow(length) {
            let mut ledger = CustodyLedger::default();
            let promotion = record(
                &mut ledger,
                CustodyRecord::PromotionAllocated(intent.clone()),
            )
            .unwrap();
            let key = ledger.promotion_at(promotion).unwrap();
            let mut steps = Vec::new();
            for step in 0..u64::from(length) {
                let choice = (code / 4u64.pow(step as u32)) % 4;
                let (word, taken) = match choice {
                    0 => (
                        r#"["begin"]"#.to_owned(),
                        CustodyRecord::PromotionBegun {
                            promotion,
                            promoter: principal(),
                        },
                    ),
                    1 => {
                        let (revision, commit) = (3 + 2 * (step % 2), 200 + step);
                        (
                            format!(r#"["land",{revision},{commit}]"#),
                            CustodyRecord::PromotionLanded {
                                promotion,
                                revision,
                                commit,
                            },
                        )
                    }
                    2 => (
                        r#"["release"]"#.to_owned(),
                        CustodyRecord::PromotionReleased { promotion },
                    ),
                    _ => (
                        r#"["void"]"#.to_owned(),
                        CustodyRecord::PromotionVoided { promotion },
                    ),
                };
                let held = ledger.holds(&taken);
                let result = denial_word(&record(&mut ledger, taken));
                steps.push(format!(
                    r#"{{"step":{word},"held":{held},"result":"{result}"}}"#
                ));
            }
            let fate = ledger.promotion(key).unwrap().fate;
            settled += usize::from(matches!(fate, HomePromotionFate::Settled { .. }));
            writeln!(
                trace,
                r#"{{"steps":[{}],"fate":{}}}"#,
                steps.join(","),
                fate_word(fate)
            )
            .unwrap();
        }
    }
    assert!(settled > 0);
    write_trace("promotion_fate.ndjson", &trace);
}
