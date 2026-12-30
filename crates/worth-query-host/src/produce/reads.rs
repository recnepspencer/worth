//! Tracked, declared producer inputs. Cross-row reads stay in the subject's
//! disclosure class except for explicitly released linked projections.

use std::collections::BTreeMap;

use worth_id::{EntityId, TableId};
use worth_query_decl::{
    decode_atomic, ClassChild, EntityDecl, EntityRef, FieldRef, FieldType, IndexDecl, IndexProbe,
    LinkedInput, ProducerDecl, RelationDecl, WorthEntity, WorthIndex, WorthProducer, WorthRelation,
};
use worth_relational::{DerivedReads, EdgeDirection, Unproduced};

use super::refusal;
use crate::schema::EntityLayout;

pub(super) struct Inputs {
    pub(super) reductions:
        BTreeMap<&'static str, (worth_query_decl::ReductionDecl, worth_id::SchemaAspectId)>,
    pub(super) labels: &'static [worth_query_decl::FieldId],
    /// The exact declaration of the producer's subject entity.
    pub(super) subject: EntityDecl,
    /// Each declared cross-class input as the spine admits it.
    pub(super) linked: Vec<super::fetch::Link>,
    /// Exact read and emission declarations exclude same-named twins.
    pub(super) declared: BTreeMap<TableId, EntityDecl>,
    pub(super) naming: &'static [worth_query_decl::NamingSchemeDecl],
    /// Each declared naming scheme, lowered, by scheme name.
    pub(super) schemes: crate::schema::Schemes,
    /// Each readable index paired with its declaration.
    pub(super) indexes: BTreeMap<&'static str, (IndexDecl, crate::schema::LoweredIndex)>,
    pub(super) emitted: BTreeMap<TableId, EntityLayout>,
    pub(super) layouts: BTreeMap<TableId, EntityLayout>,
    pub(super) reaches: &'static [worth_query_decl::ReachDecl],
    pub(super) relations: &'static [RelationDecl],
    pub(super) peers: std::collections::BTreeSet<&'static str>,
    pub(super) peer_rows: std::collections::BTreeSet<TableId>,
    pub(super) outputs: BTreeMap<&'static str, (EntityDecl, std::any::TypeId)>,
}

/// The tracked reads of one producer evaluation.
pub struct ProducerReads<'p, 'r, 'g> {
    pub(super) reads: &'p std::cell::RefCell<&'p mut DerivedReads<'r, 'g>>,
    pub(super) inputs: &'p Inputs,
    pub(super) producer: &'static str,
    subject: EntityId,
    peer_read: std::cell::Cell<bool>,
    pub(super) group: Option<(
        std::any::TypeId,
        EntityId,
        Vec<worth_value::Value>,
        Vec<EntityId>,
    )>,
}

impl<'p, 'r, 'g> ProducerReads<'p, 'r, 'g> {
    pub(super) fn new(
        reads: &'p std::cell::RefCell<&'p mut DerivedReads<'r, 'g>>,
        inputs: &'p Inputs,
        (producer, subject): (&'static str, EntityId),
    ) -> Self {
        Self {
            reads,
            inputs,
            producer,
            subject,
            peer_read: std::cell::Cell::new(false),
            group: None,
        }
    }

    pub(super) fn check_cohort(&self) -> Result<(), Unproduced> {
        if self.peer_read.get() {
            return Err(Unproduced::refused("value read inside an identity cohort"));
        }
        Ok(())
    }

    pub(super) fn check_table(&self, table: TableId) -> Result<(), Unproduced> {
        if self.inputs.peer_rows.contains(&table) {
            self.peer_read.set(true);
        }
        self.check_cohort()
    }

    /// An owner may read a complete fold only in its own disclosure class.
    pub fn reduced<R: worth_query_decl::WorthReduction>(
        &self,
        at: &worth_query_decl::GroupRef<R::Group>,
    ) -> Result<R::Summary, Unproduced> {
        use worth_query_decl::GroupKey;
        let mut reads = self.reads.borrow_mut();
        let Some((decl, aspect)) = self.inputs.reductions.get(R::NAME) else {
            return Err(reads.out_of_order());
        };
        if *decl != worth_query_decl::ReductionDecl::of::<R>() {
            return Err(reads.out_of_order());
        }
        reads.reduced(
            *aspect,
            at.owner().id(),
            &at.key().values().map_err(refusal)?,
        )
    }

    /// The complete membership of the current group, ordered by member id.
    pub fn members<G: worth_query_decl::MemberAddress>(
        &self,
        group: &G,
    ) -> Result<Vec<EntityRef<G::Row>>, Unproduced> {
        let address = group.address().map_err(refusal)?;
        if let Some((subject, owner, key, ids)) = &self.group
            && *subject == address.0
            && *owner == address.1
            && *key == address.2
            && self.inputs.subject == G::Row::ENTITY
        {
            return entities(ids.clone());
        }
        Err(Unproduced::refused(
            "membership belongs to the current group",
        ))
    }

    /// The layout of `id`'s entity, refused unless the producer's `reads`
    /// declares it and `id` is the subject or its entity is in a class.
    fn layout<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<&'p EntityLayout, Unproduced> {
        self.check_table(E::ENTITY.table())?;
        let layout = self
            .inputs
            .layouts
            .get(&E::ENTITY.table())
            .ok_or_else(|| self.reads.borrow_mut().out_of_order())?;
        if !self.declares::<E>() {
            return Err(Unproduced::refused(
                "producer read a different row declaration",
            ));
        }
        if id.id() != self.subject && !self.reads.borrow_mut().shares_class(id.id().table()) {
            return Err(Unproduced::refused(format!(
                "producer `{}` read a `{}` row other than its subject; its output is disclosed with the subject row, so it reads only rows disclosed with it",
                self.producer,
                E::ROW_NAME
            )));
        }
        Ok(layout)
    }

    /// Track the single declared owner field. A range scan over the via
    /// edges would falsely hold a departing name for a possible new writer.
    pub(super) fn output_owner<E: WorthEntity>(
        &self,
        id: EntityRef<E>,
    ) -> Result<EntityId, Unproduced> {
        let Some(class) = self
            .inputs
            .subject
            .disclosure_owner()
            .filter(|_| !self.inputs.emitted.is_empty())
        else {
            return Ok(id.id());
        };
        let aspect = self.layout(id)?.aspect_of(class.via()).map_err(refusal)?;
        match self.reads.borrow_mut().get(id.id(), aspect)?.as_deref() {
            Some([worth_value::Value::Entity(owner)]) => Ok(*owner),
            _ => Err(Unproduced::refused("missing disclosure owner")),
        }
    }

    /// Whether `E` is exactly the program's declaration of its table.
    pub(super) fn declares<E: WorthEntity>(&self) -> bool {
        self.inputs.declared.get(&E::ENTITY.table()) == Some(&E::ENTITY)
    }

    /// Charges `units` of work to the commit or preview settling this
    /// output. A refusal ends that request with its own stop, whatever the
    /// producer answers. Zero units only ask whether it was stopped.
    pub fn charge(&mut self, units: u64) -> Result<(), Unproduced> {
        self.reads.borrow_mut().charge(units)
    }

    /// Whether row `id` exists on the branch: the subject, or a row
    /// disclosed with the subject's owner.
    pub fn exists<E: WorthEntity>(&mut self, id: EntityRef<E>) -> Result<bool, Unproduced> {
        self.layout(id)?;
        self.reads.borrow_mut().exists(id.id())
    }

    /// The authored rank of this subject or its emitting root, if ranked.
    pub fn rank(&mut self) -> Result<Option<u64>, Unproduced> {
        self.reads.borrow_mut().rank()
    }

    /// Probe a declared child index within this subject's disclosure owner.
    /// A ranked reader sees earlier stages through its own rank, and its own
    /// stage only for strictly lower ranks. Interval and spatial hits sort by
    /// rank then id. Ties at the nearest key sort by id.
    /// For `spatial(partition; area)`, use `IndexProbe::overlapping_in` to
    /// select a key within this owner. Even misses track that key and extent.
    pub fn probe_owned<I: WorthIndex<On: WorthEntity>>(
        &mut self,
        owner: EntityRef<impl WorthEntity>,
        probe: &IndexProbe,
    ) -> Result<Vec<EntityRef<I::On>>, Unproduced> {
        let p = self.predicate::<I>(probe)?;
        entities(
            self.reads
                .borrow_mut()
                .probe_owned(owner.id(), p.aspect, p.query)?,
        )
    }

    /// Probe all stages of strictly earlier ranks in this partition.
    /// Footprints predict dependencies. Use `probe_predecessor` to
    /// restrict results to a single directly linked subject.
    pub fn probe_earlier<I: WorthIndex<On: WorthEntity>>(
        &mut self,
        owner: EntityRef<impl WorthEntity>,
        probe: &IndexProbe,
    ) -> Result<Vec<EntityRef<I::On>>, Unproduced> {
        let p = self.predicate::<I>(probe)?;
        entities(
            self.reads
                .borrow_mut()
                .probe_earlier(owner.id(), p.aspect, p.query)?,
        )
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
        entities(self.reads.borrow_mut().probe_predecessor(
            kind,
            predecessor.id(),
            p.aspect,
            p.query,
        )?)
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
            .borrow_mut()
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
            .borrow_mut()
            .probe_owned_first(owner.id(), p.aspect, p.query)?
            .map(|id| EntityRef::new(id).map_err(refusal))
            .transpose()
    }

    fn predicate<I: WorthIndex<On: WorthEntity>>(
        &mut self,
        probe: &IndexProbe,
    ) -> Result<crate::schema::Predicate, Unproduced> {
        self.check_table(I::On::ENTITY.table())?;
        let name = I::INDEX.name();
        let index = self
            .inputs
            .indexes
            .get(name)
            .ok_or_else(|| self.reads.borrow_mut().out_of_order())?;
        let (_, index) = Some(index)
            .filter(|(decl, index)| {
                *decl == I::INDEX
                    && index.table == I::On::ENTITY.table()
                    && self.declares::<I::On>()
            })
            .ok_or_else(|| {
                Unproduced::refused("probe requires a declared index on a declared input")
            })?;
        if !I::INDEX.labels_declared(I::On::ENTITY.field_decls(), self.inputs.labels) {
            return Err(Unproduced::refused(
                "declare labels(Entity::FIELD) for a label index probe",
            ));
        }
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
        entities(self.reads.borrow_mut().earlier()?)
    }

    /// An explicitly declared projection of the subject's sole outgoing
    /// target. An absent edge or cleared optional field returns `None`.
    pub fn linked_field<R: WorthRelation, T: FieldType, const I: u16>(
        &mut self,
        from: EntityRef<R::From>,
        field: FieldRef<R::To, T, I>,
    ) -> Result<Option<T>, Unproduced> {
        let input = ProducerDecl::linked_field::<R, T, I>(field);
        self.linked::<R, T>(from, input, true, None)
    }

    /// Read the sole S source sharing the subject's sole R target after
    /// its writer settles. Tracks both edges, the row and the field,
    /// returning None if any is absent.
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
        self.linked::<R, T>(from, input, S::RELATION.matches_endpoints::<S>(), None)
    }

    /// Read one declared public projection by the same key used with
    /// [`crate::Draft::insert_class_child_keyed`]. The subject's sole `R`
    /// target must own the child in the subject's scope. Missing links,
    /// withheld or missing children and cleared fields return `None`.
    ///
    /// ```
    /// use worth_query_decl::{EntityRef, WorthSchema, WorthProducer};
    /// use worth_query_host::{ProducerReads, Unproduced};
    /// #[derive(WorthSchema)] #[worth(entity = "shop.catalog")] pub struct Catalog { pub number: u64 }
    /// #[derive(WorthSchema)] #[worth(entity = "shop.line")] pub struct Line { pub count: u64 }
    /// #[derive(WorthSchema)] #[worth(entity = "shop.item", disclosed_with = Catalog)]
    /// pub struct Item { pub catalog: EntityRef<Catalog>, #[worth(public_projection)] pub price: u64 }
    /// #[derive(WorthSchema)] #[worth(relation = "shop.uses", from = Line, to = Catalog, max_out = 1)] pub struct Uses;
    /// #[derive(WorthProducer)] #[worth(producer = "shop.price", evaluation = fresh, required,
    ///     output = u64, reads(Line), linked_keyed(Uses, Item::PRICE))] pub struct Price;
    /// fn price(r: &mut ProducerReads<'_, '_, '_>, line: EntityRef<Line>) -> Result<u64, Unproduced> {
    ///     Ok(r.linked_keyed::<Uses, _, _, _>(line, b"bolt", Item::PRICE)?.unwrap_or(0))
    /// }
    /// ```
    pub fn linked_keyed<
        R: WorthRelation,
        E: ClassChild<Owner = R::To>,
        T: FieldType,
        const I: u16,
    >(
        &mut self,
        from: EntityRef<R::From>,
        key: &[u8],
        field: FieldRef<E, T, I>,
    ) -> Result<Option<T>, Unproduced> {
        let input = ProducerDecl::linked_keyed::<R, E, T, I>(field);
        self.linked::<R, T>(from, input, true, Some(key))
    }

    fn linked<R: WorthRelation, T: FieldType>(
        &mut self,
        from: EntityRef<R::From>,
        input: LinkedInput,
        exact: bool,
        key: Option<&[u8]>,
    ) -> Result<Option<T>, Unproduced> {
        self.check_table(TableId::derive(input.end()))?;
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
        super::fetch::projected(value.as_ref())
    }

    /// Offer either direction of an authored relation between competing
    /// rows. New disputes use branch order when an exclusive row fixes it
    /// and canonical entity order when both rows are shared. The relation
    /// must be directed, authored and keyed by these endpoints alone.
    pub fn dispute_precedence<R: WorthRelation>(
        &mut self,
        a: EntityRef<R::From>,
        b: EntityRef<R::To>,
    ) -> Result<(), Unproduced> {
        self.layout(a)?;
        let kind = self.dependency::<R>()?;
        self.reads
            .borrow_mut()
            .dispute_precedence(kind, a.id(), b.id())
    }

    /// A registered precedence query over a declared co-disclosed input.
    /// Any identifiable relation in the union refuses the output, even
    /// when the callback catches the error.
    #[must_use = "an incomplete traversal cannot establish absence"]
    pub fn reaches<R: worth_query_decl::WorthReach>(
        &mut self,
        from: EntityRef<R::Over>,
        to: EntityRef<R::Over>,
    ) -> Result<bool, crate::Error> {
        let plan = crate::schema::reach::<R>(self.inputs.reaches).inspect_err(|_| {
            self.reads
                .borrow_mut()
                .refuse_standing("required producer used an undeclared reach");
        })?;
        if self.layout(from).and_then(|_| self.layout(to)).is_err() {
            self.reads
                .borrow_mut()
                .refuse_standing("reach endpoints outside the required producer's footprint");
            return Err(crate::Error::OutsideFootprint {
                reading: self.producer,
                row: R::REACH.over().name(),
            });
        }
        Ok(self.reads.borrow_mut().reaches(&plan, from.id(), to.id())?)
    }

    /// Direct targets in entity order. Include both endpoints in `reads`.
    /// For an emitted relation, include the relation too so its writer
    /// completes before an unranked reader, even for an empty range.
    pub fn neighbors<R: WorthRelation>(
        &mut self,
        from: EntityRef<R::From>,
    ) -> Result<Vec<EntityRef<R::To>>, Unproduced> {
        self.layout(from)?;
        self.adjacent::<R, R::To>(from.id(), EdgeDirection::Out)
    }

    /// Direct sources, with the same disclosure as [`Self::neighbors`].
    pub fn neighbors_in<R: WorthRelation>(
        &mut self,
        to: EntityRef<R::To>,
    ) -> Result<Vec<EntityRef<R::From>>, Unproduced> {
        self.layout(to)?;
        self.adjacent::<R, R::From>(to.id(), EdgeDirection::In)
    }

    fn adjacent<R: WorthRelation, E: WorthEntity>(
        &mut self,
        id: EntityId,
        direction: EdgeDirection,
    ) -> Result<Vec<EntityRef<E>>, Unproduced> {
        self.check_table(E::ENTITY.table())?;
        let relation = R::RELATION;
        if !self.inputs.relations.contains(&relation) || relation.is_identifiable() {
            return Err(Unproduced::refused(
                "producer adjacency requires a declared relation without an independent edge row",
            ));
        }
        if !self.inputs.layouts.contains_key(&E::ENTITY.table()) || !self.declares::<E>() {
            return Err(self.reads.borrow_mut().out_of_order());
        }
        entities(
            self.reads
                .borrow_mut()
                .neighbors(relation.kind().get(), direction, id)?,
        )
    }

    /// Reads another required output from its producing node, even
    /// before its row is written. The same owner and field policies apply
    /// as for a field read. Propagate a pending read with `?`.
    pub fn produced<W: WorthProducer, E: WorthEntity>(
        &mut self,
        id: EntityRef<E>,
    ) -> Result<Option<W::Output>, Unproduced> {
        self.layout(id)?;
        if self.inputs.peers.contains(W::NAME) {
            self.peer_read.set(true);
            self.check_cohort()?;
        }
        if self.inputs.outputs.get(W::NAME) != Some(&(E::ENTITY, std::any::TypeId::of::<W>())) {
            return Err(Unproduced::refused(
                "no such required output on this entity",
            ));
        }
        // Forwarding a display computation must not discard its declared
        // label inputs on the way to an addressing producer.
        if W::PRODUCER
            .label_fields()
            .iter()
            .any(|id| !self.inputs.labels.contains(id))
        {
            return Err(Unproduced::refused(
                "declare labels for the upstream producer's label inputs",
            ));
        }
        let aspect = crate::schema::aspect_id(W::NAME, "produced", 0);
        match self
            .reads
            .borrow_mut()
            .produced(id.id(), aspect)?
            .as_deref()
        {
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
        if T::CONTENT.labels && !self.inputs.labels.contains(&field.id()) {
            return Err(Unproduced::refused(format!(
                "declare labels for {}.{}",
                E::ROW_NAME,
                field.name()
            )));
        }
        let slot = layout.slots.get(field.index()).ok_or_else(|| {
            Unproduced::refused(format!("`{}` has no field {}", E::ROW_NAME, field.name()))
        })?;
        let cell = self.reads.borrow_mut().get(id.id(), slot.aspect)?;
        let value = slot
            .value(cell.as_deref().unwrap_or_default())
            .map_err(refusal)?;
        T::read_slot(value.as_ref(), field.name()).map_err(refusal)
    }
}

fn entities<E: WorthEntity>(ids: Vec<EntityId>) -> Result<Vec<EntityRef<E>>, Unproduced> {
    ids.into_iter()
        .map(|id| EntityRef::new(id).map_err(refusal))
        .collect()
}
