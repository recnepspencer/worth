//! Typed complete sets, local to one callback invocation.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::Arc;

use worth_id::TableId;
use worth_query_decl::lowering::{
    Endpoint, Target, WorthEntity, WorthKey, WorthNameDiscriminator, WorthNameRole,
    WorthNamingScheme, WorthProducer,
};
use worth_query_decl::{
    __macro::PendingRow, __macro::PendingValue, lowering::Emits, lowering::EmittedEntity,
    lowering::NamingSchemeDecl, lowering::OwnerKeyed, lowering::SplitsWith, lowering::Targets,
    lowering::UnboundRelation,
};
use worth_relational::{DerivedReads, EmittedEndpoint, ProducerDefect};
use worth_value::RawBytes;

use super::{
    refusal::{codec, Engine},
    Evaluation, ProducerStop,
};

type ApplyName = Box<dyn FnOnce(&mut DerivedReads<'_, '_>, RawBytes) -> Engine<()>>;

/// Births use an authored occurrence. Split and merge inputs are keys of
/// rows of the same table that leave this producer's output in the commit:
/// first the subject's own row, else the only such row among the subjects
/// that share its disclosure owner. Only a merge that keeps its own row's
/// name reads that key from the row itself. Each side of one split may come
/// from a different subject, so a side's discriminator must differ from
/// them all.
pub struct NamePlan<E: EmittedEntity> {
    scheme: Option<NamingSchemeDecl>,
    apply: ApplyName,
    entity: PhantomData<fn() -> E>,
}

impl<E: EmittedEntity> NamePlan<E> {
    pub fn birth<S: WorthNamingScheme<Target = E>>(occurrence: &impl WorthKey) -> Self {
        Self::birth_with::<S>(occurrence, false)
    }

    /// A terminal birth qualified by disclosure scope. Use the
    /// same authored occurrence from the first birth onward. Retirement
    /// restores its holder, but a split or merge that consumed the name
    /// permanently advances this occurrence to a fresh root.
    pub fn renewable_birth<S: WorthNamingScheme<Target = E>>(occurrence: &impl WorthKey) -> Self {
        Self::birth_with::<S>(occurrence, true)
    }

    fn birth_with<S: WorthNamingScheme<Target = E>>(
        occurrence: &impl WorthKey,
        renewable: bool,
    ) -> Self {
        let mut origins = Vec::new();
        occurrence.visit_authored_origins(&mut |_, id| origins.push(id));
        let occurrence = occurrence.encode_key();
        Self::plan(Some(S::SCHEME), move |reads, key| {
            let table = E::ENTITY.table();
            let scheme = worth_id::name_id("scheme", S::SCHEME.name());
            for id in origins {
                reads.admit_origin(id)?;
            }
            let occurrence = occurrence.map_err(codec)?;
            if renewable {
                reads.emit_renewable_birth(table, key, scheme, occurrence)
            } else {
                reads.emit_birth(table, key, scheme, occurrence)
            }
        })
    }

    fn plan(
        scheme: Option<NamingSchemeDecl>,
        apply: impl FnOnce(&mut DerivedReads<'_, '_>, RawBytes) -> Engine<()> + 'static,
    ) -> Self {
        Self {
            scheme,
            apply: Box::new(apply),
            entity: PhantomData,
        }
    }

    /// Give every part its own typed discriminator under the same prior key.
    pub fn split<S, D>(parent: <E as EmittedEntity>::Key, role: S::Role, side: D) -> Self
    where
        S: SplitsWith<D, Target = E>,
        D: WorthNameDiscriminator<Role = S::Role> + 'static,
    {
        let parent = parent.encode_key();
        let rule = (worth_id::name_id("scheme", S::SCHEME.name()), role.tag());
        Self::plan(Some(S::SCHEME), move |reads, key| {
            let parent = parent.map_err(codec)?;
            reads.emit_split(E::ENTITY.table(), key, parent, rule, &side)
        })
    }

    /// Retire the current name while keeping the row and its links.
    /// Omitting a row retires its name automatically.
    pub fn retire() -> Self {
        Self::plan(None, |reads, key| {
            reads.emit_retirement(E::ENTITY.table(), key)
        })
    }

    pub fn merge(parents: &[<E as EmittedEntity>::Key]) -> Self {
        let keys = distinct(parents.iter().map(WorthKey::encode_key), 2);
        Self::plan(None, move |reads, key| {
            reads.emit_merge(E::ENTITY.table(), key, keys?)
        })
    }

    /// Merge the `absorbed` rows into the name `keeper` holds, which stays
    /// the same [`EntityName`](worth_relational::EntityName) while theirs retire into it.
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
    pub fn merge_keeping(
        keeper: <E as EmittedEntity>::Key,
        absorbed: &[<E as EmittedEntity>::Key],
    ) -> Self {
        Self::keeping(keeper, absorbed)
            .unwrap_or_else(|stop| Self::plan(None, move |_, _| Err(stop)))
    }

    // Slot declarations report bad donors immediately. Manual plans carry
    // the same refusal to application because construction is infallible.
    fn keeping(
        keeper: <E as EmittedEntity>::Key,
        absorbed: &[<E as EmittedEntity>::Key],
    ) -> Engine<Self> {
        let keeper = keeper.encode_key().map_err(codec)?;
        let keys = distinct(absorbed.iter().map(WorthKey::encode_key), 0)?;
        if keys.contains(&keeper) {
            return Err(ProducerDefect::InvalidEmission.into());
        }
        Ok(Self::plan(None, move |reads, key| {
            if keys.is_empty() && keeper == key {
                return Err(ProducerDefect::InvalidEmission.into());
            }
            reads.emit_merge_keeping(E::ENTITY.table(), key, keeper, keys)
        }))
    }
}

/// A transfer needs just the keeper. A fresh merge needs two inputs.
fn distinct(
    keys: impl Iterator<Item = Result<RawBytes, worth_query_decl::Error>>,
    minimum: usize,
) -> Engine<BTreeSet<RawBytes>> {
    let mut found = BTreeSet::new();
    for key in keys {
        if !found.insert(key.map_err(codec)?) {
            return Err(ProducerDefect::InvalidEmission.into());
        }
    }
    if found.len() < minimum {
        return Err(ProducerDefect::InvalidEmission.into());
    }
    Ok(found)
}

mod slot;
use slot::Donors;
pub use slot::Slot;

struct Image {
    lineage: Option<(u32, Rc<Cell<Donors>>)>,
    entity: &'static worth_query_decl::lowering::EntityDecl,
    slots: Vec<Option<PendingValue>>,
}

/// The current subject's rows, ordered by table and exact key.
pub struct RowSet<'a, W: WorthProducer> {
    admit: &'a dyn Fn(TableId, worth_id::EntityId) -> Engine<()>,
    owner: worth_id::EntityId,
    schemes: &'a crate::schema::Schemes,
    rows: BTreeMap<(TableId, RawBytes), Image>,
    batch: Arc<()>,
    links: Vec<(
        worth_query_decl::lowering::RelationDecl,
        EmittedEndpoint,
        EmittedEndpoint,
    )>,
    names: BTreeMap<(TableId, RawBytes), (Option<NamingSchemeDecl>, ApplyName)>,
    /// The first emission that failed. The callback cannot catch it.
    failed: Rc<Cell<Option<worth_relational::ProducerStop>>>,
    writer: PhantomData<fn() -> W>,
}

impl<'a, W: WorthProducer> RowSet<'a, W> {
    /// Address an owner-keyed output before its holder has been allocated.
    pub fn target<T: EmittedEntity<Reach = OwnerKeyed>>(
        &self,
        key: <T as EmittedEntity>::Key,
    ) -> Result<Target<T>, ProducerStop>
    where
        W: Targets<T>,
    {
        let answer = self.standing().and_then(|()| {
            if W::PRODUCER.rank().is_some()
                || !(W::PRODUCER.emitted().any(|e| e == T::ROW_NAME)
                    || W::PRODUCER.target_set().contains(&T::ENTITY))
            {
                return Err(ProducerDefect::Undeclared.into());
            }
            Ok(Target::__new(self.address::<T>(&key)?, self.batch.clone()))
        });
        self.keep(answer)
    }

    /// Add one complete pending row. Omitted rows leave this subject's set.
    pub fn put<N: PendingRow>(
        &mut self,
        key: <N::Entity as EmittedEntity>::Key,
        row: N,
    ) -> Result<Slot<N::Entity>, ProducerStop>
    where
        W: Emits<N::Entity>,
    {
        let answer = self.standing().and_then(|()| self.place(key, row));
        self.keep(answer)
    }

    pub fn link<R: UnboundRelation>(
        &mut self,
        a: Endpoint<R::From>,
        b: Endpoint<R::To>,
    ) -> Result<(), ProducerStop>
    where
        W: Emits<R>,
    {
        let ends = self.standing().and_then(|()| {
            emits::<W>(R::RELATION.name())?;
            Ok((self.endpoint(a.__value())?, self.endpoint(b.__value())?))
        });
        let (from, to) = self.keep(ends)?;
        self.links.push((R::RELATION, from, to));
        Ok(())
    }

    pub fn name<E: EmittedEntity>(
        &mut self,
        row: Slot<E>,
        plan: NamePlan<E>,
    ) -> Result<(), ProducerStop>
    where
        W: Emits<E>,
    {
        let answer = self.standing().and_then(|()| {
            if row.is_named() {
                return Err(ProducerDefect::InvalidEmission.into());
            }
            let key = row.address(&self.batch);
            let at = (
                E::ENTITY.table(),
                key.ok_or(ProducerDefect::InvalidEmission)?,
            );
            let named = (plan.scheme, plan.apply);
            if plan.scheme.is_some_and(|s| s.entity() != E::ROW_NAME)
                || self.names.insert(at, named).is_some()
            {
                return Err(ProducerDefect::InvalidEmission.into());
            }
            Ok(())
        });
        self.keep(answer)
    }

    fn standing(&self) -> Engine<()> {
        self.failed.get().map_or(Ok(()), Err)
    }

    fn keep<T>(&self, answer: Engine<T>) -> Result<T, ProducerStop> {
        answer.map_err(|stop| {
            let first = self.failed.get().unwrap_or(stop);
            self.failed.set(Some(first));
            ProducerStop(first)
        })
    }

    fn place<N: PendingRow>(
        &mut self,
        key: <N::Entity as EmittedEntity>::Key,
        row: N,
    ) -> Engine<Slot<N::Entity>> {
        let entity = &N::Entity::ENTITY;
        emits::<W>(entity.name())?;
        let address = self.address::<N::Entity>(&key)?;
        let slots = row.__slots(self.owner);
        let slots = slots.map_err(|_| ProducerDefect::InvalidEmission)?;
        let at = (entity.table(), address.clone());
        let scheme = N::Entity::NAMES;
        let lineage = self
            .schemes
            .get(scheme.name())
            .filter(|(_, decl)| *decl == scheme)
            .map(|(id, _)| (*id, Rc::new(Cell::new(Donors::Birth))));
        let slot = Slot::new(
            key,
            address,
            self.batch.clone(),
            lineage.clone(),
            self.failed.clone(),
        );
        if self
            .rows
            .insert(
                at,
                Image {
                    entity,
                    slots,
                    lineage,
                },
            )
            .is_some()
        {
            return Err(ProducerDefect::InvalidEmission.into());
        }
        Ok(slot)
    }

    fn address<E: EmittedEntity>(&self, key: &<E as EmittedEntity>::Key) -> Engine<RawBytes> {
        let mut admitted = Ok(());
        key.visit_authored_origins(&mut |table, id| {
            if admitted.is_ok() {
                admitted = (self.admit)(table, id);
            }
        });
        admitted?;
        Ok(key.encode_key().map_err(codec)?)
    }

    /// A slot or target of another callback, or an undeclared live row, is
    /// no endpoint of this set.
    fn endpoint(&self, e: PendingValue) -> Result<EmittedEndpoint, ProducerDefect> {
        let endpoint = match e {
            PendingValue::Requested(address) => {
                (address.__address(&self.batch)).map(|(_, key)| EmittedEndpoint::Keyed(key))
            }
            PendingValue::Local(address) => {
                (address.__address(&self.batch)).map(|(_, key)| EmittedEndpoint::Local(key))
            }
            PendingValue::Live(name, id) if W::PRODUCER.reads_row(name) => {
                Some(EmittedEndpoint::Live(id))
            }
            PendingValue::Live(..) | PendingValue::Field(_) => None,
        };
        endpoint.ok_or(ProducerDefect::InvalidEmission)
    }

    pub(super) fn new(
        owner: worth_id::EntityId,
        admit: &'a dyn Fn(TableId, worth_id::EntityId) -> Engine<()>,
        schemes: &'a crate::schema::Schemes,
    ) -> Self {
        Self {
            owner,
            schemes,
            admit,
            rows: BTreeMap::new(),
            links: Vec::new(),
            names: BTreeMap::new(),
            batch: Arc::new(()),
            failed: Rc::default(),
            writer: PhantomData,
        }
    }

    /// The stop of the first emission that failed, whatever the callback
    /// made of it.
    pub(super) fn failure(&self) -> Option<worth_relational::ProducerStop> {
        self.failed.get()
    }

    pub(super) fn finish(mut self, reads: &mut Evaluation<'_, '_, '_>) -> Engine<()> {
        let mut engine = reads.reads.borrow_mut();
        for ((table, key), image) in std::mem::take(&mut self.rows) {
            let Image {
                entity,
                slots,
                lineage,
            } = image;
            let layout = reads
                .inputs
                .emitted
                .get(&table)
                .ok_or(ProducerDefect::InvalidEmission)?;
            if slots.len() != layout.field_slots().len()
                || reads.inputs.declared.get(&table) != Some(entity)
            {
                return Err(ProducerDefect::InvalidEmission.into());
            }
            let mut fields = Vec::new();
            for ((slot, field), value) in layout.field_slots().zip(layout.fields()).zip(slots) {
                match value {
                    None if field.is_derived() => {}
                    Some(PendingValue::Field(value)) => {
                        let cell = value
                            .as_ref()
                            .map(|v| slot.cell(v))
                            .transpose()
                            .map_err(codec)?
                            .unwrap_or_default();
                        fields.push((slot.aspect(), cell));
                    }
                    Some(endpoint) => {
                        let relation = reads
                            .inputs
                            .emission_relations
                            .iter()
                            .find(|r| Some(r.name()) == field.linked_relation())
                            .ok_or(ProducerDefect::InvalidEmission)?;
                        let to = self.endpoint(endpoint)?;
                        self.links
                            .push((*relation, EmittedEndpoint::Local(key.clone()), to));
                    }
                    None => return Err(ProducerDefect::InvalidEmission.into()),
                }
            }
            if let Some((scheme, donors)) = lineage {
                engine.emit(table, key.clone(), fields)?;
                match donors.replace(Donors::Invalid) {
                    Donors::Birth => engine.emit_native_name(table, key, scheme)?,
                    Donors::Apply(apply) => apply(&mut engine, key)?,
                    Donors::Invalid => return Err(ProducerDefect::InvalidEmission.into()),
                }
            } else {
                engine.emit(table, key, fields)?;
            }
        }
        for (link, from, to) in self.links {
            if !reads.inputs.emission_relations.contains(&link) {
                return Err(ProducerDefect::InvalidEmission.into());
            }
            engine.emit_link(link.kind().get(), from, to)?;
        }
        for ((_, key), (scheme, apply)) in self.names {
            if scheme.is_some_and(|s| {
                reads
                    .inputs
                    .schemes
                    .get(s.name())
                    .is_none_or(|(_, decl)| *decl != s)
            }) {
                return Err(ProducerDefect::InvalidEmission.into());
            }
            apply(&mut engine, key)?;
        }
        Ok(())
    }
}

fn emits<W: WorthProducer>(target: &str) -> Result<(), ProducerDefect> {
    let declared = W::PRODUCER.emitted().any(|name| name == target);
    declared.then_some(()).ok_or(ProducerDefect::Undeclared)
}
