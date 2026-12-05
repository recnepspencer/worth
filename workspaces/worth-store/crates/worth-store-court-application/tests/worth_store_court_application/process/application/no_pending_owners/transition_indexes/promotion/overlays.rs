//! A whole-program change carries an unchanged derived Signal source to a new overlay root.
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};
use worth_execution::ExecutionRequest;
use worth_foundational::facade::DurableProductBranchReference;
use worth_foundational_identities::facade::CanonicalDigestId;
use worth_store_application::facade::PhysicalReclaimBudget;
use worth_store_testkit_application_oracle::{home_opening, world_home};

pub(super) struct UpgradeOverlays {
    expected: u64,
    predecessor_page: PathBuf,
    predecessor_schema: CanonicalDigestId,
}

pub(super) fn open_transition(
    directory: &Path,
    execution: &ExecutionRequest<'_, '_>,
) -> (world_home::WorldHomeFixture, UpgradeOverlays) {
    let a = world_home::open_with_derived_signal(
        home_opening::request(
            directory,
            crate::workload::runtime_builder(crate::schema_transition::SOURCE),
        ),
        execution,
    )
    .unwrap();
    drop(a.bootstrap_root(execution));
    let expected = world_home::reference_signal_value(execution);
    let calls = AtomicUsize::new(0);
    assert_eq!(a.read_derived_signal_overlay(execution, &calls), expected);
    let (reference, predecessor_key) = a.persist_derived_signal_overlay(execution, expected);
    let predecessor_schema = predecessor_key.schema_version_digest.0;
    let predecessor_page = path(
        directory,
        reference,
        predecessor_schema,
        predecessor_key.disclosure_scope_key.0,
    );
    super::super::super::close(a.home, execution);
    let b = world_home::open_with_derived_signal(
        super::super::super::transition_opening::successor_request(directory),
        execution,
    )
    .unwrap();
    (
        b,
        UpgradeOverlays {
            expected,
            predecessor_page,
            predecessor_schema,
        },
    )
}

pub(super) fn reopen_successor(
    directory: &Path,
    execution: &ExecutionRequest<'_, '_>,
) -> world_home::WorldHomeFixture {
    let definition = crate::workload::runtime_builder(crate::schema_transition::SOURCE)
        .schema_registry(super::target::registry())
        .resolve();
    let request = worth_store_application::ApplicationHomeRequest::new(directory.into(), definition,
        worth_query_testkit_installation::facade::installation::application_home_binding::admitted_transition_successor_binding(),
        worth_foundational::facade::ApplicationBuildIdentity::parse("11111111-1111-4111-8111-111111111111").unwrap());
    worth_store_testkit_application_oracle::world_home::open_with_derived_signal(request, execution)
        .unwrap_or_else(|cause| panic!("ordinary B reopen uses the original Home: {cause:?}"))
}

impl UpgradeOverlays {
    pub(super) fn move_predecessor_page_to_successor_root(
        &self,
        fixture: &world_home::WorldHomeFixture,
        directory: &Path,
        execution: &ExecutionRequest<'_, '_>,
    ) {
        let calls = AtomicUsize::new(0);
        assert_eq!(
            fixture.read_derived_signal_overlay(execution, &calls),
            self.expected
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        let (reference, key) = fixture.persist_derived_signal_overlay(execution, self.expected);
        assert_ne!(key.schema_version_digest.0, self.predecessor_schema);
        // Even if a predecessor page appears at the successor location, the
        // physical path never grants admission to those bytes.
        std::fs::copy(
            &self.predecessor_page,
            path(
                directory,
                reference,
                key.schema_version_digest.0,
                key.disclosure_scope_key.0,
            ),
        )
        .unwrap();
    }

    pub(super) fn replace_stale_page_after_reopen(
        &self,
        fixture: &world_home::WorldHomeFixture,
        execution: &ExecutionRequest<'_, '_>,
    ) {
        let calls = AtomicUsize::new(0);
        assert_eq!(
            fixture.read_derived_signal_overlay(execution, &calls),
            self.expected
        );
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "the stale page requires the cold evaluator"
        );
        fixture.persist_derived_signal_overlay(execution, self.expected);
    }

    pub(super) fn verify_after_reopen(
        &self,
        fixture: &world_home::WorldHomeFixture,
        execution: &ExecutionRequest<'_, '_>,
    ) {
        let calls = AtomicUsize::new(0);
        assert_eq!(
            fixture.read_derived_signal_overlay(execution, &calls),
            self.expected
        );
        assert_eq!(
            calls.load(Ordering::SeqCst),
            0,
            "the successor page readmitted"
        );
        assert!(self.predecessor_page.is_file());
        fixture
            .home
            .storage()
            .reclaim_within_budget(execution, PhysicalReclaimBudget::new(0, 0))
            .unwrap();
        assert!(self.predecessor_page.is_file());
        fixture
            .home
            .storage()
            .reclaim_within_budget(execution, PhysicalReclaimBudget::new(256, 16 << 20))
            .unwrap();
        assert!(
            !self.predecessor_page.exists(),
            "reclaimed the exact superseded root"
        );
        assert_eq!(
            fixture.read_derived_signal_overlay(execution, &calls),
            self.expected
        );
        assert_eq!(
            calls.load(Ordering::SeqCst),
            0,
            "reclaim retained the successor page"
        );
    }
}

fn path(
    directory: &Path,
    reference: DurableProductBranchReference,
    schema: CanonicalDigestId,
    scope: CanonicalDigestId,
) -> PathBuf {
    let incarnation = reference.incarnation();
    directory.join(format!(
        "families/signal-overlays/{:016x}-{:016x}/{:016x}-{}/{}-00000000.page",
        incarnation.owner().slot().get(),
        incarnation.ordinal(),
        reference.selected_commit().ordinal(),
        schema.render_hex(),
        scope.render_hex(),
    ))
}
