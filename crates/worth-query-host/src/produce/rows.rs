//! Typed complete sets, local to one callback invocation.

use std::collections::{BTreeMap, BTreeSet};
use std::marker::PhantomData;
use std::sync::Arc;

use worth_id::{EntityId, TableId};
use worth_query_decl::{
    Emits, EntityRef, NamedKind, NamingSchemeDecl, SplitsWith, WorthEntity, WorthNameDiscriminator,
    WorthNameRole, WorthNamingScheme, WorthProducer, WorthRelation,
};
use worth_relational::{DerivedReads, EmittedEndpoint, Unproduced};
use worth_value::{InlineBytes, Value};

use super::{refusal, ProducerReads};

/// A local row handle. The permanent entity id is assigned at settlement.
pub struct Slot<E: WorthEntity> {
    key: InlineBytes,
    batch: Arc<()>,
    entity: PhantomData<fn() -> E>,
}

impl<E: WorthEntity> Slot<E> {
    /// The exact local key supplied to the writer.
    pub fn key(&self) -> &[u8] {
        self.key.as_bytes()
    }
}

impl<E: WorthEntity> Clone for Slot<E> {
    fn clone(&self) -> Self {
        Self {
            key: self.key.clone(),
            batch: self.batch.clone(),
            entity: PhantomData,
        }
    }
}

/// Endpoints are local to this evaluation or tracked live rows.
pub enum Endpoint<E: WorthEntity> {
    Local(Slot<E>),
    Live(EntityRef<E>),
}

impl<E: WorthEntity> From<Slot<E>> for Endpoint<E> {
    fn from(slot: Slot<E>) -> Self {
        Self::Local(slot)
    }
}

impl<E: WorthEntity> From<EntityRef<E>> for Endpoint<E> {
    fn from(id: EntityRef<E>) -> Self {
        Self::Live(id)
    }
}

type ApplyName = Box<dyn FnOnce(&mut DerivedReads<'_, '_>, InlineBytes) -> Result<(), Unproduced>>;

/// Births use an authored occurrence. Split and merge inputs are keys of
/// rows of the same table that leave this producer's output in the commit:
/// first the subject's own row, else the only such row among the subjects
/// that share its disclosure owner. Only a merge that keeps its own row's
/// name reads that key from the row itself. Each side of one split may come
/// from a different subject, so a side's discriminator must differ from
/// them all.
pub struct NamePlan<E: WorthEntity> {
    scheme: Option<NamingSchemeDecl>,
    apply: ApplyName,
    entity: PhantomData<fn() -> E>,
}

impl<E: WorthEntity> NamePlan<E> {
    pub fn birth<S: WorthNamingScheme<Target = E>>(occurrence: &[u8]) -> Self {
        let occurrence = occurrence.to_vec();
        Self {
            scheme: Some(S::SCHEME),
            apply: Box::new(move |reads, key| {
                reads.emit_birth(
                    E::ENTITY.table(),
                    key,
                    worth_id::name_id("scheme", S::SCHEME.name()),
                    InlineBytes::try_new(occurrence).map_err(refusal)?,
                )
            }),
            entity: PhantomData,
        }
    }

    /// Give every part its own typed discriminator under the same prior key.
    pub fn split<S, D>(parent: &[u8], role: S::Role, side: D) -> Self
    where
        S: SplitsWith<D, Target = E>,
        D: WorthNameDiscriminator<Role = S::Role> + 'static,
    {
        let parent = parent.to_vec();
        let rule = (worth_id::name_id("scheme", S::SCHEME.name()), role.tag());
        Self {
            scheme: Some(S::SCHEME),
            apply: Box::new(move |reads, key| {
                reads.emit_split(
                    E::ENTITY.table(),
                    key,
                    InlineBytes::try_new(parent).map_err(refusal)?,
                    rule,
                    &side,
                )
            }),
            entity: PhantomData,
        }
    }

    /// Retire the current name while keeping the row and its links.
    /// Omitting a row retires its name automatically.
    pub fn retire() -> Self {
        Self {
            scheme: None,
            apply: Box::new(|reads, key| reads.emit_retirement(E::ENTITY.table(), key)),
            entity: PhantomData,
        }
    }

    pub fn merge(parents: &[&[u8]]) -> Self {
        let keys = parents
            .iter()
            .map(|k| InlineBytes::try_new(*k))
            .collect::<Result<BTreeSet<_>, _>>();
        let count = parents.len();
        Self {
            scheme: None,
            apply: Box::new(move |reads, key| {
                let keys = keys.map_err(refusal)?;
                if keys.len() != count || count < 2 {
                    return Err(Unproduced::refused("a merge needs distinct prior keys"));
                }
                reads.emit_merge(E::ENTITY.table(), key, keys)
            }),
            entity: PhantomData,
        }
    }

    /// Merge the `absorbed` rows into the name `keeper` holds, which stays
    /// the same [`EntityName`](crate::EntityName) while theirs retire into it.
    ///
    /// Under the row's own key `keeper` is the row itself, which stays.
    /// Otherwise `keeper` leaves with the others, and its name moves to this
    /// row, which must have none.
    ///
    /// A plan settles once. The row may state the same `keeper` and
    /// `absorbed` keys in every later commit, and absorbs nothing more,
    /// whatever leaves under those keys. Any other plan is a new merge: it
    /// names only rows that leave in its own commit, and only the row's own
    /// key can be its `keeper`. So is the same plan once the row has stood
    /// without it.
    pub fn merge_keeping(keeper: &[u8], absorbed: &[&[u8]]) -> Self {
        let keeper = InlineBytes::try_new(keeper);
        let keys = absorbed
            .iter()
            .map(|k| InlineBytes::try_new(*k))
            .collect::<Result<BTreeSet<_>, _>>();
        let count = absorbed.len();
        Self {
            scheme: None,
            apply: Box::new(move |reads, key| {
                let (keeper, keys) = (keeper.map_err(refusal)?, keys.map_err(refusal)?);
                if keys.len() != count || count == 0 || keys.contains(&keeper) {
                    return Err(Unproduced::refused("a merge needs distinct prior keys"));
                }
                reads.emit_merge_keeping(E::ENTITY.table(), key, keeper, keys)
            }),
            entity: PhantomData,
        }
    }
}

/// A producer supplies the entire set each time. Omissions retract rows.
// v2-guard: law-trait
pub trait Emit<W: WorthProducer> {
    fn put<E: WorthEntity>(&mut self, key: &[u8], row: E) -> Result<Slot<E>, Unproduced>
    where
        W: Emits<E>;
    fn link<R: WorthRelation>(
        &mut self,
        a: Endpoint<R::From>,
        b: Endpoint<R::To>,
    ) -> Result<(), Unproduced>
    where
        W: Emits<R>;
    fn name<E: WorthEntity>(&mut self, row: Slot<E>, plan: NamePlan<E>) -> Result<(), Unproduced>
    where
        W: Emits<E>;
}

struct Image {
    entity: &'static worth_query_decl::EntityDecl,
    slots: Vec<Option<Value>>,
    /// What a settled row was computed from beside its subject.
    witnesses: Option<BTreeSet<EntityId>>,
}

/// The current subject's rows, ordered by table and exact key.
pub struct RowSet<W: WorthProducer> {
    rows: BTreeMap<(TableId, InlineBytes), Image>,
    batch: Option<Arc<()>>,
    links: Vec<(
        worth_query_decl::RelationDecl,
        EmittedEndpoint,
        EmittedEndpoint,
    )>,
    names: BTreeMap<(TableId, InlineBytes), (Option<NamingSchemeDecl>, ApplyName)>,
    failed: bool,
    writer: PhantomData<fn() -> W>,
}

impl<W: WorthProducer> Emit<W> for RowSet<W> {
    fn put<E: WorthEntity>(&mut self, key: &[u8], row: E) -> Result<Slot<E>, Unproduced>
    where
        W: Emits<E>,
    {
        if self.failed {
            return Err(Unproduced::refused("a previous emission failed"));
        }
        self.failed = true;
        if !W::PRODUCER.emitted().any(|decl| decl == E::ROW_NAME) {
            return Err(Unproduced::refused("undeclared emitted table"));
        }
        let key = InlineBytes::try_new(key).map_err(refusal)?;
        let entry = self.rows.entry((E::ENTITY.table(), key.clone()));
        let std::collections::btree_map::Entry::Vacant(entry) = entry else {
            return Err(Unproduced::refused("duplicate emitted row key"));
        };
        entry.insert(Image {
            entity: &E::ENTITY,
            slots: row.into_slots().map_err(refusal)?,
            witnesses: None,
        });
        self.failed = false;
        Ok(Slot {
            key,
            batch: self.batch.get_or_insert_with(|| Arc::new(())).clone(),
            entity: PhantomData,
        })
    }

    fn link<R: WorthRelation>(
        &mut self,
        a: Endpoint<R::From>,
        b: Endpoint<R::To>,
    ) -> Result<(), Unproduced>
    where
        W: Emits<R>,
    {
        if self.failed {
            return Err(Unproduced::refused("a previous emission failed"));
        }
        self.failed = true;
        if !W::PRODUCER
            .emitted()
            .any(|target| target == R::RELATION.name())
        {
            return Err(Unproduced::refused("undeclared emitted relation"));
        }
        let from = self.endpoint(a)?;
        let to = self.endpoint(b)?;
        self.links.push((R::RELATION, from, to));
        self.failed = false;
        Ok(())
    }

    fn name<E: WorthEntity>(&mut self, row: Slot<E>, plan: NamePlan<E>) -> Result<(), Unproduced>
    where
        W: Emits<E>,
    {
        if self.failed
            || !self.owns(&row)
            || plan
                .scheme
                .is_some_and(|s| s.kind() != NamedKind::Entity(E::ROW_NAME))
            || self
                .names
                .insert((E::ENTITY.table(), row.key), (plan.scheme, plan.apply))
                .is_some()
        {
            self.failed = true;
            return Err(Unproduced::refused("invalid or duplicate emitted name"));
        }
        Ok(())
    }
}

/// The current subject's settled rows, each with what it was computed from.
/// They have no name and no link: either would tell of a row its reader may
/// not see.
#[doc(hidden)]
pub struct WitnessedRows<'a, W: WorthProducer>(pub(crate) &'a mut RowSet<W>);

impl<W: WorthProducer> WitnessedRows<'_, W> {
    /// Settles `row` for the readers of its subject and of every one of
    /// `witnesses`. Name each row that decided it or its existence. It is
    /// retracted once one of them is gone.
    pub fn put<E: WorthEntity>(
        &mut self,
        key: &[u8],
        row: E,
        witnesses: impl IntoIterator<Item = EntityId>,
    ) -> Result<(), Unproduced>
    where
        W: Emits<E>,
    {
        let slot = self.0.put(key, row)?;
        if let Some(image) = self.0.rows.get_mut(&(E::ENTITY.table(), slot.key)) {
            image.witnesses = Some(witnesses.into_iter().collect());
        }
        Ok(())
    }
}

impl<W: WorthProducer> RowSet<W> {
    fn owns<E: WorthEntity>(&self, slot: &Slot<E>) -> bool {
        self.batch
            .as_ref()
            .is_some_and(|b| Arc::ptr_eq(b, &slot.batch))
    }

    fn endpoint<E: WorthEntity>(&self, e: Endpoint<E>) -> Result<EmittedEndpoint, Unproduced> {
        match e {
            Endpoint::Local(s) if self.owns(&s) => Ok(EmittedEndpoint::Local(s.key)),
            Endpoint::Live(id) if W::PRODUCER.read_set().contains(&E::ROW_NAME) => {
                Ok(EmittedEndpoint::Live(id.id()))
            }
            Endpoint::Local(_) | Endpoint::Live(_) => Err(Unproduced::refused(
                "foreign slot or undeclared live endpoint",
            )),
        }
    }
    pub(super) fn new() -> Self {
        Self {
            rows: BTreeMap::new(),
            links: Vec::new(),
            names: BTreeMap::new(),
            batch: None,
            failed: false,
            writer: PhantomData,
        }
    }

    pub(super) fn finish(self, reads: &mut ProducerReads<'_, '_, '_>) -> Result<(), Unproduced> {
        if self.failed {
            return Err(Unproduced::refused("invalid emitted row set"));
        }
        for ((table, key), image) in self.rows {
            let Image {
                entity,
                slots,
                witnesses,
            } = image;
            let layout = reads
                .inputs
                .emitted
                .get(&table)
                .ok_or_else(|| Unproduced::refused("unknown emitted table"))?;
            if slots.len() != layout.slots.len()
                || reads.inputs.declared.get(&table) != Some(entity)
            {
                return Err(Unproduced::refused("wrong emitted row layout"));
            }
            let mut fields = Vec::new();
            for ((slot, field), value) in layout.slots.iter().zip(layout.fields).zip(slots) {
                if field.derivation().is_none() {
                    let cell = value
                        .as_ref()
                        .map(|v| slot.cell(v))
                        .transpose()
                        .map_err(refusal)?
                        .unwrap_or_default();
                    fields.push((slot.aspect, cell));
                }
            }
            match witnesses {
                Some(witnesses) => (reads.reads).emit_witnessed(table, key, fields, witnesses)?,
                None => reads.reads.emit(table, key, fields)?,
            }
        }
        for (link, from, to) in self.links {
            if !reads.inputs.relations.contains(&link) {
                return Err(Unproduced::refused("unknown emitted relation"));
            }
            reads.reads.emit_link(link.kind().get(), from, to)?;
        }
        for ((_, key), (scheme, apply)) in self.names {
            if scheme.is_some_and(|s| !reads.inputs.naming.contains(&s)) {
                return Err(Unproduced::refused("unknown naming scheme"));
            }
            apply(reads.reads, key)?;
        }
        Ok(())
    }
}
