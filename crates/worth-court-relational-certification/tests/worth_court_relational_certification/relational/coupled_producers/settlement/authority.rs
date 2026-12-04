//! Only the installed owner's coupling of an admitted merge binds settlement writers.
use super::*;
use worth_relational::facade::mvcc::RelationalBranchTransactionAdmissionDenial;

fn refused_bind(result: Result<RelationalAuthoredCoupledTransaction, TransactionCommitError>) {
    match result {
        Ok(_) => panic!("a settlement binding without its authority is refused"),
        Err(error) => require_refusal(error, Cause::ForeignCoupledOwner),
    }
}

#[test]
fn a_coupling_issues_only_for_a_merge_the_world_move_authority_admitted() {
    let host = request();
    let execution = &ExecutionRequest::serial(&host);
    let settled = Settled::new(execution);
    let owner = &settled.world.owner;
    let moves = settled.moves.authority();
    let other_moves = InstalledReferenceMoveOwner::fresh();
    assert!(owner
        .admit_settlement_coupling(&moves, &other_moves.admit_move(merge_move()))
        .is_none());
    for kind in [
        ReferenceMoveKind::Write,
        ReferenceMoveKind::FastForward,
        ReferenceMoveKind::Retire,
        ReferenceMoveKind::Administer,
    ] {
        let admitted = settled.moves.admit_move(move_of(kind));
        assert!(owner.admit_settlement_coupling(&moves, &admitted).is_none());
    }
}

#[test]
fn a_settlement_binding_refuses_every_unauthorized_combination() {
    let host = request();
    let execution = &ExecutionRequest::serial(&host);
    let settled = Settled::new(execution);
    let world = &settled.world;
    let before = world.basis();
    let sources = settled.sources();

    // A coupling another publication owner issued for a genuine merge.
    let foreign = worth_proof::InstalledApplicationPublicationOwner::fresh()
        .admit_settlement_coupling(
            &settled.moves.authority(),
            &settled.moves.admit_move(merge_move()),
        )
        .unwrap();
    refused_bind(
        settled
            .merging(execution)
            .bind_settlement_coupled_producers(
                &world.installed,
                settled.owners(execution, &sources),
                foreign,
            ),
    );

    // A transaction that carries no identities.
    let mut ordinary = begin_main_transaction(&world.runtime);
    ordinary
        .push_batch(update(world.source, "edit"), execution.allocation_policy())
        .unwrap();
    refused_bind(ordinary.bind_settlement_coupled_producers(
        &world.installed,
        settled.owners(execution, &sources),
        settled.coupling(),
    ));

    // Edit custody presented as a settlement, and settlement custody bound
    // without its coupling.
    let edit = world
        .runtime
        .readmit_edit_coupled_owners(execution, &world.installed, &before, world.source)
        .unwrap();
    refused_bind(
        settled
            .merging(execution)
            .bind_settlement_coupled_producers(&world.installed, edit, settled.coupling()),
    );
    refused_bind(settled.merging(execution).bind_authored_coupled_producers(
        &world.installed,
        settled.owners(execution, &sources),
        None,
    ));
    // Settlement custody admits no later authored stage.
    assert!(world
        .runtime
        .readmit_later_authored_stage_owners(
            execution,
            &world.installed,
            settled.owners(execution, &settled.carried),
            &[world.source],
        )
        .is_err());
    assert_eq!(world.basis(), before);
}

#[test]
fn identity_custody_alone_cannot_bind_settlement_producers() {
    let host = request();
    let execution = &ExecutionRequest::serial(&host);
    let settled = Settled::new(execution);
    let world = &settled.world;
    let before = world.basis();
    let mut transaction = world
        .runtime
        .begin_branch_transaction(&before, RelationalTransactionIntent::carrying_identities())
        .unwrap();
    transaction
        .push_batch(settled.merge_batch(), execution.allocation_policy())
        .unwrap();
    refused_bind(transaction.bind_settlement_coupled_producers(
        &world.installed,
        settled.owners(execution, &settled.sources()),
        settled.coupling(),
    ));
    assert_eq!(world.basis(), before);
}

#[test]
fn native_settlement_admission_requires_the_installed_issuer_and_target() {
    let host = request();
    let execution = &ExecutionRequest::serial(&host);
    let settled = Settled::new(execution);
    let world = &settled.world;
    let before = world.basis();
    let side = world
        .runtime
        .branch_identity(&BranchId("side".into()))
        .unwrap();
    let (_, different_basis) = world.runtime.observe_branch(&side).unwrap();
    let foreign = worth_proof::InstalledApplicationPublicationOwner::fresh();
    for proof in [
        foreign.admit_branch_settlement(settlement_target(&before)),
        world
            .owner
            .admit_branch_settlement(settlement_target(&different_basis)),
    ] {
        assert!(matches!(
            world.runtime.begin_branch_settlement_transaction(
                &before,
                &world.installed,
                proof,
                SETTLEMENT_TIME,
            ),
            Err(RelationalBranchTransactionAdmissionDenial::SettlementAuthorityRequired)
        ));
    }
    assert_eq!(world.basis(), before);
}

#[test]
fn a_settlement_admits_no_writer_for_an_unnamed_source() {
    let host = request();
    let execution = &ExecutionRequest::serial(&host);
    let settled = Settled::new(execution);
    let before = settled.world.basis();
    // The body's complete roster still grants no producer on the untouched carrier.
    let error = settled
        .settle(execution, vec![Writer::PreserveUnrelated])
        .unwrap_err();
    require_refusal(error, Cause::ExtraCoupledOwner);
    assert_eq!(settled.world.basis(), before);
    let empty = settled.world.runtime.readmit_settlement_coupled_owners(
        execution,
        &settled.world.installed,
        &before,
        (&[], &[]),
    );
    assert!(empty.is_err(), "a settlement names at least one source");
}

#[test]
fn an_identity_carrying_commit_binds_no_producer_without_its_coupling() {
    let host = request();
    let execution = &ExecutionRequest::serial(&host);
    let settled = Settled::new(execution);
    let world = &settled.world;
    let before = world.basis();
    let edit = || {
        world
            .runtime
            .readmit_edit_coupled_owners(execution, &world.installed, &before, world.source)
            .unwrap()
    };
    // Edit custody binds an ordinary edit, but not the settlement's commit.
    let mut ordinary = begin_main_transaction(&world.runtime);
    ordinary
        .push_batch(update(world.source, "edit"), execution.allocation_policy())
        .unwrap();
    assert!(ordinary
        .bind_authored_coupled_producers(&world.installed, edit(), None)
        .is_ok());
    refused_bind(settled.merging(execution).bind_authored_coupled_producers(
        &world.installed,
        edit(),
        None,
    ));

    // Nor does a single producer's publication bind to the validated commit.
    let publications = || {
        let birth = producers::birth(
            &settled,
            execution,
            &world.owner,
            settled.carried[0],
            "output-a",
            [7; 32],
        );
        let (preserve, _) = producers::preserve(world, &settled.prior, [9; 32]);
        [birth, preserve].map(|posture| match posture {
            RelationalCoupledProducerPosture::Publication(publication) => publication,
            _ => unreachable!("a producer publication"),
        })
    };
    for publication in publications() {
        let mut ordinary = begin_main_transaction(&world.runtime);
        ordinary
            .push_batch(update(world.source, "edit"), execution.allocation_policy())
            .unwrap();
        assert!(ordinary
            .validate(execution, &world.runtime)
            .unwrap()
            .bind_required_output_publication(&world.installed, publication)
            .is_ok());
    }
    for publication in publications() {
        let refused = settled
            .merging(execution)
            .validate(execution, &world.runtime)
            .unwrap()
            .bind_required_output_publication(&world.installed, publication);
        let Err(TransactionCommitError::Publication { error, .. }) = refused else {
            panic!("an identity-carrying commit binds no output without its coupling")
        };
        assert!(
            error.detail.contains("settlement coupling"),
            "{}",
            error.detail
        );
    }
    assert_eq!(world.basis(), before);
}
