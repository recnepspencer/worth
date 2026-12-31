//! A pick is read under one disclosure fence, including every successor.
use super::PinnedSnapshot;
use crate::Error;
use worth_authz::DisclosedOptional;
use worth_id::EntityId;
use worth_query_decl::{
    lowering::NameField, lowering::OnBroken, BranchGateDecl, Declares, Entity, EntityRef, FieldRef,
    FieldType, NameStanding, NamedRef, Naming, WorthEntity, WorthNamingScheme, WorthReferenceGate,
};
use worth_relational::{NameSelection, ResolvedName};
use worth_value::Value;

/// Presentation of an authored pick, without ever editing it.
pub enum Picked<T: WorthEntity> {
    Holder(EntityRef<T>),
    Choose(Vec<EntityRef<T>>),
    Gone,
    Cleared,
    Withheld,
}

// A schema type need not implement equality or debug formatting to
// compare and report its entity references.
impl<T: WorthEntity> PartialEq for Picked<T> {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Holder(a), Self::Holder(b)) => a == b,
            (Self::Choose(a), Self::Choose(b)) => a == b,
            (Self::Gone, Self::Gone)
            | (Self::Cleared, Self::Cleared)
            | (Self::Withheld, Self::Withheld) => true,
            _ => false,
        }
    }
}
impl<T: WorthEntity> Eq for Picked<T> {}
impl<T: WorthEntity> std::fmt::Debug for Picked<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Holder(id) => f.debug_tuple("Holder").field(id).finish(),
            Self::Choose(ids) => f.debug_tuple("Choose").field(ids).finish(),
            Self::Gone => f.write_str("Gone"),
            Self::Cleared => f.write_str("Cleared"),
            Self::Withheld => f.write_str("Withheld"),
        }
    }
}

// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BrokenPick {
    pub row: EntityId,
    pub entity: &'static str,
    pub field: &'static str,
    pub standing: NameStanding,
}

impl<P> PinnedSnapshot<P> {
    /// Mint from a disclosed live holder of this exact scheme.
    #[inline]
    pub fn named<S: WorthNamingScheme<Target: WorthEntity>>(
        &self,
        row: EntityRef<S::Target>,
    ) -> Result<NamedRef<S>, Error>
    where
        P: Declares<Naming, S> + Declares<Entity, S::Target>,
    {
        self.inner.named::<S>(row)
    }

    /// Resolve a required or optional pick. A withheld answer never clears.
    #[inline]
    pub fn picked<E: WorthEntity, F: NameField, const I: u16>(
        &self,
        row: EntityRef<E>,
        field: FieldRef<E, F, I>,
    ) -> Result<Picked<<F::Scheme as WorthNamingScheme>::Target>, Error>
    where
        P: Declares<Entity, E>,
        <F::Scheme as WorthNamingScheme>::Target: WorthEntity,
    {
        self.inner.picked(row, field)
    }

    /// Visible failing obligations belonging to the holder's class.
    #[inline]
    pub fn broken_references<G: WorthReferenceGate, O: WorthEntity>(
        &self,
        owner: EntityRef<O>,
    ) -> Result<Vec<BrokenPick>, Error>
    where
        P: Declares<Entity, O>,
    {
        self.inner.broken_references::<G, O>(owner)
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

    pub(super) fn picked<E: WorthEntity, F: NameField, const I: u16>(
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
            .fields
            .get(field.index())
            .and_then(|f| f.pick())
            .ok_or(Error::Undeclared { name: field.name() })?;
        let aspects = [layout.aspect_of(field.index())?, layout.aspect_of(slot)?];
        pin.read(|view| {
            let (_, cells) = view
                .fields(row.id(), &aspects)?
                .ok_or(Error::NotFound(row.id()))?;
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
                (_, Err(Error::Relational(e)))
                    if matches!(*e, worth_relational::Error::UnknownName(_)) =>
                {
                    Picked::Withheld
                }
                (_, Err(e)) => return Err(e),
                _ => Picked::Withheld,
            })
        })
    }

    pub(super) fn broken_references<G: WorthReferenceGate, O: WorthEntity>(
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
                let source = layout
                    .field_id(field.source)
                    .ok_or(Error::Undeclared { name: layout.name })?;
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
                    .fields
                    .get(source.index())
                    .ok_or(Error::Undeclared { name: layout.name })?
                    .name();
                result.push(BrokenPick {
                    row,
                    entity: layout.name,
                    field,
                    standing,
                });
            }
            Ok(result)
        })
    }
}
