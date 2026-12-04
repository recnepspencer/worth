//! Write only the exact existing relation field observed by this decision.
use super::*;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::PortableAspectContractBasis;
use worth_query_execution_lineage::facade::primary_graph::{
    application_attempt::WorthQueryApplicationObservedRelation, WorthQueryApplicationObservedFact,
};
use worth_query_installation::facade::{
    WorthQueryInstalledApplicationValueBinding, WorthQueryInstalledApplicationValueBindingCatalog,
};

impl EffectCore<'_> {
    pub(in super::super) fn write_relation_field(
        &mut self,
        execution: ExecutionRequest<'_, '_>,
        bindings: &WorthQueryInstalledApplicationValueBindingCatalog,
        edge: WorthQueryApplicationObservedRelation,
        field: ColumnIdentity,
        endpoints: (&str, &str),
        matches_binding: fn(&WorthQueryInstalledApplicationValueBinding) -> bool,
        value: AspectValue,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind as Kind;
        use worth_query_execution_lineage::facade::primary_graph::application_attempt::effect_program::model::WorthQueryApplicationRelationFieldWrite;

        let failed = |kind| denial(kind, field.field());
        let column = field
            .installed(bindings.fragments())
            .map_err(|_| failed(Kind::UndeclaredEffect))?;
        if !column.writable() || column.within_optional_record() {
            return Err(failed(Kind::UndeclaredEffect));
        }
        let locator = self
            .layout
            .relation_field_locator(field.entity(), field.aspect(), field.field())
            .ok_or_else(|| failed(Kind::UndeclaredEffect))?;
        let contract = self
            .layout
            .relation_aspect_contract(field.entity(), field.aspect())
            .ok_or_else(|| failed(Kind::UndeclaredEffect))?;
        let kind = self
            .layout
            .relation(field.entity())
            .ok_or_else(|| failed(Kind::UndeclaredEffect))?
            .kind;
        let Some(WorthQueryApplicationObservedFact::RelationFieldRevision(observed)) = self
            .routes
            .relation_field_ordinal(self.facts, edge.relation_id, locator)
            .and_then(|at| self.facts.get(at))
        else {
            return Err(failed(Kind::ForeignEffectTarget));
        };
        if observed.edge != edge || observed.kind != kind || observed.revision.is_none() {
            return Err(failed(Kind::ForeignEffectTarget));
        }

        self.admit_relation_field(
            execution,
            bindings,
            field,
            matches_binding,
            &ApplicationOperationProgramTarget::WriteRelationField {
                relation: field.entity().to_owned(),
                from: endpoints.0.to_owned(),
                to: endpoints.1.to_owned(),
                aspect: field.aspect().to_owned(),
                field: field.field().to_owned(),
            },
        )?;
        let owned_contract = PortableAspectContractBasis::from_contract(contract);
        let observed = observed.clone();
        self.reserve_effects(1)?;
        self.effects
            .push(WorthQueryApplicationRealizedEffect::WriteRelationField(
                Box::new(WorthQueryApplicationRelationFieldWrite {
                    observed,
                    contract: owned_contract,
                    relation: field.entity().to_owned(),
                    value,
                }),
            ));
        Ok(())
    }
}
