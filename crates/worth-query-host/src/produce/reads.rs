//! What a tier-one producer reads through: fields, edges and outputs, each read
//! tracked by the spine as the exact `(row, field aspect)` dependency it
//! creates, so a commit re-evaluates only the outputs whose reads it
//! touched. The output is an aspect of the subject row and is disclosed
//! with it, so it may derive only from what every viewer of the subject
//! sees: the subject's own fields and those of rows disclosed with the
//! same owner (`#[worth(disclosed_with = ...)]`), of entities its
//! `reads(...)` declares. A read of another row of an entity in no
//! co-disclosure class refuses the commit; the spine reads a class row of
//! another owner as absent, which a required field refuses.

use std::collections::BTreeMap;

use worth_id::{EntityId, TableId};
use worth_query_decl::{
    decode_atomic, BlobSlot, EntityDecl, EntityRef, FieldRef, FieldType, IndexDecl, RelationDecl,
    WorthEntity, WorthProducer, WorthRelation,
};
use worth_relational::{DerivedOutput, DerivedReads, Unproduced, WalkDirection};

use crate::schema::EntityLayout;

pub(super) struct Inputs {
    /// The exact declaration of the producer's subject entity.
    pub(super) subject: EntityDecl,
    /// The program's own declaration of every entity the producer reads
    /// or emits: a row type is admitted only if it is exactly this one,
    /// never a same-named twin sharing its table.
    pub(super) declared: BTreeMap<TableId, EntityDecl>,
    pub(super) naming: &'static [worth_query_decl::NamingSchemeDecl],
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
    producer: &'static str,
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
    fn declares<E: WorthEntity>(&self) -> bool {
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

    /// Probe a declared child index within this subject's disclosure owner.
    /// A ranked reader sees earlier stages through its own rank, and its own
    /// stage only for strictly lower ranks. Interval and spatial hits sort by
    /// rank then id. Ties at the nearest key sort by id.
    /// Even an empty answer tracks its extent or nearest-neighbor gap.
    pub fn probe_owned<I: worth_query_decl::WorthIndex>(
        &mut self,
        owner: EntityRef<impl WorthEntity>,
        probe: &worth_query_decl::IndexProbe,
    ) -> Result<Vec<EntityRef<I::On>>, Unproduced>
    where
        I::On: WorthEntity,
    {
        let predicate = self.predicate::<I>(probe)?;
        self.reads
            .probe_owned(owner.id(), predicate.aspect, predicate.query)?
            .into_iter()
            .map(|id| EntityRef::new(id).map_err(refusal))
            .collect()
    }

    /// Probe the same disclosure partition strictly below this rank.
    /// All ranked stages of earlier subjects are visible, even stages
    /// that would run later on the current subject. With stage footprints,
    /// cover such dependencies in the authored root footprint.
    pub fn probe_earlier<I: worth_query_decl::WorthIndex>(
        &mut self,
        owner: EntityRef<impl WorthEntity>,
        probe: &worth_query_decl::IndexProbe,
    ) -> Result<Vec<EntityRef<I::On>>, Unproduced>
    where
        I::On: WorthEntity,
    {
        let predicate = self.predicate::<I>(probe)?;
        self.reads
            .probe_earlier(owner.id(), predicate.aspect, predicate.query)?
            .into_iter()
            .map(|id| EntityRef::new(id).map_err(refusal))
            .collect()
    }

    /// The first visible row of an ordered predecessor or successor probe.
    /// Returns the lowest entity ID at the nearest visible key in either
    /// direction, without collecting the other ties. An empty gap is tracked
    /// too. Other probe kinds are refused.
    pub fn probe_owned_first<I: worth_query_decl::WorthIndex>(
        &mut self,
        owner: EntityRef<impl WorthEntity>,
        probe: &worth_query_decl::IndexProbe,
    ) -> Result<Option<EntityRef<I::On>>, Unproduced>
    where
        I::On: WorthEntity,
    {
        let predicate = self.predicate::<I>(probe)?;
        self.reads
            .probe_owned_first(owner.id(), predicate.aspect, predicate.query)?
            .map(|id| EntityRef::new(id).map_err(refusal))
            .transpose()
    }

    fn predicate<I: worth_query_decl::WorthIndex>(
        &self,
        probe: &worth_query_decl::IndexProbe,
    ) -> Result<crate::schema::Predicate, Unproduced>
    where
        I::On: WorthEntity,
    {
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
        match self.reads.produced(id.id(), aspect)? {
            None | Some(DerivedOutput::Absent) => Ok(None),
            Some(DerivedOutput::Blob(bytes)) => {
                worth_value::decode_admitted(bytes, worth_value::DecodeBudget::STORED)
                    .map(Some)
                    .map_err(refusal)
            }
            Some(DerivedOutput::Inline(fields)) => match fields.as_slice() {
                [value] => decode_atomic(value).map(Some).map_err(refusal),
                _ => Err(Unproduced::refused("invalid required output")),
            },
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

    /// The content of blob field `field` of the emitted row `id`, as the
    /// producer that emitted it attached it with
    /// [`Emit::attach_blob`](super::Emit::attach_blob), or `None` when the
    /// row or its blob is absent. It is read and tracked as
    /// [`field`](Self::field) reads the field, and also re-evaluates when
    /// the emitting producer's set changes. A blob no producer attached,
    /// such as an upload or a copied reference, refuses.
    pub fn blob<E: WorthEntity, F: BlobSlot, const I: u16>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, F, I>,
    ) -> Result<Option<F::Content>, Unproduced> {
        let layout = self.layout(id)?;
        let slot = layout.slots.get(field.index()).ok_or_else(|| {
            Unproduced::refused(format!("`{}` has no field {}", E::ROW_NAME, field.name()))
        })?;
        let Some(content) = self.reads.blob(id.id(), slot.aspect)? else {
            return Ok(None);
        };
        worth_value::decode_admitted(content.as_bytes(), worth_value::DecodeBudget::STORED)
            .map(Some)
            .map_err(refusal)
    }
}

fn refusal(error: impl std::fmt::Display) -> Unproduced {
    Unproduced::refused(error.to_string())
}
