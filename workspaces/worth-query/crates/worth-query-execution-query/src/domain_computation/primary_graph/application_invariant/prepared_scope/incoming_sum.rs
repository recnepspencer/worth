//! Carry one exact signed aggregate read from preparation to evaluation.
use std::collections::BTreeMap;

use super::{
    denial, retention_denial, ApplicationInvariantAdmissionAccess,
    WorthQueryInvariantAccessDenial as Denial,
};
use crate::domain_computation::primary_graph::application_invariant::typed_view::ViewPosture;
use worth_foundational::facade::AspectFieldLocator;
use worth_relational::facade::{
    identity::{EntityId, KindId},
    indexes::IncomingRelationAggregate,
    runtime::CustomInvariantReadBudget,
};

type Coordinate = (KindId, EntityId, ViewPosture);
type Fields = BTreeMap<AspectFieldLocator, IncomingRelationAggregate>;
pub(super) type IncomingSumReads = BTreeMap<Coordinate, Fields>;

pub(super) fn retained_bytes(reads: &IncomingSumReads) -> u64 {
    let coordinates = (reads.len() as u64).saturating_mul(coordinate_bytes());
    reads
        .values()
        .flat_map(|fields| fields.keys())
        .fold(coordinates, |bytes, field| {
            bytes.saturating_add(field_bytes(field))
        })
}

fn coordinate_bytes() -> u64 {
    super::retention_extent::conservative_entry_bytes::<(Coordinate, Fields)>()
}

fn field_bytes(field: &AspectFieldLocator) -> u64 {
    super::retention_extent::conservative_entry_bytes::<(
        AspectFieldLocator,
        IncomingRelationAggregate,
    )>()
    .saturating_add(field.owned_retained_bytes() as u64)
}

impl ApplicationInvariantAdmissionAccess {
    pub(in super::super) fn incoming_sum(
        &self,
        coordinate: Coordinate,
        field: &AspectFieldLocator,
        budget: CustomInvariantReadBudget<'_>,
        compute: impl FnOnce() -> Result<(IncomingRelationAggregate, u64), Denial>,
    ) -> Result<(IncomingRelationAggregate, Option<u64>), Denial> {
        let read = |sums: &IncomingSumReads| {
            budget
                .checkpoint(1 + u64::from(sums.len().checked_ilog2().unwrap_or(0)))
                .map_err(retention_denial)?;
            let Some(fields) = sums.get(&coordinate) else {
                return Ok(None);
            };
            budget
                .checkpoint(1 + u64::from(fields.len().checked_ilog2().unwrap_or(0)))
                .map_err(retention_denial)?;
            Ok::<_, Denial>(fields.get(field).copied())
        };
        match self {
            Self::Planning(admission) => {
                let mut admission = admission
                    .lock()
                    .expect("application invariant admission is live");
                if let Some(value) = read(&admission.incoming_sums)? {
                    return Ok((value, None));
                }
                let (value, steps) = compute()?;
                let mut backing = field_bytes(field);
                if !admission.incoming_sums.contains_key(&coordinate) {
                    backing = backing.saturating_add(coordinate_bytes());
                }
                budget.claim_retained(backing).map_err(retention_denial)?;
                admission
                    .incoming_sums
                    .entry(coordinate)
                    .or_default()
                    .insert(field.clone(), value);
                Ok((value, Some(steps)))
            }
            Self::Evaluation(admission) => read(&admission.incoming_sums)?
                .map(|value| (value, None))
                .ok_or_else(|| denial("incoming sum")),
        }
    }
}
