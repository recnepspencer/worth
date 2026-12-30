//! Tracked, declared producer inputs. Cross-row reads stay in the subject's
//! disclosure class except for explicitly released linked projections.

use std::collections::BTreeMap;

use worth_id::{EntityId, TableId};
use worth_query_decl::{
    decode_atomic, EntityDecl, EntityRef, FieldType, IndexDecl, IndexProbe, LinkedInput, Read,
    RelationDecl, WorthEntity, WorthIndex, WorthProducer, WorthRelation,
};
use worth_relational::{DerivedReads, EdgeDirection, Unproduced};

use super::refusal;
use crate::schema::EntityLayout;

/// A same-named twin of a declared row is not that row.
pub(super) const OTHER_DECLARATION: &str = "producer read a different row declaration";

pub(super) struct Inputs {
    pub(super) reductions:
        BTreeMap<&'static str, (worth_query_decl::ReductionDecl, worth_id::SchemaAspectId)>,
    pub(super) manifest: super::dispatch::Manifest,
    pub(super) fields: std::collections::BTreeSet<worth_query_decl::FieldId>,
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
    pub(super) reaches: Vec<worth_query_decl::ReachDecl>,
    pub(super) relations: Vec<Read>,
    /// Resolving emitted links grants no observation of existing edges.
    pub(super) emission_relations: &'static [RelationDecl],
    pub(super) outputs: BTreeMap<&'static str, (EntityDecl, std::any::TypeId)>,
}

/// The tracked reads of one producer evaluation.
pub(super) struct Evaluation<'p, 'r, 'g> {
    pub(super) reads: &'p std::cell::RefCell<&'p mut DerivedReads<'r, 'g>>,
    pub(super) inputs: &'p Inputs,
    pub(super) producer: &'static str,
    pub(super) subject: EntityId,
    pub(super) group: Option<(
        std::any::TypeId,
        EntityId,
        Vec<worth_value::Value>,
        Vec<EntityId>,
    )>,
}

impl<'p, 'r, 'g> Evaluation<'p, 'r, 'g> {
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
            group: None,
        }
    }

    /// An owner may read a complete fold only in its own disclosure class.
    pub(super) fn reduced<R: worth_query_decl::WorthReduction>(
        &self,
        at: &worth_query_decl::GroupRef<R::Group>,
    ) -> Result<R::Summary, Unproduced> {
        use worth_query_decl::GroupKey;
        let mut reads = self.reads.borrow_mut();
        let Some((decl, aspect)) = self.inputs.reductions.get(R::NAME) else {
            return Err(reads.out_of_order());
        };
        if *decl != worth_query_decl::ReductionDecl::of::<R>() {
            return Err(reads.refuse_standing(OTHER_DECLARATION));
        }
        reads.reduced(
            *aspect,
            at.owner().id(),
            &at.key().values().map_err(refusal)?,
        )
    }

    /// The complete membership of the current group, ordered by member id.
    pub(super) fn members<G: worth_query_decl::MemberAddress>(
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
    pub(super) fn layout<E: WorthEntity>(
        &self,
        id: EntityRef<E>,
    ) -> Result<&'p EntityLayout, Unproduced> {
        let layout = self
            .inputs
            .layouts
            .get(&E::ENTITY.table())
            .ok_or_else(|| self.reads.borrow_mut().out_of_order())?;
        if !self.declares::<E>() {
            return Err(self.reads.borrow_mut().refuse_standing(OTHER_DECLARATION));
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

    /// Whether row `id` exists on the branch: the subject, or a row
    /// disclosed with the subject's owner.
    pub(super) fn exists<E: WorthEntity>(&mut self, id: EntityRef<E>) -> Result<bool, Unproduced> {
        self.layout(id)?;
        self.reads.borrow_mut().exists(id.id())
    }

    /// The authored rank of this subject or its emitting root, if ranked.
    pub(super) fn rank(&mut self) -> Result<Option<u64>, Unproduced> {
        self.reads.borrow_mut().rank()
    }

    /// Probe a declared child index within this subject's disclosure owner.
    /// A ranked reader sees earlier stages through its own rank, and its own
    /// stage only for strictly lower ranks. Interval and spatial hits sort by
    /// rank then id. Ties at the nearest key sort by id.
    /// For `spatial(partition; area)`, use `IndexProbe::overlapping_in` to
    /// select a key within this owner. Even misses track that key and extent.
    pub(super) fn probe<I: WorthIndex<On: WorthEntity>>(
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
    /// Footprints predict dependencies. Use `predecessor` to
    /// restrict results to a single directly linked subject.
    pub(super) fn prefix<I: WorthIndex<On: WorthEntity>>(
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
    pub(super) fn predecessor<R: WorthRelation, I: WorthIndex<On: WorthEntity>>(
        &mut self,
        predecessor: EntityRef<R::To>,
        probe: &IndexProbe,
    ) -> Result<Vec<EntityRef<I::On>>, Unproduced> {
        let kind = self.dependency::<R>(Read::Predecessor(&R::RELATION))?;
        let p = self.predicate::<I>(probe)?;
        entities(self.reads.borrow_mut().probe_predecessor(
            kind,
            predecessor.id(),
            p.aspect,
            p.query,
        )?)
    }

    /// The current holder of an exact name among that predecessor's emissions.
    pub(super) fn predecessor_named<R: WorthRelation, E: WorthEntity>(
        &mut self,
        predecessor: EntityRef<R::To>,
        name: worth_relational::EntityName,
    ) -> Result<Option<EntityRef<E>>, Unproduced> {
        let kind = self.dependency::<R>(Read::Predecessor(&R::RELATION))?;
        if !self.declares::<E>() || !self.inputs.layouts.contains_key(&E::ENTITY.table()) {
            return Err(Unproduced::refused("undeclared name input"));
        }
        self.reads
            .borrow_mut()
            .predecessor_named(kind, predecessor.id(), E::ENTITY.table(), name)?
            .map(|id| EntityRef::new(id).map_err(refusal))
            .transpose()
    }
    fn admit_relation<R: WorthRelation>(&self, operation: Read) -> Result<(), Unproduced> {
        if !crate::kernel::graph_admitted(
            self.inputs.relations.contains(&operation),
            R::RELATION.matches_endpoints::<R>(),
        ) {
            return Err(self.reads.borrow_mut().out_of_order());
        }
        Ok(())
    }

    fn dependency<R: WorthRelation>(&self, operation: Read) -> Result<u32, Unproduced> {
        self.admit_relation::<R>(operation)?;
        if !self.declares::<R::To>() || !self.inputs.layouts.contains_key(&R::To::ENTITY.table()) {
            return Err(Unproduced::refused("undeclared dependency"));
        }
        Ok(R::RELATION.kind().get())
    }

    /// Lowest id at the nearest visible ordered key. Tracks empty gaps.
    pub(super) fn probe_first<I: WorthIndex<On: WorthEntity>>(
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
    pub(super) fn earlier<E: WorthEntity>(&mut self) -> Result<Vec<EntityRef<E>>, Unproduced> {
        if E::ENTITY != self.inputs.subject {
            return Err(self.reads.borrow_mut().refuse_standing(OTHER_DECLARATION));
        }
        entities(self.reads.borrow_mut().earlier()?)
    }

    pub(super) fn linked<R: WorthRelation, T: FieldType>(
        &mut self,
        from: EntityRef<R::From>,
        input: LinkedInput,
        exact: bool,
        key: Option<&[u8]>,
    ) -> Result<Option<T>, Unproduced> {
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
    pub(super) fn dispute_precedence<R: WorthRelation>(
        &mut self,
        a: EntityRef<R::From>,
        b: EntityRef<R::To>,
    ) -> Result<(), Unproduced> {
        let kind = self.dependency::<R>(Read::Disputes(&R::RELATION))?;
        self.layout(a)?;
        self.reads
            .borrow_mut()
            .dispute_precedence(kind, a.id(), b.id())
    }

    /// A registered precedence query over a declared co-disclosed input.
    /// Any identifiable relation in the union refuses the output, even
    /// when the callback catches the error.
    #[must_use = "an incomplete traversal cannot establish absence"]
    pub(super) fn reaches<R: worth_query_decl::WorthReach>(
        &mut self,
        from: EntityRef<R::Over>,
        to: EntityRef<R::Over>,
    ) -> Result<bool, crate::Error> {
        let plan = crate::schema::reach::<R>(&self.inputs.reaches).inspect_err(|_| {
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

    /// Direct targets in entity order. Declare `outgoing(R)` so a writer
    /// settles before an unranked reader, including for an empty range.
    pub(super) fn outgoing<R: WorthRelation>(
        &mut self,
        from: EntityRef<R::From>,
    ) -> Result<Vec<EntityRef<R::To>>, Unproduced> {
        self.admit_relation::<R>(Read::Outgoing(&R::RELATION))?;
        self.layout(from)?;
        self.adjacent::<R, R::To>(from.id(), EdgeDirection::Out)
    }

    /// Direct sources, with the same disclosure as [`Self::outgoing`].
    pub(super) fn incoming<R: WorthRelation>(
        &mut self,
        to: EntityRef<R::To>,
    ) -> Result<Vec<EntityRef<R::From>>, Unproduced> {
        self.admit_relation::<R>(Read::Incoming(&R::RELATION))?;
        self.layout(to)?;
        self.adjacent::<R, R::From>(to.id(), EdgeDirection::In)
    }

    fn adjacent<R: WorthRelation, E: WorthEntity>(
        &mut self,
        id: EntityId,
        direction: EdgeDirection,
    ) -> Result<Vec<EntityRef<E>>, Unproduced> {
        let relation = R::RELATION;
        if relation.is_identifiable() {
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
    pub(super) fn output<W: WorthProducer, E: WorthEntity>(
        &mut self,
        id: EntityRef<E>,
    ) -> Result<Option<W::Output>, Unproduced> {
        self.layout(id)?;
        if self.inputs.outputs.get(W::NAME) != Some(&(E::ENTITY, std::any::TypeId::of::<W>())) {
            return Err(self.reads.borrow_mut().out_of_order());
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
}

fn entities<E: WorthEntity>(ids: Vec<EntityId>) -> Result<Vec<EntityRef<E>>, Unproduced> {
    ids.into_iter()
        .map(|id| EntityRef::new(id).map_err(refusal))
        .collect()
}
