//! Disclosed entities over the tracked prefix of one ordered edit.
use worth_authz::DisclosedOptional;
use worth_id::EntityId;
use worth_query_decl::lowering::{
    Declares, Index, Probes, ProgramScope, Reads, Relation, WorthEntity, WorthIndex, WorthRelation,
};
use worth_query_decl::EntityRef;
use worth_relational::EdgeDirection;

use super::EditView;
use crate::{DisclosedEntity, Error, Walk};

impl<P, A> EditView<'_, P, A> {
    /// Probe a declared index on the accepted prefix. Empty predicates
    /// are tracked too. Only visible hits may spend the caller's allowance.
    #[inline]
    pub fn probe<I: WorthIndex>(
        &mut self,
        probe: impl Into<I::Probe>,
    ) -> Result<Vec<DisclosedEntity<I::On>>, Error>
    where
        P: Declares<Index, I>,
        I::On: WorthEntity,
        A: Probes<I>,
    {
        let raw = I::lower_probe(probe.into())?;
        self.inner.select::<I>(None, &raw)
    }

    /// Probe just one parent's index partition, including a newly created parent.
    #[inline]
    pub fn probe_owned<I: WorthIndex>(
        &mut self,
        owner: EntityRef<<I::On as worth_query_decl::lowering::WorthOwned>::Parent>,
        probe: impl Into<I::Probe>,
    ) -> Result<Vec<DisclosedEntity<I::On>>, Error>
    where
        P: Declares<Index, I>,
        I::On: worth_query_decl::lowering::WorthOwned,
        A: Probes<I>,
    {
        let raw = I::lower_probe(probe.into())?;
        self.inner.select::<I>(Some(owner.id()), &raw)
    }

    /// At most `limit` visible outgoing neighbors, in entity order.
    /// Check [`Walk::truncated`] before treating this as the whole adjacency.
    #[inline]
    pub fn neighbors<R: WorthRelation>(
        &mut self,
        from: EntityRef<R::From>,
        limit: usize,
    ) -> Result<Walk<R::To>, Error>
    where
        P: Declares<Relation, R>,
        A: Reads<R> + Reads<R::To>,
    {
        self.inner
            .adjacent::<R, _>(from.id(), EdgeDirection::Out, limit)
    }

    /// Outgoing neighbors and their fields as they stood when the attempt opened.
    #[inline]
    pub fn neighbors_before<R: WorthRelation>(
        &mut self,
        from: EntityRef<R::From>,
        limit: usize,
    ) -> Result<Walk<R::To>, Error>
    where
        P: Declares<Relation, R>,
        A: Reads<R> + Reads<R::To>,
    {
        self.inner
            .before()?
            .adjacent::<R, _>(from.id(), EdgeDirection::Out, limit)
    }

    /// Incoming neighbors and their fields on the opening basis.
    #[inline]
    pub fn neighbors_in_before<R: WorthRelation>(
        &mut self,
        to: EntityRef<R::To>,
        limit: usize,
    ) -> Result<Walk<R::From>, Error>
    where
        P: Declares<Relation, R>,
        A: Reads<R> + Reads<R::From>,
    {
        self.inner
            .before()?
            .adjacent::<R, _>(to.id(), EdgeDirection::In, limit)
    }

    /// Incoming neighbors under the same bound and opening authority.
    #[inline]
    pub fn neighbors_in<R: WorthRelation>(
        &mut self,
        to: EntityRef<R::To>,
        limit: usize,
    ) -> Result<Walk<R::From>, Error>
    where
        P: Declares<Relation, R>,
        A: Reads<R> + Reads<R::From>,
    {
        self.inner
            .adjacent::<R, _>(to.id(), EdgeDirection::In, limit)
    }
}

impl crate::write::EditViewCore<'_> {
    fn select<I: WorthIndex>(
        &mut self,
        owner: Option<EntityId>,
        probe: &worth_query_decl::lowering::RawIndexProbe,
    ) -> Result<Vec<DisclosedEntity<I::On>>, Error>
    where
        I::On: WorthEntity,
    {
        let name = I::INDEX.name();
        let index = self.fields.core.lowered.index(name)?;
        let predicate = index.predicate(name, probe)?;
        let aspect = predicate.aspect();
        self.work().charge(1, worth_exec::ChargedBytes::ZERO)?;
        if let Some(id) = owner
            && self.fields.tx.disclosed_aspects(id, &[])?.is_none()
        {
            return Ok(Vec::new());
        }
        let ids = self
            .fields
            .tx
            .probe(aspect, predicate.query().clone(), owner)?;
        let mut hits = Vec::new();
        for id in ids {
            if let Some(row) = self.disclosed(id)?
                && row.matches(&predicate)
            {
                self.work().charge(1, worth_exec::ChargedBytes::ZERO)?;
                hits.push(row);
            }
        }
        Ok(hits)
    }

    fn adjacent<R: WorthRelation, E: WorthEntity>(
        &mut self,
        from: EntityId,
        direction: EdgeDirection,
        limit: usize,
    ) -> Result<Walk<E>, Error> {
        let kind = self.fields.core.lowered.relation(R::RELATION.name())?;
        self.work().charge(1, worth_exec::ChargedBytes::ZERO)?;
        let walked = self.fields.tx.adjacent((kind, direction), from, limit)?;
        self.work().charge(
            worth_id::usize_to_u64(walked.steps().len()),
            worth_exec::ChargedBytes::ZERO,
        )?;
        let rows = walked
            .steps()
            .iter()
            .map(|&(_, id)| self.disclosed(id)?.ok_or(Error::not_found_entity(id)))
            .collect::<Result<Vec<_>, _>>()?;
        Walk::from_rows(walked, rows)
    }

    pub(super) fn disclosed<E: WorthEntity>(
        &mut self,
        id: EntityId,
    ) -> Result<Option<DisclosedEntity<E>>, Error> {
        let fields: Vec<_> = (0..E::FIELDS.len()).collect();
        let Some(values) = self.fields.verdicts((E::ENTITY.table(), id), &fields)? else {
            return Ok(None);
        };
        Ok(Some(DisclosedEntity::new(
            id,
            values
                .into_iter()
                .map(DisclosedOptional::into_field)
                .collect(),
        )))
    }
}

impl<P: ProgramScope, A> super::Draft<'_, P, A> {
    #[inline]
    pub(crate) fn reaches_inner<R: worth_query_decl::lowering::WorthReach>(
        &mut self,
        from: EntityRef<R::Over>,
        to: EntityRef<R::Over>,
    ) -> Result<bool, Error>
    where
        P: Declares<worth_query_decl::lowering::Reach, R>,
        A: Reads<R::Over>,
    {
        self.inner.reaches::<R>(from, to)
    }
}

impl super::DraftCore<'_> {
    fn reaches<R: worth_query_decl::lowering::WorthReach>(
        &mut self,
        from: EntityRef<R::Over>,
        to: EntityRef<R::Over>,
    ) -> Result<bool, Error> {
        let plan = worth_query_settle::reach::<R>(self.core.program.parts().reaches)?;
        Ok(self.tx.reaches(&plan, from.id(), to.id())?)
    }
}
