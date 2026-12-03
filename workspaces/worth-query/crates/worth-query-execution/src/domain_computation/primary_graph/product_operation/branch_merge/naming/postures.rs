//! Translate selected continuity into the target's normal naming admission.

use std::collections::BTreeSet;

use worth_relational::facade::branch::AdmittedRelationalBranchBasis;
use worth_relational::facade::lineage::{
    CommitNamingPlan, LineagePostureClaim, LineageRecordTarget as Record, PendingCommitBirth,
    PendingMergeClaim, PendingMergeKeeper, PendingMergeTarget, PendingSplitChild,
    PendingSplitClaim, PersistentNameBirthParts, PersistentNameDiscriminatorReference,
    PersistentNameIdentity, PersistentNameKey as Key, PersistentNameReferenceBasis,
    PersistentNameSubjectKind, RelationalPersistentNameReadDenial,
};
use worth_relational::facade::runtime::RelationalRuntime;

use super::super::change::{WorthQueryNamingChange, WorthQuerySemanticChange};
use super::super::conflict::WorthQueryMergeConflict;
use super::super::draft::DraftBasis;
use super::super::intents::MergeIntents;
use super::super::WorthQueryBranchMergeDenial as Denial;
use super::changes::{changed, moved};
use super::history::Transition;
use super::{naming_conflict, NamingDraft, RecordChoice};

pub(super) fn assemble(
    mut naming: NamingDraft,
    basis: &DraftBasis<'_>,
    intents: &MergeIntents,
    conflicts: &mut Vec<WorthQueryMergeConflict>,
    changes: &mut Vec<WorthQuerySemanticChange>,
) -> Result<Option<CommitNamingPlan>, Denial> {
    let mut naming_plan = std::mem::take(&mut naming.group_plan);
    let mut consumed = BTreeSet::new();
    let births = Births {
        runtime: basis.runtime,
        execution: basis.execution,
        target: basis.target.basis().relational_basis(),
        source: basis.patch.map_or_else(
            || basis.source.basis().relational_basis(),
            |edge| edge.after().basis().relational_basis(),
        ),
        names: &naming,
    };
    for transition in &naming.transitions {
        if transition
            .records()
            .any(|record| naming.choice(record) == Some(RecordChoice::Target))
        {
            continue;
        }
        if transition
            .records()
            .any(|record| intents.pending_name(record).is_some() || intents.retires(record))
        {
            if !transition_claim(transition, &births, intents, &mut naming_plan)? {
                conflicts.push(naming_conflict(transition.parents[0].name));
                continue;
            }
            consumed.extend(transition.records());
            changes.extend(moved(transition));
        }
    }
    for (&key, &record) in &naming.source.live {
        if !consumed.contains(&record)
            && let Some(target) = intents.pending_name(record)
        {
            let parts = &naming.source.births[&key];
            naming_plan.pending_births.push(PendingCommitBirth {
                target,
                scheme_id: parts.scheme_id().to_owned(),
                occurrence_key: parts.occurrence_key().to_owned(),
                role_path: parts.role_path().to_owned(),
                parent_identities: parts.parent_identities().to_vec(),
                referenced_names: births.references(parts)?,
                canonical_discriminator: parts.canonical_discriminator().to_vec(),
            });
        }
    }
    for (&key, &target) in &naming.target.live {
        if !consumed.contains(&target) && intents.retires(target) {
            naming_plan.postures.push(LineagePostureClaim::Retire {
                target,
                name: identity(key)?,
            });
        }
    }
    let keys: BTreeSet<_> = naming
        .target
        .live
        .keys()
        .chain(naming.source.live.keys())
        .copied()
        .collect();
    for key in keys {
        let target = naming.target.live.get(&key).copied();
        let source = naming.source.live.get(&key).copied();
        let retiring = target.is_some_and(|record| intents.retires(record));
        let creating = source.is_some_and(|record| intents.pending_name(record).is_some());
        if retiring || creating {
            changes.extend(changed(key, target, if creating { source } else { None }));
        }
    }
    changes.extend(
        naming
            .group_changes
            .into_iter()
            .map(|name| WorthQuerySemanticChange::Naming {
                name,
                change: WorthQueryNamingChange::GroupRepartitioned,
            }),
    );
    Ok(Some(naming_plan))
}

fn transition_claim(
    transition: &Transition,
    births: &Births<'_>,
    intents: &MergeIntents,
    plan: &mut CommitNamingPlan,
) -> Result<bool, Denial> {
    let target = &births.names.target.live;
    if let [parent] = transition.parents.as_slice() {
        let adopted = births.names.target.held.get(&parent.record) == Some(&(parent.name, false))
            && births.names.choice(parent.record) == Some(RecordChoice::Source);
        let retiring =
            target.get(&parent.name) == Some(&parent.record) && intents.retires(parent.record);
        if !adopted && !retiring {
            return Ok(false);
        }
        let mut children = Vec::new();
        for successor in &transition.successors {
            let Some(target) = intents.pending_name(successor.record) else {
                return Ok(false);
            };
            let parts = &births.names.source.births[&successor.name];
            children.push(PendingSplitChild {
                target,
                scheme_id: parts.scheme_id().to_owned(),
                occurrence_key: parts.occurrence_key().to_owned(),
                role_path: parts.role_path().to_owned(),
                referenced_names: births.references(parts)?,
                canonical_discriminator: parts.canonical_discriminator().to_vec(),
            });
        }
        let split = PendingSplitClaim {
            parent_target: parent.record,
            parent_name: identity(parent.name)?,
            children,
        };
        if adopted {
            plan.pending_adopted_splits.push(split);
        } else {
            plan.pending_splits.push(split);
        }
        return Ok(true);
    }
    if transition
        .parents
        .iter()
        .any(|parent| target.get(&parent.name) != Some(&parent.record))
    {
        return Ok(false);
    }
    let [successor] = transition.successors.as_slice() else {
        return Ok(false);
    };
    let parents: Vec<(Record, PersistentNameIdentity)> = transition
        .parents
        .iter()
        .map(|parent| Ok((parent.record, identity(parent.name)?)))
        .collect::<Result<_, Denial>>()?;
    let same_record = transition.parents.contains(successor);
    if parents
        .iter()
        .any(|(parent, _)| *parent != successor.record && !intents.retires(*parent))
    {
        return Ok(false);
    }
    let keeper = if transition
        .parents
        .iter()
        .any(|parent| parent.name == successor.name)
    {
        PendingMergeKeeper::KeepParent(identity(successor.name)?)
    } else {
        let parts = &births.names.source.births[&successor.name];
        PendingMergeKeeper::MintNew {
            scheme_id: parts.scheme_id().to_owned(),
            occurrence_key: parts.occurrence_key().to_owned(),
            role_path: parts.role_path().to_owned(),
            referenced_names: births.references(parts)?,
            canonical_discriminator: parts.canonical_discriminator().to_vec(),
        }
    };
    let target = match (intents.pending_name(successor.record), same_record) {
        (Some(target), false) => PendingMergeTarget::Created(target),
        (None, true) => PendingMergeTarget::Existing(successor.record),
        _ => return Ok(false),
    };
    plan.pending_merges.push(PendingMergeClaim {
        parents,
        target,
        keeper,
    });
    Ok(true)
}

struct Births<'a> {
    runtime: &'a RelationalRuntime,
    execution: &'a worth_execution::ExecutionRequest<'a, 'a>,
    target: &'a AdmittedRelationalBranchBasis,
    source: &'a AdmittedRelationalBranchBasis,
    names: &'a NamingDraft,
}

impl Births<'_> {
    fn references(
        &self,
        parts: &PersistentNameBirthParts,
    ) -> Result<Vec<PersistentNameDiscriminatorReference>, Denial> {
        let digests =
            worth_foundational::scan_name_discriminator_references(parts.canonical_discriminator())
                .map_err(|_| Denial::NamingHistoryUnavailable)?;
        let digests: BTreeSet<_> = digests.into_iter().collect();
        if digests.is_empty() {
            return Ok(Vec::new());
        }
        let find = |basis: &AdmittedRelationalBranchBasis, digest| {
            let read = self.runtime.with_persistent_names_at_observation(
                self.execution,
                &basis.observation(),
                |view| {
                    [
                        PersistentNameSubjectKind::Entity,
                        PersistentNameSubjectKind::Relation,
                    ]
                    .into_iter()
                    .find_map(|subject| view.recorded_name(subject, digest))
                    .and_then(|name| Some((name, view.birth_of(name)?.clone())))
                },
            );
            match read {
                Ok(result) => Ok(result),
                Err(RelationalPersistentNameReadDenial::EmptyBranch) => Ok(None),
                Err(denial) => Err(super::history::naming_read_denial(denial)),
            }
        };
        digests
            .iter()
            .map(|digest| {
                if let Some((name, _)) = find(self.target, digest)? {
                    return Ok(PersistentNameDiscriminatorReference {
                        identity: identity(name)?,
                        basis: PersistentNameReferenceBasis::Basis,
                    });
                }
                let (name, birth) =
                    find(self.source, digest)?.ok_or(Denial::NamingHistoryUnavailable)?;
                if birth.occurrence_key() != parts.occurrence_key() {
                    return Err(Denial::NamingHistoryUnavailable);
                }
                Ok(PersistentNameDiscriminatorReference {
                    identity: identity(name)?,
                    basis: PersistentNameReferenceBasis::SameOccurrence {
                        role: birth.role_path().to_owned(),
                    },
                })
            })
            .collect()
    }
}

fn identity(key: Key) -> Result<PersistentNameIdentity, Denial> {
    match key {
        Key::Entity(name) | Key::Relation(name) => Ok(name),
        Key::Group(_) => Err(Denial::NamingHistoryUnavailable),
    }
}
