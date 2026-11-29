//! Exercise nested action scopes against the installed, real Native provider.
use super::edit::{Binding, Denied, EditNotes, Edited};
use super::{edit, schema::*, world};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_host::facade::{
    application_entry::*, primary_graph::*, runtime::ExecutionAllocationPolicy,
};
use worth_query_testkit_document_retention::facade::document_retention_model::operator_identity::{
    authenticate_operator, request_scope,
};

pub(super) struct SavepointHandler;

#[derive(Debug)]
enum StepRefusal {
    LocalPolicy,
    Savepoint(WorthQuerySavepointDenial),
}
impl From<WorthQuerySavepointDenial> for StepRefusal {
    fn from(cause: WorthQuerySavepointDenial) -> Self {
        Self::Savepoint(cause)
    }
}
impl From<WorthQueryApplicationAttemptDenial> for StepRefusal {
    fn from(cause: WorthQueryApplicationAttemptDenial) -> Self {
        Self::Savepoint(cause.into())
    }
}

impl OperationHandler<Schema, Binding> for SavepointHandler {
    fn decide(
        &self,
        input: &EditNotes,
        reader: &mut DecisionReader<'_, '_, '_, Schema, Binding>,
    ) -> Result<WorthQueryInvariantMutationTarget<Schema, Task>, HandlerFailure<Denied>> {
        edit::Handler.decide(input, reader)
    }

    fn build_candidate(
        &self,
        input: &EditNotes,
        target: WorthQueryInvariantMutationTarget<Schema, Task>,
        writer: &mut CandidateWriter<'_, Schema, Binding>,
    ) -> Result<Edited, HandlerFailure<Denied>> {
        let target = writer
            .projected_entity(&target)
            .expect("decision target was admitted");
        let notes = select_field::<_, _, _, String, _, _>(Board, Task, TaskFacts, "Notes");
        let mut original = None;
        let refused = writer.with_savepoint(|step| {
            let read_refusal = step.applied_savepoint_field(
                &target,
                select_field::<_, _, _, String, _, _>(Board, Task, TaskFacts, "Title"),
            );
            assert!(
                matches!(read_refusal, Err(WorthQuerySavepointDenial::Attempt(cause))
                if cause.kind() == WorthQueryApplicationAttemptDenialKind::UndeclaredDecisionRead)
            );
            original = step.applied_savepoint_field(&target, notes)?;
            step.write_field(&target, notes, "abandonochre".to_owned())?;
            assert_ne!(step.applied_savepoint_field(&target, notes)?, original);
            Err::<(), _>(StepRefusal::LocalPolicy)
        });
        assert!(
            matches!(refused, Err(StepRefusal::LocalPolicy)),
            "{refused:?}"
        );
        assert_eq!(
            writer.applied_savepoint_field(&target, notes).unwrap(),
            original
        );
        let outcome = writer.with_savepoint(|outer| {
            let before = outer.applied_savepoint_field(&target, notes)?;
            outer.write_field(&target, notes, input.notes.clone())?;
            let changed = outer.applied_savepoint_field(&target, notes)?;
            assert_ne!(changed, before);
            let denied = outer.with_savepoint(|inner| {
                inner.write_field(&target, notes, "abandonsaffron".to_owned())?;
                let tentative = inner.applied_savepoint_field(&target, notes)?;
                assert_ne!(tentative, changed);
                Err::<(), _>(StepRefusal::LocalPolicy)
            });
            assert!(matches!(denied, Err(StepRefusal::LocalPolicy)));
            assert_eq!(outer.applied_savepoint_field(&target, notes)?, changed);

            let denied = outer.with_savepoint(|parent| {
                parent.with_savepoint::<_, StepRefusal>(|child| {
                    child.write_field(&target, notes, "abandoncobalt".to_owned())?;
                    assert_ne!(child.applied_savepoint_field(&target, notes)?, changed);
                    Ok(())
                })?;
                Err::<(), _>(StepRefusal::LocalPolicy)
            });
            assert!(matches!(denied, Err(StepRefusal::LocalPolicy)));
            assert_eq!(outer.applied_savepoint_field(&target, notes)?, changed);
            let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                outer.with_savepoint::<(), StepRefusal>(|inner| {
                    inner.write_field(&target, notes, "abandonindigo".to_owned())?;
                    assert_ne!(inner.applied_savepoint_field(&target, notes)?, changed);
                    panic!("exercise the scope's unwind path");
                })
            }));
            assert_eq!(
                unwound.unwrap_err().downcast_ref::<&str>(),
                Some(&"exercise the scope's unwind path"),
            );
            assert_eq!(outer.applied_savepoint_field(&target, notes)?, changed);

            let project = outer.resolve_entity(
                select_field::<_, _, _, u64, _, _>(Board, Project, ProjectFacts, "ProjectKey"),
                input.project,
            )?;
            let refused = outer.with_savepoint(|inner| {
                let duplicate = inner.create_entity_in_context(
                    &project,
                    Project::reference(),
                    WorthQueryApplicationEntityKey::new("duplicate-project").unwrap(),
                )?;
                inner.initialize_field(
                    &duplicate,
                    select_field::<_, _, _, u64, _, _>(Board, Project, ProjectFacts, "ProjectKey"),
                    input.project,
                )?;
                Ok::<(), StepRefusal>(())
            });
            assert!(
                matches!(
                    refused,
                    Err(StepRefusal::Savepoint(WorthQuerySavepointDenial::Validate(
                        _
                    )))
                ),
                "{refused:?}"
            );
            assert_eq!(outer.applied_savepoint_field(&target, notes)?, changed);
            let mut abandoned = None;
            let refused = outer.with_savepoint(|inner| {
                let created = inner.create_entity(
                    Project::reference(),
                    WorthQueryApplicationEntityKey::new("proposal-project").unwrap(),
                )?;
                inner.initialize_field(
                    &created,
                    select_field::<_, _, _, u64, _, _>(Board, Project, ProjectFacts, "ProjectKey"),
                    40,
                )?;
                // Reading an admitted field forces Native to stage the creation.
                assert_eq!(inner.applied_savepoint_field(&target, notes)?, changed);
                abandoned = Some(created);
                Err::<(), _>(StepRefusal::LocalPolicy)
            });
            assert!(matches!(refused, Err(StepRefusal::LocalPolicy)));
            let replacement = outer.create_entity(
                Project::reference(),
                WorthQueryApplicationEntityKey::new("proposal-project").unwrap(),
            )?;
            let stale = outer
                .initialize_field(
                    &abandoned.unwrap(),
                    select_field::<_, _, _, u64, _, _>(Board, Project, ProjectFacts, "ProjectKey"),
                    41,
                )
                .unwrap_err();
            assert_eq!(
                stale.kind(),
                WorthQueryApplicationAttemptDenialKind::ForeignEffectTarget
            );
            outer.initialize_field(
                &replacement,
                select_field::<_, _, _, u64, _, _>(Board, Project, ProjectFacts, "ProjectKey"),
                42,
            )?;
            Ok::<(), StepRefusal>(())
        });
        match outcome {
            Ok(()) => Ok(Edited),
            Err(StepRefusal::Savepoint(cause)) => panic!("live savepoint declined: {cause:?}"),
            Err(StepRefusal::LocalPolicy) => panic!("outer step was authorized"),
        }
    }
}

#[test]
fn committed_host_search_observes_only_surviving_savepoint_writes() {
    let host = world::install_with_savepoints(&world::board());
    let scope = request_scope();
    let principal = authenticate_operator(host.installed_schema(), &scope);
    let outcome = host
        .runtime()
        .request(&principal, &scope)
        .advanced()
        .mutate(EditNotes {
            project: 1,
            task: 4,
            notes: "keepsaffron".to_owned(),
        })
        .without_source()
        .idempotency(&1)
        .execute_in_program(&host, ExecutionAllocationPolicy::SystemAllocation)
        .expect("the admitted action reaches publication");
    assert!(matches!(
        outcome,
        WorthQueryApplicationMutationOutcome::<_, Edited>::Committed { .. }
    ));
    for abandoned in [40, 41] {
        let Err(WorthQueryApplicationRequestQueryDenial::ScopeResolution(cause)) =
            world::exact_project(&host, abandoned)
        else {
            panic!("the abandoned project must not resolve");
        };
        assert_eq!(
            cause.kind(),
            WorthQueryEntityResolutionDenialKind::Refused(
                WorthQueryEntityResolutionRefusalKind::UnknownEntity,
            )
        );
    }
    // The literal filter selects only key 1. Reaching it here proves key 42
    // resolved as a real committed scope.
    assert!(world::exact_project(&host, 42).unwrap().is_empty());
    for (text, expected) in [
        ("keepsaffron", vec![4]),
        ("abandonsaffron", vec![]),
        ("abandoncobalt", vec![]),
        ("abandonindigo", vec![]),
        ("abandonochre", vec![]),
    ] {
        assert_eq!(
            world::keys(world::search(&host, super::search_text(1, text), None)),
            expected
        );
    }
}
