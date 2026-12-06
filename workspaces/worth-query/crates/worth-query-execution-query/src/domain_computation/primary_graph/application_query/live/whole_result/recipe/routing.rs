//! Signal routes exact delivered touch addresses to the original retained facts.
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};

use worth_query_execution_lineage::facade::primary_graph::output_lineage::invalidation::{
    fact_key::FactPostingKey, fact_keys, touch_keys,
};
use worth_runtime_bridge::facade::{
    BridgeScopedRecipe, BridgeScopedRecipeAddress, BridgeScopedRecipeOwner,
};
use worth_signal::facade::{ChangedRegion, PartitionSubscription, ScopePath, SignalError};

use super::*;

pub(super) struct LiveFactRecipe {
    recipe: BridgeScopedRecipe,
    owner: BridgeScopedRecipeOwner,
    ordinals: BTreeMap<BridgeScopedRecipeAddress, usize>,
    unkeyed: Vec<usize>,
    publication_keys: Option<Arc<PublicationTouchKeys>>,
}

pub(super) struct SelectedFacts {
    ordinals: Vec<usize>,
    _allocation: Arc<SourceFactsAllocation>,
}

impl SelectedFacts {
    pub(super) fn ordinals(&self) -> &[usize] {
        &self.ordinals
    }
}

// These addresses only select evidence to recheck. A hash collision can widen
// verification, while equal posting keys always reach the same Signal scope.
fn scope_digest(key: FactPostingKey) -> u64 {
    BuildHasherDefault::<DefaultHasher>::default().hash_one(key)
}

fn scope(digest: u64) -> ScopePath {
    ScopePath::one(format!("query-fact:{digest:016x}")).expect("valid digest scope")
}

impl LiveFactRecipe {
    pub(super) fn capture(
        execution: &ExecutionRequest<'_, '_>,
        request: &WorthQueryRequestScope,
        allocation: &SourceFactsAllocation,
        owner: BridgeScopedRecipeOwner,
        facts: &[Fact],
        wake_authorization: Option<WakeAuthorization<'_>>,
    ) -> Result<Self, FootprintStop> {
        let mut recipe = owner
            .attach_scoped_recipe()
            .map_err(|_| FootprintStop::Unavailable)?;
        let mut ordinals = BTreeMap::new();
        let mut unkeyed = Vec::new();
        let mut publication_keys = wake_authorization
            .as_ref()
            .map(|_| PublicationTouchKeys::new(execution))
            .transpose()?;
        let output = Arc::new(());
        for (ordinal, fact) in facts.iter().enumerate() {
            check_interruption(request)?;
            SourceFactsAllocation::work(execution, 1).map_err(map_cause)?;
            let mut subscriptions = Vec::new();
            match fact_keys::visit(fact, |key| {
                SourceFactsAllocation::work(execution, 1).map_err(map_cause)?;
                allocation.claim(execution, 384).map_err(map_cause)?;
                let digest = match &mut publication_keys {
                    Some(keys) => keys.include_key(execution, key)?,
                    None => scope_digest(key),
                };
                subscriptions.push(PartitionSubscription::exact(scope(digest)));
                Ok(())
            }) {
                Ok(()) => {
                    let key = recipe
                        .insert(subscriptions, None, Arc::clone(&output))
                        .map_err(|_| FootprintStop::Unavailable)?;
                    ordinals.insert(key.address(), ordinal);
                }
                Err(fact_keys::FactKeyProjectionStop::Admission(stop)) => return Err(stop),
                Err(fact_keys::FactKeyProjectionStop::FullVerificationRequired(_)) => {
                    publication_keys = None;
                    allocation
                        .claim_slice::<usize>(execution, 2)
                        .map_err(map_cause)?;
                    unkeyed.push(ordinal);
                }
            }
        }
        let publication_keys = match (publication_keys, wake_authorization) {
            (Some(mut keys), Some(authorization)) => keys
                .include_authority(execution, request, authorization)?
                .then(|| Arc::new(keys)),
            _ => None,
        };
        Ok(Self {
            recipe,
            owner,
            ordinals,
            unkeyed,
            publication_keys,
        })
    }

    pub(super) fn owner(&self) -> BridgeScopedRecipeOwner {
        self.owner.clone()
    }

    pub(super) fn publication_keys(&self) -> Option<Arc<PublicationTouchKeys>> {
        self.publication_keys.clone()
    }

    pub(super) fn select(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        request: &WorthQueryRequestScope,
        publication: Option<&CommitResult>,
        after: Option<PatchStreamPosition>,
    ) -> Result<Option<SelectedFacts>, FootprintStop> {
        let Some(publication) = publication else {
            return Ok(None);
        };
        let envelope = publication.envelope();
        let Some(touches) = envelope.descriptive_touches().exact_touches() else {
            return Ok(None);
        };
        let scratch = SourceFactsAllocation::open(execution).map_err(map_cause)?;
        let mut regions = Vec::new();
        let mut lower = |key| {
            check_interruption(request)?;
            SourceFactsAllocation::work(execution, 1).map_err(map_cause)?;
            scratch
                .claim(execution, 2 * size_of::<ChangedRegion>() as u64 + 128)
                .map_err(map_cause)?;
            regions.push(ChangedRegion::exact(scope(scope_digest(key))));
            Ok(())
        };
        for touch in touches {
            touch_keys::visit(touch, &mut lower)?;
        }
        for event in envelope.lineage_events() {
            touch_keys::visit_lineage(event, &mut lower)?;
        }
        let mut denial = None;
        let matched = self
            .recipe
            .prepare_publication(publication, after, regions, |work| {
                check_interruption(request)
                    .and_then(|()| {
                        SourceFactsAllocation::work(execution, work as u64).map_err(map_cause)
                    })
                    .map_err(|stop| {
                        denial = Some(stop);
                        SignalError::invalid_input("whole-result touch admission stopped")
                    })
            })
            .map_err(|_| denial.unwrap_or(FootprintStop::Unavailable))?;
        let Some(matched) = matched else {
            return Ok(None);
        };
        let mut ordinals = Vec::new();
        for ordinal in self
            .unkeyed
            .iter()
            .copied()
            .chain(matched.addresses().map(|key| self.ordinals[&key]))
        {
            scratch
                .claim_slice::<usize>(execution, 2)
                .map_err(map_cause)?;
            ordinals.push(ordinal);
        }
        ordinals.sort_unstable();
        Ok(Some(SelectedFacts {
            ordinals,
            _allocation: scratch,
        }))
    }
}

/// The publication side only needs to know whether an observed address may
/// have moved. Pull still verifies the actual facts and admits disclosure.
pub(in super::super) struct PublicationTouchKeys {
    scopes: BTreeSet<u64>,
    requires_index_row_touches: bool,
    allocation: Arc<SourceFactsAllocation>,
}

impl PublicationTouchKeys {
    pub(in super::super) fn new(
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<Self, FootprintStop> {
        let allocation = SourceFactsAllocation::open(execution).map_err(map_cause)?;
        allocation.claim_arc::<Self>(execution).map_err(map_cause)?;
        Ok(Self {
            scopes: BTreeSet::new(),
            requires_index_row_touches: false,
            allocation,
        })
    }

    pub(in super::super) fn include_key(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        key: FactPostingKey,
    ) -> Result<u64, FootprintStop> {
        self.requires_index_row_touches |= matches!(
            key,
            FactPostingKey::ReachabilityRow(..) | FactPostingKey::AggregateTarget(..)
        );
        let digest = scope_digest(key);
        let len = self.scopes.len();
        SourceFactsAllocation::work(
            execution,
            u64::from((usize::BITS - len.leading_zeros()).max(1)),
        )
        .map_err(map_cause)?;
        if !self.scopes.contains(&digest) {
            self.allocation
                .claim_tree::<u64>(execution, len)
                .map_err(map_cause)?;
            self.scopes.insert(digest);
        }
        Ok(digest)
    }

    pub(in super::super) fn include_field(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        entity: worth_relational::facade::identity::EntityId,
        field: &worth_foundational::facade::AspectFieldLocator,
    ) -> Result<(), FootprintStop> {
        let bytes = u64::try_from(field.owned_retained_bytes())
            .map_err(|_| FootprintStop::Execution(Cause::ChargedBytesOverflow))?;
        let scratch = SourceFactsAllocation::open(execution).map_err(map_cause)?;
        scratch.claim(execution, bytes).map_err(map_cause)?;
        SourceFactsAllocation::work(execution, bytes).map_err(map_cause)?;
        self.include_key(
            execution,
            FactPostingKey::FieldRevision {
                entity,
                aspect: field.aspect().aspect_key().clone(),
                path: field.field_path().clone(),
            },
        )
        .map(|_| ())
    }

    fn include_authority(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        request: &WorthQueryRequestScope,
        authorization: WakeAuthorization<'_>,
    ) -> Result<bool, FootprintStop> {
        use worth_relational::facade::mvcc::CompanionPreflightStop;
        let scratch = SourceFactsAllocation::open(execution).map_err(map_cause)?;
        let key_bytes = authorization
            .scope_key_bytes()
            .ok_or(FootprintStop::Execution(Cause::ChargedBytesOverflow))?;
        SourceFactsAllocation::work(execution, key_bytes).map_err(map_cause)?;
        scratch.claim(execution, key_bytes).map_err(map_cause)?;
        for key in authorization.scope_keys() {
            self.include_key(execution, key)?;
        }
        let facts = authorization
            .principal
            .source_query_principal_facts(|bytes| {
                let bytes = u64::try_from(bytes)
                    .map_err(|_| CompanionPreflightStop::PreparationMemoryCounterOverflow)?;
                scratch
                    .claim(execution, bytes)
                    .map_err(CompanionPreflightStop::Execution)
            })
            .map_err(|stop| match stop {
                CompanionPreflightStop::Execution(cause) => map_cause(cause),
                CompanionPreflightStop::PreparationMemoryCounterOverflow => {
                    FootprintStop::Execution(Cause::ChargedBytesOverflow)
                }
                _ => FootprintStop::Unavailable,
            })?;
        for fact in &facts {
            check_interruption(request)?;
            match fact_keys::visit(fact, |key| self.include_key(execution, key).map(|_| ())) {
                Ok(()) => {}
                Err(fact_keys::FactKeyProjectionStop::Admission(stop)) => return Err(stop),
                Err(fact_keys::FactKeyProjectionStop::FullVerificationRequired(_)) => {
                    return Ok(false)
                }
            }
        }
        Ok(true)
    }

    /// O(T log(F + P)) for T touch addresses, F observed addresses and P
    /// installed policy addresses.
    pub(in super::super) fn may_touch(&self, commit: &CommitResult, policy: Option<&Self>) -> bool {
        let envelope = commit.envelope();
        let Some(touches) = envelope.descriptive_touches().exact_touches() else {
            return true;
        };
        let matched = |key| {
            let digest = scope_digest(key);
            if self.scopes.contains(&digest)
                || policy.is_some_and(|policy| policy.scopes.contains(&digest))
            {
                Err(())
            } else {
                Ok(())
            }
        };
        let matches_touch = |touch| touch_keys::visit(touch, matched).is_err();
        let requires_index_rows = self.requires_index_row_touches
            || policy.is_some_and(|policy| policy.requires_index_row_touches);
        touches.iter().any(matches_touch)
            || (requires_index_rows
                && envelope
                    .index_row_touches()
                    .is_none_or(|rows| rows.iter().any(matches_touch)))
            || envelope
                .lineage_events()
                .iter()
                .any(|event| touch_keys::visit_lineage(event, matched).is_err())
    }
}
