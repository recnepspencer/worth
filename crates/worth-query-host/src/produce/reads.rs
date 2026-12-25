//! Tracked, declared producer inputs. Cross-row reads stay in the subject's
//! disclosure class except for explicitly released linked projections.

use std::collections::BTreeMap;

use worth_id::{EntityId, TableId};
use worth_query_decl::{
    decode_atomic, EntityDecl, EntityRef, FieldRef, FieldType, IndexDecl, IndexProbe, LinkedInput,
    ProducerDecl, RelationDecl, WorthEntity, WorthIndex, WorthProducer, WorthRelation,
};
use worth_relational::{DerivedReads, Unproduced, WalkDirection};

use crate::schema::EntityLayout;

pub(super) struct Inputs {
    /// The exact declaration of the producer's subject entity.
    pub(super) subject: EntityDecl,
    /// Each declared cross-class input as the spine admits it.
    pub(super) linked: Vec<(LinkedInput, worth_relational::LinkedInput)>,
    /// The program's own declaration of every entity the producer reads
    /// or emits: a row type is admitted only if it is exactly this one,
    /// never a same-named twin sharing its table.
    pub(super) declared: BTreeMap<TableId, EntityDecl>,
    pub(super) naming: &'static [worth_query_decl::NamingSchemeDecl],
    /// Each declared naming scheme, lowered, by scheme name.
    pub(super) schemes: crate::schema::Schemes,
    /// Each index on a read entity, with the program's own declaration of
    /// it: a same-named index declared otherwise never stands in for it.
    pub(super) indexes: BTreeMap<&'static str, (IndexDecl, crate::schema::LoweredIndex)>,
    pub(super) emitted: BTreeMap<TableId, EntityLayout>,
    pub(super) layouts: BTreeMap<TableId, EntityLayout>,
    pub(super) relations: &'static [RelationDecl],
    pub(super) outputs: BTreeMap<&'static str, EntityDecl>,
}

/// The tracked reads of one producer evaluation.
pub struct ProducerReads<'p, 'r, 'g> {
    pub(super) reads: &'p mut DerivedReads<'r, 'g>,
    pub(super) inputs: &'p Inputs,
    pub(super) producer: &'static str,
    subject: EntityId,
}

impl<'p, 'r, 'g> ProducerReads<'p, 'r, 'g> {
    pub(super) fn new(
        reads: &'p mut DerivedReads<'r, 'g>,
        inputs: &'p Inputs,
        (producer, subject): (&'static str, EntityId),
    ) -> Self {
        Self {
            reads,
            inputs,
            producer,
            subject,
        }
    }

    /// The layout of `id`'s entity, refused unless the producer's `reads`
    /// declares it and `id` is the subject or its entity is in a class.
    fn layout<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<&'p EntityLayout, Unproduced> {
        let layout = self.inputs.layouts.get(&E::ENTITY.table()).ok_or_else(|| {
            Unproduced::refused(format!(
                "producer `{}` read `{}`, which its `reads` does not declare",
                self.producer,
                E::ROW_NAME
            ))
        })?;
        if !self.declares::<E>() {
            return Err(Unproduced::refused(
                "producer read a different row declaration",
            ));
        }
        if id.id() != self.subject && !self.reads.shares_class(id.id().table()) {
            return Err(Unproduced::refused(format!(
                "producer `{}` read a `{}` row other than its subject; its output is disclosed with the subject row, so it reads only rows disclosed with it",
                self.producer,
                E::ROW_NAME
            )));
        }
        Ok(layout)
    }

    /// Whether `E` is exactly the program's declaration of its table.
    pub(super) fn declares<E: WorthEntity>(&self) -> bool {
        self.inputs.declared.get(&E::ENTITY.table()) == Some(&E::ENTITY)
    }

    /// Whether row `id` exists on the branch: the subject, or a row
    /// disclosed with the subject's owner.
    pub fn exists<E: WorthEntity>(&mut self, id: EntityRef<E>) -> Result<bool, Unproduced> {
        self.layout(id)?;
        self.reads.exists(id.id())
    }

    /// The authored rank of this subject or its emitting root, if ranked.
    pub fn rank(&mut self) -> Result<Option<u64>, Unproduced> {
        self.reads.rank()
    }

    /// Probe the disclosure owner through this stage's settled rank prefix.
    /// Empty extents and nearest-key gaps remain tracked.
    pub fn probe_owned<I: WorthIndex<On: WorthEntity>>(
        &mut self,
        owner: EntityRef<impl WorthEntity>,
        probe: &IndexProbe,
    ) -> Result<Vec<EntityRef<I::On>>, Unproduced> {
        let p = self.predicate::<I>(probe)?;
        self.reads
            .probe_owned(owner.id(), p.aspect, p.query)?
            .into_iter()
            .map(|id| EntityRef::new(id).map_err(refusal))
            .collect()
    }

    /// Probe every stage of strictly earlier ranks within the owner.
    pub fn probe_earlier<I: WorthIndex<On: WorthEntity>>(
        &mut self,
        owner: EntityRef<impl WorthEntity>,
        probe: &IndexProbe,
    ) -> Result<Vec<EntityRef<I::On>>, Unproduced> {
        let p = self.predicate::<I>(probe)?;
        self.reads
            .probe_earlier(owner.id(), p.aspect, p.query)?
            .into_iter()
            .map(|id| EntityRef::new(id).map_err(refusal))
            .collect()
    }

    /// Read the settled emissions of a direct, strictly earlier input.
    /// The authored acyclic relation points from dependent to predecessor.
    pub fn probe_predecessor<R: WorthRelation, I: WorthIndex<On: WorthEntity>>(
        &mut self,
        predecessor: EntityRef<R::To>,
        probe: &IndexProbe,
    ) -> Result<Vec<EntityRef<I::On>>, Unproduced> {
        let kind = self.dependency::<R>()?;
        let p = self.predicate::<I>(probe)?;
        self.reads
            .probe_predecessor(kind, predecessor.id(), p.aspect, p.query)?
            .into_iter()
            .map(|id| EntityRef::new(id).map_err(refusal))
            .collect()
    }

    /// The current holder of an exact name among that predecessor's emissions.
    pub fn predecessor_named<R: WorthRelation, E: WorthEntity>(
        &mut self,
        predecessor: EntityRef<R::To>,
        name: worth_relational::EntityName,
    ) -> Result<Option<EntityRef<E>>, Unproduced> {
        let kind = self.dependency::<R>()?;
        if !self.declares::<E>() || !self.inputs.layouts.contains_key(&E::ENTITY.table()) {
            return Err(Unproduced::refused("undeclared name input"));
        }
        self.reads
            .predecessor_named(kind, predecessor.id(), E::ENTITY.table(), name)?
            .map(|id| EntityRef::new(id).map_err(refusal))
            .transpose()
    }
    fn dependency<R: WorthRelation>(&self) -> Result<u32, Unproduced> {
        if !self.inputs.relations.contains(&R::RELATION)
            || !R::RELATION.matches_endpoints::<R>()
            || !self.declares::<R::To>()
            || !self.inputs.layouts.contains_key(&R::To::ENTITY.table())
        {
            return Err(Unproduced::refused("undeclared dependency"));
        }
        Ok(R::RELATION.kind().get())
    }

    /// Lowest id at the nearest visible ordered key. Tracks empty gaps.
    pub fn probe_owned_first<I: WorthIndex<On: WorthEntity>>(
        &mut self,
        owner: EntityRef<impl WorthEntity>,
        probe: &IndexProbe,
    ) -> Result<Option<EntityRef<I::On>>, Unproduced> {
        let p = self.predicate::<I>(probe)?;
        self.reads
            .probe_owned_first(owner.id(), p.aspect, p.query)?
            .map(|id| EntityRef::new(id).map_err(refusal))
            .transpose()
    }

    fn predicate<I: WorthIndex<On: WorthEntity>>(
        &self,
        probe: &IndexProbe,
    ) -> Result<crate::schema::Predicate, Unproduced> {
        let name = I::INDEX.name();
        let (_, index) = (self.inputs.indexes.get(name))
            .filter(|(decl, index)| {
                *decl == I::INDEX
                    && index.table == I::On::ENTITY.table()
                    && self.declares::<I::On>()
            })
            .ok_or_else(|| {
                Unproduced::refused("probe requires a declared index on a declared input")
            })?;
        crate::schema::Predicate::new(name, index.plan, probe).map_err(refusal)
    }

    /// Subjects of this producer strictly before its authored rank, in
    /// rank order within this owner. Even an empty prefix is tracked.
    pub fn earlier<E: WorthEntity>(&mut self) -> Result<Vec<EntityRef<E>>, Unproduced> {
        if E::ENTITY != self.inputs.subject {
            return Err(Unproduced::refused(
                "earlier requires the producer's subject type",
            ));
        }
        self.reads
            .earlier()?
            .into_iter()
            .map(|id| EntityRef::new(id).map_err(refusal))
            .collect()
    }

    /// An explicitly declared projection of the subject's sole outgoing
    /// target. An absent edge or cleared optional field returns `None`.
    pub fn linked_field<R: WorthRelation, T: FieldType, const I: u16>(
        &mut self,
        from: EntityRef<R::From>,
        field: FieldRef<R::To, T, I>,
    ) -> Result<Option<T>, Unproduced> {
        self.linked::<R, T>(from, ProducerDecl::linked_field::<R, T, I>(field), true)
    }

    /// An explicitly declared projection of the sole row whose `S` edge
    /// names the subject's sole `R` target. `None` when either edge, the
    /// row or its optional field is absent.
    ///
    /// The row may be one another required producer emits. This producer
    /// then runs only after that one settles, in the same commit, and runs
    /// again only when the edges, the row or this one field change.
    pub fn linked_through<R, S, T, const I: u16>(
        &mut self,
        from: EntityRef<R::From>,
        field: FieldRef<S::From, T, I>,
    ) -> Result<Option<T>, Unproduced>
    where
        R: WorthRelation,
        S: WorthRelation<To = R::To>,
        T: FieldType,
    {
        let input = ProducerDecl::linked_through::<R, S, T, I>(field);
        self.linked::<R, T>(from, input, S::RELATION.matches_endpoints::<S>())
    }

    fn linked<R: WorthRelation, T: FieldType>(
        &mut self,
        from: EntityRef<R::From>,
        input: LinkedInput,
        exact: bool,
    ) -> Result<Option<T>, Unproduced> {
        let declared = (self.inputs.linked.iter()).find(|(declared, _)| *declared == input);
        let Some((_, lowered)) = declared.filter(|_| {
            exact
                && from.id() == self.subject
                && R::From::ENTITY == self.inputs.subject
                && R::RELATION.matches_endpoints::<R>()
        }) else {
            return Err(self.reads.undisclosed_link());
        };
        let value = self.reads.linked_field(*lowered)?;
        value
            .as_ref()
            .map(T::from_value)
            .transpose()
            .map_err(refusal)
    }

    /// Direct targets in entity order. Both endpoint types must be in
    /// `reads`. The dependency includes the empty adjacency range.
    pub fn neighbors<R: WorthRelation>(
        &mut self,
        from: EntityRef<R::From>,
    ) -> Result<Vec<EntityRef<R::To>>, Unproduced> {
        self.layout(from)?;
        self.adjacent::<R, R::To>(from.id(), WalkDirection::Out)
    }

    /// Direct sources, with the same disclosure as [`Self::neighbors`].
    pub fn neighbors_in<R: WorthRelation>(
        &mut self,
        to: EntityRef<R::To>,
    ) -> Result<Vec<EntityRef<R::From>>, Unproduced> {
        self.layout(to)?;
        self.adjacent::<R, R::From>(to.id(), WalkDirection::In)
    }

    fn adjacent<R: WorthRelation, E: WorthEntity>(
        &mut self,
        id: EntityId,
        direction: WalkDirection,
    ) -> Result<Vec<EntityRef<E>>, Unproduced> {
        let relation = R::RELATION;
        if !self.inputs.relations.contains(&relation) || relation.is_identifiable() {
            return Err(Unproduced::refused(
                "producer adjacency requires a declared relation without an independent edge row",
            ));
        }
        if !self.inputs.layouts.contains_key(&E::ENTITY.table()) || !self.declares::<E>() {
            return Err(Unproduced::refused(
                "producer reads must declare both endpoints",
            ));
        }
        self.reads
            .neighbors(relation.kind().get(), direction, id)?
            .into_iter()
            .map(|row| EntityRef::new(row).map_err(refusal))
            .collect()
    }

    /// Reads another required output from its producing node, even
    /// before its row is written. The same owner and field policies apply
    /// as for a field read. Propagate a pending read with `?`.
    pub fn produced<W: WorthProducer, E: WorthEntity>(
        &mut self,
        id: EntityRef<E>,
    ) -> Result<Option<W::Output>, Unproduced> {
        self.layout(id)?;
        if self.inputs.outputs.get(W::NAME) != Some(&E::ENTITY) {
            return Err(Unproduced::refused(
                "no such required output on this entity",
            ));
        }
        let aspect = crate::schema::aspect_id(W::NAME, "produced", 0);
        match self.reads.produced(id.id(), aspect)?.as_deref() {
            None => Ok(None),
            Some([value]) => decode_atomic(value).map(Some).map_err(refusal),
            Some(_) => Err(Unproduced::refused("invalid required output")),
        }
    }

    /// Field `field` of row `id`: one tracked read of that field's aspect
    /// alone, so an edit of any other field never re-evaluates the output.
    /// A row that does not exist reads as absent, which a required field
    /// refuses.
    pub fn field<E: WorthEntity, T: FieldType, const I: u16>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, T, I>,
    ) -> Result<T, Unproduced> {
        let layout = self.layout(id)?;
        let slot = layout.slots.get(field.index()).ok_or_else(|| {
            Unproduced::refused(format!("`{}` has no field {}", E::ROW_NAME, field.name()))
        })?;
        let cell = self.reads.get(id.id(), slot.aspect)?;
        let value = match cell {
            Some(cell) => slot.value(&cell).map_err(refusal)?,
            None => slot.value(&[]).map_err(refusal)?,
        };
        T::read_slot(value.as_ref(), field.name()).map_err(refusal)
    }
}

fn refusal(error: impl std::fmt::Display) -> Unproduced {
    Unproduced::refused(error.to_string())
}
