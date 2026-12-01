//! A live Memory resource keeps only its owning branch in custody.
use super::*;
use worth_execution::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_query_host::facade::product::WorthQueryApplicationProductBranchCloseDenial;
use worth_query_host::facade::world_management::*;

#[test]
fn a_memory_resource_blocks_its_branch_close_and_leaves_a_sibling_free() {
    let serial = SerialRequest::from_memory(
        SerialMemoryBudget::new(Some(256 << 20)),
        CancellationSource::new().token(),
        None,
    );
    let execution = ExecutionRequest::serial(&serial);
    let contacts = Arc::new(Contacts::default());
    let home = with_bootstrap_advancement_from_request(execution, |phase| {
        request_at(
            WorthQueryApplicationHomeLocation::MemoryOnly,
            contacts.clone(),
            Arc::new(AtomicUsize::new(0)),
        )
        .open_in_advancement(&phase)
    })
    .unwrap()
    .unwrap_or_else(|refused| panic!("{}", refused.phase().detail()));
    let scope = request_scope();
    let actor = authenticate(&home, 1, &scope);
    let session = home.session(&actor);
    let graph = home.primary_graph();
    let [held, sibling] = {
        let inventory = home
            .branches()
            .observe_installed_product_branches(&session)
            .unwrap();
        let [source] = inventory.branches() else {
            panic!("one serving branch before forking");
        };
        ["resource-held", "resource-clear"].map(|name| {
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
            assert!(matches!(
                outcome,
                WorthQueryProductBranchCreationOutcome::Performed(_)
            ));
            graph
                .with_execution_request_advancement(execution, |phase| {
                    graph
                        .branches()
                        .inventory(&phase)
                        .unwrap()
                        .find_by_name(name)
                        .unwrap()
                })
                .unwrap()
        })
    };

    let inside = session.on_branch(held);
    let resources = inside.resources();
    let mut resource = resources
        .with_request(|request| {
            request
                .start::<Resource>(41)
                .unwrap_or_else(|_| panic!("the resource starts on its branch"))
        })
        .unwrap();
    assert_eq!(contacts.resource.input(0), 41);

    graph
        .with_execution_request_advancement(execution, |phase| {
            assert!(matches!(
                graph.on_branch(held).close(&phase),
                Err(WorthQueryApplicationProductBranchCloseDenial::ObligationUnsettled)
            ));
            graph.on_branch(sibling).close(&phase).unwrap();
        })
        .unwrap();

    resources.close_occurrence(&mut resource).unwrap();
    graph
        .with_execution_request_advancement(execution, |phase| {
            graph.on_branch(held).close(&phase).unwrap();
        })
        .unwrap();
    drop(inside);
    home.close(&execution).unwrap().reclaim();
}
