//! Fragment reads retain native snapshot reads, decision facts and original controls.

use super::super::super::content::{ContentFieldSelection, ContentReadDenial};
pub(crate) use super::super::super::fragment_view::erased_reader::inspection_view;
use super::super::super::fragment_view::{
    AdmittedReadPort, ErasedObserved, FragmentDenial, FragmentInspectionInternalPort, Inspecting,
    ReadPort, Reading, RefusalRetention, View,
};
use super::WorthQueryApplicationOperationInvariantProjectionReader as Reader;
use crate::domain_computation::primary_graph::fragment_view::owned_relation_request::{
    OwnedChildKey, OwnedRelationNames,
};
use crate::domain_computation::primary_graph::handler::outcome::HandlerExecutionDenial;
use std::collections::BTreeMap;
use worth_query_declaration::facade::application_schema::fragment::{AspectDefinition, Fragment};
use worth_query_installation::facade::ApplicationSchema;

impl<S: ApplicationSchema, O> Reader<'_, '_, S, O> {
    #[doc(hidden)]
    pub fn erased_decision_fragment_reader(
        &mut self,
    ) -> crate::facade::ports::ErasedDecisionFragmentReader<'_, S> {
        crate::facade::ports::ErasedDecisionFragmentReader::new(self.reader.value_bindings, self)
    }

    pub fn fragment<F: Fragment>(
        &mut self,
        marker: F,
    ) -> Result<View<'_, F, Reading<'_>>, FragmentDenial> {
        let catalog = self.reader.value_bindings;
        let definition = catalog
            .fragment(marker)
            .ok_or(FragmentDenial::NotInstalled { fragment: F::NAME })?;
        Ok(View::reading(definition, self, None))
    }
}

impl<S: ApplicationSchema, O> Reader<'_, '_, S, O, false> {
    pub fn fragment<F: Fragment>(
        &mut self,
        marker: F,
    ) -> Result<View<'_, F, Inspecting<'_>>, FragmentDenial> {
        self.inspect_fragment(marker, None)
    }
}

impl<S: ApplicationSchema, O, const MUTABLE: bool> Reader<'_, '_, S, O, MUTABLE> {
    #[doc(hidden)]
    pub fn erased_producer_fragment_reader<'a>(
        &'a mut self,
        refusals: &'a dyn RefusalRetention,
    ) -> crate::facade::ports::ErasedProducerFragmentReader<'a, S> {
        crate::facade::ports::ErasedProducerFragmentReader::new(
            self.reader.value_bindings,
            self,
            refusals,
        )
    }
}

impl<S: ApplicationSchema, O, const MUTABLE: bool> FragmentInspectionInternalPort
    for Reader<'_, '_, S, O, MUTABLE>
{
    fn inspect_fragment<'a, F: Fragment, Basis>(
        &'a mut self,
        marker: F,
        refusals: Option<&'a dyn RefusalRetention>,
    ) -> Result<View<'a, F, Inspecting<'a, Basis>>, FragmentDenial> {
        let catalog = self.reader.value_bindings;
        inspection_view(catalog, marker, self, refusals)
    }
}

impl<S: ApplicationSchema, O, const MUTABLE: bool> ReadPort for Reader<'_, '_, S, O, MUTABLE> {
    fn with_decode_admission(
        &mut self,
        path: &str,
        decode: &mut dyn FnMut(
            &mut worth_query_declaration::facade::application_schema::ValueDecodeAdmission<'_>,
        ) -> Result<(), FragmentDenial>,
    ) -> Result<(), FragmentDenial> {
        super::fragment_native::with_decode_admission(self.reader.value_decode, path, decode)
    }

    fn resolve(
        &mut self,
        field: &worth_query_declaration::facade::application_schema::ApplicationFieldBindingLocus,
        value: worth_foundational::facade::AspectValue,
    ) -> Result<ErasedObserved, FragmentDenial> {
        self.native_fragment().resolve(field, value)
    }

    fn record(
        &mut self,
        target: &ErasedObserved,
        aspect: &AspectDefinition,
    ) -> Result<Option<BTreeMap<String, worth_foundational::facade::AspectValue>>, FragmentDenial>
    {
        self.native_fragment().record(target, aspect)
    }

    fn relations_from(
        &mut self,
        from: &ErasedObserved,
        relation: &worth_query_declaration::facade::application_schema::fragment::RelationDefinition,
    ) -> Result<Vec<ErasedObserved>, FragmentDenial> {
        use crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationAdjacencyDirection;
        use worth_query_declaration::facade::application_schema::{
            ApplicationOperationDecisionReadTarget, RelationDirection,
        };
        use worth_query_execution_contracts::facade::WorthQueryInvariantProjectionTraversalDenial;
        let target = ApplicationOperationDecisionReadTarget::Relation {
            relation: relation.name.clone(),
            from: relation.from.clone(),
            to: relation.to.clone(),
        };
        self.admit_decision_target(&target)
            .map_err(HandlerExecutionDenial::new)?;
        self.recorded_adjacency(
            &target,
            from.identity.entity_id,
            WorthQueryApplicationAdjacencyDirection::Outgoing,
            |reader| {
                let mut targets = Vec::new();
                reader.native_read().relations(
                    &relation.name,
                    &relation.from,
                    &relation.to,
                    from.identity.native_identity(),
                    RelationDirection::Forward,
                    &mut |_, _, identity| targets.push(ErasedObserved { identity }),
                )?;
                Ok::<_, WorthQueryInvariantProjectionTraversalDenial>(targets)
            },
        )
        .map_err(|cause| FragmentDenial::Read(HandlerExecutionDenial::new(cause)))
    }

    fn owned_child_by_key(
        &mut self,
        owner: &ErasedObserved,
        relation: OwnedRelationNames<'_>,
        key: OwnedChildKey,
    ) -> Result<Option<ErasedObserved>, FragmentDenial> {
        let owner = owner.identity.native_identity();
        let child = Reader::owned_child_by_key(self, relation, owner, key)?;
        Ok(child.map(|identity| ErasedObserved { identity }))
    }

    fn owned_children(
        &mut self,
        owner: &ErasedObserved,
        relation: OwnedRelationNames<'_>,
    ) -> Result<Vec<ErasedObserved>, FragmentDenial> {
        let owner = owner.identity.native_identity();
        let children =
            Reader::owned_children(self, relation, owner).map_err(HandlerExecutionDenial::new)?;
        Ok(children
            .into_iter()
            .map(|identity| ErasedObserved { identity })
            .collect())
    }

    fn content(
        &mut self,
        target: &ErasedObserved,
        selection: ContentFieldSelection,
    ) -> Result<Option<worth_relational::facade::content::RelationalContentFrame>, FragmentDenial>
    {
        let identity = target.identity.native_identity();
        self.native_decision()
            .require_field(identity, selection.column)
            .map_err(|cause| {
                FragmentDenial::ContentRead(ContentReadDenial::Field(HandlerExecutionDenial::new(
                    cause,
                )))
            })?;
        self.reader
            .content_frame(identity, selection)
            .map_err(FragmentDenial::ContentRead)
    }
}

impl<S: ApplicationSchema, O> AdmittedReadPort for Reader<'_, '_, S, O> {
    fn target(
        &self,
        target: &ErasedObserved,
    ) -> Result<super::super::WorthQueryInvariantMutationTarget<(), ()>, FragmentDenial> {
        crate::domain_computation::primary_graph::operation_body::mutation_target::admit(
            target.identity.native_identity(),
            self.reader.authority_identity,
            self.reader
                .native
                .candidate_identity()
                .map(|id| id.qualification()),
            self.runtime_authority,
            self.binding_identity,
            (!self.opaque_read_only)
                .then_some(self.admission_identity)
                .flatten(),
        )
        .map_err(|cause| FragmentDenial::Read(HandlerExecutionDenial::new(cause)))
    }

    fn observe(&mut self, target: &ErasedObserved, entity: &str) -> Result<(), FragmentDenial> {
        self.native_decision()
            .observe_entity(target.identity.native_identity(), entity)
            .map_err(|cause| FragmentDenial::Read(HandlerExecutionDenial::new(cause)))
    }
}
