use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

use worth_relational::facade::identity::{EntityId, RelationId};
use worth_relational::facade::runtime::CustomInvariantReadBudget;

use super::{WorthQueryInvariantAccessDenial, WorthQueryInvariantAccessDenialKind};

mod component_census;
mod derived_relation;
mod incoming_sum;
pub use component_census::PreparedComponentCensus;
mod retention_extent;

#[derive(Default)]
pub struct PlanningAdmission {
    entities: BTreeSet<EntityId>,
    relations: BTreeSet<RelationId>,
    incoming_sums: incoming_sum::IncomingSumReads,
    censuses: HashMap<
        worth_relational::facade::runtime::AggregateCensusReadIdentity,
        PreparedComponentCensus,
    >,
    derived: HashMap<
        worth_relational::facade::runtime::DerivedRelationReadIdentity,
        worth_relational::facade::runtime::PreparedDerivedRelationRead,
    >,
}

pub struct ApplicationInvariantAdmission {
    entities: BTreeSet<EntityId>,
    relations: BTreeSet<RelationId>,
    incoming_sums: incoming_sum::IncomingSumReads,
    censuses: HashMap<
        worth_relational::facade::runtime::AggregateCensusReadIdentity,
        PreparedComponentCensus,
    >,
    derived: HashMap<
        worth_relational::facade::runtime::DerivedRelationReadIdentity,
        worth_relational::facade::runtime::PreparedDerivedRelationRead,
    >,
}

#[derive(Clone)]
pub enum ApplicationInvariantAdmissionAccess {
    Planning(Arc<Mutex<PlanningAdmission>>),
    Evaluation(Arc<ApplicationInvariantAdmission>),
}

impl ApplicationInvariantAdmissionAccess {
    pub fn planning(
        budget: CustomInvariantReadBudget<'_>,
    ) -> Result<Self, WorthQueryInvariantAccessDenial> {
        budget
            .claim_retained(retention_extent::planning_arc_bytes())
            .map_err(retention_denial)?;
        Ok(Self::Planning(Arc::new(Mutex::new(
            PlanningAdmission::default(),
        ))))
    }

    pub fn freeze(
        &self,
        budget: CustomInvariantReadBudget<'_>,
    ) -> Result<Arc<ApplicationInvariantAdmission>, WorthQueryInvariantAccessDenial> {
        let Self::Planning(admission) = self else {
            unreachable!("only planning admission can be frozen");
        };
        let admission = admission
            .lock()
            .expect("application invariant admission mutex must not be poisoned");
        budget
            .claim_retained(
                retention_extent::frozen_bytes(
                    admission.entities.len(),
                    admission.relations.len(),
                    admission.derived.len(),
                    admission.censuses.len(),
                )
                .saturating_add(incoming_sum::retained_bytes(&admission.incoming_sums)),
            )
            .map_err(retention_denial)?;
        Ok(Arc::new(ApplicationInvariantAdmission {
            entities: admission.entities.clone(),
            relations: admission.relations.clone(),
            incoming_sums: admission.incoming_sums.clone(),
            derived: admission.derived.clone(),
            censuses: admission.censuses.clone(),
        }))
    }

    pub fn entity(
        &self,
        entity_id: EntityId,
        budget: CustomInvariantReadBudget<'_>,
    ) -> Result<(), WorthQueryInvariantAccessDenial> {
        budget.check_live().map_err(retention_denial)?;
        match self {
            Self::Planning(admission) => {
                let mut admission = admission
                    .lock()
                    .expect("application invariant admission mutex must not be poisoned");
                if !admission.entities.contains(&entity_id) {
                    budget
                        .claim_retained(retention_extent::entity_entry_bytes())
                        .map_err(retention_denial)?;
                    admission.entities.insert(entity_id);
                }
                Ok(())
            }
            Self::Evaluation(admission) if admission.entities.contains(&entity_id) => Ok(()),
            Self::Evaluation(_) => Err(denial("entity")),
        }
    }

    pub fn relation(
        &self,
        relation_id: RelationId,
        budget: CustomInvariantReadBudget<'_>,
    ) -> Result<(), WorthQueryInvariantAccessDenial> {
        budget.check_live().map_err(retention_denial)?;
        match self {
            Self::Planning(admission) => {
                let mut admission = admission
                    .lock()
                    .expect("application invariant admission mutex must not be poisoned");
                if !admission.relations.contains(&relation_id) {
                    budget
                        .claim_retained(retention_extent::relation_entry_bytes())
                        .map_err(retention_denial)?;
                    admission.relations.insert(relation_id);
                }
                Ok(())
            }
            Self::Evaluation(admission) if admission.relations.contains(&relation_id) => Ok(()),
            Self::Evaluation(_) => Err(denial("relation")),
        }
    }
}

fn retention_denial(
    cause: worth_relational::facade::runtime::StructuralWalkDenialKind,
) -> WorthQueryInvariantAccessDenial {
    WorthQueryInvariantAccessDenial::from_native_read(cause, "prepared read admission")
}

fn denial(subject: &str) -> WorthQueryInvariantAccessDenial {
    WorthQueryInvariantAccessDenial::new(
        WorthQueryInvariantAccessDenialKind::OutsidePreparedScope,
        subject,
    )
}
