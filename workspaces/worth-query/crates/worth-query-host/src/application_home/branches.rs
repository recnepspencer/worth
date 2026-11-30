//! Product branch inventory, ancestry, and retained fork admission, funded by a session.

use std::num::NonZeroUsize;

use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::{
    application_home_integration::{home_world_ports, WorthQueryRetainedBranchForkDenial},
    product::WorthQueryProductBranchCreationOutcome,
};
use worth_runtime_world::facade::{
    InstalledProductBranches, ObservedProductBranches, ProductBranchCreationIntent,
    ProductBranchHistoryTraversal, ProductBranchIncarnation, ProductBranchInventoryDenial,
    ProductBranchObservation, ProductBranchReferenceSnapshot, RuntimeWorldBranchAdmissionDenial,
    RuntimeWorldBranchArchiveDenial, RuntimeWorldCancellationToken, RuntimeWorldServiceDenial,
};

use super::{HomeWorldAccessDenial, WorthQueryApplicationHome};
use crate::session::WorthQueryHostSession;

mod history;
mod previews;
mod programs;

type InventoryDenial =
    HomeWorldAccessDenial<RuntimeWorldServiceDenial<ProductBranchInventoryDenial>>;
type AncestryDenial =
    HomeWorldAccessDenial<RuntimeWorldServiceDenial<RuntimeWorldBranchAdmissionDenial>>;

/// Borrowed branch capabilities of an installed Home.
pub struct HomeBranches<'home, Schema, Program> {
    home: &'home WorthQueryApplicationHome<Schema, Program>,
}

impl<Schema, Program> WorthQueryApplicationHome<Schema, Program> {
    pub fn branches(&self) -> HomeBranches<'_, Schema, Program> {
        HomeBranches { home: self }
    }
}

impl<Schema: ApplicationSchema, Program> HomeBranches<'_, Schema, Program> {
    /// Archive an inactive product reference and preserve its exact World basis.
    pub fn archive(
        &self,
        session: &WorthQueryHostSession<'_, Schema, Program>,
        occurrence: ProductBranchIncarnation,
    ) -> Result<
        ProductBranchReferenceSnapshot,
        HomeWorldAccessDenial<RuntimeWorldBranchArchiveDenial>,
    > {
        self.home.access_world_with(session, |request| {
            home_world_ports(self.home.graph_runtime())
                .branch_port()
                .archive_branch(request, occurrence)
        })
    }

    /// Retain the archived basis for read-only inspection or an independent
    /// `fork_retained_branch` under its owning World.
    pub fn observe_archived(
        &self,
        session: &WorthQueryHostSession<'_, Schema, Program>,
        occurrence: ProductBranchIncarnation,
    ) -> Result<ProductBranchObservation, HomeWorldAccessDenial<RuntimeWorldBranchArchiveDenial>>
    {
        self.home.access_world_with(session, |request| {
            home_world_ports(self.home.graph_runtime())
                .branch_port()
                .observe_archived_branch(request, occurrence)
        })
    }

    pub fn installed_product_branches(
        &self,
        session: &WorthQueryHostSession<'_, Schema, Program>,
    ) -> Result<InstalledProductBranches, InventoryDenial> {
        self.home.access_world_with(session, |request| {
            self.home.installed_product_branches(request)
        })
    }

    /// Retain exact branch bases when an operation needs an original observation.
    pub fn observe_installed_product_branches(
        &self,
        session: &WorthQueryHostSession<'_, Schema, Program>,
    ) -> Result<ObservedProductBranches, InventoryDenial> {
        self.home.access_world_with(session, |request| {
            self.home.observe_installed_product_branches(request)
        })
    }

    pub fn trace_product_branch_ancestry(
        &self,
        session: &WorthQueryHostSession<'_, Schema, Program>,
        occurrence: ProductBranchIncarnation,
        maximum: Option<NonZeroUsize>,
    ) -> Result<ProductBranchHistoryTraversal, AncestryDenial> {
        self.home.access_world_with(session, |request| {
            self.home
                .trace_product_branch_ancestry(request, occurrence, maximum)
        })
    }

    pub fn continue_product_branch_ancestry(
        &self,
        session: &WorthQueryHostSession<'_, Schema, Program>,
        previous: &ProductBranchHistoryTraversal,
        maximum: Option<NonZeroUsize>,
    ) -> Result<ProductBranchHistoryTraversal, AncestryDenial> {
        self.home.access_world_with(session, |request| {
            self.home
                .continue_product_branch_ancestry(request, previous, maximum)
        })
    }

    /// Fork both components from the supplied retained observation.
    pub fn fork_retained_branch(
        &self,
        session: &WorthQueryHostSession<'_, Schema, Program>,
        source: &ProductBranchObservation,
        intent: ProductBranchCreationIntent,
        cancellation: &RuntimeWorldCancellationToken,
    ) -> Result<
        WorthQueryProductBranchCreationOutcome,
        HomeWorldAccessDenial<WorthQueryRetainedBranchForkDenial>,
    > {
        self.home.access_world_with(session, |request| {
            self.home
                .fork_retained_branch(request, source, intent, cancellation)
        })
    }
}
