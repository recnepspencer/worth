//! Whether one fact evidence read stands after a merge, on native records.
//!
//! The evidence comparison reads each side as an exact commit. The commits here are
//! of one branch, which the comparison does not ask about.
use worth_foundational::facade::{
    AspectFieldLocator, AspectKey, AspectValue, ContractValidationInput, FieldKey, LocatorAuthority, PortableAspectContractBasis,
    PortableAspectPatchOperation, PortableRecordAspectPatch, StructAspectValue,
};
use worth_query_declaration::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::workflow::merge::{
    CollectedReadForTest, WorkflowEvidenceCause as Cause, WorkflowMergeDenial, WorkflowMergeSide as Side,
    WorkflowMergedRecords, WorkflowView,
};
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::{
    application_attempt::resolved_account,
    fixture::{
        product_publication::publish_relational_mutation_for_basis,
        schema_types::{
            live_scope,
            storage_model::{
                Account, AccountAnnotation, AccountAnnotations, AccountAnnotationsValue, ExecutionRecords,
                ExecutionRecordsBindings,
            },
        },
        world_installation::installed_authorization_world,
        AuthorizationWorld,
    },
};
use worth_relational::facade::branch::AdmittedRelationalBranchBasis;
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::transactions::{
    ApplyEntityAspectPatchIntent, EntityMutationIntent, MutationIntent, WorkerIntentBatch,
};

/// The merged records, where each record is one or none of them is.
struct Records {
    one_identity: bool,
    merged_field: Option<Option<AspectValue>>,
}

impl WorkflowMergedRecords for Records {
    fn holds(&self, _: EntityId) -> Result<bool, WorkflowMergeDenial> {
        Ok(true)
    }

    fn one_identity(&self, _: EntityId) -> bool {
        self.one_identity
    }

    fn field(
        &self,
        _: EntityId,
        _: &AspectFieldLocator,
    ) -> Result<Option<Option<AspectValue>>, WorkflowMergeDenial> {
        Ok(self.merged_field.clone())
    }
}

/// One account whose optional annotations each commit writes.
struct Annotated<'w> {
    world: &'w AuthorizationWorld,
    entity: EntityId,
    locator: AspectFieldLocator,
}

impl Annotated<'_> {
    fn aspect(&self) -> AspectKey {
        self.locator.aspect().aspect_key().clone()
    }

    /// Commit the note, or no annotations at all.
    fn write(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        note: Option<&str>,
    ) -> AdmittedRelationalBranchBasis {
        let graph = (*self.world.application.runtime_for_test())
            .primary_graph_for_test()
            .unwrap();
        let layout = graph.layout_for_test();
        let contract = layout.aspect_contract("Account", &self.aspect()).unwrap();
        let basis = PortableAspectContractBasis::from_contract(contract);
        let operation = match note {
            Some(note) => {
                let bindings = self.world.application.installed_schema().value_bindings();
                let definition = bindings
                    .fragment(ExecutionRecords)
                    .unwrap()
                    .aspect::<Account, AccountAnnotations>()
                    .unwrap();
                let value = AccountAnnotationsValue {
                    account_annotation: Some(note.into()),
                };
                let encoded = definition
                    .encode::<ExecutionRecordsBindings, _>(&value)
                    .unwrap();
                let fields = definition.fields().iter().filter_map(|field| {
                    let value = encoded.get(field.path())?;
                    Some((
                        FieldKey::new(field.recipe().locus().field())?,
                        value.clone(),
                    ))
                });
                PortableAspectPatchOperation::SetWhole {
                    basis,
                    value: ContractValidationInput::Struct(StructAspectValue::new(fields).unwrap()),
                }
            }
            None => PortableAspectPatchOperation::ClearWhole { basis },
        };
        let patch = MutationIntent::Entity(EntityMutationIntent::ApplyAspectPatch(
            ApplyEntityAspectPatchIntent {
                mode: Default::default(),
                entity_id: self.entity,
                aspect_patch: PortableRecordAspectPatch::new([operation]),
            },
        ));
        let batch = WorkerIntentBatch::new("annotate").push(patch);
        publish_relational_mutation_for_basis(execution, &self.world.application, batch)
    }
}

/// What each commit of `notes` holds, by place.
fn with_commits(
    notes: &[Option<&str>],
    court: impl FnOnce(&Annotated<'_>, &[WorkflowView<'_>], &dyn Fn(&Judged<'_>) -> Option<Cause>),
) {
    let world = installed_authorization_world(
        true,
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    let request = live_scope();
    world
        .application
        .with_host_advancement(|phase| {
            let host = phase.test_host_request_for_test();
            let execution = host.execution_request_for(world.application.product_runtime()).unwrap();
            let account = resolved_account(&host, &world, "unrelated", &request);
            let field = select_field::<_, _, _, <AccountAnnotation as RecordSelection>::Value, _, _>(
                ExecutionRecords,
                Account,
                AccountAnnotations,
                "AccountAnnotation",
            );
            let graph = (*world.application.runtime_for_test()).primary_graph_for_test().unwrap();
            let layout = graph.layout_for_test();
            let locator = (*layout)
                .field_locator_for_test(field.entity(), field.aspect(), field.field())
                .unwrap();
            let annotated = Annotated {
                world: &world,
                entity: account.entity_id_for_test(),
                locator: AspectFieldLocator::new(
                    LocatorAuthority::Authoritative,
                    locator.aspect().aspect_key().clone(),
                    locator.field_path().clone(),
                ),
            };
            let commits: Vec<_> = notes.iter().map(|note| annotated.write(&execution, *note)).collect();
            graph.integration_handle_for_test().with_runtime_for_test(&execution, |runtime| {
                let views: Vec<_> = commits
                    .iter()
                    .map(|commit| WorkflowView::open(runtime, &execution, commit).unwrap())
                    .collect();
                let judge = |judged: &Judged<'_>| {
                    let merged = Records {
                        one_identity: judged.one_identity,
                        merged_field: judged.merged_field.map(|value| {
                            Some(AspectValue::String(worth_foundational::facade::InternedString::Raw(value.into())))
                        }),
                    };
                    let base = WorkflowView::open(runtime, &execution, &commits[judged.base]).unwrap();
                    let sides = (&views[judged.holder], &views[judged.other]);
                    judged
                        .read
                        .stale(layout.workflow(), sides, &[base], &merged, judged.held_on)
                        .unwrap()
                };
                court(&annotated, &views, &judge);
            });
        })
        .unwrap();
}

/// One merge of commits, by their places.
struct Judged<'r> {
    read: &'r CollectedReadForTest,
    base: usize,
    holder: usize,
    other: usize,
    held_on: Side,
    one_identity: bool,
    merged_field: Option<&'r str>,
}

/// A merge writes what its source holds at a revision of its own, which is no edit.
#[test]
fn a_value_written_again_stands_and_another_value_does_not() {
    with_commits(
        &[Some("a"), Some("b"), Some("a")],
        |annotated, views, judge| {
            let read =
                CollectedReadForTest::field(annotated.entity, annotated.locator.clone(), &views[0]);
            let read = read.unwrap();
            for held_on in [Side::Source, Side::Target] {
                let judged = |other| Judged {
                    read: &read,
                    base: 0,
                    holder: 0,
                    other,
                    held_on,
                    one_identity: true,
                    merged_field: None,
                };
                assert_eq!(judge(&judged(0)), None);
                assert_eq!(judge(&judged(2)), None, "the same value, written again");
                assert_eq!(judge(&judged(1)), Some(Cause::ReadChanged));
            }
        },
    );
}

/// Evidence that fell stands up on the target only where the target keeps what was
/// read: then the merge may not bring it.
#[test]
fn evidence_that_fell_is_carried_where_the_merge_writes_over_what_it_read() {
    with_commits(
        &[Some("a"), Some("b"), Some("a")],
        |annotated, views, judge| {
            let read =
                CollectedReadForTest::field(annotated.entity, annotated.locator.clone(), &views[0]);
            let read = read.unwrap();
            let judged = |holder| Judged {
                read: &read,
                base: 0,
                holder,
                other: 0,
                held_on: Side::Source,
                one_identity: true,
                merged_field: None,
            };
            assert_eq!(judge(&judged(1)), None, "the merge writes `b` over it");
            assert_eq!(
                judge(&judged(2)),
                Some(Cause::ReadFell),
                "the target keeps it"
            );
        },
    );
}

/// The other side's own write of the aspect would bring it back.
#[test]
fn an_aspect_one_side_cleared_and_the_other_wrote_does_not_come_back_as_evidence() {
    with_commits(&[Some("a"), Some("b"), None], |annotated, views, judge| {
        let present =
            CollectedReadForTest::aspect_present(annotated.entity, annotated.aspect(), &views[0]);
        let present = present.unwrap();
        for held_on in [Side::Source, Side::Target] {
            let judged = |other| Judged {
                read: &present,
                base: 0,
                holder: 2,
                other,
                held_on,
                one_identity: true,
                merged_field: None,
            };
            assert_eq!(judge(&judged(1)), Some(Cause::ReadFell));
            assert_eq!(judge(&judged(0)), None, "the merge clears it there as well");
        }
        let standing = Judged {
            read: &present,
            base: 0,
            holder: 0,
            other: 1,
            held_on: Side::Source,
            one_identity: true,
            merged_field: None,
        };
        assert_eq!(judge(&standing), None, "it is there on both sides");
    });
}

/// Each side clearing part of an aspect leaves none of it, which neither side holds.
#[test]
fn an_absence_both_sides_put_together_does_not_come_back_as_evidence() {
    with_commits(
        &[None, Some("a"), Some("b"), Some("c")],
        |annotated, views, judge| {
            let absent = CollectedReadForTest::aspect_absent(
                annotated.entity,
                annotated.aspect(),
                &views[0],
            );
            let absent = absent.unwrap();
            for held_on in [Side::Source, Side::Target] {
                let judged = |other| Judged {
                    read: &absent,
                    base: 1,
                    holder: 2,
                    other,
                    held_on,
                    one_identity: true,
                    merged_field: None,
                };
                assert_eq!(judge(&judged(3)), Some(Cause::ReadFell));
                assert_eq!(judge(&judged(1)), None, "the other side wrote nothing");
            }
        },
    );
}

/// Each side created the record under one unique key, so the target's is another.
#[test]
fn evidence_of_a_record_the_other_side_holds_as_another_does_not_stand() {
    with_commits(&[Some("a")], |annotated, views, judge| {
        let read =
            CollectedReadForTest::field(annotated.entity, annotated.locator.clone(), &views[0]);
        let read = read.unwrap();
        for (one_identity, expected) in [(true, None), (false, Some(Cause::ReadRemapped))] {
            for held_on in [Side::Source, Side::Target] {
                let judged = Judged {
                    read: &read,
                    base: 0,
                    holder: 0,
                    other: 0,
                    held_on,
                    one_identity,
                    merged_field: None,
                };
                assert_eq!(judge(&judged), expected);
            }
        }
    });
}

#[test]
fn field_evidence_compares_the_selected_value_after_a_restamp() {
    with_commits(
        &[Some("a"), Some("b"), Some("a")],
        |annotated, views, judge| {
            let read =
                CollectedReadForTest::field(annotated.entity, annotated.locator.clone(), &views[0])
                    .unwrap();
            let judged = |after| Judged {
                read: &read,
                base: 2,
                holder: 0,
                other: 1,
                held_on: Side::Target,
                one_identity: true,
                merged_field: Some(after),
            };
            assert_eq!(judge(&judged("a")), None);
            assert_eq!(judge(&judged("b")), Some(Cause::ReadChanged));
        },
    );
}
