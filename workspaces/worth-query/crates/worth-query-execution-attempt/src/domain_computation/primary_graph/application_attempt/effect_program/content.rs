//! Atomic field-plus-attachment authoring under the existing operation authority.
use super::core::Target;
use super::*;
use crate::domain_computation::primary_graph::content::staging::AcquireBinding;
use crate::domain_computation::primary_graph::fragment_view::ContentAttachment;
use crate::domain_computation::primary_graph::value_decode::ValueDecodeSession;
use crate::domain_computation::primary_graph::ContentWriteDenial as Denial;
use std::any::Any;
use worth_foundational::facade::ContentRefId;
use worth_query_declaration::facade::application_schema::{
    ApplicationContentBinding, ApplicationContentFieldRef,
};
use worth_query_execution_lineage::facade::ports::EffectEntityInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_installation::facade::WorthQueryInstalledApplicationValueBindingCatalog as Catalog;
use worth_relational::facade::content::RelationalContentAttachments;

type Locus<'a> = (&'a str, &'a str, &'a str);

impl<S, O, I, P> WorthQueryApplicationEffectProgramBuilder<S, O, I, P> {
    /// A created target must still be this candidate's creation; an existing
    /// one needs its field read and its aspect not removed in this candidate.
    fn admit_content_target(
        &self,
        target: Target<'_>,
        locus: Locus<'_>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        let (entity, aspect, field) = locus;
        let grant = target
            .created_effect
            .map_or(&self.program, |position| self.creation_grant(position));
        core::validate_target(grant, target, entity)?;
        self.admit_program_target(&ApplicationOperationProgramTarget::Write {
            entity: entity.to_owned(),
            aspect: aspect.to_owned(),
            field: field.to_owned(),
        })?;
        let locator = self.field_locator(entity, aspect, field)?;
        let foreign = || {
            denial(
                WorthQueryApplicationAttemptDenialKind::ForeignEffectTarget,
                field,
            )
        };
        if let Some(position) = target.created_effect {
            if !matches!(
                self.effects.get(position),
                Some(WorthQueryApplicationRealizedEffect::CreateEntity { .. })
            ) {
                return Err(foreign());
            }
        } else {
            let EntityReference::Existing(entity_id) = *target.reference else {
                return Err(foreign());
            };
            self.require_parent_not_removed(entity, entity_id, &locator)?;
            self.require_field_observation(entity_id, &locator)?;
        }
        Ok(())
    }

    /// Admits the target, then stages the frame. Nothing changes until the
    /// caller adopts the staged attachments.
    fn stage_content(
        &mut self,
        content: (&worth_execution::ExecutionRequest<'_, '_>, &Catalog),
        target: Target<'_>,
        locus: Locus<'_>,
        input: &dyn Any,
        acquire: AcquireBinding,
    ) -> Result<(RelationalContentAttachments, ContentRefId), Denial> {
        self.admit_content_target(target, locus)
            .map_err(Denial::Effect)?;
        crate::domain_computation::primary_graph::content::ContentStaging {
            basis: self.read_set.lease.product().relational_basis(),
            execution: content.0,
            current: &self.content_attachments,
            bindings: content.1,
            denial: &mut self.content_denial,
        }
        .prepare(locus, input, acquire)
    }

    fn adopt_content(&mut self, staged: RelationalContentAttachments) {
        if let Some(undo) = self.savepoints.undo.last_mut() {
            undo.content_changed(&self.content_attachments);
        }
        self.content_attachments = staged;
    }

    /// Stages one fragment content field's frame; the caller's record, edit
    /// or case write carries the returned reference.
    pub(super) fn attach_fragment_content(
        &mut self,
        target: Target<'_>,
        content: ContentAttachment<'_>,
    ) -> Result<ContentRefId, Denial> {
        let locus = content.field.recipe().locus();
        let (staged, identity) = self.stage_content(
            (&content.scope.execution, content.scope.bindings),
            target,
            (locus.entity(), locus.aspect(), locus.field()),
            content.input,
            content.acquire,
        )?;
        self.adopt_content(staged);
        Ok(identity)
    }

    pub(crate) fn initialize_content<E, F, C>(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        bindings: &Catalog,
        target: &WorthQueryApplicationEffectEntity<S, E>,
        content: ApplicationContentFieldRef<F, C>,
        value: &C::Value,
    ) -> Result<(), Denial>
    where
        E: OperationCreates<O>,
        F: worth_query_declaration::facade::application_schema::fragment::RecordSelection<
            Entity = E,
        >,

        F::Binding:
            worth_query_declaration::facade::application_schema::ApplicationContentReferenceBinding,
        C: ApplicationContentBinding,
    {
        let field = content.field();
        let locus = (field.entity(), field.aspect(), field.field());
        if target.created_effect().is_none() {
            return Err(Denial::Effect(denial(
                WorthQueryApplicationAttemptDenialKind::ForeignEffectTarget,
                field.field(),
            )));
        }
        let (staged, identity) = self.stage_content(
            (execution, bindings),
            target.borrowed(),
            locus,
            value,
            format_binding::<C>,
        )?;
        self.initialize_field(target, field, <F::Binding as worth_query_declaration::facade::application_schema::ApplicationContentReferenceBinding>::from_reference(identity))
            .map_err(Denial::Effect)?;
        self.adopt_content(staged);
        Ok(())
    }
    pub(crate) fn write_content<E, F, C>(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        bindings: &Catalog,
        target: &WorthQueryApplicationEffectEntity<S, E>,
        content: ApplicationContentFieldRef<F, C>,
        value: &C::Value,
    ) -> Result<(), Denial>
    where
        F::WriteMarker: worth_query_declaration::facade::application_schema::OperationWrites<O>,
        F: worth_query_declaration::facade::application_schema::fragment::RecordSelection<
            Entity = E,
        >,

        F::Binding:
            worth_query_declaration::facade::application_schema::ApplicationContentReferenceBinding,
        C: ApplicationContentBinding,
    {
        let field = content.field();
        let locus = (field.entity(), field.aspect(), field.field());
        if target.created_effect().is_some() {
            return Err(Denial::Effect(denial(
                WorthQueryApplicationAttemptDenialKind::ForeignEffectTarget,
                field.field(),
            )));
        }
        let (staged, identity) = self.stage_content(
            (execution, bindings),
            target.borrowed(),
            locus,
            value,
            format_binding::<C>,
        )?;
        self.write_field(target, field, <F::Binding as worth_query_declaration::facade::application_schema::ApplicationContentReferenceBinding>::from_reference(identity))
            .map_err(Denial::Effect)?;
        self.adopt_content(staged);
        Ok(())
    }
}

fn format_binding<C: ApplicationContentBinding>(
    session: &ValueDecodeSession<'_>,
    entity: &str,
    aspect: &str,
    field: &str,
) -> Result<
    std::sync::Arc<worth_query_installation::facade::WorthQueryInstalledApplicationValueBinding>,
    crate::domain_computation::primary_graph::WorthQueryValueDecodeDenial,
> {
    session.content_binding::<C>(entity, aspect, field)
}
