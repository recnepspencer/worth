//! Fragment reads beside this reader's identity, derived and component reads.
//!
//! The view holds this reader itself, so it reads the same snapshot and charges
//! the same work. Each read runs through the inspection envelope that
//! `project_operation` reads through. No admission issued it, so it is never an
//! `AdmittedReadPort` and its views mint no mutation target.
use super::super::super::content::ContentFieldSelection;
use super::super::super::fragment_view::{
    ErasedObserved, FragmentDenial, Inspecting, ReadPort, View,
};
use super::super::operation_reader::fragment::inspection_view;
use super::WorthQueryApplicationInvariantProjectionReader as Reader;
use crate::domain_computation::primary_graph::fragment_view::owned_relation_request::{
    OwnedChildKey, OwnedRelationNames,
};
use std::collections::BTreeMap;
use worth_foundational::facade::AspectValue;
use worth_query_declaration::facade::application_schema::{
    fragment::{AspectDefinition, Fragment, RelationDefinition},
    ApplicationFieldBindingLocus, ValueDecodeAdmission,
};
use worth_query_installation::facade::ApplicationSchema;
use worth_relational::facade::content::RelationalContentFrame;

impl<S: ApplicationSchema> Reader<'_, S> {
    /// Opens `marker`'s installed fragment for inspection at this reader's
    /// snapshot. The view reads only; no write target comes from it.
    pub fn fragment<F: Fragment>(
        &mut self,
        marker: F,
    ) -> Result<View<'_, F, Inspecting<'_>>, FragmentDenial> {
        let catalog = self.value_bindings;
        inspection_view(catalog, marker, self, None)
    }

    /// No operation is being decided, so there are no contracts to read under
    /// and no decision to record facts for.
    fn inspect_fragment_read<T>(&mut self, read: impl FnOnce(&mut dyn ReadPort) -> T) -> T {
        let (output, _) = self.inspect::<(), _>(None, None, |reader| read(reader));
        output
    }
}

impl<S: ApplicationSchema> ReadPort for Reader<'_, S> {
    fn with_decode_admission(
        &mut self,
        path: &str,
        decode: &mut dyn FnMut(&mut ValueDecodeAdmission<'_>) -> Result<(), FragmentDenial>,
    ) -> Result<(), FragmentDenial> {
        self.inspect_fragment_read(|port| port.with_decode_admission(path, decode))
    }

    fn resolve(
        &mut self,
        field: &ApplicationFieldBindingLocus,
        value: AspectValue,
    ) -> Result<ErasedObserved, FragmentDenial> {
        self.inspect_fragment_read(|port| port.resolve(field, value))
    }

    fn record(
        &mut self,
        target: &ErasedObserved,
        aspect: &AspectDefinition,
    ) -> Result<Option<BTreeMap<String, AspectValue>>, FragmentDenial> {
        self.inspect_fragment_read(|port| port.record(target, aspect))
    }

    fn relations_from(
        &mut self,
        from: &ErasedObserved,
        relation: &RelationDefinition,
    ) -> Result<Vec<ErasedObserved>, FragmentDenial> {
        self.inspect_fragment_read(|port| port.relations_from(from, relation))
    }

    fn owned_child_by_key(
        &mut self,
        owner: &ErasedObserved,
        relation: OwnedRelationNames<'_>,
        key: OwnedChildKey,
    ) -> Result<Option<ErasedObserved>, FragmentDenial> {
        self.inspect_fragment_read(|port| port.owned_child_by_key(owner, relation, key))
    }

    fn owned_children(
        &mut self,
        owner: &ErasedObserved,
        relation: OwnedRelationNames<'_>,
    ) -> Result<Vec<ErasedObserved>, FragmentDenial> {
        self.inspect_fragment_read(|port| port.owned_children(owner, relation))
    }

    fn content(
        &mut self,
        target: &ErasedObserved,
        selection: ContentFieldSelection,
    ) -> Result<Option<RelationalContentFrame>, FragmentDenial> {
        self.inspect_fragment_read(|port| port.content(target, selection))
    }
}
