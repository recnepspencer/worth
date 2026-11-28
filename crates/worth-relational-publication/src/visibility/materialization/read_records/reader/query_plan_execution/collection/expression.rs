//! Bind one row and run the Foundation machine at original-request safe points.
use super::{
    funding::{lookup_work, Funding},
    Cause, CollectionRead, QueryPlanDenial,
};
use worth_execution::ExecutionMemoryReservation;
use worth_foundational::{
    expression_api::{
        ExpressionDenial, ExpressionDenialDetail, ExpressionInputs, ExpressionResource,
        ExpressionStep, ExpressionValue, MAX_SLICE_QUANTUM,
    },
    facade::{AspectValue, AuthoritativeRecordAspectState, InternedString},
};
use worth_relational_contracts::internal_port::{
    identity::data::{EntityId, KindId},
    query::data::collection_plan::QueryWhereFilter,
};

/// Converted constants share their backing across every examined row.
pub(super) struct BoundConstants {
    values: Vec<ExpressionValue>,
    _memory: Option<ExecutionMemoryReservation>,
}

impl BoundConstants {
    fn prepare(
        read: &CollectionRead<'_>,
        filter: &QueryWhereFilter<'_>,
        funding: &mut Funding<'_, '_, '_, '_, '_, '_>,
    ) -> Result<Self, QueryPlanDenial> {
        let mut memory =
            funding.reserve((filter.constants.len() * size_of::<ExpressionValue>()) as u64)?;
        let mut values = Vec::new();
        values
            .try_reserve_exact(filter.constants.len())
            .map_err(|_| Cause::AllocationFailed)?;
        for &(name, value, optional) in &filter.constants {
            let value = if optional && matches!(value, AspectValue::Null) {
                None
            } else {
                Some(value)
            };
            values.push(operand(read, name, value, optional, &mut memory, funding)?);
        }
        Ok(Self {
            values,
            _memory: memory,
        })
    }
}

impl CollectionRead<'_> {
    pub(super) fn evaluate_filter(
        &mut self,
        entity: EntityId,
        kind: KindId,
        state: Option<&AuthoritativeRecordAspectState>,
        filter: &QueryWhereFilter<'_>,
        bound: &mut Option<BoundConstants>,
        funding: &mut Funding<'_, '_, '_, '_, '_, '_>,
    ) -> Result<bool, QueryPlanDenial> {
        let schema_bytes = ExpressionInputs::scalar_builder_schema_and_conform_bytes(filter.schema)
            .ok_or(QueryPlanDenial::Unavailable)? as u64;
        funding.work(schema_bytes + lookup_work(filter.schema.operands().len()))?;
        let mut bindings = funding.reserve(schema_bytes)?;
        let mut inputs = ExpressionInputs::builder(filter.schema);
        if bound.is_none() {
            *bound = Some(BoundConstants::prepare(self, filter, funding)?);
        }
        if let Some(bound) = &*bound {
            for ((name, _, optional), value) in filter.constants.iter().zip(&bound.values) {
                funding.work((name.len() + 1) as u64)?;
                funding.grow(&mut bindings, binding_bytes(name, *optional))?;
                inputs = inputs.bind(name, value.clone())?;
            }
        }
        for (name, field) in &filter.fields {
            let value = self.field(entity, kind, state, field, funding)?;
            inputs = inputs.bind(
                name,
                operand(self, name, value, field.optional, &mut bindings, funding)?,
            )?;
        }
        let slots = filter.program.slots().len();
        funding.work(slots as u64 * lookup_work(filter.schema.operands().len()))?;
        let mut profile = filter.profile;
        // The machine has a fixed initial allocation and one operand slot per
        // declaration. Foundation meters its variable scratch and read trace.
        let _machine =
            funding.reserve(4096 + (slots * size_of::<Option<ExpressionValue>>()) as u64)?;
        let scratch = profile.limit(ExpressionResource::ScratchBytes);
        let retained = profile.limit(ExpressionResource::RetainedConsumptionBytes);
        let room = funding
            .request
            .in_scope(ExecutionMemoryReservation::available_in_scope)
            .map_err(Cause::from)?
            .unwrap_or(u64::MAX);
        let scratch_grant = scratch.min(room.saturating_sub(room / 5)).max(1);
        let retained_grant = retained.min(room.saturating_sub(scratch_grant)).max(1);
        let _evaluation = funding.reserve(scratch_grant + retained_grant)?;
        profile = profile
            .narrowed(ExpressionResource::ScratchBytes, scratch_grant)?
            .narrowed(ExpressionResource::RetainedConsumptionBytes, retained_grant)?;
        let mut continuation = filter.program.start(&inputs.build(), &profile)?;
        let mut billed = 0;
        loop {
            funding.work(0)?;
            match continuation.step(MAX_SLICE_QUANTUM) {
                ExpressionStep::Suspended(next) => {
                    let used = next.cost().used(ExpressionResource::SemanticWork);
                    funding.work(used - billed)?;
                    billed = used;
                    continuation = next;
                }
                ExpressionStep::Complete(evaluation) => {
                    funding
                        .work(evaluation.cost().used(ExpressionResource::SemanticWork) - billed)?;
                    return evaluation
                        .into_result()
                        .map_err(|denial| evaluation_denial(denial, &filter.profile, &profile))?
                        .as_bool()
                        .ok_or(QueryPlanDenial::Unavailable);
                }
            }
        }
    }
}

fn operand(
    read: &CollectionRead<'_>,
    name: &str,
    value: Option<&AspectValue>,
    optional: bool,
    memory: &mut Option<ExecutionMemoryReservation>,
    funding: &mut Funding<'_, '_, '_, '_, '_, '_>,
) -> Result<ExpressionValue, QueryPlanDenial> {
    if let Some(AspectValue::String(text @ InternedString::Symbol(_))) = value {
        return read.with_text(text, funding, |text, funding| {
            funding.work((name.len() + text.len() + 1) as u64)?;
            funding.grow(memory, text.len() + binding_bytes(name, optional))?;
            let value = ExpressionValue::string(text);
            Ok(if optional {
                ExpressionValue::some(value)
            } else {
                value
            })
        });
    }
    let width = value.map_or(0, AspectValue::semantic_byte_width);
    funding.work((name.len() + width + 1) as u64)?;
    funding.grow(memory, width + binding_bytes(name, optional))?;
    match (value, optional) {
        (Some(value), true) => Ok(ExpressionValue::some(ExpressionValue::from_aspect_value(
            value,
        )?)),
        (Some(value), false) => Ok(ExpressionValue::from_aspect_value(value)?),
        (None, true) => Ok(ExpressionValue::none()),
        (None, false) => Err(QueryPlanDenial::Unavailable),
    }
}

fn binding_bytes(name: &str, optional: bool) -> usize {
    name.len()
        + super::witness::tree_entry::<(Box<str>, ExpressionValue)>()
        + if optional {
            size_of::<ExpressionValue>()
        } else {
            0
        }
}

fn evaluation_denial(
    denial: ExpressionDenial,
    installed: &worth_foundational::expression_api::ExpressionProfile,
    funded: &worth_foundational::expression_api::ExpressionProfile,
) -> QueryPlanDenial {
    if let ExpressionDenialDetail::ResourceExceeded { resource, limit } = *denial.detail()
        && matches!(
            resource,
            ExpressionResource::ScratchBytes | ExpressionResource::RetainedConsumptionBytes
        )
        && limit == funded.limit(resource)
        && limit < installed.limit(resource)
    {
        // Foundation stopped at the execution-derived memory grant. It exposes
        // the refusing limit, so the first byte beyond it is the minimum demand.
        return Cause::DeclaredMemoryExhausted {
            requested: limit.saturating_add(1),
            admitted: limit,
        }
        .into();
    }
    denial.into()
}
