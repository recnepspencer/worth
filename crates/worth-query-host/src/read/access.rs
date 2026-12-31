//! The typed reads of a pinned snapshot (DX-027): each answered from the
//! one immutable commit it pinned and disclosed to one principal.

use worth_authz::DisclosedField;
use worth_id::{EntityId, Stamp};
use worth_query_decl::lowering::{
    decode_atomic, AllOpen, CheckVerdict, PersistentNameId, RawIndexProbe, SplitsWith, WorthAspect,
    WorthCheck, WorthEntity, WorthIndex, WorthNameDiscriminator, WorthNameRole, WorthProducer,
    WorthQuery,
};
use worth_query_decl::EntityRef;
use worth_relational::{EntityName, NameSelection, ResolvedName};

use crate::disclose::{self, disclose_rows, record_slots, DisclosedEntity};
use crate::query::{self, QueryCall, QueryPage, Ranked, Window};
use crate::{Error, Interruption};

impl crate::read::PinnedCore {
    pub(super) fn get_row<E: AllOpen>(&self, id: EntityRef<E>) -> Result<Option<E>, Error> {
        self.with_row(id, |row| row.map(|row| row.decode()).transpose())
    }

    pub(super) fn row<E: AllOpen>(&self, id: EntityRef<E>) -> Result<E, Error> {
        self.get_row(id)?.ok_or(Error::not_found_entity(id.id()))
    }

    pub(crate) fn view<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<E::View, Error> {
        self.get_view(id)?.ok_or(Error::not_found_entity(id.id()))
    }

    pub(crate) fn get_view<E: WorthEntity>(
        &self,
        id: EntityRef<E>,
    ) -> Result<Option<E::View>, Error> {
        self.with_row(id, |row| row.map(|r| r.view()).transpose())
    }

    pub(crate) fn with_row<E: WorthEntity, T>(
        &self,
        id: EntityRef<E>,
        mut read: impl FnMut(Option<DisclosedEntity<E>>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let pinned = self.pinned()?;
        let layout = pinned.core.lowered.layout(E::ENTITY.table())?;
        pinned.read(|view| {
            read(
                disclose_rows(view, layout, &[id.id()])?
                    .pop()
                    .map(|(row, slots)| DisclosedEntity::new(row.entity(), slots)),
            )
        })
    }

    pub(crate) fn exists<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<bool, Error> {
        self.pinned()?.read(|view| Ok(view.exists(id.id())?))
    }

    pub(super) fn stamp<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<Option<Stamp>, Error> {
        self.pinned()?.read(|view| Ok(view.stamp(id.id())?))
    }

    pub(super) fn aspect<R: WorthAspect>(
        &self,
        entity: EntityRef<R::Of>,
    ) -> Result<Option<DisclosedEntity<R>>, Error> {
        let pinned = self.pinned()?;
        pinned.read(|view| {
            if !view.exists(entity.id())? {
                return Err(Error::not_found_entity(entity.id()));
            }
            let aspect = pinned.core.lowered.aspect(R::ROW_NAME)?;
            Ok(view
                .get(entity.id(), aspect.aspect())?
                .map(|row| DisclosedEntity::new(entity.id(), record_slots(aspect.fields(), &row))))
        })
    }

    pub(super) fn component_of<C: worth_query_decl::lowering::WorthComponents>(
        &self,
        member: EntityRef<C::Member>,
    ) -> Result<Option<worth_query_decl::lowering::ComponentRef<C>>, Error> {
        let pinned = self.pinned()?;
        let table = *pinned
            .core
            .lowered
            .group_table(&std::any::TypeId::of::<C>())
            .ok_or(worth_query_runtime::error_from_inner(
                worth_query_runtime::ErrorInner::Undeclared { name: C::NAME },
            ))?;
        pinned.read(|view| {
            view.component_of(table, member.id())?
                .map(|(owner, label)| {
                    Ok(C::bind(
                        owner,
                        &[worth_query_decl::lowering::Value::Entity(label)],
                    )?)
                })
                .transpose()
        })
    }

    pub(super) fn output<W: WorthProducer>(
        &self,
        id: EntityId,
        group: Option<(std::any::TypeId, Vec<worth_value::Value>)>,
        observe: impl Fn(EntityId),
    ) -> Result<Option<W::Output>, Error> {
        let pinned = self.pinned()?;
        pinned.read(|view| {
            let subject =
                if let Some((subject_type, key)) = &group {
                    if !view.exists(id)? {
                        return Err(Error::not_found_entity(id));
                    }
                    let table = *pinned.core.lowered.group_table(subject_type).ok_or(
                        Error::unsupported(W::PRODUCER.name(), "unregistered group subject"),
                    )?;
                    if pinned.core.lowered.output(W::PRODUCER.name())?.0 != table {
                        return Err(Error::unsupported(
                            W::PRODUCER.name(),
                            "different group subject",
                        ));
                    }
                    let Some(subject) = view.group_subject(table, id, key.clone())? else {
                        return Ok(None);
                    };
                    subject
                } else {
                    id
                };
            observe(subject);
            read_output(pinned, view, subject, W::PRODUCER.name())?
                .map(|v| decode_atomic(&v).map_err(Error::from))
                .transpose()
        })
    }

    pub(super) fn verdict<W: WorthCheck>(
        result: Result<Option<W::Output>, Error>,
    ) -> Result<CheckVerdict, Error> {
        match result {
            Ok(verdict) => Ok(CheckVerdict::from_disclosed(verdict.as_ref())),
            Err(ref error) if error.withheld_field().is_some() => Ok(CheckVerdict::NotRun),
            Err(error)
                if matches!(
                    error.interruption(),
                    Some(
                        Interruption::Cancelled
                            | Interruption::TimedOut
                            | Interruption::BudgetExceeded
                            | Interruption::NestedBudgetExceeded
                            | Interruption::WorkerPanicked
                    )
                ) =>
            {
                Ok(CheckVerdict::Stopped)
            }
            Err(error) => Err(error),
        }
    }

    pub(super) fn run_query<Q: WorthQuery>(
        &self,
        query: Q,
        window: Window<'_>,
        limit: Option<std::num::NonZeroUsize>,
    ) -> Result<QueryPage<Q::From>, Error> {
        let pinned = self.pinned()?;
        let mut call = QueryCall::of(&pinned.core, query, window)?;
        call.limit = limit;
        query::run(pinned, call)
    }

    pub(super) fn search<I: WorthIndex<On: WorthEntity>>(
        &self,
        terms: &[&str],
        limit: usize,
    ) -> Result<Vec<Ranked<I::On>>, Error> {
        query::search(self.pinned()?, I::INDEX.name(), terms, limit)
    }

    pub(super) fn probe<I: WorthIndex<On: WorthEntity>>(
        &self,
        probe: &RawIndexProbe,
    ) -> Result<Vec<DisclosedEntity<I::On>>, Error> {
        disclose::probe(self.pinned()?, I::INDEX.name(), probe, None)
    }

    pub(super) fn name_of(&self, entity: EntityId) -> Result<Option<EntityName>, Error> {
        self.pinned()?.read(|view| Ok(view.name_of(entity)?))
    }

    pub(crate) fn resolve_stored_name(
        &self,
        name: PersistentNameId,
        selection: NameSelection<'_>,
    ) -> Result<ResolvedName<EntityId>, Error> {
        self.pinned()?.read(|view| {
            let verified: EntityName = view.verify_name(name.to_bytes())?;
            Ok(view.resolve(verified, selection)?)
        })
    }

    pub(crate) fn resolve_stored_side<S, D>(
        &self,
        name: PersistentNameId,
        role: S::Role,
        side: &D,
    ) -> Result<ResolvedName<EntityId>, Error>
    where
        S: SplitsWith<D>,
        S::Target: WorthEntity,
        D: WorthNameDiscriminator<Role = S::Role>,
    {
        let lowered = &self.pinned()?.core.lowered;
        let scheme = lowered.typed_scheme::<S>()?;
        let label: worth_relational::SplitLabel =
            lowered.schema().split_label(scheme, role.tag(), side)?;
        self.resolve_stored_name(name, NameSelection::TypedSide(&label))
    }

    pub(crate) fn verify_name(&self, bytes: [u8; 32]) -> Result<EntityName, Error> {
        self.pinned()?.read(|view| Ok(view.verify_name(bytes)?))
    }
}

pub(super) fn read_output(
    pinned: &crate::home::Pinned,
    view: &worth_relational::ReadView,
    entity: EntityId,
    name: &'static str,
) -> Result<Option<worth_value::Value>, Error> {
    let (table, aspect) = pinned.core.lowered.output(name)?;
    if table != entity.table() {
        return Err(Error::unsupported(
            name,
            "the producer settles over the rows of another entity",
        ));
    }
    if !view.exists(entity)? {
        return Err(Error::not_found_entity(entity));
    }
    let Some(row) = view.get(entity, aspect)? else {
        return Ok(None);
    };
    match row.field(0) {
        Some(DisclosedField::Value(value)) => Ok(Some(value.clone())),
        Some(_) => Err(worth_query_runtime::error_from_inner(
            worth_query_runtime::ErrorInner::Withheld { field: name },
        )),
        None => Ok(None),
    }
}
