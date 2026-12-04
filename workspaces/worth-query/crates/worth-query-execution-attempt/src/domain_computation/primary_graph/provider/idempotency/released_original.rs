//! Read-only terminal original: an owner effect was released, never published.
use super::snapshot_resolution::RecordedOriginalBinding;
use std::sync::Arc;
use worth_execution::{ExecutionMemoryReservation, ExecutionRequest};
use worth_query_execution_contracts::facade::WorthQueryProviderIdempotencyResolutionDenial as Denial;
use worth_relational::facade::{
    durability::ReadmittedRelationalCreatedEntity, transactions::RelationalCommitSemanticResult,
};
use worth_runtime_world::facade::WorldReleasedOriginal;

#[derive(Debug)]
pub struct OriginalBinding {
    pub binding: RecordedOriginalBinding,
    _funding: Option<ExecutionMemoryReservation>,
}
impl PartialEq for OriginalBinding {
    fn eq(&self, other: &Self) -> bool {
        self.binding == other.binding
    }
}
impl Eq for OriginalBinding {}

/// Original keyed owner meaning and its actual terminal release. It grants no
/// occurrence, application receipt, delivery, adoption or custody authority.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryReleasedApplicationEffect {
    binding: Arc<OriginalBinding>,
    original: WorldReleasedOriginal,
}
impl WorthQueryReleasedApplicationEffect {
    pub(crate) fn new(binding: Arc<OriginalBinding>, original: WorldReleasedOriginal) -> Self {
        assert!(
            original.native_semantic_result().is_some(),
            "effect-bearing terminal original"
        );
        Self { binding, original }
    }
    pub fn original_effect(&self) -> &WorldReleasedOriginal {
        &self.original
    }
    pub fn idempotency_key_identity(&self) -> &[u8; 32] {
        &self.binding.binding.key
    }
    pub fn recorded_intent(&self) -> &str {
        &self.binding.binding.intent
    }
    pub fn recorded_affinity(&self) -> &str {
        &self.binding.binding.affinity
    }
    pub fn outcome_identity(&self) -> crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationCommitOutcomeIdentity{
        self.binding.binding.outcome
    }
    pub fn emitted_effect_count(&self) -> usize {
        self.binding.binding.emitted
    }
    pub fn exact_output_settlement(
        &self,
    ) -> &worth_foundational::facade::DurableQueryOutputSettlement {
        &self.binding.binding.settlement
    }
    pub fn semantic_result(&self) -> &RelationalCommitSemanticResult {
        self.original
            .native_semantic_result()
            .expect("sealed effect-bearing original")
    }
}

pub fn read<'source>(
    execution: &ExecutionRequest<'_, '_>,
    layout: &crate::domain_computation::primary_graph::schema_layout::WorthQueryProviderIdempotencyLayout,
    semantic: &RelationalCommitSemanticResult,
    mut row: impl FnMut(
        worth_relational::facade::identity::EntityId,
    ) -> Result<Option<ReadmittedRelationalCreatedEntity<'source>>, Denial>,
) -> Result<Arc<OriginalBinding>, Denial> {
    let mut original = None;
    for created in semantic.created_entities() {
        if created.key.kind != layout.entity_kind {
            continue;
        }
        let Some(key) = created
            .key
            .client_key
            .strip_prefix(super::registration::ORIGINAL_CLIENT_KEY_PREFIX)
        else {
            continue;
        };
        if original.is_some() {
            return Err(Denial::Unavailable);
        }
        let row = row(created.assigned)?.ok_or(Denial::Unavailable)?;
        let bytes = row
            .owned_retained_bytes()
            .checked_mul(2)
            .and_then(|n| {
                n.checked_add(
                    (worth_foundational::allocation_layout::arc_bytes::<OriginalBinding>()
                        .expect("sized Arc layout")) as u64,
                )
            })
            .ok_or(Denial::Unavailable)?;
        let funding = execution
            .reserve_retained_memory(bytes)
            .map_err(|_| Denial::RetentionCapacityExhausted)?;
        let binding = super::snapshot_resolution::original_binding::read(&row, layout)?;
        if key != super::WorthQueryApplicationIdempotencyBinding::recorded_key_text(binding.key) {
            return Err(Denial::Unavailable);
        }
        original = Some(Arc::new(OriginalBinding {
            binding,
            _funding: funding,
        }));
    }
    original.ok_or(Denial::Unavailable)
}
