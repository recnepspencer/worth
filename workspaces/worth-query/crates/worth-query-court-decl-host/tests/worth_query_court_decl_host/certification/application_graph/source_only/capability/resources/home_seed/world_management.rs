//! Home's funded branch and publication inspection over an installed World.
use super::*;
use std::num::NonZeroUsize;
use worth_execution::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_query_host::facade::world_management::*;

#[test]
fn memory_home_forks_a_retained_source_and_inspects_its_world() {
    let serial = SerialRequest::from_memory(
        SerialMemoryBudget::new(Some(256 << 20)),
        CancellationSource::new().token(),
        None,
    );
    let execution = ExecutionRequest::serial(&serial);
    let home = with_bootstrap_advancement_from_request(execution, |phase| {
        request_at(
            WorthQueryApplicationHomeLocation::MemoryOnly,
            Arc::new(Contacts::default()),
            Arc::new(AtomicUsize::new(0)),
        )
        .open_in_advancement(&phase)
    })
    .unwrap()
    .unwrap_or_else(|refused| {
        let phase = refused.phase();
        panic!(
            "fixture opening refused: {}; preparation: {:?}; Native schema: {:?}",
            phase.detail(),
            phase.preparation_denial(),
            phase.native_preparation_denial()
        );
    });

    home.close_blockers(&execution).unwrap();
    let scope = request_scope();
    let actor = authenticate(&home, 1, &scope);
    let session = home.session(&actor);
    let before = home
        .branches()
        .installed_product_branches(&session)
        .unwrap();
    let [primary] = before.branches() else {
        panic!("one installed root branch")
    };
    let observed = home
        .branches()
        .observe_installed_product_branches(&session)
        .unwrap();
    let [source] = observed.branches() else {
        panic!("one observed root branch")
    };
    assert_eq!(source.selected_commit(), primary.selected_commit());
    let retention = RuntimeWorldRetentionKey::relational(source.basis());
    assert!(
        home.inspect_world_retention(&execution, &retention)
            .unwrap()
            .unwrap()
            .live_claims()
            > 0
    );
    let ancestry = home
        .branches()
        .trace_product_branch_ancestry(
            &session,
            primary.lifecycle_incarnation(),
            Some(NonZeroUsize::MIN),
        )
        .unwrap();
    assert_eq!(
        ancestry.commits().next().unwrap().identity(),
        primary.selected_commit()
    );

    let name = "retained-child";
    let intent = ProductBranchCreationIntent::from_source(
        name,
        ProductBranchCreationPlans::new(
            RelationalBranchCreationPlan::ForkExact {
                target: BranchId(name.into()),
            },
            SignalBranchCreationPlan::fork_exact_named(name).unwrap(),
        ),
    )
    .unwrap();
    let outcome = home
        .branches()
        .fork_retained_branch(
            &session,
            source,
            intent,
            &RuntimeWorldCancellationSource::new().token(),
        )
        .unwrap();
    let WorthQueryProductBranchCreationOutcome::Performed(child) = outcome else {
        panic!("the actual World fork should perform");
    };
    let after = home
        .branches()
        .installed_product_branches(&session)
        .unwrap();
    assert_eq!(after.branches().len(), 2);
    assert!(after
        .branches()
        .iter()
        .any(|branch| branch.lifecycle_incarnation() == child.lifecycle_incarnation()));
    let child_bases = home
        .branches()
        .observe_installed_product_branches(&session)
        .unwrap();
    let child_basis = child_bases
        .branches()
        .iter()
        .find(|branch| branch.lifecycle_incarnation() == child.lifecycle_incarnation())
        .unwrap();
    let cursor = home
        .branches()
        .open_exact_history(&session, child_basis)
        .unwrap();
    let (first, next) = home
        .branches()
        .exact_history_page(&session, &cursor)
        .unwrap();
    assert_eq!(
        first.commit().unwrap().identity(),
        child_basis.selected_commit()
    );
    assert!(!first.is_complete(), "the child has its actual fork parent");
    let (parent, _) = home.branches().exact_history_page(&session, &next).unwrap();
    assert_eq!(
        parent.commit().unwrap().identity(),
        source.selected_commit()
    );
    drop((parent, next, first, cursor, child_bases));

    let stopping = CancellationSource::new();
    let stopped = SerialRequest::from_memory(
        SerialMemoryBudget::new(Some(256 << 20)),
        stopping.token(),
        None,
    );
    stopping.cancel();
    let stopped = ExecutionRequest::serial(&stopped);
    assert!(home.inspect_world_retention(&stopped, &retention).is_err());
    assert!(home
        .performed_publication_page(&stopped, None, NonZeroUsize::MIN)
        .is_err());
    assert!(home.close_blockers(&stopped).is_err());
    assert!(matches!(
        home.close_blockers(&execution),
        Err(worth_query_host::facade::ApplicationHomeCloseDenial::World(
            worth_query_host::facade::RuntimeWorldServiceDenial::Denied(
                worth_query_host::facade::RuntimeWorldCloseDenial::UnresolvedBusinessCustody
            )
        ))
    ));
    drop((after, before, ancestry, child, observed, session));
    let graph = home.primary_graph();
    graph
        .with_execution_request_advancement(execution, |phase| {
            let inventory = graph.branches().inventory(&phase).unwrap();
            let branch = inventory.find_by_name(name).unwrap();
            drop(inventory);
            graph.on_branch(branch).close(&phase).unwrap();
        })
        .unwrap();
    home.close_blockers(&execution).unwrap();
    home.close(&execution).unwrap().reclaim();
}
