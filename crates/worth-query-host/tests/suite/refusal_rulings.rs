//! Every refusal the front door raises itself and marks safe is told to any
//! caller, so each is ruled on in the refusal model by the facts its check
//! reads. A refusal wrapped from another crate is ruled on with that crate.

use std::collections::BTreeSet;

use worth_query_host::{CursorRefusal, Error, IdempotencyUnknownReason, MAIN};
use worth_relational::Error as Spine;

const SUBJECT: worth_query_host::EntityId =
    worth_query_host::EntityId::new(worth_id::TableId::new(1), 2, 0);

const RULINGS: &str =
    include_str!("../../../../proofs/lean/HostSoundness/RefusalNonInterference.lean");

/// The codes of this crate that the refusal model rules safe to tell.
fn adjudicated() -> BTreeSet<&'static str> {
    let table = RULINGS.split_once("def adjudicated ").unwrap().1;
    let table = table.split_once(")]").unwrap().0;
    let codes = table.split('"').skip(1).step_by(2);
    codes.filter(|code| code.starts_with("HOST_")).collect()
}

/// One sample of every variant, from the arms of an exhaustive match, so a
/// new variant does not compile here until it has a sample. The `unsampled`
/// carry a recovery point, which only a real archive mints; restoring a home
/// raises both before any principal can call it. A producer's refusal comes
/// only from the commit it stopped.
macro_rules! every_variant {
    (unsampled: $unsampled:pat, $($pattern:pat => $sample:expr,)*) => {
        fn every_variant() -> Vec<Error> {
            let samples = vec![$($sample),*];
            for sample in &samples {
                match sample {
                    $($pattern => (),)*
                    $unsampled => (),
                }
            }
            samples
        }
    };
}

every_variant! {
    unsampled: Error::SpeculativeCut { .. } | Error::RevokedLater(_) | Error::ProducerRefused(_),
    Error::ReachIncomplete { .. } => Error::ReachIncomplete { reach: "order", limit: worth_query_host::TraversalLimit::Rows },
    Error::UnlawfulSummary { .. } => Error::UnlawfulSummary { reduction:"stock",law:"identity" },
    Error::AggregateOverflow { .. } => Error::AggregateOverflow { index: "i" },
    Error::Declaration(_) => Error::Declaration(Box::new(worth_query_decl::Error::InvalidName { name: String::new() })),
    Error::Relational(_) => Error::Relational(Box::new(Spine::NameTaken)),
    Error::Store(_) => Error::Store(Box::new(worth_store::Error::WriterLocked)),
    Error::SpeculativeBranches => Error::SpeculativeBranches,
    Error::Authz(_) => Error::Authz(Box::new(worth_authz::Error::ZeroLimit)),
    Error::Exec(_) => Error::Exec(worth_exec::Error::Cancelled),
    Error::DemandStopped(_) => Error::DemandStopped(worth_exec::ExecutionStop::Cancelled),
    Error::Unsupported { .. } => Error::Unsupported { item: "i", why: "w" },
    Error::Undeclared { .. } => Error::Undeclared { name: "n" },
    Error::NotFound(_) => Error::NotFound(SUBJECT),
    Error::Frozen { .. } => Error::Frozen { owner: SUBJECT },
    Error::Cursor(_) => Error::Cursor(CursorRefusal::Forged),
    Error::Invariant { .. } => Error::Invariant { rule: "r", message: "m".into() },
    Error::HeadMoved { .. } => Error::HeadMoved { branch: MAIN },
    Error::LeaseChanged => Error::LeaseChanged,
    Error::ForeignView => Error::ForeignView,
    Error::Contended { .. } => Error::Contended { attempts: 3 },
    Error::ReleaseUnavailable => Error::ReleaseUnavailable,
    Error::NotExecuted { .. } => Error::NotExecuted { outcome: "replayed" },
    Error::UnknownBookmark => Error::UnknownBookmark,
    Error::BranchName { exists: true } => Error::BranchName { exists: true },
    Error::BranchName { exists: false } => Error::BranchName { exists: false },
    Error::StepUpRequired(_) => Error::StepUpRequired(SUBJECT),
    Error::Withheld { .. } => Error::Withheld { field: "f" },
    Error::GestureOpen(_) => Error::GestureOpen(MAIN),
    Error::SpeculativeBranch { .. } => Error::SpeculativeBranch { branch: MAIN },
    Error::SpeculativeEffect { .. } => Error::SpeculativeEffect { action: "a" },
    Error::UndeclaredWrite { .. } => Error::UndeclaredWrite { action: "a", wrote: "w" },
    Error::SnapshotStale { .. } => Error::SnapshotStale { commit: worth_id::CommitId::from_bytes([4; 32]) },
    Error::ProducerUnregistered { .. } => Error::ProducerUnregistered { producer: "p" },
    Error::CyclicProducerDependency => Error::CyclicProducerDependency,
    Error::QuestionTooLarge => Error::QuestionTooLarge,
    Error::RecipeBinding { .. } => Error::RecipeBinding { recipe: "r" },
    Error::QuestionDeclined { .. } => Error::QuestionDeclined { recipe: "r" },
    Error::EmissionOwner(_) => Error::EmissionOwner(Box::new(worth_query_host::EmissionOwner {producer:"p",table:"t",root:"r",required:"o"})),
    Error::Schema { .. } => Error::Schema {producer:"p", root:"r"},
    Error::BrokenReference(_) => Error::BrokenReference(worth_relational::BrokenReference { row:"r",field:"f",subject:SUBJECT,breach:worth_relational::ReferenceBreach::Missing }),
    Error::ContestedKey { .. } => Error::ContestedKey { row:"r",subject:SUBJECT },
    Error::ProducerOrder {..} => Error::ProducerOrder {problem:worth_relational::OrderProblem::Cycle,path:Box::new([])},
    Error::ProducerDefect { .. } => Error::ProducerDefect { producer: "p", subject: SUBJECT, defect: worth_query_host::ProducerDefect::Codec },
    Error::DerivedField { .. } => Error::DerivedField { row: "r", field: "f", cause: worth_query_decl::FormulaCause::Overflow },
    Error::IdempotencyUnknown { .. } => Error::IdempotencyUnknown { reason: IdempotencyUnknownReason::RetentionExpired },
    Error::Formula { .. } => Error::Formula { entity: "e", field: "f", span: None, reason: "r".into() },
    Error::OutsideFootprint { .. } => Error::OutsideFootprint { reading: "r", row: "w", reduction: None },
    Error::UndeclaredEffect => Error::UndeclaredEffect,
    Error::ObservationUnavailable => Error::ObservationUnavailable,
    Error::InvalidReport => Error::InvalidReport,
    Error::ObservationCapacity => Error::ObservationCapacity,
    Error::ScheduleFailures(_) => Error::ScheduleFailures(Vec::new()),
    Error::LiveClosed => Error::LiveClosed,
    Error::NoMergeContribution => Error::NoMergeContribution,
    Error::AccessDenied { .. } => Error::AccessDenied { record: "r" },
    Error::UnconfinedRead => Error::UnconfinedRead,
    Error::AnswerClosed(_) => Error::AnswerClosed(SUBJECT),
    Error::AnswerRefused(_) => super::supplied_answers::refusal(),
    Error::EffectHandler { .. } => Error::EffectHandler { reason: "r".into() },
}

#[test]
fn every_safe_code_of_the_front_door_is_ruled_on() {
    let mut samples = every_variant();
    samples.push(super::tier_one_producers::an_empty_panel_refused());
    let safe: BTreeSet<&str> = samples
        .iter()
        .map(Error::spec)
        .filter(|spec| spec.s8_oracle_safe && spec.code.starts_with("HOST_"))
        .map(|spec| spec.code)
        .collect();
    assert_eq!(safe, adjudicated());
}
