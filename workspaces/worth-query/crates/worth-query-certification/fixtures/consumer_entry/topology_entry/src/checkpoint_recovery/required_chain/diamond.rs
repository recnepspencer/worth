//! Two root outputs feed one shared dependent through two consumed edges.

use super::*;
use worth_query_consumer_values::PositiveLength;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_host::facade::primary_graph::{
    WorthQueryApplicationEntityKey, WorthQueryApplicationEntitySeed,
    WorthQueryApplicationRelationSeed, WorthQueryPrimaryGraphBootstrap,
};

/// Three separate rings: each root's source reads only its own ring, and the
/// shared dependent's source reads only its own.
pub(super) fn seed(graph: &mut WorthQueryPrimaryGraphBootstrap<CheckpointSchema>) {
    for (ring, offset) in [("left", 1), ("right", 50), ("join", 100)] {
        let keys = [
            format!("diamond-{ring}"),
            format!("diamond-{ring}-b"),
            format!("diamond-{ring}-c"),
        ];
        for (key, (x, y)) in keys.iter().zip([(0, 0), (9, 0), (0, 9)]) {
            graph
                .bind_entity(
                    WorthQueryApplicationEntitySeed::new(
                        Body::reference::<CheckpointSchema>(),
                        entity_key(key),
                    )
                    .field(
                        select_field::<_, _, _, String, _, _>(
                            TopologyRecords,
                            Body,
                            PlanarPosition,
                            "BodyKey",
                        ),
                        key.clone(),
                    )
                    .field(
                        select_field::<_, _, _, <Length as RecordSelection>::Value, _, _>(
                            TopologyRecords,
                            Body,
                            Geometry,
                            "Length",
                        ),
                        length(offset + y + 1),
                    )
                    .field(
                        select_field::<_, _, _, <PositionX as RecordSelection>::Value, _, _>(
                            TopologyRecords,
                            Body,
                            PlanarPosition,
                            "PositionX",
                        ),
                        length(offset + x),
                    )
                    .field(
                        select_field::<_, _, _, <PositionY as RecordSelection>::Value, _, _>(
                            TopologyRecords,
                            Body,
                            PlanarPosition,
                            "PositionY",
                        ),
                        length(offset + y),
                    ),
                )
                .unwrap();
            crate::checkpoint_recovery::support::principal_bootstrap::link_body_editor(graph, key);
        }
        for (from, to) in [(0, 1), (1, 2), (2, 0)] {
            graph
                .bind_relation(WorthQueryApplicationRelationSeed::new(
                    PlanarSuccessor::reference::<CheckpointSchema>(),
                    format!("{}-to-{}", keys[from], keys[to]),
                    entity_key(&keys[from]),
                    entity_key(&keys[to]),
                ))
                .unwrap();
        }
    }
}

fn entity_key(key: &str) -> WorthQueryApplicationEntityKey<CheckpointSchema, Body> {
    WorthQueryApplicationEntityKey::new(key.to_owned()).unwrap()
}

macro_rules! settle {
    ($demand:expr, $request:expr) => {
        (0..256)
            .find_map(|_| match $demand.advance(&$request).unwrap() {
                WorthQueryApplicationOutputDemandProgress::Pending
                | WorthQueryApplicationOutputDemandProgress::Progressed => None,
                WorthQueryApplicationOutputDemandProgress::Settled(settled) => Some(settled),
            })
            .expect("the diamond demand initially settles")
    };
}

macro_rules! settled_in_one_advance {
    ($demand:expr, $request:expr, $what:literal) => {
        match $demand.advance(&$request).unwrap() {
            WorthQueryApplicationOutputDemandProgress::Settled(settled) => settled,
            WorthQueryApplicationOutputDemandProgress::Pending
            | WorthQueryApplicationOutputDemandProgress::Progressed => {
                panic!(concat!($what, " needs another advance"))
            }
        }
    };
}

/// Moves a root's source Y, which changes that root producer's input. The
/// new Y must keep the ring's turn positive, or the commit is denied.
macro_rules! change_root {
    ($request:expr, $application:expr, $root:expr, $y:expr, $idempotency:expr) => {
        change_root!(
            $request,
            $application,
            $root,
            $y,
            $idempotency,
            program::ChainProgram
        )
    };
    ($request:expr, $application:expr, $root:expr, $y:expr, $idempotency:expr, $program:ty) => {{
        let selected = $request
            .query(PlanarRead {
                body_key: $root.to_owned(),
            })
            .execute()
            .unwrap();
        let outcome = $request
            .advanced()
            // PlanarEdit is the installed native action without delivery.
            // This court needs stale outputs for the later ordinary demand;
            // the fixed source-adjustment entry would co-commit them now.
            .mutate(PlanarEdit(PlanarMutation {
                scope_key: $root.to_owned(),
                operation: worth_query_consumer_values::PlanarOperation::Adjust(vec![
                    worth_query_consumer_values::PlanarAdjustment {
                        body_key: $root.to_owned(),
                        replacement_y: length($y),
                    },
                ]),
            }))
            .expect_source(selected.observed_sources()[0].clone())
            .idempotency(&$idempotency)
            .execute_in_program::<$program>(
                &$application,
                worth_query_host::facade::runtime::ExecutionAllocationPolicy::SystemAllocation,
            )
            .unwrap();
        assert!(
            matches!(
                outcome,
                worth_query_host::facade::application_entry::WorthQueryApplicationMutationOutcome::Committed { .. }
            ),
            "the {} source change commits",
            $root
        );
    }};
}
pub(super) use change_root;

/// The Length each named output carries now.
macro_rules! output_lengths {
    ($request:expr, [$($key:literal),+]) => {
        [$(PositiveLength::get(
            &$request
                .query(PlanarOutputRead {
                    body_key: $key.to_owned(),
                })
                .execute()
                .unwrap()
                .rows()[0]
                .value,
        )),+]
    };
}

mod dropped_dependency;
mod dropped_plan;
mod initial_dependency;

#[cfg(test)]
mod serial {
    use super::*;
    #[test]
    fn a_diamond_output_settles_in_one_advance_after_both_roots_change() {
        let _guard = checkpoint_recovery_test_guard();
        let provider_observation = crate::producer::ProviderContacts::default();
        take_decisions("diamond-join");
        let profile =
            worth_query_host::facade::runtime::WorthQueryOutputDemandResourceProfile::standard();
        let application = support::observed::install_program_with_seed::<program::ChainProgram>(
            None,
            profile,
            4_096,
            seed,
            &provider_observation,
        );
        let (scope, principal) = authenticate(&application);
        let request = application.request(&principal, &scope);
        let mut left = request
            .demand(PlanarOutputDemand::new("diamond-left"))
            .start_in_program::<program::ChainProgram, program::ChainRoot>(&application)
            .unwrap();
        let mut right = request
            .demand(PlanarOutputDemand::new("diamond-right"))
            .start_in_program::<program::ChainProgram, program::ChainRoot>(&application)
            .unwrap();
        let mut join = request
            .demand(ChainDemand("diamond-join".to_owned()))
            .start_dependent_in_program::<program::ChainProgram, program::ChainConnection>(
                &application,
            )
            .unwrap();
        settle!(left, request);
        settle!(right, request);
        settle!(join, request);
        assert_eq!(
            take_decisions("diamond-join"),
            [[2, 51]],
            "the shared dependent first reads both seeded root outputs"
        );

        // Both roots change; one caller advance of the shared dependent follows
        // both consumed edges.
        change_root!(request, application, "diamond-left", 5, 0x9176_3500_u64);
        change_root!(request, application, "diamond-right", 54, 0x9176_3501_u64);
        provider_observation.reset();
        let settled = settled_in_one_advance!(join, request, "the shared dependent");
        assert_eq!(
            settled.producer_contacts_in_this_demand(),
            2,
            "initial execution plus 1 join refreshes"
        );
        let both_roots = provider_observation.count();
        assert_eq!(
            output_lengths!(request, ["diamond-left", "diamond-right"]),
            [6, 55],
            "both roots published their new outputs inside that advance"
        );
        assert_eq!(
            take_decisions("diamond-join"),
            [[6, 55]],
            "the shared dependent decided once, reading both new root outputs"
        );
        let basis =
            crate::checkpoint_recovery::support::retain_read(&application, &request).unwrap();
        for (name, root) in [("left", &mut left), ("right", &mut right)] {
            let settled = settled_in_one_advance!(root, request, "a refreshed root");
            assert_eq!(
            settled.producer_contacts_in_this_demand(),
            1,
            "the {name} root retains its initial execution; the upstream refresh is counted by no demand handle"
        );
        }
        assert_eq!(
            crate::checkpoint_recovery::support::retain_read(&application, &request)
                .unwrap()
                .selected_commit(),
            basis.selected_commit(),
            "the refreshed roots were already current"
        );

        // Only the left root changes: the right branch is reused clean.
        change_root!(request, application, "diamond-left", 7, 0x9176_3502_u64);
        provider_observation.reset();
        let settled = settled_in_one_advance!(join, request, "the shared dependent");
        assert_eq!(
            settled.producer_contacts_in_this_demand(),
            3,
            "initial execution plus 2 join refreshes"
        );
        // The shared planar provider counts each refresh contact the same way.
        let left_root = provider_observation.count();
        assert!(left_root > 0);
        assert_eq!(
            both_roots,
            2 * left_root,
            "each changed root producer was contacted once, the unchanged one never"
        );
        assert_eq!(
            take_decisions("diamond-join"),
            [[8, 55]],
            "the shared dependent reads the new left output and the unchanged right one"
        );
        let settled = settled_in_one_advance!(right, request, "the clean right root");
        assert_eq!(
            settled.producer_contacts_in_this_demand(),
            1,
            "the unchanged right root retains its initial execution"
        );

        // The left root returns to an earlier value, so the shared dependent's
        // inputs equal those of its first refreshed decision. Its consumed edge
        // still names the newer left output; one advance settles it again.
        change_root!(request, application, "diamond-left", 5, 0x9176_3503_u64);
        let settled = settled_in_one_advance!(join, request, "the shared dependent");
        assert_eq!(
            settled.producer_contacts_in_this_demand(),
            4,
            "initial execution plus 3 join refreshes"
        );
        assert_eq!(
            output_lengths!(request, ["diamond-left", "diamond-right"]),
            [6, 55],
            "the left root published its earlier output again"
        );
        assert_eq!(
            take_decisions("diamond-join"),
            [[6, 55]],
            "the shared dependent reads the left output it returned to"
        );
        let settled = settled_in_one_advance!(left, request, "the returned left root");
        assert_eq!(
        settled.producer_contacts_in_this_demand(),
        1,
        "the left root retains its initial execution; the upstream refresh is counted by no demand handle"
    );
        drop((left, right, join));
    }
}
