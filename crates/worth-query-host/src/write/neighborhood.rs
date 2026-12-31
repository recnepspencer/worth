//! Disclosed entities over the tracked prefix of one ordered edit.
use worth_authz::DisclosedOptional;
use worth_id::EntityId;
use worth_query_decl::{
    Declares, EntityRef, Index, Relation, WorthEntity, WorthIndex, WorthRelation,
};
use worth_relational::EdgeDirection;

use super::EditView;
use crate::{DisclosedEntity, Error, Walk};

impl<P, A> EditView<'_, P, A> {
    /// Probe a declared index on the accepted prefix. Empty predicates
    /// are tracked too. Only visible hits may spend the caller's allowance.
    #[inline]
    pub fn probe<I: WorthIndex>(
        &mut self,
        probe: &worth_query_decl::IndexProbe,
    ) -> Result<Vec<DisclosedEntity<I::On>>, Error>
    where
        P: Declares<Index, I>,
        I::On: WorthEntity,
    {
        self.inner.probe::<I>(probe)
    }

    /// Probe just one parent's index partition, including a newly created parent.
    #[inline]
    pub fn probe_owned<I: WorthIndex>(
        &mut self,
        owner: EntityRef<<I::On as worth_query_decl::WorthOwned>::Parent>,
        probe: &worth_query_decl::IndexProbe,
    ) -> Result<Vec<DisclosedEntity<I::On>>, Error>
    where
        P: Declares<Index, I>,
        I::On: worth_query_decl::WorthOwned,
    {
        self.inner.probe_owned::<I>(owner, probe)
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
    {
        self.inner.neighbors::<R>(from, limit)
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
    {
        self.inner.neighbors_before::<R>(from, limit)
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
    {
        self.inner.neighbors_in_before::<R>(to, limit)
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
    {
        self.inner.neighbors_in::<R>(to, limit)
    }
}

impl crate::write::EditViewCore<'_> {
    pub(super) fn probe<I: WorthIndex>(
        &mut self,
        probe: &worth_query_decl::IndexProbe,
    ) -> Result<Vec<DisclosedEntity<I::On>>, Error>
    where
        I::On: WorthEntity,
    {
        self.select::<I>(None, probe)
    }

    pub(super) fn probe_owned<I: WorthIndex>(
        &mut self,
        owner: EntityRef<<I::On as worth_query_decl::WorthOwned>::Parent>,
        probe: &worth_query_decl::IndexProbe,
    ) -> Result<Vec<DisclosedEntity<I::On>>, Error>
    where
        I::On: worth_query_decl::WorthOwned,
    {
        self.select::<I>(Some(owner.id()), probe)
    }

    fn select<I: WorthIndex>(
        &mut self,
        owner: Option<EntityId>,
        probe: &worth_query_decl::IndexProbe,
    ) -> Result<Vec<DisclosedEntity<I::On>>, Error>
    where
        I::On: WorthEntity,
    {
        let name = I::INDEX.name();
        let index = self.fields.core.lowered.index(name)?;
        let predicate = crate::schema::Predicate::new(name, index.plan, probe)?;
        let aspect = predicate.aspect;
        self.work().charge(1, worth_exec::ChargedBytes::ZERO)?;
        if let Some(id) = owner
            && self.fields.tx.disclosed_aspects(id, &[])?.is_none()
        {
            return Ok(Vec::new());
        }
        let ids = self
            .fields
            .tx
            .probe(aspect, predicate.query.clone(), owner)?;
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

    pub(super) fn neighbors<R: WorthRelation>(
        &mut self,
        from: EntityRef<R::From>,
        limit: usize,
    ) -> Result<Walk<R::To>, Error> {
        self.adjacent::<R, _>(from.id(), EdgeDirection::Out, limit)
    }

    pub(super) fn neighbors_before<R: WorthRelation>(
        &mut self,
        from: EntityRef<R::From>,
        limit: usize,
    ) -> Result<Walk<R::To>, Error> {
        self.before()?.neighbors::<R>(from, limit)
    }

    pub(super) fn neighbors_in_before<R: WorthRelation>(
        &mut self,
        to: EntityRef<R::To>,
        limit: usize,
    ) -> Result<Walk<R::From>, Error> {
        self.before()?.neighbors_in::<R>(to, limit)
    }

    pub(super) fn neighbors_in<R: WorthRelation>(
        &mut self,
        to: EntityRef<R::To>,
        limit: usize,
    ) -> Result<Walk<R::From>, Error> {
        self.adjacent::<R, _>(to.id(), EdgeDirection::In, limit)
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
            .map(|&(_, id)| self.disclosed(id)?.ok_or(Error::NotFound(id)))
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

impl<P, A> super::Draft<'_, P, A> {
    /// Read this action's current edges, before rank repair.
    #[must_use = "an incomplete traversal cannot establish absence"]
    #[inline]
    pub fn reaches<R: worth_query_decl::WorthReach>(
        &mut self,
        from: EntityRef<R::Over>,
        to: EntityRef<R::Over>,
    ) -> Result<bool, Error>
    where
        P: Declares<worth_query_decl::Reach, R>,
    {
        self.inner.reaches::<R>(from, to)
    }
}

impl super::DraftCore<'_> {
    fn reaches<R: worth_query_decl::WorthReach>(
        &mut self,
        from: EntityRef<R::Over>,
        to: EntityRef<R::Over>,
    ) -> Result<bool, Error> {
        let plan = crate::schema::reach::<R>(self.core.program.parts().reaches)?;
        Ok(self.tx.reaches(&plan, from.id(), to.id())?)
    }
}
