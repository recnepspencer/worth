//! Every relational refusal maps to one stable spec row: a distinct code,
//! an HTTP error status, a fix hint, and an S8 posture that marks every
//! variant able to reveal what a principal may not observe.

use std::collections::BTreeSet;

use worth_id::{BranchId, CommitId, EntityId, SchemaAspectId, TableId};
use worth_relational::{ConflictReason, Error, HolderCensus, NameHolder, RelationEdge};
use worth_value::GraphBreach;
use worth_value::PersistentNameId;

fn entity() -> EntityId {
    EntityId::new(TableId::new(1), 2, 0)
}

fn name() -> PersistentNameId {
    PersistentNameId::from_bytes([7; 32])
}

/// Pairs one sample of every variant with the arm it must take. The arms
/// form an exhaustive match, so a new variant does not compile here until
/// it has a sample.
macro_rules! every_variant {
    ($($pattern:pat => $sample:expr,)*) => {
        fn every_variant() -> Vec<(&'static str, Error)> {
            vec![$((stringify!($pattern), $sample)),*]
        }

        fn arm(error: &Error) -> &'static str {
            match error {
                $($pattern => stringify!($pattern),)*
            }
        }
    };
}

every_variant! {
    Error::NameTaken => Error::NameTaken,
    Error::TimeUnavailable => Error::TimeUnavailable,
    Error::DecisionUnavailable => Error::DecisionUnavailable,
    Error::ReleaseUnavailable => Error::ReleaseUnavailable,
    Error::OutcomeUnknown(_) => Error::OutcomeUnknown(Box::new(Error::Poisoned)),
    Error::Id(_) => Error::Id(worth_id::Error::CounterExhausted),
    Error::Value(_) => Error::Value(worth_value::Error::InvalidUtf8),
    Error::Ptree(_) => Error::Ptree(worth_ptree::Error::InvertedBox),
    Error::Exec(_) => Error::Exec(worth_exec::Error::Cancelled),
    Error::Merge(_) => Error::Merge(worth_merge::Error::EmptyIntersection),
    Error::Signal(_) => Error::Signal(worth_signal::Error::UnknownSubscriber { subscriber: 1 }),
    Error::Authz(_) => Error::Authz(worth_authz::Error::SecretFieldNotIndexable),
    Error::Store(_) => Error::Store(worth_store::Error::WriterLocked),
    Error::UnknownBranch(_) => Error::UnknownBranch(BranchId::new(9)),
    Error::ReachIncomplete { .. } => Error::ReachIncomplete { reach: "order", limit: worth_relational::TraversalLimit::Rows },
    Error::AggregateOverflow => Error::AggregateOverflow,
    Error::SnapshotStale(_) => Error::SnapshotStale(CommitId::from_bytes([4;32])),
    Error::UnknownCommit(_) => Error::UnknownCommit(CommitId::from_bytes([3; 32])),
    Error::UnknownTable(_) => Error::UnknownTable(TableId::new(9)),
    Error::UnknownAspect(_) => Error::UnknownAspect(SchemaAspectId::new(9)),
    Error::UnknownRelation(_) => Error::UnknownRelation(9),
    Error::ReductionWithheld => Error::ReductionWithheld,
    Error::UnknownEntity(_) => Error::UnknownEntity(entity()),
    Error::UnknownAction(_) => Error::UnknownAction(9),
    Error::UnknownEffect(_) => Error::UnknownEffect(9),
    Error::WrongTable { .. } => Error::WrongTable { expected: TableId::new(1), found: TableId::new(2) },
    Error::Shape { .. } => Error::Shape { aspect: SchemaAspectId::new(1), expected: 2, found: 3 },
    Error::ReservedCluster(_) => Error::ReservedCluster(u64::MAX),
    Error::InvalidInitialOwner(_) => Error::InvalidInitialOwner("empty key"),
    Error::LinkedPick { .. } => Error::LinkedPick {
        producer: worth_relational::ProducerLabel { producer: "drawing.measure", field: None },
        pick: SchemaAspectId::new(2),
    },
    Error::Schema(_) => Error::Schema("a naming scheme is declared twice"),
    Error::Frozen { .. } => Error::Frozen { owner: entity() },
    Error::ClassMoveLimit { .. } => Error::ClassMoveLimit { entity: entity(), limit: 1 },
    Error::Law { .. } => Error::Law { law: GraphBreach::Acyclicity, entity: entity() },
    Error::OneOf { .. } => Error::OneOf { entity: entity() },
    Error::Invariant { .. } => Error::Invariant { name: "positive", entity: entity() },
    Error::FollowBudget { .. } => Error::FollowBudget { rule: "r", limit: 1 },
    Error::RuleViolated { .. } => Error::RuleViolated { rule: "positive", message: "a negative total".into() },
    Error::StillReferencedByBranches { .. } => Error::StillReferencedByBranches { record: entity(), branches: 2 },
    Error::Conflict(ConflictReason::ReadSetChanged) => Error::Conflict(ConflictReason::ReadSetChanged),
    Error::Conflict(ConflictReason::WriteWrite) => Error::Conflict(ConflictReason::WriteWrite),
    Error::Conflict(ConflictReason::Rewound) => Error::Conflict(ConflictReason::Rewound),
    Error::Conflict(ConflictReason::ObservationUnavailable) => Error::Conflict(ConflictReason::ObservationUnavailable),
    Error::Conflict(ConflictReason::BranchGone) => Error::Conflict(ConflictReason::BranchGone),
    Error::Contended => Error::Contended,
    Error::HeadMoved { .. } => Error::HeadMoved { branch: BranchId::new(1), heads:None },
    Error::LeaseChanged => Error::LeaseChanged,
    Error::SharingMoved { .. } => Error::SharingMoved { branch: BranchId::new(1) },
    Error::TagMoved => Error::TagMoved,
    Error::NothingToUndo => Error::NothingToUndo,
    Error::NothingToRedo => Error::NothingToRedo,
    Error::EffectAlreadySent { .. } => Error::EffectAlreadySent { effect: 1 },
    Error::StaleClaim { .. } => Error::StaleClaim { effect: 1 },
    Error::EffectClosed { .. } => Error::EffectClosed { effect: 1 },
    Error::EffectState { .. } => Error::EffectState { effect: 1 },
    Error::ForeignView => Error::ForeignView,
    Error::EffectPinMismatch { .. } => Error::EffectPinMismatch { effect: 1 },
    Error::GestureActive(_) => Error::GestureActive(BranchId::new(2)),
    Error::NotAGesture(_) => Error::NotAGesture(BranchId::new(2)),
    Error::BranchPinned(_) => Error::BranchPinned(BranchId::new(2)),
    Error::MainBranch => Error::MainBranch,
    Error::MergeConflicts { .. } => Error::MergeConflicts { conflicts: 2 },
    Error::AskedThenChanged => Error::AskedThenChanged,
    Error::StalePlan(_) => Error::StalePlan(worth_relational::StalePlanReason::EvidenceChanged),
    Error::ActionPlanSpent => Error::ActionPlanSpent,
    Error::MergePlanChanged => Error::MergePlanChanged,
    Error::Stage { .. } => Error::Stage { stage: 1, cause: Box::new(Error::OneOf { entity: entity() }) },
    Error::Naming(_) => Error::Naming("a merge needs a name"),
    Error::DuplicateBirth { .. } => Error::DuplicateBirth {
        identity: name(),
        first: Box::new(NameHolder::Entity(entity())),
        second: Box::new(NameHolder::Relation(RelationEdge::new(4, entity(), entity()))),
    },
    Error::LineagePostureMismatch { .. } => Error::LineagePostureMismatch { identity: name() },
    Error::InvalidMergeKeeper { .. } => Error::InvalidMergeKeeper { keeper: name() },
    Error::UnknownName(_) => Error::UnknownName(name()),
    Error::DanglingReference { .. } => Error::DanglingReference { entity: entity(), what: "a half edge" },
    Error::TopologicalRankCycle { .. } => Error::TopologicalRankCycle { owner: entity() },
    Error::IdentifiedEdge { .. } => Error::IdentifiedEdge { entity: entity(), what: "a second row on one pair of endpoints" },
    Error::Corrupt(_) => Error::Corrupt("tag row"),
    Error::ProducerRefused(_) => Error::ProducerRefused(Box::new(worth_relational::RefusedProducer {
        label: worth_relational::ProducerLabel { producer: "bank.hold", field: None },
        version: 1,
        subject: entity(),
        refusal: worth_relational::Refusal::encode(&7u64).unwrap(),
        shown: None,
    })),
    Error::ProducerDefect { .. } => Error::ProducerDefect {
        label: worth_relational::ProducerLabel { producer: "bank.hold", field: None },
        subject: entity(),
        defect: worth_relational::ProducerDefect::Undeclared,
    },
    Error::IndexSource { .. } => Error::IndexSource { index: "bank.by_name" },
    Error::EmissionOwner {..} => Error::EmissionOwner {output: worth_id::SchemaAspectId::new(1),table:worth_id::TableId::new(2),root:worth_id::TableId::new(3),required:worth_id::TableId::new(4)},
    Error::MissingRankedFootprint {..} => Error::MissingRankedFootprint {output: worth_id::SchemaAspectId::new(1),root:worth_id::TableId::new(1)},
    Error::BrokenReference(_) => Error::BrokenReference(worth_relational::BrokenReference { row:"r",field:"f",subject:entity(),breach:worth_relational::ReferenceBreach::Missing }),
    Error::ContestedKey { .. } => Error::ContestedKey { row:"r",subject:entity() },
    Error::ProducerOrder {..} => Error::ProducerOrder {problem:worth_relational::OrderProblem::Cycle,path:Box::new([])},
    Error::DerivedCycle { .. } => Error::DerivedCycle { entity: entity(), output: SchemaAspectId::new(3) },
    Error::CoDisclosedGrant { .. } => Error::CoDisclosedGrant { entity: entity() },
    Error::ExpectationFailed { .. } => Error::ExpectationFailed { entity: entity() },
    Error::EffectPosture { .. } => Error::EffectPosture { branch: BranchId::new(2) },
    Error::HomeClosed => Error::HomeClosed,
    Error::HoldersRemain(_) => Error::HoldersRemain(HolderCensus { sessions: 1, ..HolderCensus::default() }),
    Error::BranchNeedsReconciliation { .. } => Error::BranchNeedsReconciliation { branch: BranchId::new(2) },
    Error::UploadFinished => Error::UploadFinished,
    Error::CorruptBlob { .. } => Error::CorruptBlob { chunk: "00ff".into() },
    Error::BreakGlass(_) => Error::BreakGlass("an elevation must give a reason"),
    Error::EffectDispatchHeld { .. } => Error::EffectDispatchHeld { effect: 1 },
    Error::EnvironmentForkSharesHome { .. } => Error::EnvironmentForkSharesHome { home: worth_id::HomeId::from_bytes([1; 16]) },
    Error::ExternalEffectCannotRewind { .. } => Error::ExternalEffectCannotRewind { commit: CommitId::from_bytes([3; 32]), effect: 1 },
    Error::UnknownBranchPolicy(_) => Error::UnknownBranchPolicy(worth_authz::BranchPolicyId::new(7)),
    Error::ApprovalsBypassed(_) => Error::ApprovalsBypassed(worth_authz::BranchPolicyId::new(7)),
    Error::GateRefused { .. } => Error::GateRefused { gate: worth_authz::GateId::new(9), subject: None, reason: None },
    Error::Poisoned => Error::Poisoned,
    Error::SpeculativeBranches => Error::SpeculativeBranches,
}

#[test]
fn every_sample_takes_its_own_arm() {
    for (pattern, error) in every_variant() {
        assert_eq!(arm(&error), pattern);
    }
}

#[test]
fn spec_codes_are_distinct_screaming_snake_identifiers() {
    let samples = every_variant();
    let codes: BTreeSet<&str> = samples.iter().map(|(_, error)| error.spec().code).collect();
    assert_eq!(codes.len(), samples.len(), "two variants share a code");
    for code in codes {
        let owned = ["REL_", "STORE_", "MERGE_", "AUTHZ_"];
        assert!(owned.iter().any(|owner| code.starts_with(owner)), "{code}");
        assert!(
            code.bytes().all(|b| b.is_ascii_uppercase() || b == b'_'),
            "{code}"
        );
    }
}

#[test]
fn spec_rows_carry_an_http_error_status_and_a_fix_hint() {
    for (pattern, error) in every_variant() {
        let spec = error.spec();
        assert!((400..=599).contains(&spec.http_status), "{pattern}");
        assert!(spec.fix_hint.ends_with('.'), "{pattern}: {}", spec.fix_hint);
    }
}

#[test]
fn variants_that_can_reveal_withheld_state_are_marked_s8_unsafe() {
    let unsafe_codes: BTreeSet<&str> = every_variant()
        .iter()
        .filter(|(_, error)| !error.spec().s8_oracle_safe)
        .map(|(_, error)| error.spec().code)
        .collect();
    for code in [
        "REL_UNKNOWN_ENTITY",
        "REL_LAW",
        "REL_CLASS_MOVE_LIMIT",
        "REL_DUPLICATE_BIRTH",
        "REL_DANGLING_REFERENCE",
        "REL_DERIVED_CYCLE",
        "REL_IDENTIFIED_EDGE",
        "REL_STILL_REFERENCED",
        "REL_MERGE_CONFLICTS",
        "REL_ASKED_THEN_CHANGED",
        "REL_GATE_REFUSED",
        "AUTHZ_SECRET_FIELD_NOT_INDEXABLE",
    ] {
        assert!(unsafe_codes.contains(code), "{code} must be S8-unsafe");
    }
}

const RULINGS: &str =
    include_str!("../../../../proofs/lean/HostSoundness/RefusalNonInterference.lean");

/// The codes of this crate that the refusal model rules safe to tell.
fn adjudicated() -> BTreeSet<&'static str> {
    let table = RULINGS.split_once("def adjudicated ").unwrap().1;
    let table = table.split_once(")]").unwrap().0;
    let codes = table.split('"').skip(1).step_by(2);
    codes.filter(|code| code.starts_with("REL_")).collect()
}

/// A safe code is told to any caller, so each is ruled on in the refusal
/// model: marking a new one safe fails here until it has a ruling.
#[test]
fn every_safe_code_is_ruled_on() {
    let published = Error::GateRefused {
        gate: worth_authz::GateId::new(9),
        reason: Some("capped"),
        subject: None,
    };
    let samples = every_variant().into_iter().map(|(_, error)| error);
    let safe: BTreeSet<&str> = samples
        .chain([published])
        .map(|error| error.spec())
        .filter(|spec| spec.s8_oracle_safe && spec.code.starts_with("REL_"))
        .map(|spec| spec.code)
        .collect();
    assert_eq!(safe, adjudicated());
}

/// A gate may judge rows the mover cannot read, so its refusal is told to
/// the mover only under a tag its author published.
#[test]
fn a_gate_refusal_is_safe_only_under_a_declared_public_reason() {
    let refused = |reason| {
        let gate = worth_authz::GateId::new(9);
        Error::GateRefused {
            gate,
            reason,
            subject: None,
        }
        .spec()
    };
    let (withheld, published) = (refused(None), refused(Some("capped")));
    assert!(!withheld.s8_oracle_safe && withheld.gate_reason.is_none());
    assert!(published.s8_oracle_safe);
    assert_eq!(published.gate_reason, Some("capped"));
    assert_eq!(published.code, withheld.code);
    // The model's tripped gate, untagged then tagged: 1 withheld, 2 told.
    let answers = [withheld, published].map(|spec| if spec.s8_oracle_safe { "2" } else { "1" });
    let vector = RULINGS
        .split_once("def gateVector : List Nat := [")
        .unwrap()
        .1;
    assert_eq!(vector.split_once(']').unwrap().0, answers.join(", "));
}

#[test]
fn a_wrapped_storage_refusal_keeps_the_store_spec() {
    let store = worth_store::Error::Corrupt {
        name: "wal".into(),
        offset: 0,
        reason: "crc",
    };
    assert_eq!(Error::Store(store.clone()).spec(), store.spec());
    assert!(
        Error::Store(worth_store::Error::WriterLocked)
            .spec()
            .retryable
    );
}

#[test]
fn a_wrapped_merge_or_authorization_refusal_keeps_its_owners_spec() {
    let merge = worth_merge::Error::MalformedPlanDigest;
    assert_eq!(Error::Merge(merge).spec(), merge.spec());
    let authz = worth_authz::Error::ZeroLimit;
    assert_eq!(Error::Authz(authz.clone()).spec(), authz.spec());
}

#[test]
fn a_refused_stage_keeps_its_cause_posture_under_its_own_code() {
    let cause = Error::Law {
        law: GraphBreach::Uniqueness,
        entity: entity(),
    };
    let staged = Error::Stage {
        stage: 3,
        cause: Box::new(cause.clone()),
    }
    .spec();
    assert_eq!(staged.code, "REL_STAGE");
    assert_eq!(staged.kind, cause.spec().kind);
    assert_eq!(staged.s8_oracle_safe, cause.spec().s8_oracle_safe);
    assert_eq!(staged.http_status, cause.spec().http_status);
}

#[test]
fn refusal_messages_describe_problems_without_rust_identifiers() {
    for (pattern, error) in every_variant() {
        let message = error.to_string();
        assert!(!message.contains("::"), "{pattern}: {message}");
        for identifier in [
            "SchemaBuilder",
            "Home",
            "HolderCensus",
            "NameHolder",
            "PersistentNameId",
        ] {
            assert!(!message.contains(identifier), "{pattern}: {message}");
        }
    }
}

#[test]
fn installation_preserves_declaration_refusals() -> Result<(), Error> {
    use worth_relational::{IndexDecl, NamingScheme, Schema};

    let invalid = Schema::builder().index(IndexDecl::Reduction {
        aspect: SchemaAspectId::new(4),
        unit: "cents",
    });
    assert!(matches!(
        invalid.build(),
        Err(Error::Schema("missing reduction binding"))
    ));

    let schema = Schema::builder().naming(NamingScheme::new(7)).build()?;
    assert!(matches!(
        schema.split_label(7, 1, &42_u64),
        Err(Error::Naming("the scheme has no typed split roles"))
    ));
    Ok(())
}
