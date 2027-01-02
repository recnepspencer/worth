//! A pick is read under one disclosure fence, including every successor.
use super::ReadHead;
use crate::Error;
use worth_authz::DisclosedOptional;

use worth_query_decl::lowering::{
    BranchGateDecl, Declares, Entity, FieldRef, FieldType, NameField, Naming, OnBroken,
    WorthEntity, WorthNamingScheme, WorthReferenceGate,
};
use worth_query_decl::lowering::{EmittedEntity, EmittedNames};
use worth_query_decl::{EntityRef, FollowRef, NameStanding, NamedRef};
use worth_relational::{NameSelection, ResolvedName};
use worth_value::Value;

pub(crate) use worth_query_runtime::{BrokenPick, Picked};

/// Immediate disclosed neighbours of an emitted selection.
// v2-guard: plain-data
pub struct FollowLineage<T: EmittedEntity> {
    pub parents: Vec<FollowRef<T>>,
    pub successors: Vec<FollowRef<T>>,
}

impl super::PinnedCore {
    pub(crate) fn lineage<T: EmittedEntity>(
        &self,
        name: worth_value::PersistentNameId,
        scheme: u32,
    ) -> Result<Option<FollowLineage<T>>, Error> {
        let convert = |peer: worth_relational::EntityName| {
            FollowRef::<T>::from_value(&Value::name(peer.id()))
        };
        self.pinned()?.read(|view| {
            let Some(links) = view.lineage_links(name, scheme)? else {
                return Ok(None);
            };
            Ok(Some(FollowLineage {
                parents: links
                    .parents
                    .into_iter()
                    .map(convert)
                    .collect::<Result<_, _>>()?,
                successors: links
                    .successors
                    .into_iter()
                    .map(convert)
                    .collect::<Result<_, _>>()?,
            }))
        })
    }
}

impl<P> ReadHead<P> {
    /// Select the persistent identity of a disclosed emitted row.
    pub fn follow<E: EmittedEntity>(&self, row: EntityRef<E>) -> Result<FollowRef<E>, Error>
    where
        P: Declares<Entity, E>,
    {
        let name = self.inner.named::<EmittedNames<E>>(row)?;
        Ok(FollowRef::from_value(&name.to_value()?)?)
    }

    /// Disclosed rows with a broken selection in this field and owner partition.
    pub fn broken<
        E,
        F: worth_query_decl::lowering::FollowField,
        I: worth_query_decl::lowering::FieldMarker + 'static,
    >(
        &self,
        _: FieldRef<E, F, I>,
        owner: EntityRef<E::Owner>,
    ) -> Result<Vec<EntityRef<E>>, Error>
    where
        E: worth_query_decl::lowering::ClassChild + worth_query_decl::lowering::Follows<I>,
        P: Declares<Entity, E> + Declares<Entity, E::Owner>,
    {
        self.inner
            .broken_references::<FieldRef<E, F, I>, _>(owner)?
            .into_iter()
            .map(|hit| Ok(EntityRef::new(hit.row)?))
            .collect()
    }

    /// Mint from a disclosed live holder of this exact scheme.
    #[inline]
    pub(crate) fn named_inner<S: WorthNamingScheme<Target: WorthEntity>>(
        &self,
        row: EntityRef<S::Target>,
    ) -> Result<NamedRef<S>, Error>
    where
        P: Declares<Naming, S> + Declares<Entity, S::Target>,
    {
        self.inner.named::<S>(row)
    }
}

impl super::PinnedCore {
    pub(super) fn named<S: WorthNamingScheme<Target: WorthEntity>>(
        &self,
        row: EntityRef<S::Target>,
    ) -> Result<NamedRef<S>, Error> {
        let pin = self.pinned()?;
        let scheme = pin.core.lowered.typed_scheme::<S>()?;
        pin.read(|view| {
            Ok(NamedRef::from_value(&Value::name(
                view.named(row.id(), scheme)?,
            ))?)
        })
    }

    pub(crate) fn picked<E: WorthEntity, F: NameField, I>(
        &self,
        row: EntityRef<E>,
        field: FieldRef<E, F, I>,
    ) -> Result<Picked<<F::Scheme as WorthNamingScheme>::Target>, Error>
    where
        <F::Scheme as WorthNamingScheme>::Target: WorthEntity,
    {
        let pin = self.pinned()?;
        let layout = pin.core.lowered.layout(row.id().table())?;
        let (slot, policy, _) = layout
            .fields()
            .get(field.index())
            .and_then(|f| f.pick())
            .ok_or(worth_query_runtime::error_from_inner(
                worth_query_runtime::ErrorInner::Undeclared { name: field.name() },
            ))?;
        let aspects = [layout.aspect_of(field.index())?, layout.aspect_of(slot)?];
        pin.read(|view| {
            let (_, cells) = view
                .fields(row.id(), &aspects)?
                .ok_or(Error::not_found_entity(row.id()))?;
            let [source, state] = cells.as_slice() else {
                return Ok(Picked::Withheld);
            };
            if matches!(source, DisclosedOptional::Withheld)
                || matches!(state, DisclosedOptional::Withheld)
            {
                return Ok(Picked::Withheld);
            }
            let name = match source {
                DisclosedOptional::Present(cell) => match cell.as_ref() {
                    [Value::Name(name)] => **name,
                    [] => return Ok(Picked::Cleared),
                    _ => return Ok(Picked::Withheld),
                },
                DisclosedOptional::Absent => return Ok(Picked::Cleared),
                DisclosedOptional::Withheld => return Ok(Picked::Withheld),
            };
            let DisclosedOptional::Present(state) = state else {
                return Ok(Picked::Withheld);
            };
            let Some(value) = state.first() else {
                return Ok(Picked::Withheld);
            };
            let standing = NameStanding::from_value(value)?;
            if standing == NameStanding::Unresolved {
                return Ok(Picked::Withheld);
            }
            let resolution =
                view.resolve_admitting::<Error>(name, NameSelection::Exact, &|_| Ok(()));
            let clear = policy == OnBroken::Clear;
            Ok(match (standing, resolution) {
                (NameStanding::Live, Ok(ResolvedName::Exact(id))) => {
                    Picked::Holder(EntityRef::new(id)?)
                }
                (NameStanding::Choose, Ok(ResolvedName::Ambiguous { candidates }))
                    if candidates.len() >= 2 =>
                {
                    if clear {
                        Picked::Cleared
                    } else {
                        Picked::Choose(
                            candidates
                                .into_iter()
                                .map(EntityRef::new)
                                .collect::<Result<_, _>>()?,
                        )
                    }
                }
                (NameStanding::Retired, Ok(ResolvedName::Retired { .. })) => {
                    if clear {
                        Picked::Cleared
                    } else {
                        Picked::Gone
                    }
                }
                (_, Err(ref e))
                    if matches!(worth_query_runtime::error_inner(e), worth_query_runtime::ErrorInner::Relational(r) if matches!(**r, worth_relational::Error::UnknownName(_))) =>
                {
                    Picked::Withheld
                }
                (_, Err(e)) => return Err(e),
                _ => Picked::Withheld,
            })
        })
    }

    pub(crate) fn broken_references<G: WorthReferenceGate, O: WorthEntity>(
        &self,
        owner: EntityRef<O>,
    ) -> Result<Vec<BrokenPick>, Error> {
        let pin = self.pinned()?;
        pin.read(|view| {
            let mut result = Vec::new();
            for (row, field) in
                view.broken_references(BranchGateDecl::reference::<G>().id(), owner.id())?
            {
                let layout = pin.core.lowered.layout(field.table)?;
                let source =
                    layout
                        .field_id(field.source)
                        .ok_or(worth_query_runtime::error_from_inner(
                            worth_query_runtime::ErrorInner::Undeclared {
                                name: layout.name(),
                            },
                        ))?;
                let Some((_, cells)) = view.fields(row, &[field.standing])? else {
                    continue;
                };
                let Some(cell) = cells
                    .into_iter()
                    .next()
                    .and_then(DisclosedOptional::present)
                else {
                    continue;
                };
                let Some(value) = cell.first() else {
                    continue;
                };
                let standing = NameStanding::from_value(value)?;
                let field = layout
                    .fields()
                    .get(source.index())
                    .ok_or(worth_query_runtime::error_from_inner(
                        worth_query_runtime::ErrorInner::Undeclared {
                            name: layout.name(),
                        },
                    ))?
                    .name();
                result.push(BrokenPick {
                    row,
                    entity: layout.name(),
                    field,
                    standing,
                });
            }
            Ok(result)
        })
    }
}
pub(super) fn followed<F: worth_query_decl::lowering::FollowField>(
    picked: Picked<F::Target>,
) -> F::Observation {
    use super::Followed;
    match picked {
        Picked::Holder(id) => Followed::Live(id),
        Picked::Choose(mut candidates) => {
            candidates.sort_unstable();
            Followed::Broken { candidates }
        }
        Picked::Gone => Followed::Retired,
        Picked::Cleared => return F::EMPTY,
        Picked::Withheld => Followed::Withheld,
    }
    .into()
}
