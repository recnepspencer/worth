use crate::domain_computation::primary_graph::application_attempt::effect_program::EffectEntityBorrowedExt;
use worth_query_installation::facade::ApplicationOperationProgramTarget;
use worth_query_installation::facade::ApplicationRelationRef;
use worth_query_installation::facade::OperationLinks;
use worth_query_installation::facade::OperationReads;
use worth_query_installation::facade::OperationUnlinks;

use super::WorthQueryApplicationEffectEntity;
use super::WorthQueryApplicationEffectProgramBuilder;
use crate::domain_computation::primary_graph::WorthQueryObservedApplicationRelation;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial;

impl<Schema, Operation, Input, Scope>
    WorthQueryApplicationEffectProgramBuilder<Schema, Operation, Input, Scope>
{
    #[inline(always)]
    pub(crate) fn unlink_observed<Relation, From, To>(
        &mut self,
        relation: ApplicationRelationRef<Schema, Relation, From, To>,
        from: &WorthQueryApplicationEffectEntity<Schema, From>,
        to: &WorthQueryApplicationEffectEntity<Schema, To>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial>
    where
        Relation: OperationReads<Operation> + OperationUnlinks<Operation>,
    {
        self.native_effects().unlink_observed(
            (relation.name(), relation.from(), relation.to()),
            from.borrowed(),
            to.borrowed(),
        )
    }

    #[inline(always)]
    pub(crate) fn unlink_at_target<From, To>(
        &mut self,
        target: &ApplicationOperationProgramTarget,
        from: &WorthQueryApplicationEffectEntity<Schema, From>,
        to: &WorthQueryApplicationEffectEntity<Schema, To>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        self.native_effects()
            .unlink_at_target(target, from.borrowed(), to.borrowed())
    }

    #[inline(always)]
    pub fn link<Relation, From, To>(
        &mut self,
        relation: ApplicationRelationRef<Schema, Relation, From, To>,
        key: impl Into<String>,
        from: &WorthQueryApplicationEffectEntity<Schema, From>,
        to: &WorthQueryApplicationEffectEntity<Schema, To>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial>
    where
        Relation: OperationLinks<Operation>,
    {
        let mut key = Some(key);
        self.native_effects().link_named(
            (relation.name(), relation.from(), relation.to()),
            &mut || key.take().expect("one admitted key conversion").into(),
            from.borrowed(),
            to.borrowed(),
        )
    }

    /// Typed writers and installed bodies share the same relation effect admission.
    pub(crate) fn link_at_target<From, To>(
        &mut self,
        target: &ApplicationOperationProgramTarget,
        key: impl Into<String>,
        from: &WorthQueryApplicationEffectEntity<Schema, From>,
        to: &WorthQueryApplicationEffectEntity<Schema, To>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        self.link_at_target_index(target, key, from, to).map(|_| ())
    }

    pub(super) fn link_at_target_index<From, To>(
        &mut self,
        target: &ApplicationOperationProgramTarget,
        key: impl Into<String>,
        from: &WorthQueryApplicationEffectEntity<Schema, From>,
        to: &WorthQueryApplicationEffectEntity<Schema, To>,
    ) -> Result<usize, WorthQueryApplicationAttemptDenial> {
        let mut key = Some(key);
        self.native_effects().link_at_target_index(
            target,
            &mut || key.take().expect("one admitted key conversion").into(),
            from.borrowed(),
            to.borrowed(),
        )
    }

    #[inline(always)]
    pub fn unlink<Relation, From, To>(
        &mut self,
        relation: ApplicationRelationRef<Schema, Relation, From, To>,
        observed: WorthQueryObservedApplicationRelation<Schema, Relation, From, To>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial>
    where
        Relation: OperationUnlinks<Operation>,
    {
        self.native_effects().unlink_observation(
            (relation.name(), relation.from(), relation.to()),
            observed.matching_relations,
        )
    }
}

pub mod court_doors_for_test;
