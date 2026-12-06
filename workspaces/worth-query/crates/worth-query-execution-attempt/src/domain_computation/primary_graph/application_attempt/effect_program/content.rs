//! Atomic field-plus-attachment authoring under the existing operation authority.
use super::core::Target;
use super::*;
use crate::domain_computation::primary_graph::content::staging::{format_binding, AcquireBinding};
use crate::domain_computation::primary_graph::fragment_view::ContentAttachment;
use crate::domain_computation::primary_graph::ContentWriteDenial as Denial;
use std::any::Any;
use worth_foundational::facade::ContentRefId;
use worth_query_declaration::facade::application_schema::{
    ApplicationContentBinding, ApplicationContentFieldRef, ApplicationFieldBindingLocus,
};
use worth_query_execution_lineage::facade::ports::EffectEntityInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_installation::facade::WorthQueryInstalledApplicationValueBindingCatalog as Catalog;
use worth_relational::facade::content::RelationalContentAttachments;

type Locus<'a> = (&'a str, &'a str, &'a str);

enum ContentTargetUse {
    FragmentAttachment,
    FieldWrite,
}

impl<S, O, I, P> WorthQueryApplicationEffectProgramBuilder<S, O, I, P> {
    /// An existing field needs an observation. A fragment attachment can
    /// precede a case write that supersedes the case's pending removal.
    fn admit_content_target(
        &self,
        target: Target<'_>,
        locus: Locus<'_>,
        target_use: ContentTargetUse,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        let (entity, aspect, field) = locus;
        let grant = target
            .created_effect
            .map_or(&self.authoring.program, |position| {
                self.creation_grant(position)
            });
        core::validate_target(grant, target, entity)?;
        let use_initialization =
            target.created_effect.is_some() && matches!(target_use, ContentTargetUse::FieldWrite);
        if use_initialization {
            core::admit_initial_field(
                self.read_set.admission.allowed_graph_contract(),
                self.read_set.admission.operation(),
                &ApplicationFieldBindingLocus::new(entity, aspect, field),
            )?;
        } else {
            self.admit_program_target(&ApplicationOperationProgramTarget::Write {
                entity: entity.to_owned(),
                aspect: aspect.to_owned(),
                field: field.to_owned(),
            })?;
        }
        let locator = self.field_locator(entity, aspect, field)?;
        let foreign = || {
            denial(
                WorthQueryApplicationAttemptDenialKind::ForeignEffectTarget,
                field,
            )
        };
        if let Some(position) = target.created_effect {
            if !matches!(
                self.authoring.effects.get(position),
                Some(WorthQueryApplicationRealizedEffect::CreateEntity { .. })
            ) {
                return Err(foreign());
            }
        } else {
            let EntityReference::Existing(entity_id) = *target.reference else {
                return Err(foreign());
            };
            let transitions = match target_use {
                ContentTargetUse::FragmentAttachment => {
                    self.authoring.case_transitions.get(&entity_id)
                }
                ContentTargetUse::FieldWrite => None,
            };
            aspect_removal::require_parent_not_removed(
                &self.authoring.field_write_positions,
                &self.authoring.effects,
                entity,
                entity_id,
                &locator,
                |position| {
                    transitions.is_some_and(|groups| {
                        groups.values().any(|slots| slots.contains(&position))
                    })
                },
            )?;
            self.require_field_observation(entity_id, &locator)?;
        }
        Ok(())
    }

    /// Stages the frame for an admitted target. The caller adopts it separately.
    fn stage_content(
        &mut self,
        content: (&worth_execution::ExecutionRequest<'_, '_>, &Catalog),
        locus: Locus<'_>,
        input: &dyn Any,
        acquire: AcquireBinding,
    ) -> Result<(RelationalContentAttachments, ContentRefId), Denial> {
        crate::domain_computation::primary_graph::content::ContentStaging {
            basis: self.read_set.lease.product().relational_basis(),
            execution: content.0,
            current: &self.authoring.content_attachments,
            bindings: content.1,
            denial: &mut self.authoring.content_denial,
        }
        .prepare(locus, input, acquire)
    }

    fn adopt_content(&mut self, staged: RelationalContentAttachments) {
        if let Some(undo) = self.authoring.savepoints.undo.last_mut() {
            undo.content_changed(&self.authoring.content_attachments);
        }
        self.authoring.content_attachments = staged;
        self.authoring.savepoints.body_changed();
    }

    /// Stages one fragment content field's frame; the caller's record, edit
    /// or case write carries the returned reference.
    pub(super) fn attach_fragment_content(
        &mut self,
        target: Target<'_>,
        content: ContentAttachment<'_>,
    ) -> Result<ContentRefId, Denial> {
        if target.created_effect.is_none() && !content.field.writable() {
            return Err(Denial::Effect(denial(
                WorthQueryApplicationAttemptDenialKind::UndeclaredEffect,
                content.field.path(),
            )));
        }
        let field = content.field.recipe().locus();
        let locus = (field.entity(), field.aspect(), field.field());
        self.admit_content_target(target, locus, ContentTargetUse::FragmentAttachment)
            .map_err(Denial::Effect)?;
        let (staged, identity) = self.stage_content(
            (&content.scope.execution, content.scope.bindings),
            locus,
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
        self.admit_content_target(target.borrowed(), locus, ContentTargetUse::FieldWrite)
            .map_err(Denial::Effect)?;
        let (staged, identity) =
            self.stage_content((execution, bindings), locus, value, format_binding::<C>)?;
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
        self.admit_content_target(target.borrowed(), locus, ContentTargetUse::FieldWrite)
            .map_err(Denial::Effect)?;
        let (staged, identity) =
            self.stage_content((execution, bindings), locus, value, format_binding::<C>)?;
        self.write_field(target, field, <F::Binding as worth_query_declaration::facade::application_schema::ApplicationContentReferenceBinding>::from_reference(identity))
            .map_err(Denial::Effect)?;
        self.adopt_content(staged);
        Ok(())
    }
}
