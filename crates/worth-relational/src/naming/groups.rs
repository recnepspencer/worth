//! Group names: an orbit or component of entities named by authored inputs
//! alone, so its identity never depends on which members exist, how they
//! were allocated, or which of them an audience may see. Its members are
//! entity names, recorded for continuity only. When members regroup, each
//! old group's scheme decides which successor continues it under the
//! closed three-rule model; the other successors are minted from the
//! groups they draw members from and their least member's name, so a group
//! that sheds parts again and again never re-mints an earlier spin-off. A
//! dissolved group retires; a later birth of the same inputs revives its
//! lineage row.

use std::cmp::Reverse;
use std::collections::BTreeSet;

use worth_value::PersistentNameId;

use super::name::{EntityName, Grammar, NameHolder, NameKind, NameSpec, OfEntity, OfGroup};
use super::ops::{Birth, Naming};
use super::record::{LineageOp, Record};
use crate::schema::ContinuityRule;
use crate::Error;

/// One successor of a regrouping: the role its producer tags it with, and
/// its member entity names.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GroupPart {
    pub role: u32,
    pub members: Vec<EntityName>,
}

type Members = BTreeSet<PersistentNameId>;

impl Naming<'_> {
    fn members(&mut self, names: &[EntityName]) -> Result<Members, Error> {
        let mut members = Members::new();
        for name in names {
            if self.record(name.id())?.kind != OfEntity::TAG {
                return Err(Error::UnknownName(name.id()));
            }
            members.insert(name.id());
        }
        if members.is_empty() {
            return Err(Error::Naming("a group needs a member"));
        }
        Ok(members)
    }

    /// Births the group `spec` names over `members`; reviving a dissolved
    /// group restores its lineage row with the new members.
    pub(crate) fn name_group(
        &mut self,
        spec: &NameSpec,
        members: &[EntityName],
    ) -> Result<(PersistentNameId, Birth), Error> {
        let members = self.members(members)?;
        if !spec.authored {
            return Err(Error::Naming("an authored occurrence key is mandatory"));
        }
        self.schema.scheme(spec.scheme)?;
        let mut record = Self::born(
            &Grammar {
                kind: OfGroup::TAG,
                scheme: spec.scheme,
                occurrence: &spec.occurrence,
                roles: &spec.roles,
                parents: &[],
                discriminator: spec.discriminator,
            },
            NameHolder::Group,
        );
        record.anchor = members.first().copied();
        record.members = members.into_iter().collect();
        let name = record.name;
        Ok((name, self.birth(record)?))
    }

    pub(crate) fn dissolve_group(&mut self, group: PersistentNameId) -> Result<(), Error> {
        self.group(group)?;
        self.retire(group)
    }

    fn group(&mut self, group: PersistentNameId) -> Result<Record, Error> {
        let record = self.live(group)?;
        if record.kind != OfGroup::TAG {
            return Err(Error::UnknownName(group));
        }
        Ok(record)
    }

    /// Regroups the members of `groups` into `parts`; answers each part's
    /// group name, in order.
    pub(crate) fn regroup(
        &mut self,
        groups: &[PersistentNameId],
        parts: &[GroupPart],
    ) -> Result<Vec<PersistentNameId>, Error> {
        let mut preds = Vec::new();
        for group in groups.iter().collect::<BTreeSet<_>>() {
            preds.push(self.group(*group)?);
        }
        let sets = parts
            .iter()
            .map(|part| self.members(&part.members))
            .collect::<Result<Vec<_>, _>>()?;
        let mut claims = Vec::with_capacity(preds.len());
        for pred in &preds {
            let rule = self.schema.scheme(pred.scheme)?.continuity;
            claims.push(claim(pred, rule, parts, &sets));
        }
        let overlap =
            |pred: &Record, set: &Members| pred.members.iter().filter(|m| set.contains(m)).count();
        // Each claimed successor continues the claimant sharing the most
        // members with it; a tie goes to the least group name.
        let winners: Vec<Option<usize>> = (0..parts.len())
            .map(|at| {
                (0..preds.len())
                    .filter(|p| claims[*p] == Some(at))
                    .max_by_key(|p| (overlap(&preds[*p], &sets[at]), Reverse(preds[*p].name)))
            })
            .collect();
        let mut names = vec![None; parts.len()];
        let mut unclaimed: Vec<usize> = (0..parts.len())
            .filter(|at| winners[*at].is_none())
            .collect();
        unclaimed.sort_by_key(|at| sets[*at].first().copied());
        for at in &unclaimed {
            let mut parents: Vec<PersistentNameId> = preds
                .iter()
                .filter(|pred| overlap(pred, &sets[*at]) > 0)
                .map(|pred| pred.name)
                .collect();
            if parents.is_empty() {
                parents = preds.iter().map(|pred| pred.name).collect();
            }
            let first = preds
                .iter()
                .find(|pred| pred.name == parents[0])
                .ok_or(Error::Naming("a regroup needs a group"))?;
            let mut record = Self::born(
                &Grammar {
                    kind: OfGroup::TAG,
                    scheme: first.scheme,
                    occurrence: &first.occurrence,
                    roles: &[parts[*at].role],
                    parents: &parents,
                    discriminator: least_member(&sets[*at]),
                },
                NameHolder::Group,
            );
            record.anchor = sets[*at].first().copied();
            record.members = sets[*at].iter().copied().collect();
            names[*at] = Some(record.name);
            self.birth(record)?;
        }
        let op = if preds.len() > 1 {
            LineageOp::Merge
        } else {
            LineageOp::Split
        };
        for (at, winner) in winners.iter().enumerate() {
            let Some(p) = winner else { continue };
            let pred = &mut preds[*p];
            names[at] = Some(pred.name);
            if !pred.anchor.is_some_and(|anchor| sets[at].contains(&anchor)) {
                pred.anchor = sets[at].first().copied();
            }
            (pred.op, pred.members) = (op, sets[at].iter().copied().collect());
            self.write(pred)?;
        }
        let names: Vec<PersistentNameId> = names.into_iter().flatten().collect();
        for (p, pred) in preds.iter_mut().enumerate() {
            if winners.contains(&Some(p)) {
                continue;
            }
            let successors: Vec<PersistentNameId> = (0..parts.len())
                .filter(|at| overlap(pred, &sets[*at]) > 0)
                .map(|at| names[at])
                .collect();
            pred.successors.extend(successors);
            (pred.op, pred.live, pred.retired) = (op, false, self.clock);
            self.write(pred)?;
        }
        Ok(names)
    }
}

/// The discriminator of a minted successor: its least member's name. Two
/// parts of one regrouping that share it overlap, and refuse as a
/// duplicate birth.
fn least_member(members: &Members) -> u64 {
    let least = members.first().map_or([0; 32], |name| name.to_bytes());
    u64::from_le_bytes([
        least[0], least[1], least[2], least[3], least[4], least[5], least[6], least[7],
    ])
}

/// The successor `pred` claims under `rule`, if any.
fn claim(
    pred: &Record,
    rule: ContinuityRule,
    parts: &[GroupPart],
    sets: &[Members],
) -> Option<usize> {
    let holding = |member: &PersistentNameId| sets.iter().position(|set| set.contains(member));
    match rule {
        ContinuityRule::Anchor => pred
            .anchor
            .and_then(|anchor| holding(&anchor))
            .or_else(|| pred.members.iter().find_map(holding)),
        ContinuityRule::Boundary => (0..sets.len())
            .map(|at| {
                (
                    at,
                    pred.members.iter().filter(|m| sets[at].contains(m)).count(),
                )
            })
            .filter(|(_, shared)| *shared > 0)
            .max_by_key(|(at, shared)| (*shared, Reverse(sets[*at].first().copied())))
            .map(|(at, _)| at),
        ContinuityRule::ProducerRole => {
            let tagged: Vec<usize> = (0..parts.len())
                .filter(|at| parts[*at].role == pred.role())
                .collect();
            (tagged.len() == 1).then(|| tagged[0])
        }
    }
}
