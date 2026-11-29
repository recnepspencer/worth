//! Invariant rows use the installed fragment grammar and this view's read payer.
use super::{
    denial, map_structural_error, WorthQueryApplicationInvariantEntity,
    WorthQueryApplicationInvariantReadView, WorthQueryInvariantAccessDenial,
    WorthQueryInvariantAccessDenialKind as Kind,
};
use std::collections::BTreeMap;
use worth_foundational::facade::ContractValidatedAspectValueView;
use worth_query_declaration::facade::application_schema::{
    fragment::{
        Aspect, AspectDefinition, BindingSet, Entity, Fragment, FragmentDefinition, In, OneOf,
    },
    ValueDecodeAdmission,
};
use worth_query_execution_lineage::facade::primary_graph::fragment_view::{
    read::{RawRecord, RecordReadPort},
    FragmentDenial, Readable,
};

pub struct WorthQueryInvariantFragment<'a, 'runtime, Schema, F> {
    view: &'a WorthQueryApplicationInvariantReadView<'runtime, Schema>,
    definition: &'a FragmentDefinition,
    marker: std::marker::PhantomData<fn() -> F>,
}

impl<Schema> WorthQueryApplicationInvariantReadView<'_, Schema> {
    pub fn fragment<F: Fragment>(
        &self,
        marker: F,
    ) -> Result<WorthQueryInvariantFragment<'_, '_, Schema, F>, FragmentDenial> {
        let definition = self
            .content_fields
            .bindings
            .fragment(marker)
            .ok_or(FragmentDenial::NotInstalled { fragment: F::NAME })?;
        Ok(WorthQueryInvariantFragment {
            view: self,
            definition,
            marker: std::marker::PhantomData,
        })
    }
}

impl<Schema, F: Fragment> WorthQueryInvariantFragment<'_, '_, Schema, F> {
    pub fn record<E, A, EntityWitness, AspectWitness>(
        &self,
        entity: &WorthQueryApplicationInvariantEntity<Schema, E>,
        _: A,
        work: &mut <F::Bindings as BindingSet>::Work<'_>,
    ) -> Result<A::Output, FragmentDenial>
    where
        E: Entity,
        A: Aspect
            + In<F::Members, (EntityWitness, AspectWitness), (F, E)>
            + Readable<F::Bindings, AspectWitness, E>,
    {
        self.read::<E, A, AspectWitness>(entity, work)
    }

    pub fn one_of<E, G, EntityWitness, GroupWitness>(
        &self,
        entity: &WorthQueryApplicationInvariantEntity<Schema, E>,
        _: G,
        work: &mut <F::Bindings as BindingSet>::Work<'_>,
    ) -> Result<G::Output, FragmentDenial>
    where
        E: Entity,
        G: OneOf
            + In<F::Members, (EntityWitness, GroupWitness), (F, E)>
            + Readable<F::Bindings, GroupWitness, E>,
    {
        self.read::<E, G, GroupWitness>(entity, work)
    }

    fn read<E, Marker, Witness>(
        &self,
        entity: &WorthQueryApplicationInvariantEntity<Schema, E>,
        work: &mut <F::Bindings as BindingSet>::Work<'_>,
    ) -> Result<Marker::Output, FragmentDenial>
    where
        E: Entity,
        Marker: Readable<F::Bindings, Witness, E>,
    {
        let mut record = InvariantRecordRead {
            view: self.view,
            entity,
        };
        let result = Marker::read(&mut record, self.definition, work);
        if let Err(cause) = &result {
            let veto = match cause {
                FragmentDenial::InvariantAccess(cause) => Some(cause.clone()),
                FragmentDenial::MissingAspect { path } => {
                    Some(denial(Kind::MissingRequiredField, path))
                }
                FragmentDenial::Record(_) | FragmentDenial::CorruptOneOf { .. } => {
                    Some(denial(Kind::InvalidValue, "invariant fragment record"))
                }
                _ => None,
            };
            if let Some(veto) = veto {
                self.view.reads.refuse_access(&veto);
            }
        }
        result
    }
}

struct InvariantRecordRead<'a, 'runtime, S, E> {
    view: &'a WorthQueryApplicationInvariantReadView<'runtime, S>,
    entity: &'a WorthQueryApplicationInvariantEntity<S, E>,
}

impl<S, E: Entity> RecordReadPort for InvariantRecordRead<'_, '_, S, E> {
    fn record(&mut self, aspect: &AspectDefinition) -> Result<Option<RawRecord>, FragmentDenial> {
        self.read_record(aspect)
            .map_err(FragmentDenial::InvariantAccess)
    }

    fn with_decode_admission(
        &mut self,
        path: &str,
        decode: &mut dyn FnMut(&mut ValueDecodeAdmission<'_>) -> Result<(), FragmentDenial>,
    ) -> Result<(), FragmentDenial> {
        self.view
            .with_decode_budget(path, |admission| decode(admission))
            .map_err(FragmentDenial::InvariantAccess)?
    }
}

impl<S, E: Entity> InvariantRecordRead<'_, '_, S, E> {
    fn read_record(
        &self,
        aspect: &AspectDefinition,
    ) -> Result<Option<RawRecord>, WorthQueryInvariantAccessDenial> {
        let installed = |field: &worth_query_declaration::facade::application_schema::fragment::RecordFieldDefinition| {
            self.view.content_fields.fields.get(field.recipe().locus())
                .ok_or_else(|| denial(Kind::ForeignBinding, field.path()))
        };
        let first = aspect
            .fields()
            .first()
            .ok_or_else(|| denial(Kind::ForeignBinding, aspect.path()))?;
        let field = installed(first)?;
        self.view.check_entity(self.entity, field.kind)?;
        let state = self
            .view
            .aspects
            .entity_aspect_state(self.entity.entity_id)
            .map_err(|cause| map_structural_error(cause, aspect.path()))?;
        self.view.reads.field();
        let Some(material) = state.get(field.locator.aspect().aspect_key()) else {
            return Ok(None);
        };
        let ContractValidatedAspectValueView::Struct(fields) = material.view() else {
            return Err(denial(Kind::InvalidValue, aspect.path()));
        };
        let mut raw = BTreeMap::new();
        let budget = self.view.relations.read_budget();
        for authored in aspect
            .fields()
            .iter()
            .filter(|field| !field.internal_presence())
        {
            let bound = installed(authored)?;
            if let Some(value) = bound
                .locator
                .field_path()
                .fields()
                .first()
                .and_then(|key| fields.get(key))
            {
                let bytes = value
                    .owned_allocation_capacity_bytes()
                    .checked_add(authored.path().len())
                    .and_then(|bytes| {
                        bytes.checked_add(
                            std::mem::size_of::<(String, worth_foundational::facade::AspectValue)>(
                            ) + 8 * std::mem::size_of::<usize>(),
                        )
                    })
                    .and_then(|bytes| u64::try_from(bytes).ok())
                    .ok_or_else(|| denial(Kind::MemoryBudgetExceeded, authored.path()))?;
                budget
                    .checkpoint(1)
                    .and_then(|()| budget.claim_retained(bytes))
                    .map_err(|cause| {
                        WorthQueryInvariantAccessDenial::from_native_read(cause, authored.path())
                    })?;
                raw.insert(authored.path().to_owned(), value.clone());
            }
        }
        Ok(Some(raw))
    }
}
