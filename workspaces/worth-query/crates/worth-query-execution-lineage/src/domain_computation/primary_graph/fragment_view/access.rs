//! Read and write loans expose only their original Query phase's verbs.

use super::super::WorthQueryInvariantMutationTarget;
use super::{ErasedCandidate, ErasedObserved, FragmentDenial};
use crate::domain_computation::primary_graph::fragment_view::owned_relation_request::{
    OwnedChildKey, OwnedRelationNames,
};
use std::collections::BTreeMap;
use std::marker::PhantomData;
use worth_foundational::facade::AspectValue;
use worth_query_declaration::facade::application_schema::fragment::{
    AspectDefinition, GroupDefinition, RecordFieldDefinition, RelationDefinition,
};

/// The state a decision is deciding on. Only an entity observed here can become
/// a write target.
pub enum CurrentBasis {}
/// A retained earlier state: a predecessor's input or an original's basis. An
/// entity observed here is read at that state and nowhere else.
pub enum BeforeBasis {}

pub struct Reading<'a, Port: ?Sized = dyn AdmittedReadPort + 'a, Basis = CurrentBasis> {
    port: &'a mut Port,
    refusals: Option<&'a dyn RefusalRetention>,
    basis: PhantomData<fn() -> Basis>,
}
pub type Inspecting<'a, Basis = CurrentBasis> = Reading<'a, dyn ReadPort + 'a, Basis>;

/// Keeps every refusal of a view whose owner must not outlive one, even when
/// the reader discards the error.
pub trait RefusalRetention {
    /// Returns the refusal the reader receives.
    fn retain(&self, refusal: FragmentDenial) -> FragmentDenial;
}

impl<'a, Port: ?Sized, Basis> Reading<'a, Port, Basis> {
    pub(crate) fn new(port: &'a mut Port, refusals: Option<&'a dyn RefusalRetention>) -> Self {
        Self {
            port,
            refusals,
            basis: PhantomData,
        }
    }

    pub(crate) fn port(&self) -> &Port {
        self.port
    }

    /// The only way a view reads, so no refusal can bypass its retention.
    #[inline(always)]
    pub(crate) fn attempt<T>(
        &mut self,
        read: impl FnOnce(&mut Port) -> Result<T, FragmentDenial>,
    ) -> Result<T, FragmentDenial> {
        read(self.port).map_err(|refusal| retained(self.refusals, refusal))
    }
}

/// Keeps a refusal with its retention, when the view has one.
pub(crate) fn retained(
    refusals: Option<&dyn RefusalRetention>,
    refusal: FragmentDenial,
) -> FragmentDenial {
    match refusals {
        Some(refusals) => refusals.retain(refusal),
        None => refusal,
    }
}

#[doc(hidden)]
pub trait ReadPortLoan: ReadPort {
    fn inspect(&mut self) -> &mut dyn ReadPort;
}
impl ReadPortLoan for dyn ReadPort + '_ {
    fn inspect(&mut self) -> &mut dyn ReadPort {
        self
    }
}
impl ReadPortLoan for dyn AdmittedReadPort + '_ {
    fn inspect(&mut self) -> &mut dyn ReadPort {
        self
    }
}
pub struct Writing<'a> {
    pub(crate) port: &'a mut dyn WritePort,
    pub(crate) content: Option<ContentScope<'a>>,
}

/// The handler's original request and installed bindings, which stage Store
/// content. A raw candidate loan opened without a handler has none.
#[derive(Clone, Copy)]
pub struct ContentScope<'a> {
    pub execution: worth_execution::ExecutionRequest<'a, 'a>,
    pub bindings:
        &'a worth_query_installation::facade::WorthQueryInstalledApplicationValueBindingCatalog,
}

/// One typed payload bound to an installed content field.
pub struct ContentAttachment<'a> {
    pub field: &'a RecordFieldDefinition,
    pub acquire: super::super::content::staging::AcquireBinding,
    pub input: &'a dyn std::any::Any,
    pub scope: ContentScope<'a>,
}

pub trait ReadPort {
    fn with_decode_admission(
        &mut self,
        path: &str,
        decode: &mut dyn FnMut(
            &mut worth_query_declaration::facade::application_schema::ValueDecodeAdmission<'_>,
        ) -> Result<(), FragmentDenial>,
    ) -> Result<(), FragmentDenial>;
    fn resolve(
        &mut self,
        field: &worth_query_declaration::facade::application_schema::ApplicationFieldBindingLocus,
        value: AspectValue,
    ) -> Result<ErasedObserved, FragmentDenial>;
    fn record(
        &mut self,
        target: &ErasedObserved,
        aspect: &AspectDefinition,
    ) -> Result<Option<BTreeMap<String, AspectValue>>, FragmentDenial>;
    fn relations_from(
        &mut self,
        from: &ErasedObserved,
        relation: &RelationDefinition,
    ) -> Result<Vec<ErasedObserved>, FragmentDenial>;
    /// Seeks the child holding `key` under `owner` through the owned-key index.
    fn owned_child_by_key(
        &mut self,
        owner: &ErasedObserved,
        relation: OwnedRelationNames<'_>,
        key: OwnedChildKey,
    ) -> Result<Option<ErasedObserved>, FragmentDenial>;
    /// Reads every child of `owner` in `(key, child identity)` order.
    fn owned_children(
        &mut self,
        owner: &ErasedObserved,
        relation: OwnedRelationNames<'_>,
    ) -> Result<Vec<ErasedObserved>, FragmentDenial>;
    /// Reads a content field's admitted frame under the field read grant.
    fn content(
        &mut self,
        target: &ErasedObserved,
        selection: super::super::content::ContentFieldSelection,
    ) -> Result<Option<worth_relational::facade::content::RelationalContentFrame>, FragmentDenial>;
}
pub trait AdmittedReadPort: ReadPort {
    fn target(
        &self,
        target: &ErasedObserved,
    ) -> Result<WorthQueryInvariantMutationTarget<(), ()>, FragmentDenial>;
    fn observe(&mut self, target: &ErasedObserved, entity: &str) -> Result<(), FragmentDenial>;
}
pub trait WritePort {
    fn edit(
        &mut self,
        target: &ErasedCandidate,
        aspect: &AspectDefinition,
        changes: Vec<(&RecordFieldDefinition, Option<AspectValue>)>,
    ) -> Result<(), FragmentDenial>;
    fn case_record(
        &mut self,
        target: &ErasedCandidate,
        aspect: &AspectDefinition,
        group: &GroupDefinition,
        cases: &[&AspectDefinition],
        fields: BTreeMap<String, AspectValue>,
    ) -> Result<(), FragmentDenial>;
    fn target(
        &self,
        target: &WorthQueryInvariantMutationTarget<(), ()>,
    ) -> Result<ErasedCandidate, FragmentDenial>;
    fn create(&mut self, entity: &str, key: &str) -> Result<ErasedCandidate, FragmentDenial>;
    fn record(
        &mut self,
        target: &ErasedCandidate,
        aspect: &AspectDefinition,
        fields: BTreeMap<String, AspectValue>,
    ) -> Result<(), FragmentDenial>;
    fn link(
        &mut self,
        from: &ErasedCandidate,
        relation: &RelationDefinition,
        to: &ErasedCandidate,
    ) -> Result<(), FragmentDenial>;
    fn unlink(
        &mut self,
        from: &ErasedCandidate,
        relation: &RelationDefinition,
        to: &ErasedCandidate,
    ) -> Result<(), FragmentDenial>;
    fn delete(&mut self, target: &ErasedCandidate, entity: &str) -> Result<(), FragmentDenial>;
    fn remove_aspect(
        &mut self,
        target: &ErasedCandidate,
        aspect: &AspectDefinition,
    ) -> Result<(), FragmentDenial>;
    fn stage_blob(
        &mut self,
        target: &ErasedCandidate,
        field: worth_query_declaration::facade::application_schema::fragment::ColumnIdentity,
        bytes: &[u8],
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<(), FragmentDenial>;

    /// Stages content under the field's write grant and returns its reference.
    fn attach_content(
        &mut self,
        target: &ErasedCandidate,
        content: ContentAttachment<'_>,
    ) -> Result<worth_foundational::facade::ContentRefId, FragmentDenial>;
}
