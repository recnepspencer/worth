use super::*;

impl<'p, 'r, 'g> Evaluation<'p, 'r, 'g> {
    pub(in super::super) fn linked<R: WorthRelation, T: FieldType>(
        &mut self,
        from: EntityRef<R::From>,
        input: LinkedInput,
        exact: bool,
        key: Option<&[u8]>,
    ) -> Result<Option<T>, ProducerStop> {
        let declared = (self.inputs.linked.iter()).find(|(declared, _)| *declared == input);
        let Some((_, lowered)) = declared.filter(|_| {
            exact
                && from.id() == self.subject
                && R::From::ENTITY == self.inputs.subject
                && R::RELATION.matches_endpoints::<R>()
        }) else {
            return Err(self.reads.borrow_mut().undisclosed_link());
        };
        let value = self.reads.borrow_mut().linked_field(*lowered, key)?;
        super::super::fetch::projected(value.as_ref())
    }

    /// Offer either direction of an authored relation between competing
    /// rows. New disputes use branch order when an exclusive row fixes it
    /// and canonical entity order when both rows are shared. The relation
    /// must be directed, authored and keyed by these endpoints alone.
    pub(in super::super) fn dispute_precedence<R: WorthRelation>(
        &mut self,
        a: EntityRef<R::From>,
        b: EntityRef<R::To>,
    ) -> Result<(), ProducerStop> {
        let kind = self.dependency::<R>(Read::Disputes(&R::RELATION))?;
        self.layout(a)?;
        self.reads
            .borrow_mut()
            .dispute_precedence(kind, a.id(), b.id())
    }

    /// A registered precedence query over a declared co-disclosed input.
    /// Any identifiable relation in the union refuses the output, even
    /// when the callback catches the stop.
    #[must_use = "an incomplete traversal cannot establish absence"]
    pub(in super::super) fn reaches<R: worth_query_decl::WorthReach>(
        &mut self,
        from: EntityRef<R::Over>,
        to: EntityRef<R::Over>,
    ) -> Result<bool, ProducerStop> {
        let plan = crate::schema::reach::<R>(&self.inputs.reaches);
        let plan = plan.map_err(|_| ProducerDefect::Undeclared)?;
        self.layout(from)?;
        self.layout(to)?;
        self.reads.borrow_mut().reaches(&plan, from.id(), to.id())
    }

    /// Direct targets in entity order. Declare `outgoing(R)` so a writer
    /// settles before an unranked reader, including for an empty range.
    pub(in super::super) fn outgoing<R: WorthRelation>(
        &mut self,
        from: EntityRef<R::From>,
    ) -> Result<Vec<EntityRef<R::To>>, ProducerStop> {
        self.admit_relation::<R>(Read::Outgoing(&R::RELATION))?;
        self.layout(from)?;
        self.adjacent::<R, R::To>(from.id(), EdgeDirection::Out)
    }

    /// Direct sources, with the same disclosure as [`Self::outgoing`].
    pub(in super::super) fn incoming<R: WorthRelation>(
        &mut self,
        to: EntityRef<R::To>,
    ) -> Result<Vec<EntityRef<R::From>>, ProducerStop> {
        self.admit_relation::<R>(Read::Incoming(&R::RELATION))?;
        self.layout(to)?;
        self.adjacent::<R, R::From>(to.id(), EdgeDirection::In)
    }

    fn adjacent<R: WorthRelation, E: WorthEntity>(
        &mut self,
        id: EntityId,
        direction: EdgeDirection,
    ) -> Result<Vec<EntityRef<E>>, ProducerStop> {
        let relation = R::RELATION;
        // An identifiable edge is a row of its own, which adjacency would skip.
        if relation.is_identifiable()
            || !self.inputs.layouts.contains_key(&E::ENTITY.table())
            || !self.declares::<E>()
        {
            return Err(ProducerDefect::Undeclared.into());
        }
        entities(
            self.reads
                .borrow_mut()
                .neighbors(relation.kind().get(), direction, id)?,
        )
    }
}
