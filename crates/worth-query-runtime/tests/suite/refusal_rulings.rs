//! Every refusal the front door raises itself and marks safe is told to any
//! caller, so each is ruled on in the refusal model by the facts its check
//! reads. A refusal wrapped from another crate is ruled on with that crate.

use std::collections::BTreeSet;

use worth_query_runtime::{
    error_from_inner, error_into_inner, AnswerRefusal, CursorRefusal, EmissionOwner, Error,
    ErrorInner, IdempotencyUnknownReason,
};
use worth_relational::{Error as Spine, MAIN};

#[derive(Clone, Debug, worth_query_decl::WorthBinaryValue)]
#[worth(name = "runtime.test.reason")]
struct TestReason(bool);
impl std::fmt::Display for TestReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("r")
    }
}
impl worth_query_decl::lowering::ProducerRefusal for TestReason {}

const SUBJECT: worth_query_decl::EntityId =
    worth_query_decl::EntityId::new(worth_id::TableId::new(1), 2, 0);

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
            samples.into_iter().map(error_from_inner).collect()
        }
    };
}

every_variant! {
    unsampled: ErrorInner::SpeculativeCut { .. }
        | ErrorInner::RevokedLater(_)
        | ErrorInner::ProducerRefused(_),
    ErrorInner::BatchItem { .. } => ErrorInner::BatchItem { index: 2, source: Error::from(Spine::NameTaken) },
    ErrorInner::ReachIncomplete { .. } => ErrorInner::ReachIncomplete { reach: "order", limit: worth_relational::TraversalLimit::Rows },
    ErrorInner::UnlawfulSummary { .. } => ErrorInner::UnlawfulSummary { reduction: "stock", law: "identity" },
    ErrorInner::Declaration(_) => ErrorInner::Declaration(Box::new(worth_query_decl::Error::InvalidName { name: String::new() })),
    ErrorInner::Relational(_) => ErrorInner::Relational(Box::new(Spine::NameTaken)),
    ErrorInner::Store(_) => ErrorInner::Store(Box::new(worth_store::Error::WriterLocked)),
    ErrorInner::SpeculativeBranches => ErrorInner::SpeculativeBranches,
    ErrorInner::Authz(_) => ErrorInner::Authz(Box::new(worth_authz::Error::ZeroLimit)),
    ErrorInner::Exec(_) => ErrorInner::Exec(worth_exec::Error::Cancelled),
    ErrorInner::DemandStopped(_) => ErrorInner::DemandStopped(worth_exec::ExecutionStop::Cancelled),
    ErrorInner::Unsupported { .. } => ErrorInner::Unsupported { item: "i", why: "w" },
    ErrorInner::Undeclared { .. } => ErrorInner::Undeclared { name: "n" },
    ErrorInner::NotFound(_) => ErrorInner::NotFound(SUBJECT),
    ErrorInner::Frozen { .. } => ErrorInner::Frozen { owner: SUBJECT },
    ErrorInner::Cursor(_) => ErrorInner::Cursor(CursorRefusal::Forged),
    ErrorInner::Invariant(_) => error_into_inner(Error::invariant_violation("r", "m")),
    ErrorInner::HeadMoved { .. } => ErrorInner::HeadMoved { branch: MAIN, heads:None },
    ErrorInner::LeaseChanged => ErrorInner::LeaseChanged,
    ErrorInner::ForeignView => ErrorInner::ForeignView,
    ErrorInner::Contended { .. } => ErrorInner::Contended { attempts: 3 },
    ErrorInner::Indeterminate => ErrorInner::Indeterminate,
    ErrorInner::ReleaseUnavailable => ErrorInner::ReleaseUnavailable,
    ErrorInner::IdempotencyConflict => ErrorInner::IdempotencyConflict,
    ErrorInner::InFlight => ErrorInner::InFlight,
    ErrorInner::UnknownBookmark => ErrorInner::UnknownBookmark,
    ErrorInner::BranchName { exists: true } => ErrorInner::BranchName { exists: true },
    ErrorInner::BranchName { exists: false } => ErrorInner::BranchName { exists: false },
    ErrorInner::StepUpRequired(..) => ErrorInner::StepUpRequired(SUBJECT,None),
    ErrorInner::Withheld { .. } => ErrorInner::Withheld { field: "f" },
    ErrorInner::SpeculativeBranch { .. } => ErrorInner::SpeculativeBranch { branch: MAIN },
    ErrorInner::SpeculativeEffect { .. } => ErrorInner::SpeculativeEffect { action: "a" },
    ErrorInner::Write(worth_query_runtime::WriteViolation { reason: worth_query_runtime::WriteReason::Derived, .. }) => ErrorInner::Write(worth_query_runtime::WriteViolation{action:"a",entity:"w",field:Some("total"),verb:worth_query_decl::lowering::EditVerb::Set,reason:worth_query_runtime::WriteReason::Derived}),
    ErrorInner::Write(_) => ErrorInner::Write(worth_query_runtime::WriteViolation{action:"a",entity:"w",field:None,verb:worth_query_decl::lowering::EditVerb::Set,reason:worth_query_runtime::WriteReason::Undeclared}),
    ErrorInner::SnapshotStale { .. } => ErrorInner::SnapshotStale { commit: worth_id::CommitId::from_bytes([4; 32]) },
    ErrorInner::ProducerUnregistered { .. } => ErrorInner::ProducerUnregistered { producer: "p" },
    ErrorInner::CyclicProducerDependency => ErrorInner::CyclicProducerDependency,
    ErrorInner::QuestionTooLarge => ErrorInner::QuestionTooLarge,
    ErrorInner::RecipeBinding { .. } => ErrorInner::RecipeBinding { recipe: "r",reason:worth_query_runtime::RecipeBinding::Missing },
    ErrorInner::QuestionDeclined { .. } => ErrorInner::QuestionDeclined { recipe: "r" },
    ErrorInner::EmissionOwner(_) => ErrorInner::EmissionOwner(Box::new(EmissionOwner { producer: "p", table: "t", root: "r", required: "o" })),
    ErrorInner::Schema { .. } => ErrorInner::Schema { producer: "p", root: "r" },
    ErrorInner::ProducerOrder { .. } => ErrorInner::ProducerOrder { problem: worth_relational::OrderProblem::Cycle, path: Box::new([]) },
    ErrorInner::ProducerDefect { .. } => ErrorInner::ProducerDefect { producer: "p", subject: SUBJECT, defect: worth_relational::ProducerDefect::Codec },
    ErrorInner::DerivedField { .. } => ErrorInner::DerivedField { row: "r", field: "f", cause: worth_query_decl::lowering::FormulaCause::Overflow },
    ErrorInner::IdempotencyUnknown { .. } => ErrorInner::IdempotencyUnknown { reason: IdempotencyUnknownReason::RetentionExpired },
    ErrorInner::Formula(_) => error_into_inner(Error::from(worth_query_settle::SettleError::Formula {
        entity: "e",
        field: "f",
        span: None,
        reason: "r".into(),
    })),
    ErrorInner::OutsideFootprint { .. } => ErrorInner::OutsideFootprint { reading: "r", row: "w", reduction: None },
    ErrorInner::UndeclaredEffect => ErrorInner::UndeclaredEffect,
    ErrorInner::ObservationUnavailable => ErrorInner::ObservationUnavailable,
    ErrorInner::InvalidReport => ErrorInner::InvalidReport,
    ErrorInner::ObservationCapacity => ErrorInner::ObservationCapacity,
    ErrorInner::ScheduleFailures(_) => ErrorInner::ScheduleFailures(Vec::new()),
    ErrorInner::LiveClosed => ErrorInner::LiveClosed,
    ErrorInner::NoMergeContribution => ErrorInner::NoMergeContribution,
    ErrorInner::UnresolvedConflicts(_) => ErrorInner::UnresolvedConflicts(vec!["#2 field".into()]),
    ErrorInner::AccessDenied { .. } => ErrorInner::AccessDenied { record: "r" },
    ErrorInner::UnconfinedRead => ErrorInner::UnconfinedRead,
    ErrorInner::UnbornQuestionSubject(_) => ErrorInner::UnbornQuestionSubject(SUBJECT),
    ErrorInner::AnswerClosed(_) => ErrorInner::AnswerClosed(SUBJECT),
    ErrorInner::AnswerRefused(_) => ErrorInner::AnswerRefused(Box::new(
        AnswerRefusal::new("a", &TestReason(true)).unwrap(),
    )),
    ErrorInner::EffectHandler { .. } => ErrorInner::EffectHandler { reason: "r".into() },
}

#[test]
fn external_refusals_keep_input_detail_and_hide_undisclosed_evidence() {
    let input = AnswerRefusal::new("survey", &TestReason(true)).unwrap();
    let input = error_from_inner(ErrorInner::AnswerRefused(Box::new(input)));
    assert_eq!(
        input.external_refusal(),
        (input.spec(), Some(("survey", "r")))
    );
    let hidden = Error::invariant_violation("private.rate", "rate was 120");
    let withheld = Error::from(worth_query_decl::Error::Withheld { field: "salary" });
    let absent = Error::not_found_entity(SUBJECT);
    for refusal in [hidden, withheld, absent, Error::release_unavailable()] {
        assert_eq!(refusal.external_refusal(), (Error::NOT_AVAILABLE, None));
    }
}

#[test]
fn every_safe_code_of_the_front_door_is_ruled_on() {
    let samples = every_variant();
    let safe: BTreeSet<&str> = samples
        .iter()
        .map(Error::spec)
        .filter(|spec| spec.s8_oracle_safe && spec.code.starts_with("HOST_"))
        .map(|spec| spec.code)
        .collect();
    assert_eq!(safe, adjudicated());
}

#[test]
fn relational_broken_reference_and_contested_key_preserve_metadata_and_category() {
    let broken = Error::from(Spine::BrokenReference(worth_relational::BrokenReference {
        row: "r",
        field: "f",
        subject: SUBJECT,
        breach: worth_relational::ReferenceBreach::Missing,
    }));
    assert_eq!(broken.code(), "REL_BROKEN_REFERENCE");
    assert_eq!(broken.category(), worth_query_runtime::ErrorKind::Invalid);

    let contested = Error::from(Spine::ContestedKey {
        row: "r",
        subject: SUBJECT,
    });
    assert_eq!(contested.code(), "REL_CONTESTED_KEY");
    assert_eq!(
        contested.category(),
        worth_query_runtime::ErrorKind::Conflict
    );
}
