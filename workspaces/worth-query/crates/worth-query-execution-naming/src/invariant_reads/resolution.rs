//! Resolution against the invariant's native naming posture.
use super::*;
use crate::admission::verify_resolved_subject;
use crate::tracked_resolution::{
    selection_lowering::{lower_selection, LoweredSelection},
    ExecutionNameResolveDenial,
};
use worth_query_declaration::facade::application_naming::{
    ApplicationGroupKind, NameCandidate, NameResolutionDenial, NameSelection, ResolvedName,
};
use worth_relational::facade::lineage::{
    PersistentNameKey, PersistentNameResolution, PersistentNameResolutionDenial,
    PersistentNameSelection, PersistentNameTarget,
};
use worth_relational::facade::runtime::{CustomInvariantAccessDenial, CustomInvariantReadBudget};

pub type InvariantNameResolution<K, T> =
    Result<Result<ResolvedName<T>, ExecutionNameResolveDenial<K>>, CustomInvariantNameReadDenial>;

pub fn invariant_resolve_entity<S, E: ApplicationEntityMarkerIdentity<S>>(
    names: &CustomInvariantNameReads<'_>,
    budget: &CustomInvariantReadBudget<'_>,
    held: &WorthQueryName<E>,
    selection: &NameSelection,
) -> InvariantNameResolution<E, EntityId> {
    resolve(
        names,
        budget,
        held,
        selection,
        entity::<S, E>(),
        |target, _| match target {
            Some(LineageRecordTarget::Entity(entity)) => Some(entity),
            _ => None,
        },
    )
}

pub fn invariant_resolve_relation<R: fragment::Relation>(
    names: &CustomInvariantNameReads<'_>,
    budget: &CustomInvariantReadBudget<'_>,
    held: &WorthQueryName<R>,
    selection: &NameSelection,
) -> InvariantNameResolution<R, RelationId> {
    resolve(
        names,
        budget,
        held,
        selection,
        relation::<R>(),
        |target, _| match target {
            Some(LineageRecordTarget::Relation(relation)) => Some(relation),
            _ => None,
        },
    )
}

pub fn invariant_resolve_group<G: ApplicationGroupKind>(
    names: &CustomInvariantNameReads<'_>,
    budget: &CustomInvariantReadBudget<'_>,
    held: &WorthQueryName<G>,
    selection: &NameSelection,
) -> InvariantNameResolution<G, WorthQueryName<G>> {
    resolve(
        names,
        budget,
        held,
        selection,
        group::<G>(),
        |target, name| target.is_none().then_some(name),
    )
}

pub fn invariant_group_name_of<
    S,
    G: ApplicationGroupKind,
    E: ApplicationEntityMarkerIdentity<S>,
>(
    names: &CustomInvariantNameReads<'_>,
    member: &WorthQueryName<E>,
) -> InvariantNameRead<Option<WorthQueryName<G>>> {
    let Some(scheme) = names.group_scheme(G::NAME) else {
        return Ok(Err(ExecutionNameReadDenial::UnknownScheme {
            scheme_id: None,
        }));
    };
    names.read(|view| {
        let Some(key @ PersistentNameKey::Entity(identity)) =
            view.recorded_name(PersistentNameSubjectKind::Entity, member.as_bytes())
        else {
            return Ok(Ok(None));
        };
        let recorded = InInvariant { names, view };
        if let Err(denial) = verify_resolved_subject(&recorded, key, entity::<S, E>()) {
            return Ok(Err(denial));
        }
        let key = view.group_of_member(&scheme, identity)?;
        Ok(key
            .map(|key| kind_verified_resolved_name(&recorded, key, group::<G>()))
            .transpose())
    })?
}

fn group<G: ApplicationGroupKind>() -> RequestedSubject<'static> {
    RequestedSubject {
        kind: PersistentNameSubjectKind::Group,
        name: G::NAME,
    }
}

fn resolve<K, T>(
    names: &CustomInvariantNameReads<'_>,
    budget: &CustomInvariantReadBudget<'_>,
    held: &WorthQueryName<K>,
    selection: &NameSelection,
    requested: RequestedSubject<'_>,
    handle: impl Fn(Option<LineageRecordTarget>, WorthQueryName<K>) -> Option<T>,
) -> InvariantNameResolution<K, T> {
    let mut admit = |work, bytes| {
        budget
            .checkpoint(work)
            .and_then(|()| budget.claim_retained(bytes))
            .map_err(|cause| {
                CustomInvariantNameReadDenial::Access(
                    CustomInvariantAccessDenial::from_native_read(cause, requested.name),
                )
            })
    };
    names.read(|view| {
        let Some(key) = view.recorded_name(requested.kind, held.as_bytes()) else {
            return Ok(Err(NameResolutionDenial::UnknownName.into()));
        };
        let recorded = InInvariant { names, view };
        if let Err(denial) = verify_resolved_subject(&recorded, key, requested) {
            return Ok(Err(denial.into()));
        }
        let names_bytes = match selection {
            NameSelection::BoundedByCarriers { carriers } => {
                (carriers.as_slice().len() as u64).saturating_mul(128)
            }
            NameSelection::KeepSide { discriminator } => discriminator.as_bytes().len() as u64,
            _ => 0,
        };
        admit(names_bytes, names_bytes)?;
        let (native, unmatched) =
            match lower_selection(selection, |kind, digest| view.recorded_name(kind, digest)) {
                LoweredSelection::Relational(selection) => (selection, false),
                LoweredSelection::UnrecordedCarriers(_) => {
                    (PersistentNameSelection::AllDescendants, true)
                }
            };
        let name = |key| kind_verified_resolved_name(&recorded, key, requested);
        if let Some(record) = view.born_record(key) {
            let birth = view
                .birth_of(key)
                .ok_or(CustomInvariantNameReadDenial::Unavailable)?;
            admit(1, 0)?;
            let selected = !unmatched
                && match &native {
                    PersistentNameSelection::Exact | PersistentNameSelection::AllDescendants => {
                        true
                    }
                    PersistentNameSelection::KeepSide { discriminator } => {
                        birth.canonical_discriminator() == discriminator.as_slice()
                    }
                    PersistentNameSelection::BoundedByCarriers { .. } => false,
                };
            return Ok(lift_pending(key, record, selected, name, handle));
        }
        let outcome = view.resolve(key, &native, &mut admit)?;
        let result = if unmatched && !outcome.footprint.live.is_empty() {
            Err(PersistentNameResolutionDenial::NoMatchingCandidate {
                live_candidates: outcome
                    .footprint
                    .live
                    .iter()
                    .map(PersistentNameTarget::key)
                    .collect(),
            })
        } else {
            outcome.result
        };
        Ok(lift(result, requested, name, handle))
    })?
}

fn lift_pending<K, T>(
    key: PersistentNameKey,
    record: LineageRecordTarget,
    selected: bool,
    name: impl Fn(PersistentNameKey) -> Result<WorthQueryName<K>, ExecutionNameReadDenial>,
    handle: impl Fn(Option<LineageRecordTarget>, WorthQueryName<K>) -> Option<T>,
) -> Result<ResolvedName<T>, ExecutionNameResolveDenial<K>> {
    let name = name(key)?;
    if selected {
        return handle(Some(record), name)
            .map(ResolvedName::Exact)
            .ok_or_else(|| ExecutionNameReadDenial::UnknownName.into());
    }
    Err(NameResolutionDenial::NoMatchingCandidate {
        live_candidates: vec![name],
    }
    .into())
}

fn lift<K, T>(
    result: Result<PersistentNameResolution, PersistentNameResolutionDenial>,
    requested: RequestedSubject<'_>,
    name: impl Fn(PersistentNameKey) -> Result<WorthQueryName<K>, ExecutionNameReadDenial>,
    handle: impl Fn(Option<LineageRecordTarget>, WorthQueryName<K>) -> Option<T>,
) -> Result<ResolvedName<T>, ExecutionNameResolveDenial<K>> {
    let issue = |target: PersistentNameTarget| {
        let key = target.key();
        let record = match target {
            PersistentNameTarget::Entity { entity, .. } => {
                Some(LineageRecordTarget::Entity(entity))
            }
            PersistentNameTarget::Relation { relation, .. } => {
                Some(LineageRecordTarget::Relation(relation))
            }
            PersistentNameTarget::Group { .. } => None,
        };
        handle(record, name(key)?).ok_or_else(|| ExecutionNameReadDenial::SubjectKindMismatch {
            expected: requested.kind,
            actual: key.subject_kind(),
        })
    };
    let refusal = match result {
        Ok(PersistentNameResolution::Exact(target)) => {
            return Ok(ResolvedName::Exact(issue(target)?))
        }
        Ok(PersistentNameResolution::Plural(targets)) => {
            return Ok(ResolvedName::Plural(
                targets.into_iter().map(issue).collect::<Result<_, _>>()?,
            ));
        }
        Ok(PersistentNameResolution::Retired { at_commit }) => {
            return Ok(ResolvedName::Retired {
                at_commit: at_commit.0,
            })
        }
        Err(refusal) => refusal,
    };
    Err(match refusal {
        PersistentNameResolutionDenial::UnknownName { .. } => NameResolutionDenial::UnknownName,
        PersistentNameResolutionDenial::BasisPruned { .. } => NameResolutionDenial::BasisPruned,
        PersistentNameResolutionDenial::EmptySelectionFilter => {
            return Err(ExecutionNameReadDenial::EmptySelectionFilter.into())
        }
        PersistentNameResolutionDenial::Ambiguous { candidates } => {
            NameResolutionDenial::Ambiguous {
                candidates: candidates
                    .into_iter()
                    .map(|key| Ok(NameCandidate::new(name(key)?, Vec::new())))
                    .collect::<Result<_, ExecutionNameReadDenial>>()?,
            }
        }
        PersistentNameResolutionDenial::NoMatchingCandidate { live_candidates } => {
            NameResolutionDenial::NoMatchingCandidate {
                live_candidates: live_candidates
                    .into_iter()
                    .map(name)
                    .collect::<Result<_, _>>()?,
            }
        }
    }
    .into())
}
