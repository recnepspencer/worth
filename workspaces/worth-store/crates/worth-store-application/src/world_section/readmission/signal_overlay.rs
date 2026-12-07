//! Bind optional physical Signal pages to the selected World head.
use super::WorldReadmittedApplicationHome;
use worth_execution::ExecutionRequest;
use worth_foundational_identities::facade::CanonicalDigestId;
use worth_proof::AdmittedBranchProgramSource;
use worth_runtime_world::facade::{
    world_branch_program_source_commitment, ProductBranchObservation, RuntimeWorldBranchPort,
};
use worth_signal::facade::durability::{
    DisclosureScopeKey, OverlayEntryKey, SchemaVersionDigest, SignalDurableBranchSourcePort,
    SignalOverlayBasis, SignalOverlayPage, SIGNAL_OVERLAY_PAGE_MAXIMUM_BYTES,
};
use worth_store::physical_runtime::{
    ServingPhysicalRuntime, VolatileOverlayHead, VolatileOverlayPageKey,
};

/// The Store addresses a Signal page root by its exact basis coordinates;
/// framing and basis readmission stay with the Signal page codec.
pub(crate) fn signal_overlay_head(basis: SignalOverlayBasis) -> VolatileOverlayHead {
    VolatileOverlayHead::new(
        basis.branch(),
        basis.head_commit().ordinal(),
        *basis.schema_version().0.bytes(),
    )
}

fn signal_overlay_page_key(
    basis: SignalOverlayBasis,
    scope: DisclosureScopeKey,
    slot: u32,
) -> VolatileOverlayPageKey {
    VolatileOverlayPageKey::new(signal_overlay_head(basis), *scope.0.bytes(), slot)
}

/// A discardable sidecar for an admitted branch and program. The retained
/// observation remains the authority for recomputing on a cache miss.
pub struct DirectorySignalOverlay<'home, D = (), I = (), T = ()>
where
    D: Copy + Ord + std::fmt::Debug + 'static,
    I: Copy + Ord + 'static,
    T: Copy + Ord + 'static,
{
    serving: &'home ServingPhysicalRuntime,
    basis: SignalOverlayBasis,
    branch: &'home ProductBranchObservation,
    branch_port: RuntimeWorldBranchPort,
    graph: OverlayGraphSource<D, I, T>,
}

enum OverlayGraphSource<D, I, T>
where
    D: Copy + Ord + std::fmt::Debug + 'static,
    I: Copy + Ord + 'static,
    T: Copy + Ord + 'static,
{
    Standalone(SignalDurableBranchSourcePort<D, I, T>),
    Bridge(SignalDurableBranchSourcePort<(), (), ()>),
}

impl<D, I, E, Ctx, T> WorldReadmittedApplicationHome<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    E: Send + Sync + 'static,
    Ctx: Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    pub fn signal_overlay<'home>(
        &'home self,
        branch: &'home ProductBranchObservation,
        program: &AdmittedBranchProgramSource,
    ) -> Option<DirectorySignalOverlay<'home, D, I, T>> {
        self.home
            .incarnation()
            .fence()
            .admit(branch.owner_identity().home_incarnation_fence()?)
            .ok()?;
        let revision = CanonicalDigestId::new(program.program_revision());
        self.binding().program(revision)?;
        let commitment = world_branch_program_source_commitment(branch, *revision.bytes()).ok()?;
        self.program_source_owner
            .authority()
            .admit(program, &commitment)
            .ok()?;
        let reference = branch.durable_product_reference().ok()??;
        let root = branch.basis().relational_basis().root_read();
        let native_schema = CanonicalDigestId::new(root.schema_authority().authority_digest());
        let schema = SchemaVersionDigest::from_program(native_schema, revision);
        let basis =
            SignalOverlayBasis::new(reference.incarnation(), reference.selected_commit(), schema)?;
        let graph = match &self.standalone_signal {
            Some(owner) => OverlayGraphSource::Standalone(owner.source_port()),
            None => OverlayGraphSource::Bridge(
                self.composition
                    .as_ref()?
                    .conditional
                    .as_ref()?
                    .signal_owner()
                    .source_port(),
            ),
        };
        Some(DirectorySignalOverlay {
            serving: &self.home.context.serving,
            basis,
            branch,
            branch_port: self.world().branch_port(),
            graph,
        })
    }
}

impl<D, I, T> DirectorySignalOverlay<'_, D, I, T>
where
    D: Copy + Ord + std::fmt::Debug + 'static,
    I: Copy + Ord + 'static,
    T: Copy + Ord + 'static,
{
    pub const fn schema_version(&self) -> SchemaVersionDigest {
        self.basis.schema_version()
    }

    pub fn inspect<R>(
        &self,
        slot: u32,
        scope: DisclosureScopeKey,
        request: &ExecutionRequest<'_, '_>,
        inspect: impl FnOnce(SignalOverlayPage<'_>) -> Option<R>,
    ) -> Option<R> {
        let key = signal_overlay_page_key(self.basis, scope, slot);
        self.branch_is_retained()
            .then(|| {
                self.serving.inspect_signal_overlay_page(
                    key,
                    SIGNAL_OVERLAY_PAGE_MAXIMUM_BYTES as u64,
                    request,
                    |bytes| {
                        let page = SignalOverlayPage::readmit(self.basis, scope, bytes, request)?;
                        inspect(page)
                    },
                )
            })
            .flatten()
    }

    /// An unavailable, corrupt or incompatible page goes through the exact
    /// same retained branch source as a cold computation.
    pub fn lookup_or_recompute<R, E>(
        &self,
        slot: u32,
        key: OverlayEntryKey,
        request: &ExecutionRequest<'_, '_>,
        decode: impl FnOnce(&[u8]) -> Option<R>,
        recompute: impl FnOnce(&ProductBranchObservation) -> Result<R, E>,
    ) -> Result<R, E> {
        let cached = self.inspect(slot, key.disclosure_scope_key, request, |page| {
            decode(page.lookup(key)?)
        });
        if let Some(value) = cached {
            return Ok(value);
        }
        recompute(self.branch)
    }

    pub fn persist(
        &self,
        slot: u32,
        scope: DisclosureScopeKey,
        request: &ExecutionRequest<'_, '_>,
        entries: &[(OverlayEntryKey, &[u8])],
    ) -> Option<()> {
        let page = SignalOverlayPage::encode(self.basis, scope, entries, request).ok()?;
        let nodes: Vec<_> = entries.iter().map(|(key, _)| key.node_id).collect();
        if !self.nodes_are_persistable(request, &nodes) {
            return None;
        }
        let key = signal_overlay_page_key(page.basis(), page.scope(), slot);
        self.serving
            .persist_signal_overlay_page(key, request, page.bytes(), || self.branch_is_retained())
    }

    fn nodes_are_persistable(
        &self,
        request: &ExecutionRequest<'_, '_>,
        nodes: &[worth_signal::facade::NodeId],
    ) -> bool {
        let basis = self.branch.basis().signal_basis();
        match &self.graph {
            OverlayGraphSource::Standalone(source) => {
                source.overlay_nodes_are_persistable(request, basis, nodes)
            }
            OverlayGraphSource::Bridge(source) => {
                source.overlay_nodes_are_persistable(request, basis, nodes)
            }
        }
        .unwrap_or(false)
    }

    fn branch_is_retained(&self) -> bool {
        // A retained observation may outlive the reference it read. Check
        // the exact incarnation without taking a checkout that can refuse
        // an authoritative branch retirement while optional I/O runs. An
        // archived reference still owns its retained sidecar.
        self.branch_port
            .installed_product_branch(self.branch.branch_identity().name().as_str())
            .is_ok_and(|installed| {
                installed.is_some_and(|current| {
                    current.lifecycle_incarnation() == self.branch.lifecycle_incarnation()
                })
            })
    }
}
