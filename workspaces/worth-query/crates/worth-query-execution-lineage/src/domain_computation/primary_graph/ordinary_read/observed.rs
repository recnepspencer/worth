//! Sample a declared channel before lending the committed projection reader.
use std::any::TypeId;
use std::marker::PhantomData;

use worth_execution::ExecutionRequest;
use worth_foundational::facade::{EntityId, PartitionId};
use worth_query_declaration::facade::application_schema::{
    fragment::RecordSelection,
    observed::{ObservedValue, WorthObservedChannel},
    ApplicationSchema,
};
use worth_query_execution_runtime::facade::{
    execution_runtime::product_world::{WorthQueryObservedRuntimeDenial, WorthQueryObservedSample},
    ports::ProductBranchLeaseInternalPort as _,
};

use super::{InspectProjectionReader, WorthQueryReadingTable};
use crate::{
    basis::WorthQueryProductBranchLease,
    domain_computation::execution_runtime::product_world::WorthQueryProductRuntime,
    ports::AdmittedOperationPort,
};

pub(crate) struct ObservedReadingSample {
    channel: TypeId,
    sample: WorthQueryObservedSample,
}
type Capture = fn(&ObservedReadingSite<'_>) -> Result<ObservedReadingSample, ObservedReadingDenial>;

/// The live channel whose entity is this reading's root. The read operation
/// must require the channel's ability directly on the root.
pub struct ObservedReadingChannel<Schema, Root> {
    capture: Capture,
    channel: PhantomData<fn() -> (Schema, Root)>,
}

#[derive(Debug)]
pub enum ObservedReadingDenial {
    ChannelNotInstalled,
    PermissionDenied,
    LiveHeadRequired,
    Runtime(Box<WorthQueryObservedRuntimeDenial>),
}

worth_query_admission::query_denial_report!(
    ObservedReadingDenial, "query.observed.reading", "The reading could not sample its observed channel.",
    match {
        Self::ChannelNotInstalled => (NotFound),
        Self::PermissionDenied => (Authorization),
        Self::LiveHeadRequired => (InvalidInput),
        Self::Runtime(_) => (Unavailable),
    }
);

impl<Schema: ApplicationSchema, Root> ObservedReadingChannel<Schema, Root> {
    pub const fn of<C>() -> Self
    where
        C: WorthObservedChannel<Schema>,
        C::KeyField: RecordSelection<Entity = Root>,
    {
        Self {
            capture: capture::<Schema, C>,
            channel: PhantomData,
        }
    }

    pub(super) fn sample(
        &self,
        site: &ObservedReadingSite<'_>,
        live_head: bool,
    ) -> Result<ObservedReadingSample, ObservedReadingDenial> {
        if !live_head {
            return Err(ObservedReadingDenial::LiveHeadRequired);
        }
        (self.capture)(site)
    }
}

pub(super) struct ObservedReadingSite<'a> {
    pub readings: &'a WorthQueryReadingTable,
    pub runtime: &'a WorthQueryProductRuntime,
    pub execution: &'a ExecutionRequest<'a, 'a>,
    pub product: &'a WorthQueryProductBranchLease,
    pub admission: &'a dyn AdmittedOperationPort,
}

fn capture<Schema: ApplicationSchema, C: WorthObservedChannel<Schema>>(
    site: &ObservedReadingSite<'_>,
) -> Result<ObservedReadingSample, ObservedReadingDenial> {
    use ObservedReadingDenial as Denial;
    let channel = site
        .readings
        .observed_channel::<Schema, C>()
        .ok_or(Denial::ChannelNotInstalled)?;
    let ability = C::publish_ability();
    let contract = site.admission.retain_graph_contract();
    let admits_channel_scope = contract.reading_scope_path().is_none()
        && contract.ability_requirements().iter().any(|requirement| {
            requirement.ability() == ability.name() && requirement.scope_entity() == ability.scope()
        });
    if !admits_channel_scope || site.admission.scope_entity_name() != ability.scope() {
        return Err(Denial::PermissionDenied);
    }
    let scope = site.admission.scope_entity_id();
    let key = EntityId::new(
        PartitionId::new(scope.partition_value()),
        scope.local_slot_value(),
        scope.generation_value(),
    );
    let sample = site
        .runtime
        .capture_observed(site.execution, site.product.observation(), channel, key)
        .map_err(|cause| Denial::Runtime(Box::new(cause)))?;
    Ok(ObservedReadingSample {
        channel: TypeId::of::<C>(),
        sample,
    })
}

impl<Schema: ApplicationSchema, Operation> InspectProjectionReader<'_, '_, Schema, Operation> {
    /// Return the declared live sample captured for this read's admitted root.
    pub fn observed_sample<C: WorthObservedChannel<Schema>>(
        &self,
    ) -> Option<ObservedValue<C::Value>> {
        let captured = self.reader.observed_sample.as_ref()?;
        if captured.channel != TypeId::of::<C>() {
            return None;
        }
        captured.sample.copy_value()
    }
}
