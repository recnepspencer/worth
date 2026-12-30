//! Typed complete sets, local to one callback invocation.

use std::collections::{BTreeMap, BTreeSet};
use std::marker::PhantomData;
use std::sync::Arc;

use worth_id::TableId;
use worth_query_decl::{
    Emits, EmittedEntity, NamingSchemeDecl, OwnerKeyed, PendingRow, PendingValue, SplitsWith,
    Targets, UnboundRelation, WorthEntity, WorthKey, WorthNameDiscriminator, WorthNameRole,
    WorthNamingScheme, WorthProducer,
};
pub use worth_query_decl::{Endpoint, Slot, Target};
use worth_relational::{DerivedReads, EmittedEndpoint, Unproduced};
use worth_value::InlineBytes;

use super::{refusal, ProducerReads};

type ApplyName = Box<dyn FnOnce(&mut DerivedReads<'_, '_>, InlineBytes) -> Result<(), Unproduced>>;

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
            let occurrence = occurrence.map_err(refusal)?;
            if renewable {
                reads.emit_renewable_birth(table, key, scheme, occurrence)
            } else {
                reads.emit_birth(table, key, scheme, occurrence)
            }
        })
    }

    fn plan(
        scheme: Option<NamingSchemeDecl>,
        apply: impl FnOnce(&mut DerivedReads<'_, '_>, InlineBytes) -> Result<(), Unproduced> + 'static,
    ) -> Self {
        Self {
            scheme,
            apply: Box::new(apply),
            entity: PhantomData,
        }
    }

    /// Give every part its own typed discriminator under the same prior key.
    pub fn split<S, D>(parent: E::Key, role: S::Role, side: D) -> Self
    where
        S: SplitsWith<D, Target = E>,
        D: WorthNameDiscriminator<Role = S::Role> + 'static,
    {
        let parent = parent.encode_key();
        let rule = (worth_id::name_id("scheme", S::SCHEME.name()), role.tag());
        Self::plan(Some(S::SCHEME), move |reads, key| {
            let parent = parent.map_err(refusal)?;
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

    pub fn merge(parents: &[E::Key]) -> Self {
        let keys = distinct(parents, 2);
        Self::plan(None, move |reads, key| {
            reads.emit_merge(E::ENTITY.table(), key, keys?)
        })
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
    pub fn merge_keeping(keeper: E::Key, absorbed: &[E::Key]) -> Self {
        let keys = distinct(&[std::slice::from_ref(&keeper), absorbed].concat(), 1);
        let keeper = keeper.encode_key();
        Self::plan(None, move |reads, key| {
            let (keeper, mut keys) = (keeper.map_err(refusal)?, keys?);
            keys.remove(&keeper);
            if keys.is_empty() && keeper == key {
                return Err(Unproduced::refused("a merge needs distinct prior keys"));
            }
            reads.emit_merge_keeping(E::ENTITY.table(), key, keeper, keys)
        })
    }
}

/// A transfer needs just the keeper. A fresh merge needs two inputs.
fn distinct(keys: &[impl WorthKey], minimum: usize) -> Result<BTreeSet<InlineBytes>, Unproduced> {
    let found: Result<BTreeSet<_>, _> = keys.iter().map(WorthKey::encode_key).collect();
    let found = found.map_err(refusal)?;
    if found.len() != keys.len() || found.len() < minimum {
        return Err(Unproduced::refused("a merge needs distinct prior keys"));
    }
    Ok(found)
}

struct Image {
    entity: &'static worth_query_decl::EntityDecl,
    slots: Vec<Option<PendingValue>>,
}

/// The current subject's rows, ordered by table and exact key.
pub struct RowSet<'a, W: WorthProducer> {
    admit: &'a dyn Fn(TableId, worth_id::EntityId) -> Result<(), Unproduced>,
    owner: worth_id::EntityId,
    rows: BTreeMap<(TableId, InlineBytes), Image>,
    batch: Arc<()>,
    links: Vec<(
        worth_query_decl::RelationDecl,
        EmittedEndpoint,
        EmittedEndpoint,
    )>,
    names: BTreeMap<(TableId, InlineBytes), (Option<NamingSchemeDecl>, ApplyName)>,
    failed: std::cell::Cell<bool>,
    writer: PhantomData<fn() -> W>,
}

impl<'a, W: WorthProducer> RowSet<'a, W> {
    fn address<E: EmittedEntity>(&self, key: &E::Key) -> Result<InlineBytes, Unproduced> {
        self.begin(E::ROW_NAME, "undeclared emitted table")?;
        let mut admitted = Ok(());
        key.visit_authored_origins(&mut |table, id| {
            if admitted.is_ok() {
                admitted = (self.admit)(table, id);
            }
        });
        admitted?;
        key.encode_key().map_err(refusal)
    }

    /// Address an owner-keyed output before its holder has been allocated.
    pub fn target<T: EmittedEntity<Reach = OwnerKeyed>>(
        &self,
        key: T::Key,
    ) -> Result<Target<T>, Unproduced>
    where
        W: Targets<T>,
    {
        let key = self.address::<T>(&key)?;
        self.failed.set(false);
        Ok(Target::__new(key, self.batch.clone()))
    }

    /// Add one complete pending row. Omitted rows leave this subject's set.
    pub fn put<N: PendingRow>(
        &mut self,
        key: <N::Entity as EmittedEntity>::Key,
        row: N,
    ) -> Result<Slot<N::Entity>, Unproduced>
    where
        W: Emits<N::Entity>,
    {
        let address = self.address::<N::Entity>(&key)?;
        let entity = &N::Entity::ENTITY;
        let slots = row.__slots(self.owner).map_err(refusal)?;
        let at = (entity.table(), address.clone());
        if self.rows.insert(at, Image { entity, slots }).is_some() {
            return Err(Unproduced::refused(format!(
                "{}: duplicate emitted row key for {}",
                W::NAME,
                entity.name()
            )));
        }
        self.failed.set(false);
        Ok(Slot::__new(key, Target::__new(address, self.batch.clone())))
    }

    pub fn link<R: UnboundRelation>(
        &mut self,
        a: Endpoint<R::From>,
        b: Endpoint<R::To>,
    ) -> Result<(), Unproduced>
    where
        W: Emits<R>,
    {
        self.begin(R::RELATION.name(), "undeclared emitted relation")?;
        let from = self.endpoint(a.__value())?;
        let to = self.endpoint(b.__value())?;
        self.links.push((R::RELATION, from, to));
        self.failed.set(false);
        Ok(())
    }

    pub fn name<E: EmittedEntity>(
        &mut self,
        row: Slot<E>,
        plan: NamePlan<E>,
    ) -> Result<(), Unproduced>
    where
        W: Emits<E>,
    {
        if self.failed.replace(true)
            || plan.scheme.is_some_and(|s| s.entity() != E::ROW_NAME)
            || self
                .names
                .insert(
                    (
                        E::ENTITY.table(),
                        row.__address(&self.batch)
                            .ok_or_else(|| Unproduced::refused("foreign slot"))?,
                    ),
                    (plan.scheme, plan.apply),
                )
                .is_some()
        {
            self.failed.set(true);
            return Err(Unproduced::refused("invalid or duplicate emitted name"));
        }
        self.failed.set(false);
        Ok(())
    }
    /// The set stays failed unless the emission of `target` completes.
    fn begin(&self, target: &str, undeclared: &'static str) -> Result<(), Unproduced> {
        if self.failed.replace(true) {
            return Err(Unproduced::refused("a previous emission failed"));
        }
        if !W::PRODUCER.emitted().any(|decl| decl == target) {
            return Err(Unproduced::refused(undeclared));
        }
        Ok(())
    }

    fn endpoint(&self, e: PendingValue) -> Result<EmittedEndpoint, Unproduced> {
        match e {
            PendingValue::Local(address) => address
                .__address(&self.batch)
                .map(|(_, key)| EmittedEndpoint::Local(key))
                .ok_or_else(|| Unproduced::refused("foreign slot")),
            PendingValue::Live(name, id) if W::PRODUCER.read_set().contains(&name) => {
                Ok(EmittedEndpoint::Live(id))
            }
            PendingValue::Live(..) | PendingValue::Field(_) => Err(Unproduced::refused(
                "foreign slot or undeclared live endpoint",
            )),
        }
    }
    pub(super) fn new(
        owner: worth_id::EntityId,
        admit: &'a dyn Fn(TableId, worth_id::EntityId) -> Result<(), Unproduced>,
    ) -> Self {
        Self {
            owner,
            admit,
            rows: BTreeMap::new(),
            links: Vec::new(),
            names: BTreeMap::new(),
            batch: Arc::new(()),
            failed: std::cell::Cell::new(false),
            writer: PhantomData,
        }
    }

    pub(super) fn finish(
        mut self,
        reads: &mut ProducerReads<'_, '_, '_>,
    ) -> Result<(), Unproduced> {
        if self.failed.get() {
            return Err(Unproduced::refused("invalid emitted row set"));
        }
        for image in self.rows.values() {
            for (field, value) in image.entity.field_decls().iter().zip(&image.slots) {
                if let Some(PendingValue::Local(address)) = value
                    && !address
                        .__address(&self.batch)
                        .is_some_and(|at| self.rows.contains_key(&at))
                {
                    return Err(Unproduced::refused(format!(
                        "{}: missing emitted endpoint for {}.{}",
                        W::NAME,
                        image.entity.name(),
                        field.name()
                    )));
                }
            }
        }
        let mut engine = reads.reads.borrow_mut();
        for ((table, key), image) in std::mem::take(&mut self.rows) {
            let Image { entity, slots } = image;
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
                match value {
                    None if field.is_derived() => {}
                    Some(PendingValue::Field(value)) => {
                        let cell = value
                            .as_ref()
                            .map(|v| slot.cell(v))
                            .transpose()
                            .map_err(refusal)?
                            .unwrap_or_default();
                        fields.push((slot.aspect, cell));
                    }
                    Some(endpoint) => {
                        let relation = reads
                            .inputs
                            .relations
                            .iter()
                            .find(|r| Some(r.name()) == field.linked_relation())
                            .ok_or_else(|| Unproduced::refused("unknown bound relation"))?;
                        let to = self.endpoint(endpoint)?;
                        self.links
                            .push((*relation, EmittedEndpoint::Local(key.clone()), to));
                    }
                    None => return Err(Unproduced::refused("missing emitted field")),
                }
            }
            engine.emit(table, key, fields)?;
        }
        for (link, from, to) in self.links {
            if !reads.inputs.relations.contains(&link) {
                return Err(Unproduced::refused("unknown emitted relation"));
            }
            engine.emit_link(link.kind().get(), from, to)?;
        }
        for ((_, key), (scheme, apply)) in self.names {
            if scheme.is_some_and(|s| !reads.inputs.naming.contains(&s)) {
                return Err(Unproduced::refused("unknown naming scheme"));
            }
            apply(&mut engine, key)?;
        }
        Ok(())
    }
}
