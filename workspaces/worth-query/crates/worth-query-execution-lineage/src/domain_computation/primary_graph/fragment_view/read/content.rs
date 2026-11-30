//! A content field reads back its admitted frame under the field read grant.
use super::super::access::ReadPortLoan;
use super::super::{FragmentDenial, ObservedEntity, Reading, View};
use crate::domain_computation::primary_graph::content::{AdmittedContent, ContentFieldSelection};
use worth_query_declaration::facade::application_schema::fragment::{
    Aspect, Entity, Fragment, In, RecordSelection,
};
use worth_query_declaration::facade::application_schema::{
    ApplicationContentBinding, ApplicationContentFieldRef, ApplicationContentReferenceBinding,
};

impl<F: Fragment, Port: ReadPortLoan + ?Sized, Basis> View<'_, F, Reading<'_, Port, Basis>> {
    /// Returns the frame the field references, or `None` when an optional
    /// field or aspect is absent. The operation must read the field
    /// (`read_fields`, `reads_records` or `reads_one_of`).
    pub fn read_content<E, S, C, EntityWitness, AspectWitness>(
        &mut self,
        target: &ObservedEntity<E, Basis>,
        content: ApplicationContentFieldRef<S, C>,
    ) -> Result<Option<AdmittedContent<C>>, FragmentDenial>
    where
        E: Entity,
        S: RecordSelection<Fragment = F, Entity = E>,
        S::Aspect: Aspect + In<F::Members, (EntityWitness, AspectWitness), (F, E)>,
        S::Binding: ApplicationContentReferenceBinding,
        C: ApplicationContentBinding,
    {
        let selection = content.field();
        let definition = self.definition;
        let frame = self.access.attempt(|port| {
            if definition.selected_column(selection.identity()).is_none() {
                return Err(FragmentDenial::MemberNotInstalled {
                    entity: E::NAME,
                    member: S::Aspect::NAME,
                });
            }
            port.inspect()
                .content(&target.erased, ContentFieldSelection::of::<S, C>(selection))
        })?;
        Ok(frame.map(AdmittedContent::from_resolved_frame))
    }
}
