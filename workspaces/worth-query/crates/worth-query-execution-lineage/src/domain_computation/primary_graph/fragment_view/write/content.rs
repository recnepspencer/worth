//! Store content stages under its field's write grant; the returned typed
//! reference is the value the row, edit or one-of case then writes.
use super::super::{CandidateEntity, ContentAttachment, FragmentDenial, View, Writing};
use crate::domain_computation::primary_graph::value_decode::ValueDecodeSession;
use crate::domain_computation::primary_graph::WorthQueryValueDecodeDenial;
use std::sync::Arc;
use worth_query_declaration::facade::application_schema::fragment::{
    Aspect, Entity, Fragment, In, RecordSelection,
};
use worth_query_declaration::facade::application_schema::{
    ApplicationContentBinding, ApplicationContentFieldRef, ApplicationContentReferenceBinding,
};
use worth_query_installation::facade::WorthQueryInstalledApplicationValueBinding as Installed;

impl<F: Fragment> View<'_, F, Writing<'_>> {
    /// Stages `value` in the field's installed content format and returns the
    /// reference that field holds. Write the reference with `write`,
    /// `apply_edit` or `write_one_of`; the commit publishes the frame with it,
    /// and a savepoint rollback or a refused candidate discards both.
    ///
    /// The operation must be able to write the field (`writes`,
    /// `writes_records` or `writes_one_of`). An existing entity's field must
    /// also have been read by the decision.
    pub fn attach_content<E, S, C, EntityWitness, AspectWitness>(
        &mut self,
        target: &CandidateEntity<E>,
        content: ApplicationContentFieldRef<S, C>,
        value: &C::Value,
    ) -> Result<S::Value, FragmentDenial>
    where
        E: Entity,
        S: RecordSelection<Fragment = F, Entity = E>,
        S::Aspect: Aspect + In<F::Members, (EntityWitness, AspectWitness), (F, E)>,
        S::Binding: ApplicationContentReferenceBinding,
        C: ApplicationContentBinding,
    {
        let selection = content.field();
        let field = self
            .definition
            .selected_column(selection.identity())
            .ok_or(FragmentDenial::MemberNotInstalled {
                entity: E::NAME,
                member: S::Aspect::NAME,
            })?;
        let scope = self
            .access
            .content
            .ok_or(FragmentDenial::ContentScopeUnavailable)?;
        let reference = self.access.port.attach_content(
            &target.erased,
            ContentAttachment {
                field,
                acquire: format_binding::<C>,
                input: value,
                scope,
            },
        )?;
        Ok(S::Binding::from_reference(reference))
    }
}

fn format_binding<C: ApplicationContentBinding>(
    session: &ValueDecodeSession<'_>,
    entity: &str,
    aspect: &str,
    field: &str,
) -> Result<Arc<Installed>, WorthQueryValueDecodeDenial> {
    session.content_binding::<C>(entity, aspect, field)
}
