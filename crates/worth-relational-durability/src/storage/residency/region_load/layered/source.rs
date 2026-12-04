//! The cold source of a layered region: its overlay members from memory,
//! every other member, commit and custody request from the durable base.
//! Overlay members need no custody (they are owned here) and are never
//! counted as Store member reads; the Head pool charge funding them lives
//! as long as this source.
use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};
use worth_execution::{ExecutionImmutableBytes, ExecutionRequest};
use worth_relational_contracts::internal_port::storage::data::storage_unavailable::RelationalStorageUnavailableCause as Cause;
use worth_relational_storage::internal_port::durability::medium;
use worth_relational_storage::internal_port::durability::medium::cold_source::{
    OverlayBytes, RelationalDurableColdSource,
};
use worth_relational_storage::internal_port::durability::medium::RelationalDurableMemberLocator as Locator;
use worth_relational_storage::internal_port::storage::residency::layered_region::OverlayCustody;
use worth_relational_storage::internal_port::storage::residency::working_set::WorkingSetCharge;

type Refusal = medium::RelationalDurableOwnedReadRefusal;
type Any = dyn std::any::Any + Send + Sync;

/// A member a layered source can rebuild from its durable base on demand
/// (a resealed chunk), holding only its recipe.
pub trait DerivedMember: Send + Sync + std::fmt::Debug {
    /// The bytes of `locator`, rebuilt from `base`.
    fn materialize(
        &self,
        base: &Arc<dyn RelationalDurableColdSource>,
        locator: Locator,
    ) -> Result<Vec<u8>, Cause>;
    /// Bytes the recipe keeps resident.
    fn resident_bytes(&self) -> u64;
    /// The durable members it rebuilds from, retained while it lives.
    fn bases(&self) -> Vec<Locator>;
    fn as_any(&self) -> &dyn std::any::Any;
}

/// One overlay member: its bytes, or a recipe over the durable base.
#[derive(Debug, Clone)]
pub enum OverlayMember {
    Bytes(OverlayBytes),
    Derived(Arc<dyn DerivedMember>),
}

#[derive(Debug)]
pub struct LayeredColdSource {
    base: Arc<dyn RelationalDurableColdSource>,
    overlay: BTreeMap<Locator, OverlayMember>,
    charge: OnceLock<WorkingSetCharge>,
}

impl LayeredColdSource {
    /// `base` must be durable: a layered base contributes its still-named
    /// overlay members to `overlay` instead of chaining sources.
    pub fn new(
        base: Arc<dyn RelationalDurableColdSource>,
        overlay: BTreeMap<Locator, OverlayMember>,
    ) -> Arc<Self> {
        Arc::new(Self {
            base,
            overlay,
            charge: OnceLock::new(),
        })
    }

    /// The overlay entry of `locator`, recipes kept as recipes.
    pub fn entry(&self, locator: Locator) -> Option<OverlayMember> {
        self.overlay.get(&locator).cloned()
    }

    /// The durable members custody must retain: those not in the overlay,
    /// and every member a recipe rebuilds from.
    fn durable(&self, members: &[Locator]) -> Vec<Locator> {
        let mut durable = members
            .iter()
            .copied()
            .filter(|member| !self.overlay.contains_key(member))
            .collect::<std::collections::BTreeSet<_>>();
        for member in self.overlay.values() {
            if let OverlayMember::Derived(recipe) = member {
                durable.extend(recipe.bases());
            }
        }
        durable.into_iter().collect()
    }

    /// The bytes of an overlay member, a recipe rebuilt from the base; one
    /// longer than `limit` refuses before any rebuild.
    fn bytes(&self, locator: Locator, limit: u64) -> Option<Result<OverlayBytes, Cause>> {
        let member = self.overlay.get(&locator)?;
        if locator.length > limit {
            return Some(Err(Cause::LimitExceeded {
                length: locator.length,
                limit,
            }));
        }
        Some(match member {
            OverlayMember::Bytes(bytes) => Ok(bytes.clone()),
            OverlayMember::Derived(recipe) => recipe
                .materialize(&self.base, locator)
                .map(|bytes| Arc::new(bytes.into_boxed_slice())),
        })
    }
}

impl OverlayCustody for LayeredColdSource {
    fn overlay_bytes(&self) -> u64 {
        let mut recipes = Vec::<*const ()>::new();
        self.overlay
            .values()
            .map(|member| match member {
                OverlayMember::Bytes(bytes) => bytes.len() as u64,
                OverlayMember::Derived(recipe) => {
                    let identity = Arc::as_ptr(recipe).cast::<()>();
                    if recipes.contains(&identity) {
                        return 0;
                    }
                    recipes.push(identity);
                    recipe.resident_bytes()
                }
            })
            .sum()
    }
    fn hold(&self, charge: WorkingSetCharge) {
        let _ = self.charge.set(charge);
    }
}
impl RelationalDurableColdSource for LayeredColdSource {
    fn overlay_member(&self, member: Locator) -> Option<medium::cold_source::OverlayRead> {
        self.bytes(member, u64::MAX)
    }
    fn as_layered(&self) -> Option<&(dyn std::any::Any + Send + Sync)> {
        Some(self)
    }
    fn durable_base(&self) -> Option<Arc<dyn RelationalDurableColdSource>> {
        Some(self.base.clone())
    }
    fn observe_canonical_member_read(&self, member: Locator) {
        if !self.overlay.contains_key(&member) {
            self.base.observe_canonical_member_read(member);
        }
    }
    fn observe_region_member_read(&self, member: Locator) {
        if !self.overlay.contains_key(&member) {
            self.base.observe_region_member_read(member);
        }
    }
    fn read_member_prefix_owned(
        &self,
        request: &ExecutionRequest<'_, '_>,
        original: &Any,
        member: Locator,
        length: usize,
    ) -> Result<ExecutionImmutableBytes, Refusal> {
        match self.bytes(member, u64::MAX) {
            Some(bytes) => {
                let bytes = bytes.map_err(Refusal::Storage)?;
                Ok(ExecutionImmutableBytes::from_external_bytes(Arc::new(
                    bytes[..length.min(bytes.len())].to_vec().into_boxed_slice(),
                )))
            }
            None => self
                .base
                .read_member_prefix_owned(request, original, member, length),
        }
    }
    fn read_initial_inputs_owned(
        &self,
        request: &ExecutionRequest<'_, '_>,
        original: &Any,
        limit: u64,
    ) -> Result<Option<ExecutionImmutableBytes>, Refusal> {
        self.base
            .read_initial_inputs_owned(request, original, limit)
    }
    fn journal_read_protection(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<
        (
            medium::RelationalDurableReadBounds,
            medium::RelationalDurableReadPayload,
        ),
        Refusal,
    > {
        self.base.journal_read_protection(request)
    }
    fn checkpoint_read_protection(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<
        (
            medium::RelationalDurableReadBounds,
            medium::RelationalDurableReadPayload,
        ),
        Refusal,
    > {
        self.base.checkpoint_read_protection(request)
    }
    fn checkpoint_selected_read_protection(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<medium::RelationalDurableReadPayload, Refusal> {
        self.base.checkpoint_selected_read_protection(request)
    }
    fn read_commit_owned(
        &self,
        request: &ExecutionRequest<'_, '_>,
        original: &Any,
        position: worth_relational_contracts::internal_port::publication::patch::data::PatchStreamPosition,
        limit: u64,
    ) -> Result<ExecutionImmutableBytes, Refusal> {
        self.base
            .read_commit_owned(request, original, position, limit)
    }
    fn read_transition_owned(
        &self,
        request: &ExecutionRequest<'_, '_>,
        original: &Any,
        sequence: worth_relational_contracts::internal_port::branch::transition::sequence::RelationalBranchTransitionSequence,
        limit: u64,
    ) -> Result<ExecutionImmutableBytes, Refusal> {
        self.base
            .read_transition_owned(request, original, sequence, limit)
    }
    fn read_member_owned(
        &self,
        request: &ExecutionRequest<'_, '_>,
        original: &Any,
        member: Locator,
        limit: u64,
    ) -> Result<ExecutionImmutableBytes, Refusal> {
        match self.bytes(member, limit) {
            Some(bytes) => Ok(ExecutionImmutableBytes::from_external_bytes(
                bytes.map_err(Refusal::Storage)?,
            )),
            None => self
                .base
                .read_member_owned(request, original, member, limit),
        }
    }
    fn validate_member_custody_retirement(
        &self,
        original: &Any,
    ) -> Result<(), medium::RelationalDurableMemberRetirementRefusal> {
        self.base.validate_member_custody_retirement(original)
    }
    fn advance_member_custody_retirement(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        original: &mut Any,
    ) -> medium::RelationalDurableMemberRetirementObservation {
        self.base
            .advance_member_custody_retirement(execution, original)
    }
    fn retain_members_for_request(
        &self,
        request: &ExecutionRequest<'_, '_>,
        members: &[Locator],
        _issuer: std::sync::Weak<dyn RelationalDurableColdSource>,
    ) -> Result<medium::RelationalDurableMemberCustody, Refusal> {
        // The base issues the token for its durable members; custody admits
        // a token issued by a layered source's durable base.
        self.base.retain_members_for_request(
            request,
            &self.durable(members),
            Arc::downgrade(&self.base),
        )
    }
    fn retain_members(
        &self,
        members: &[Locator],
    ) -> Result<medium::RelationalDurableMemberCustody, Cause> {
        // The base issues the token; a cell's retirement admits this source's
        // durable base as the token's issuing source.
        self.base.retain_members(&self.durable(members))
    }
    fn read_member(&self, locator: Locator, limit: u64) -> Result<Vec<u8>, Cause> {
        match self.bytes(locator, limit) {
            Some(bytes) => Ok(bytes?.to_vec()),
            None => self.base.read_member(locator, limit),
        }
    }
    fn read_commit(
        &self,
        position: worth_relational_contracts::internal_port::publication::patch::data::PatchStreamPosition,
        limit: u64,
    ) -> Result<Vec<u8>, Cause> {
        self.base.read_commit(position, limit)
    }
}
