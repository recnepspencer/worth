//! Fragment traversal delegates to the original tracked adjacency read.
use super::{FragmentDenial, ObservedEntity, ReadPort, Reading, View};
use worth_query_declaration::facade::application_schema::fragment::{
    Entity, Fragment, In, Relation,
};
impl<F: Fragment, Port: ReadPort + ?Sized, Basis> View<'_, F, Reading<'_, Port, Basis>> {
    #[inline(always)]
    pub fn relations_from<E, R, EP, RP>(
        &mut self,
        from: &ObservedEntity<E, Basis>,
        _: R,
    ) -> Result<Vec<ObservedEntity<R::To, Basis>>, FragmentDenial>
    where
        E: Entity,
        R: Relation + In<F::Members, (EP, RP), (F, E)>,
    {
        let definition = self.definition;
        let targets = self.access.attempt(|port| {
            let relation =
                definition
                    .relation::<E, R>()
                    .ok_or(FragmentDenial::MemberNotInstalled {
                        entity: E::NAME,
                        member: R::NAME,
                    })?;
            port.relations_from(&from.erased, relation)
        })?;
        Ok(targets.into_iter().map(ObservedEntity::observed).collect())
    }
}
