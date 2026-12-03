//! Exercise Query's settlement publisher with the installed Part producer.
use super::*;
mod reentry;
mod refusing_support;
mod released_preparation;
use crate::causal_merge_dx::measure::FootprintDemand;
use crate::causal_merge_dx::program::{MeasurePart, PART_IDS};
use crate::causal_merge_dx::sizing::Widen;
use worth_proof::{ReferenceMoveAbilities, ReferenceMoveDecision, ReferenceMoveKind};
use worth_query_decl::facade::{
    application_program::{ApplicationConnectionIdentity, ApplicationNoOutputGraph},
    application_schema::fragment::RecordSelection,
};
use worth_query_execution::facade::application_home_integration::{
    admit_reference_move, home_branch_observation, home_world_ports, publish_settlement_coupled,
    reference_move_scope, settlement_merge_publication_binding, WorthQueryCoupledSettlementFailure,
};
use worth_query_execution_attempt::facade::{
    ports::PrimaryGraphProviderInternalPort as _,
    primary_graph::provider::{
        WorthQuerySettlementCompletion, WorthQuerySettlementPublicationDenial,
    },
};
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_query::facade::{
    ports::ApplicationRuntimeCoreInternalPort as _,
    primary_graph::{
        application_attempt::coupled_outputs::DeclaredCoupledOutputDemands,
        application_contribution::{
            producer::synchronous_outputs::source, CoupledApplicationAssembly,
        },
        provider::{invariant_execution::WorthQuerySettlementCoupling, WorthQueryCoupledRoot},
    },
};
use worth_query_host::facade::branches::BranchName;
use worth_query_host::facade::{
    application_entry::WorthQueryEditEnvelopeOutcome, WorthQuerySessionRunDenial,
};
use worth_relational::facade::transactions as native;

#[derive(Clone, Copy, Eq, PartialEq)]
enum Cutover {
    Complete,
    Interrupt,
    Resume,
    Pause,
    StopAfterPreparation,
    RefuseSupport,
}

fn settle(workshop: &Workshop, cutover: Cutover) {
    assert!(perform_settlement(workshop, cutover).is_none());
}

fn perform_settlement(
    workshop: &Workshop,
    cutover: Cutover,
) -> Option<WorthQuerySettlementCompletion> {
    let session = workshop.session();
    let scope = session.fresh_scope();
    let target = session.branch();
    let branches = session.branches();
    let revision = branches.observe(target).unwrap().revision();
    let side = branches
        .create_branch(target, &BranchName::new("coupled-side").unwrap(), revision)
        .unwrap()
        .branch();
    let application = workshop.home.runtime().runtime();
    let target = home_branch_observation(application, target).unwrap();
    let source_head = home_branch_observation(application, side).unwrap();
    let product = application.product_runtime();
    let admitted = product.decide_reference_move(ReferenceMoveDecision {
        scope: reference_move_scope(application, &target, &target, ReferenceMoveKind::Merge)
            .unwrap(),
        draft_digest: [3; 32],
        principal: [4; 32],
        abilities: ReferenceMoveAbilities {
            merge: true,
            ..Default::default()
        },
    });
    let moving = admit_reference_move(
        application,
        target.clone().merging(source_head).unwrap(),
        &admitted,
    )
    .unwrap();
    let (inner, runtime) = application.settlement_assembly_runtime_for_test();
    let provider = runtime.primary_provider_ref();
    application.with_host_advancement(|phase| {
        let execution = phase.checked_execution_request_for(product).unwrap();
        let selected = application.on_branch(session.branch()).select(&phase).unwrap();
        let binding = settlement_merge_publication_binding(application, &phase, moving.clone()).unwrap();
        let mut demands = DeclaredCoupledOutputDemands::default();
        for part in PART_IDS {
            demands.values.push(source::capture::<PartSchema, _>(
                <MeasurePart as ApplicationConnectionIdentity>::IDENTITY, FootprintDemand(part),
            ));
        }
        let lane = provider.application_branch_commit_lane(&target);
        let coordination = lane.enter();
        let assembly = CoupledApplicationAssembly::new(
            &phase, &coordination, inner, Some(application), Some(session.principal()), selected.product(),
            &scope, &demands, WorthQueryCoupledRoot::settlement(),
        );
        let graph = provider.graph_ref();
        let publisher = graph.application_publication_ref().unwrap();
        let layout = graph.layout_ref();
        let (transaction, subject) = graph.with_runtime(&execution, |runtime| {
            let basis = target.basis().relational_basis();
            let snapshot = runtime.snapshots().snapshot_for_observation(&basis.observation()).unwrap();
            let column = schema::PartRow::COL.width;
            let kind = layout.entity_kind(column.entity()).unwrap();
            let part = runtime.read_truth().visible_entities_of_kind(&execution, kind, snapshot.version_id()).unwrap();
            runtime.snapshots().release_snapshot(&snapshot).unwrap();
            assert_eq!(part.len(), PART_IDS.len());
            let subject = part[0].entity_id;
            let width = layout.field_locator(column.entity(), column.aspect(), column.field()).unwrap();
            let mut batch = native::WorkerIntentBatch::new("settlement-width");
            for row in part {
                let fields = native::AspectFieldPatch::from_locator(
                    width.clone(), worth_foundational::facade::AspectValue::UInt64(7),
                );
                batch = batch.push(native::MutationIntent::Entity(native::EntityMutationIntent::UpdateFields(
                    native::UpdateEntityFieldsIntent::new(row.entity_id, fields),
                )));
            }
            let proof = publisher.owner.admit_branch_settlement(
                worth_proof::BranchSettlementTarget {
                    runtime_instance: basis.identity().runtime_instance_id(),
                    root: basis.descriptor().root_identity(),
                    truth_version: basis.truth_version().as_u64(),
                },
            );
            let admitted_at = worth_foundational::facade::CanonicalTimestamp {
                micros_since_unix_epoch: 0,
            };
            let mut transaction = runtime
                .begin_branch_settlement_transaction(basis, &publisher.native, proof, admitted_at)
                .unwrap();
            transaction.push_batch(batch, execution.allocation_policy()).unwrap();
            (transaction, subject)
        });
        let coupling = provider.admit_settlement_coupling(&product.reference_move_authority().unwrap(), &admitted).unwrap();
        let refused = refusing_support::RefusingSettlement::new(&assembly, provider, subject);
        let assembled: &dyn worth_query_execution_attempt::facade::primary_graph::provider::CoupledProducerAssembly =
            if cutover == Cutover::RefuseSupport { &refused } else { &assembly };
        let candidate = match provider.admit_settlement_coupled_candidate(
            &execution, transaction, coupling, &moving, assembled, None,
        ).unwrap() {
            WorthQuerySettlementCoupling::Coupled(candidate) => candidate,
            _ => panic!("the authored settlement writes producer scopes"),
        };
        if cutover == Cutover::StopAfterPreparation {
            let pending = application.prepare_settlement_world_open_for_test(&execution, &binding, &scope).unwrap();
            let prepared = released_preparation::journal_group(
                &execution, provider, &binding, candidate, pending, inner,
            );
            assert_eq!(prepared, PART_IDS.len());
            let originals = home_world_ports(application).inspection_port()
                .observe_program_activation_history(&execution).unwrap();
            assert!(originals.original_states().any(|original| {
                original.fate() == worth_foundational::facade::WorldOriginalFate::Open
            }));
            assert_eq!(prepared_group_count(workshop), 1);
            std::process::exit(74);
        }
        if matches!(cutover, Cutover::Interrupt | Cutover::Resume | Cutover::Pause) {
            provider.fail_next_post_commit_snapshot_for_test();
        }
        let result = publish_settlement_coupled(application, &binding, &coordination, candidate, None, &scope, execution);
        if cutover == Cutover::Interrupt {
            assert!(matches!(result, Err(WorthQueryCoupledSettlementFailure::PendingRecovery(_))));
            // Simulate abrupt loss after the actual World movement, before a
            // single accepted-output record can have been flushed.
            std::process::exit(73);
        }
        if matches!(cutover, Cutover::Resume | Cutover::Pause) {
            let Err(WorthQueryCoupledSettlementFailure::PendingRecovery(
                WorthQuerySettlementPublicationDenial::PendingRecovery { completion, .. }
            )) = result else { panic!("World performed and Query retained pending cutover"); };
            assert!(completion.take().is_none());
            if cutover == Cutover::Pause {
                return Some(completion);
            }
            assembly.settle_settlement_writers(&execution, None, None).unwrap();
            let receipt = completion.take().expect("member recovery completed the original settlement");
            let after = home_branch_observation(application, session.branch()).unwrap();
            assert_eq!(receipt.publication.composite_commit(), after.selected_commit());
            assert!(completion.take().is_none());
            return None;
        }
        if cutover == Cutover::RefuseSupport {
            assert!(matches!(result, Err(WorthQueryCoupledSettlementFailure::Refused(_))));
            assembly.settle_settlement_writers(&execution, None, None).unwrap();
            let after = home_branch_observation(application, session.branch()).unwrap();
            assert_eq!(after.selected_commit(), target.selected_commit());
            return None;
        }
        let published = result.unwrap();
        assembly.settle_settlement_writers(&execution, Some(&published.publication), None).unwrap();
        None
    }).unwrap()
}

#[test]
fn a_coupled_settlement_is_immediately_current_on_memory_and_directory_homes() {
    let path = temp_home("atomic-coupled");
    for directory in [None, Some(path.as_path())] {
        let workshop = Workshop::open(directory);
        settle(&workshop, Cutover::Complete);
        assert_current(&workshop);
        workshop.close();
    }
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn a_directory_settlement_that_refuses_final_support_leaves_the_home_closeable() {
    let path = temp_home("atomic-coupled-refused");
    let workshop = Workshop::open(Some(&path));
    settle(&workshop, Cutover::RefuseSupport);
    workshop.close();
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn a_directory_reopen_recovers_every_member_after_cutover_is_interrupted() {
    const CHILD_HOME: &str = "WORTH_SETTLEMENT_PUBLICATION_CHILD_HOME";
    if let Some(path) = std::env::var_os(CHILD_HOME) {
        settle(&Workshop::open(Some(Path::new(&path))), Cutover::Interrupt);
        unreachable!();
    }
    let path = temp_home("atomic-coupled-interrupted");
    let test = concat!(
        module_path!(),
        "::a_directory_reopen_recovers_every_member_after_cutover_is_interrupted"
    );
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test.split_once("::").unwrap().1, "--nocapture"])
        .env(CHILD_HOME, &path)
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(73), "{status:?}");
    let reopened = Workshop::open(Some(&path));
    assert_current(&reopened);
    reopened.close();
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn a_member_can_resume_pending_settlement_and_deliver_the_root_receipt() {
    let path = temp_home("atomic-coupled-resume");
    let workshop = Workshop::open(Some(&path));
    settle(&workshop, Cutover::Resume);
    assert_current(&workshop);
    workshop.close();
    std::fs::remove_dir_all(path).unwrap();
}

pub(super) fn accepted_output_payloads(workshop: &Workshop) -> Vec<Vec<u8>> {
    let application = workshop.home.runtime().runtime();
    let (inner, _) = application.settlement_assembly_runtime_for_test();
    let history = inner.installed_program_support().unwrap().lifecycle();
    application
        .with_host_advancement(|phase| {
            let execution = phase
                .checked_execution_request_for(application.product_runtime())
                .unwrap();
            history
                .accepted_outputs()
                .into_iter()
                .map(|row| {
                    history
                        .open_accepted_output(&execution, row)
                        .expect("durable payload resolves")
                        .payload
                })
                .collect()
        })
        .unwrap()
}

fn prepared_group_count(workshop: &Workshop) -> usize {
    let application = workshop.home.runtime().runtime();
    let (inner, _) = application.settlement_assembly_runtime_for_test();
    inner
        .installed_program_support()
        .unwrap()
        .lifecycle()
        .prepared_settlement_outputs()
        .len()
}

fn assert_current(workshop: &Workshop) {
    let session = workshop.session();
    for part in PART_IDS {
        let held = super::part(&session, part);
        assert_eq!(held.width, 7);
        assert_eq!(footprint(&session, part), Some(7 * held.depth));
        assert_eq!(
            super::measure(workshop, &session, part),
            0,
            "member {part} is already current"
        );
    }
}

#[test]
fn an_authored_edit_resumes_settlement_and_wakes_after_releasing_the_branch() {
    let edit = |session: &Session<'_>, edited: u64| {
        session.batch().ordered_runtime_stages(1_u64, |draft| {
            draft.push_stage::<ApplicationNoOutputGraph, _>(Widen {
                part: edited,
                width: 9,
            });
        })
    };
    reentry::assert_recovery_wakes_after_branch_release(
        |session, edited| {
            assert!(matches!(
                edit(session, edited),
                Ok(WorthQueryEditEnvelopeOutcome::Committed(_))
            ));
        },
        |session, edited| {
            // Execute-mode replay enters authored-envelope resolution but
            // generates no second publication. The only wake is the settlement's.
            let replayed = edit(session, edited);
            assert!(
                matches!(
                    replayed,
                    Ok(WorthQueryEditEnvelopeOutcome::AlreadyCommitted(_)
                        | WorthQueryEditEnvelopeOutcome::RecoveredCommitted(_))
                ),
                "{replayed:?}"
            );
        },
    );
}

#[test]
fn a_single_binding_replay_resumes_settlement_and_wakes_after_releasing_the_branch() {
    let edit = |session: &Session<'_>, edited: u64| {
        session.run_with_key(
            Widen {
                part: edited,
                width: 9,
            },
            &1_u64,
        )
    };
    reentry::assert_recovery_wakes_after_branch_release(
        |session, edited| {
            assert!(edit(session, edited).is_ok());
        },
        |session, edited| {
            // Execute-mode single-binding replay enters
            // `resolve_admitted_application_idempotencies` without publishing a
            // second commit. The only subscriber wake is the settlement's.
            let replayed = edit(session, edited);
            assert!(
                matches!(
                    replayed,
                    Err(WorthQuerySessionRunDenial::AlreadyCommitted(_)
                        | WorthQuerySessionRunDenial::RecoveredCommitted(_))
                ),
                "{replayed:?}"
            );
        },
    );
}

#[test]
fn a_single_binding_replay_resumes_ordinary_writer_and_wakes_after_releasing_the_branch() {
    let edit = |session: &Session<'_>, edited: u64| {
        session.run_with_key(
            Widen {
                part: edited,
                width: 9,
            },
            &1_u64,
        )
    };
    reentry::assert_ordinary_writer_recovery_wakes_after_branch_release(
        |session, edited| {
            assert!(edit(session, edited).is_ok());
        },
        |session, edited| {
            // Execute-mode single-binding replay enters
            // `resolve_admitted_application_idempotencies` without publishing a
            // second commit. The only subscriber wake is the resumed ordinary
            // writer's.
            let replayed = edit(session, edited);
            assert!(
                matches!(
                    replayed,
                    Err(WorthQuerySessionRunDenial::AlreadyCommitted(_)
                        | WorthQuerySessionRunDenial::RecoveredCommitted(_))
                ),
                "{replayed:?}"
            );
        },
    );
}
