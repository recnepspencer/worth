//! Reads inside an attempt: a row as this attempt's own writes leave it,
//! field by field, and a declared query's page as the head the attempt
//! began on holds it. Which fields the writer may read is judged on the head
//! the attempt began on (a row it created here it wrote itself): a field
//! the writer may not observe refuses ([`Error::Withheld`]), and a row it
//! may not see answers as absent, never told apart. A derived field reads
//! as its formula evaluates over the cells it names as the attempt leaves
//! them, each read as the writer may read it.

use worth_authz::{Ability, DisclosedOptional, GrantTarget};
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_query_decl::{
    lowering::FormulaRead, Declares, Entity, EntityRef, FieldRef, FieldType, GroupKey, GroupRef,
    Query, Reduction, WorthEntity, WorthQuery, WorthReduction,
};
use worth_relational::{FieldReader, Reader};
use worth_value::Value;

use super::Draft;
use crate::home::Pinned;
use crate::home::{Core, Fenced};
use crate::query::{self, PageRead, QueryCall, QueryPage, Window};
use crate::Error;
use worth_query_settle::{evaluate, EntityLayout};

/// Exact signed aggregate of the admitted group after this draft's edits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SignedTotal {
    count: u64,
    sum: i128,
}

impl SignedTotal {
    pub fn count(&self) -> u64 {
        self.count
    }
    pub fn sum(&self) -> i128 {
        self.sum
    }
}

impl<P, A> Draft<'_, P, A> {
    /// Look up a class child in this transaction, tracking the selected row.
    pub fn get_child<E: worth_query_decl::lowering::ClassChild>(
        &mut self,
        owner: EntityRef<E::Owner>,
        key: &[u8],
    ) -> Result<Option<EntityRef<E>>, Error>
    where
        P: Declares<Entity, E>,
    {
        let id = EntityRef::new(worth_relational::class_child_id(
            E::ENTITY.table(),
            owner.id(),
            key,
        ))?;
        Ok(self.get_row::<E>(id)?.map(|_| id))
    }

    /// Row `id` as this attempt leaves it, or `None` when it is absent or
    /// invisible; refused when a field it holds is withheld from the writer.
    #[inline]
    pub fn get_row<E: WorthEntity>(&mut self, id: EntityRef<E>) -> Result<Option<E>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner.get_row::<E>(id)
    }

    /// Row `id` as this attempt leaves it; refused as
    /// [`Error::NotFound`] when absent or invisible.
    #[inline]
    pub fn row<E: WorthEntity>(&mut self, id: EntityRef<E>) -> Result<E, Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner.row::<E>(id)
    }

    /// Field `field` of row `id` as this attempt leaves it: one aspect read;
    /// `None` when the field holds nothing; refused when the row is absent
    /// or the field is withheld from the writer.
    #[inline]
    pub fn read_field<E: WorthEntity, T: FieldType, const I: u16>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, T, I>,
    ) -> Result<Option<T>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner.fields()?.field::<E, T, I>(id, field)
    }

    /// Exact count and signed sum after the writes staged so far. A
    /// publication (including a home effect) revalidates the base predicate.
    #[inline]
    pub fn staged_total<R: WorthReduction>(
        &mut self,
        at: &GroupRef<R::Group>,
    ) -> Result<SignedTotal, Error>
    where
        P: Declares<Reduction, R>,
    {
        let owner = at.owner().id();
        if !self.inner.log.fields.created.contains(&owner) {
            self.inner.view.exists(owner)?;
        }
        let (_, aspect) = self.inner.core.reduction_slot::<R>()?;
        let (count, sum) = self
            .inner
            .tx
            .group_total(aspect, owner, &at.key().values()?)?;
        Ok(SignedTotal { count, sum })
    }

    /// The first page of declared query `query`, run as
    /// [`crate::SnapshotRead::query`](crate::SnapshotRead::query) runs it on
    /// the head this attempt began on, disclosed to the writer under the
    /// authority the attempt began with and the query's own: what a
    /// scheduled handler finds its rows by. The attempt's own writes are
    /// not among its rows. Refused unless the writer may enter the branch.
    /// That right joins the attempt's read set with what decided the page:
    /// the part of an index it was read through, up to its last row, with
    /// the fields read of each row there, or every row of the entity when
    /// no index answers the call; and every fact deciding whether the
    /// writer sees each. A commit that changes any of them since refuses
    /// this attempt at the fence instead of letting it rebase.
    #[inline]
    pub fn query<Q: WorthQuery>(&mut self, query: Q) -> Result<QueryPage<Q::From>, Error>
    where
        P: Declares<Query, Q>,
    {
        self.inner.query::<Q>(query)
    }
}

impl crate::write::DraftCore<'_> {
    pub(super) fn get_row<E: WorthEntity>(&mut self, id: EntityRef<E>) -> Result<Option<E>, Error> {
        let fields: Vec<usize> = (0..E::FIELDS.len()).collect();
        let Some(slots) = self
            .fields()?
            .read_slots((E::ENTITY.table(), id.id()), &fields)?
        else {
            return Ok(None);
        };
        Ok(Some(E::from_slots(&slots)?))
    }

    pub(super) fn row<E: WorthEntity>(&mut self, id: EntityRef<E>) -> Result<E, Error> {
        self.get_row(id)?.ok_or(Error::not_found_entity(id.id()))
    }

    pub(super) fn fields(&mut self) -> Result<Fields<'_>, Error> {
        Ok(Fields {
            tx: self.tx.field_reader()?,
            core: self.core,
        })
    }

    pub(super) fn query<Q: WorthQuery>(&mut self, query: Q) -> Result<QueryPage<Q::From>, Error> {
        // Admitted first: a query refused here records no read, so an
        // action that catches the refusal fences nothing it did not read.
        let call = QueryCall::of(self.core, query, Window::First)?;
        let audience = self.view.audience();
        // Reading the branch's grants for this fences them all, the
        // query's own branch right among them.
        if !self.tx.allows_on_branch(Ability::Enter)? {
            return Err(worth_authz::Error::MissingRight {
                principal: audience.principal(),
                ability: Ability::Enter,
                target: GrantTarget::Branch(self.view.branch()),
            }
            .into());
        }
        let reader = Reader::new(audience.principal()).for_purpose(audience.purpose());
        let fenced = Fenced {
            posture: self.view.posture()?.into(),
            view: self.view.revision(self.view.commit())?,
        };
        let pinned = Pinned::in_attempt(self.core.clone(), fenced, reader);
        let answer = query::run_reading(&pinned, call);
        // A refusal met while reading rows tells of rows, too.
        match &answer {
            Ok((_, (read, aspects))) => self.record_page(Q::From::ENTITY.table(), read, aspects)?,
            Err(_) => self.tx.read_table(Q::From::ENTITY.table())?,
        }
        answer.map(|(page, _)| page)
    }

    /// Joins what decided a page to the attempt's read set.
    fn record_page(
        &mut self,
        table: TableId,
        read: &PageRead,
        aspects: &[SchemaAspectId],
    ) -> Result<(), Error> {
        let mut reader = self.tx.field_reader()?;
        let rows = match read {
            PageRead::Table => return Ok(self.tx.read_table(table)?),
            PageRead::Listed(index, ranges) => {
                let mut rows = Vec::new();
                for range in ranges {
                    rows.extend(reader.list(*index, range.clone())?);
                }
                rows
            }
            PageRead::Answered(index, query) => reader.probe(*index, query.clone(), None)?,
        };
        Ok(reader.observe(&rows, aspects)?)
    }
}

/// Both ordinary and ordered reads use this decoder, including every
/// recursive read of a derived field.
pub(super) struct Fields<'a> {
    pub(super) tx: FieldReader<'a>,
    pub(super) core: &'a Core,
}

impl Fields<'_> {
    pub(super) fn field<E: WorthEntity, T: FieldType, const I: u16>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, T, I>,
    ) -> Result<Option<T>, Error> {
        let slots = self.read_slots((E::ENTITY.table(), id.id()), &[field.index()])?;
        let slot = slots.ok_or(Error::not_found_entity(id.id()))?;
        let value = slot.into_iter().next().flatten();
        Ok(value.map(|value| T::from_value(&value)).transpose()?)
    }

    /// The slots of `fields` of row `id` of `table`, in order, each
    /// field's disclosure judged before its cell is read.
    pub(super) fn read_slots(
        &mut self,
        (table, id): (TableId, EntityId),
        fields: &[usize],
    ) -> Result<Option<Vec<Option<Value>>>, Error> {
        let Some(slots) = self.verdicts((table, id), fields)? else {
            return Ok(None);
        };
        let layout = self.core.lowered.layout(table)?;
        let mut values = Vec::with_capacity(fields.len());
        for (&field, verdict) in fields.iter().zip(slots) {
            if !verdict.influence_bit() {
                return Err(worth_query_runtime::error_from_inner(
                    worth_query_runtime::ErrorInner::Withheld {
                        field: layout
                            .fields()
                            .get(field)
                            .map_or(layout.name(), |decl| decl.name()),
                    },
                ));
            }
            values.push(verdict.present());
        }
        Ok(Some(values))
    }

    pub(super) fn verdicts(
        &mut self,
        (table, id): (TableId, EntityId),
        fields: &[usize],
    ) -> Result<Option<Vec<DisclosedOptional<Value>>>, Error> {
        let layout = self.core.lowered.layout(table)?;
        let aspects = fields
            .iter()
            .map(|field| layout.aspect_of(*field))
            .collect::<Result<Vec<_>, _>>()?;
        let Some(allowed) = self.tx.disclosed_aspects(id, &aspects)? else {
            return Ok(None);
        };
        let mut slots = Vec::with_capacity(fields.len());
        for ((field, aspect), visible) in fields.iter().zip(aspects).zip(allowed) {
            if !visible {
                slots.push(DisclosedOptional::Withheld);
                continue;
            }
            if let Some(formula) = layout.derivation(field) {
                let value = match evaluate(formula, |read| self.operand((layout, id), read)) {
                    Err(ref e) if e.withheld_field().is_some() => {
                        slots.push(DisclosedOptional::Withheld);
                        continue;
                    }
                    other => other?,
                };
                slots.push(DisclosedOptional::Present(value.map_err(|cause| {
                    worth_query_runtime::error_from_inner(
                        worth_query_runtime::ErrorInner::DerivedField {
                            row: layout.name(),
                            field: layout.fields().get(*field).map_or("", |f| f.name()),
                            cause,
                        },
                    )
                })?));
                continue;
            }
            let cell = self.tx.get(id, aspect)?.unwrap_or_default();
            let slot = layout.slot(*field)?.value(&cell)?;
            slots.push(slot.map_or(DisclosedOptional::Absent, DisclosedOptional::Present));
        }
        Ok(Some(slots))
    }

    /// Operand `read` of a derived field of row `id`: a field of the row,
    /// or of the owner it is disclosed with, read as above.
    fn operand(
        &mut self,
        (layout, id): (&EntityLayout, EntityId),
        read: FormulaRead,
    ) -> Result<Option<Value>, Error> {
        let one = |slots: Option<Vec<Option<Value>>>| slots.into_iter().flatten().next().flatten();
        let (row, field) = match (read, layout.class_parent()) {
            (FormulaRead::Own(field), _) => ((layout.table(), id), field),
            (FormulaRead::Owner(field), Some((via, owner))) => {
                match one(self.read_slots((layout.table(), id), &[via])?) {
                    Some(Value::Entity(row)) => ((owner, row), field),
                    _ => return Ok(None),
                }
            }
            (FormulaRead::Owner(_), _) => return Ok(None),
        };
        Ok(one(self.read_slots(row, &[field])?))
    }
}
