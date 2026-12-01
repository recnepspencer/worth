//! The ordinary workflow shares the emergency review entity and relation.

use super::{close, fixture, program, scope, session, Session};
use fixture::{
    capability::elevated::{CapabilityReviewKind, CapabilityReviewStatus},
    routine_review::{RecordReview, RoutineReview, REVIEW},
    Account, CapabilityReview, CapabilityReviewFacts, CapabilityReviewResource, ExecutionRecords,
    IdentityExecutionSchema as Schema,
};
use std::{path::Path, sync::Arc};
use worth_query_decl::facade::{
    application_operation::ApplicationMutationBinding, application_schema::fragment::select_field,
};
use worth_query_host::facade::{
    application_entry::{
        WorthQueryApplicationMutationOutcome, WorthQueryApplicationRequestExt as _,
    },
    branches::{BranchName, MergeOutcome, PreviewOutcome, RefSpec, SemanticChange},
    primary_graph::{
        CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
        WorthQueryApplicationAttemptDenial, WorthQueryApplicationEntityKey,
        WorthQueryInvariantMutationTarget, WorthQueryOperationDurableCapability,
    },
    runtime::{time::ControlledTime, ExecutionAllocationPolicy},
};

macro_rules! review_field {
    ($name:literal, $value:ty) => {
        select_field::<_, _, _, $value, _, _>(
            ExecutionRecords,
            CapabilityReview,
            CapabilityReviewFacts,
            $name,
        )
    };
}

pub(super) struct Handler;

impl OperationHandler<Schema, RecordReview> for Handler {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        Some(&[WorthQueryOperationDurableCapability::RelationalMutation])
    }

    fn decide(
        &self,
        _: &(),
        reader: &mut DecisionReader<'_, '_, '_, Schema, RecordReview>,
    ) -> Result<WorthQueryInvariantMutationTarget<Schema, Account>, HandlerFailure<()>> {
        let account = reader
            .resolve_entity(RecordReview::scope_field(), "account-1".into())
            .map_err(HandlerFailure::Execution)?;
        reader
            .mutation_target(&account)
            .map_err(HandlerFailure::Execution)
    }

    fn build_candidate(
        &self,
        _: &(),
        account: WorthQueryInvariantMutationTarget<Schema, Account>,
        writer: &mut CandidateWriter<'_, Schema, RecordReview>,
    ) -> Result<(), HandlerFailure<()>> {
        let written = (|| {
            let account = writer.projected_entity(&account)?;
            let review = writer.create_entity(
                CapabilityReview::reference(),
                WorthQueryApplicationEntityKey::new(REVIEW).unwrap(),
            )?;
            writer.initialize_field(
                &review,
                review_field!("CapabilityReviewIdentity", String),
                REVIEW.to_owned(),
            )?;
            writer.initialize_field(
                &review,
                review_field!("CapabilityReviewKindField", CapabilityReviewKind),
                CapabilityReviewKind::Routine,
            )?;
            writer.initialize_field(
                &review,
                review_field!("CapabilityReviewStatusField", CapabilityReviewStatus),
                CapabilityReviewStatus::Required,
            )?;
            writer.link(
                CapabilityReviewResource::reference(),
                REVIEW,
                &review,
                &account,
            )?;
            Ok::<(), WorthQueryApplicationAttemptDenial>(())
        })();
        written.map_err(|cause| HandlerFailure::Execution(HandlerExecutionDenial::new(cause)))
    }
}

#[test]
fn an_ordinary_review_sharing_elevation_kinds_is_disclosed_and_transfers() {
    ordinary_review(None);
    let path = super::super::fixture::location();
    ordinary_review(Some(&path));
}

fn ordinary_review(path: Option<&Path>) {
    let home = program::open(path, Arc::new(ControlledTime::at_unix_secs(100)));
    let owner = session(&home, "alice");
    let scoped_reader = session(&home, "bob");
    let branches = owner.branches();
    let main = owner.branch();
    let before = branches.observe(main).unwrap();
    let name = BranchName::new("routine-review").unwrap();
    let source = branches
        .create_branch(main, &name, before.revision())
        .unwrap()
        .branch();
    record_review(&home, &scoped_reader.clone().on_branch(source));

    let main_ref = RefSpec::Branch(BranchName::new(before.name()).unwrap());
    let source_ref = RefSpec::Branch(name);
    let diff = scoped_reader
        .branches()
        .diff_within(&program::disclosure(), &main_ref, &source_ref)
        .unwrap();
    assert!(diff.changes().iter().any(|change| matches!(
        change, SemanticChange::Entity { entity, .. } if entity.kind() == Some("CapabilityReview")
    )));
    assert!(diff.changes().iter().any(|change| matches!(
        change, SemanticChange::Relation { relation, .. } if relation == "CapabilityReviewResource"
    )));

    let PreviewOutcome::Preview(preview) = branches.preview_merge(main, source).unwrap() else {
        panic!("the ordinary review must be eligible to merge");
    };
    assert!(matches!(
        branches
            .merge(main, source, preview.review().unwrap())
            .unwrap(),
        MergeOutcome::Merged { .. }
    ));
    let merged = scoped_reader
        .branches()
        .diff_within(&program::disclosure(), &main_ref, &source_ref)
        .unwrap();
    assert!(merged.changes().is_empty());
    if path.is_some() {
        drop(scoped_reader);
        drop(owner);
        close(home);
    }
}

fn record_review(home: &program::Home, reviewer: &Session<'_>) {
    let principal = reviewer.current_principal();
    let scope = scope(home);
    let result = home
        .runtime()
        .request(&principal, &scope)
        .on_branch(reviewer.branch())
        .advanced()
        .mutate(RoutineReview)
        .without_source()
        .idempotency(&42)
        .execute_in_program(home.runtime(), ExecutionAllocationPolicy::SystemAllocation)
        .unwrap();
    assert!(matches!(
        result,
        WorthQueryApplicationMutationOutcome::Committed { .. }
    ));
}
