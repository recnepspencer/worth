use std::collections::{BTreeMap, BTreeSet};
use std::marker::PhantomData;
use std::sync::{Arc, Mutex, Weak};

use worth_query_declaration::facade::application_query::ApplicationDerivedViewLimits;
use worth_query_installation::facade::{
    ApplicationSchemaBindingIdentity, WorthQueryInstalledApplicationQueryIdentity,
};
use worth_relational::facade::history::BranchId;
use worth_relational::facade::identity::EntityId;
use worth_runtime_world::facade::{
    CompositeCommitIdentity, ProductBranchIdentity, ProductBranchIncarnation,
};

use super::dependency::ViewDependency;
use super::{registry::ManagedDerivedViewRegistry, WorthQueryManagedDerivedViewKey};
use worth_runtime_bridge::facade::{BridgeScopedRecipe, BridgeScopedRecipeKey, BridgeScopedRecipeOwner};

use worth_query_execution_lineage::facade::domain_computation::primary_graph::application_query::derived_view::retention::denial;
mod image;
mod member_binding;
mod publication;
mod reconcile;
mod reconstruction_observation;
mod refresh;
pub mod storage_quote;
use storage_quote::image_quote;
pub use storage_quote::ManagedStoragePolicy;
pub use storage_quote::WorthQueryManagedDerivedStorageQuote;

pub use denial::{
    WorthQueryManagedDerivedCollectionBatchRefreshDenial, WorthQueryManagedDerivedViewDenial,
};
pub use member_binding::PreparedMemberBinding;
pub use member_binding::WorthQueryManagedDerivedMemberToken;

/// A projected value declares its retained heap footprint. Query charges
/// entry and source-provenance overhead in addition to this payload. Equality
/// must cover every observable distinction in the projected value.
pub trait WorthQueryManagedDerivedValue: Eq + Send + Sync + 'static {
    fn retained_bytes(&self) -> usize;
}

struct RetainedEntry<Value> {
    dependencies: BTreeSet<ViewDependency>,
    recipe: BridgeScopedRecipeKey<Value>,
}

struct ViewState<Value> {
    current_commit: CompositeCommitIdentity,
    membership_key: Option<WorthQueryManagedDerivedViewKey>,
    membership: BTreeSet<ViewDependency>,
    entries: BTreeMap<WorthQueryManagedDerivedViewKey, RetainedEntry<Value>>,
    recipe: Option<BridgeScopedRecipe>,
    recipe_owner: BridgeScopedRecipeOwner,
    membership_recipe: Option<BridgeScopedRecipeKey<()>>,
    charged_bytes: usize,
    revision: u64,
    revision_exhausted: bool,
    cold: bool,
    disposed: bool,
}

pub struct ManagedDerivedViewState<Value> {
    pub runtime_authority: u64,
    pub binding: ApplicationSchemaBindingIdentity,
    pub query: WorthQueryInstalledApplicationQueryIdentity,
    pub entry_query: Option<WorthQueryInstalledApplicationQueryIdentity>,
    pub secondary_entry_query: Option<WorthQueryInstalledApplicationQueryIdentity>,
    pub branch: BranchId,
    pub product_branch: ProductBranchIdentity,
    pub incarnation: ProductBranchIncarnation,
    pub limits: ManagedStoragePolicy,
    retained: Mutex<ViewState<Value>>,
}

impl<Value> ManagedDerivedViewState<Value>
where
    Value: WorthQueryManagedDerivedValue,
{
    pub fn new(
        runtime_authority: u64,
        binding: ApplicationSchemaBindingIdentity,
        query: WorthQueryInstalledApplicationQueryIdentity,
        entry_query: Option<WorthQueryInstalledApplicationQueryIdentity>,
        secondary_entry_query: Option<WorthQueryInstalledApplicationQueryIdentity>,
        branch: BranchId,
        product_branch: ProductBranchIdentity,
        incarnation: ProductBranchIncarnation,
        commit: CompositeCommitIdentity,
        limits: ManagedStoragePolicy,
        recipe_owner: BridgeScopedRecipeOwner,
    ) -> Self {
        Self {
            runtime_authority,
            binding,
            query,
            entry_query,
            secondary_entry_query,
            branch,
            product_branch,
            incarnation,
            limits,
            retained: Mutex::new(ViewState {
                current_commit: commit,
                membership_key: None,
                membership: BTreeSet::new(),
                entries: BTreeMap::new(),
                recipe: None,
                recipe_owner,
                membership_recipe: None,
                charged_bytes: 0,
                revision: 0,
                revision_exhausted: false,
                cold: true,
                disposed: false,
            }),
        }
    }

    pub fn reconstruct(
        &self,
        membership_key: WorthQueryManagedDerivedViewKey,
        member_tokens: Option<BTreeMap<EntityId, PreparedMemberBinding>>,
        entries: Vec<(
            WorthQueryManagedDerivedViewKey,
            Value,
            BTreeSet<ViewDependency>,
        )>,
        membership: BTreeSet<ViewDependency>,
        observed_commit: &CompositeCommitIdentity,
    ) -> Result<(), WorthQueryManagedDerivedViewDenial> {
        let mut retained = self
            .retained
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if retained.disposed {
            return Err(WorthQueryManagedDerivedViewDenial::Disposed);
        }
        if retained.revision_exhausted {
            return Err(WorthQueryManagedDerivedViewDenial::ViewRevisionExhausted);
        }
        if retained.revision == u64::MAX {
            retained.revision_exhausted = true;
            retained.cold = true;
            return Err(WorthQueryManagedDerivedViewDenial::ViewRevisionExhausted);
        }
        if &retained.current_commit != observed_commit {
            return Err(WorthQueryManagedDerivedViewDenial::StaleSource);
        }
        if membership.is_empty()
            || entries
                .iter()
                .any(|(_, _, dependencies)| dependencies.is_empty())
        {
            return Err(WorthQueryManagedDerivedViewDenial::IncompleteDependencies);
        }
        if self.limits.rejects_entries(entries.len()) {
            return Err(WorthQueryManagedDerivedViewDenial::EntryCapacityExceeded);
        }
        // Complete the checked owner quote before copying values into retained
        // Arcs or constructing the dependency index.
        let bytes = image_quote::<WorthQueryManagedDerivedViewKey, Value>(
            entries
                .iter()
                .map(|(_, value, dependencies)| (value, dependencies)),
            entries.len(),
            &membership,
            member_tokens.as_ref(),
        )?;
        if self.limits.rejects_bytes(bytes) {
            return Err(WorthQueryManagedDerivedViewDenial::RetainedBytesExceeded);
        }
        let mut replacement = BTreeMap::new();
        for (key, value, dependencies) in entries {
            if replacement
                .insert(key, (Arc::new(value), dependencies))
                .is_some()
            {
                return Err(WorthQueryManagedDerivedViewDenial::IncompleteDependencies);
            }
        }
        retained.replace_image(membership_key, member_tokens, membership, replacement)?;
        retained.charged_bytes = bytes;
        retained.advance_revision();
        retained.cold = false;
        Ok(())
    }

    pub fn current_commit(&self) -> Option<CompositeCommitIdentity> {
        let retained = self
            .retained
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (!retained.disposed).then(|| retained.current_commit.clone())
    }

    pub fn get(
        &self,
        key: &WorthQueryManagedDerivedViewKey,
        commit: &CompositeCommitIdentity,
    ) -> Result<Option<Arc<Value>>, WorthQueryManagedDerivedViewDenial> {
        let retained = self
            .retained
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.verify_observation(&retained, commit)?;
        let Some(entry) = retained.entries.get(key) else {
            return Ok(None);
        };
        if !retained.entry_current(entry) {
            return Err(WorthQueryManagedDerivedViewDenial::EntryRefreshRequired);
        }
        Ok(Some(Arc::clone(entry.recipe.retained_output())))
    }

    fn can_reconcile_membership(&self) -> bool {
        self.entry_query.is_some() && self.secondary_entry_query.is_some()
    }

    fn verify_observation(
        &self,
        retained: &ViewState<Value>,
        commit: &CompositeCommitIdentity,
    ) -> Result<(), WorthQueryManagedDerivedViewDenial> {
        use WorthQueryManagedDerivedViewDenial as Denial;
        if retained.disposed {
            return Err(Denial::Disposed);
        }
        if retained.revision_exhausted {
            return Err(Denial::ViewRevisionExhausted);
        }
        if retained.cold {
            return Err(Denial::ColdReconstructionRequired);
        }
        if &retained.current_commit != commit {
            return Err(Denial::StaleSource);
        }
        if !retained.membership_current() {
            return Err(if self.can_reconcile_membership() {
                Denial::MembershipReconciliationRequired
            } else {
                Denial::ColdReconstructionRequired
            });
        }
        if retained.membership.is_empty() {
            return Err(Denial::IncompleteDependencies);
        }
        Ok(())
    }

    pub fn discard(&self) {
        let mut retained = self
            .retained
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        retained.clear_image();
        retained.advance_revision();
        retained.cold = true;
    }

    pub(crate) fn rebase_cold(&self, commit: CompositeCommitIdentity) {
        let mut retained = self
            .retained
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        retained.clear_image();
        retained.advance_revision();
        retained.cold = true;
        retained.current_commit = commit;
    }
}

impl<Value> ViewState<Value> {
    fn clear_image(&mut self) {
        self.entries.clear();
        self.membership_key = None;
        self.membership.clear();
        self.recipe = None;
        self.membership_recipe = None;
        self.charged_bytes = 0;
    }

    fn advance_revision(&mut self) {
        match self.revision.checked_add(1) {
            Some(next) => self.revision = next,
            None => {
                self.revision_exhausted = true;
                self.cold = true;
            }
        }
    }
}

pub struct WorthQueryManagedDerivedView<Query, Value> {
    pub(crate) state: Arc<ManagedDerivedViewState<Value>>,
    pub(crate) id: u64,
    pub(crate) registry: Weak<ManagedDerivedViewRegistry>,
    pub(crate) _query: PhantomData<fn() -> Query>,
}

impl<Query, Value> Drop for WorthQueryManagedDerivedView<Query, Value> {
    fn drop(&mut self) {
        if let Some(registry) = self.registry.upgrade() {
            registry.unregister(self.id);
        }
        let mut retained = self
            .state
            .retained
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        retained.clear_image();
        retained.disposed = true;
    }
}

/// A point-in-time view observation. It never asserts future currentness.
pub struct WorthQueryManagedDerivedViewSnapshot<Value> {
    pub(crate) state: Arc<ManagedDerivedViewState<Value>>,
    pub(crate) commit: CompositeCommitIdentity,
    pub(crate) _entry: PhantomData<fn() -> Value>,
}

impl<Value> WorthQueryManagedDerivedViewSnapshot<Value>
where
    Value: WorthQueryManagedDerivedValue,
{
    /// The commit this snapshot observed. Comparing it with a fresh selected
    /// product establishes matching commit identity, not future currentness;
    /// `get` still validates the managed view's current state.
    pub const fn selected_commit(&self) -> &CompositeCommitIdentity {
        &self.commit
    }

    pub fn get(
        &self,
        key: &WorthQueryManagedDerivedViewKey,
    ) -> Result<Option<Arc<Value>>, WorthQueryManagedDerivedViewDenial> {
        self.state.get(key, &self.commit)
    }
}

impl<Query, Value> WorthQueryManagedDerivedView<Query, Value>
where
    Value: WorthQueryManagedDerivedValue,
{
    pub fn discard(&self) {
        self.state.discard();
    }
}
