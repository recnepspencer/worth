//! The touched records a reach covers, as every side holds them.
//!
//! A record may hold one key on the target and another on the source or a base,
//! and a relation may join other records on each: every one of them counts, so
//! no side's version of a record escapes the reach the others are asked under.
use std::collections::{BTreeMap, BTreeSet};

use worth_foundational::facade::AspectValue;
use worth_relational::facade::identity::{EntityId, KindId, RelationId};

use super::super::policies::FieldRef;
use super::super::records::CommitRecords;
use super::super::regions::TouchedRecords;
use super::super::WorthQueryBranchMergeDenial as Denial;
use super::{WorthQueryTouchedSubject, WorthQueryTouchedSubjects};

/// How one record stands against the reaches asked about, over every side.
enum Coverage {
    /// No side holds it: it changed nothing.
    Absent,
    /// Its kind is covered, by every key some side holds it under. `keyless` is a
    /// side that holds it without its key.
    Covered {
        keys: Vec<(usize, AspectValue)>,
        keyless: bool,
    },
    /// No reach covers its kind.
    Uncovered,
}

/// The reaches asked about, over every side a touched record may be held on.
pub(super) struct Covered<'k, 'v, 'a> {
    pub(super) keys: &'k [(KindId, FieldRef)],
    pub(super) views: &'v [CommitRecords<'a>],
}

impl Covered<'_, '_, '_> {
    pub(super) fn subjects(
        &self,
        touched: &TouchedRecords,
    ) -> Result<WorthQueryTouchedSubjects, Denial> {
        let mut found = BTreeMap::new();
        let mut uncovered = touched.workflow_entities.len() + touched.workflow_relations.len();
        for entity in &touched.entities {
            if !self.reachable(*entity, &mut found)? {
                uncovered += 1;
            }
        }
        for relation in &touched.relations {
            // A relation is shown where every covered record it joins, on any
            // side, is reached, and landed only where every record it joins is
            // covered: a link to a record no reach covers changes what lies
            // outside every reach.
            let mut landable = true;
            for (from, to) in self.ends(*relation)? {
                landable &= self.reachable(from, &mut found)?;
                landable &= self.reachable(to, &mut found)?;
            }
            if !landable {
                uncovered += 1;
            }
        }
        Ok(subjects_of(found, uncovered, self.keys))
    }

    /// Note `entity`, and whether a reach could land it: absent everywhere, or
    /// covered under a key on every side that holds it.
    fn reachable(
        &self,
        entity: EntityId,
        found: &mut BTreeMap<EntityId, Coverage>,
    ) -> Result<bool, Denial> {
        if !found.contains_key(&entity) {
            let coverage = self.coverage(entity)?;
            found.insert(entity, coverage);
        }
        Ok(match &found[&entity] {
            Coverage::Absent => true,
            Coverage::Covered { keyless, .. } => !keyless,
            Coverage::Uncovered => false,
        })
    }

    fn coverage(&self, entity: EntityId) -> Result<Coverage, Denial> {
        let mut coverage = Coverage::Absent;
        for view in self.views {
            let Some(held) = view.entity(entity)? else {
                continue;
            };
            let covering = self.keys.iter().position(|(kind, _)| *kind == held.kind);
            let Some(reach) = covering else {
                return Ok(Coverage::Uncovered);
            };
            if matches!(coverage, Coverage::Absent) {
                coverage = Coverage::Covered {
                    keys: Vec::new(),
                    keyless: false,
                };
            }
            let Coverage::Covered { keys, keyless } = &mut coverage else {
                unreachable!("a covered record stays covered");
            };
            match held.fields.get(&self.keys[reach].1) {
                Some(key) if !keys.iter().any(|(_, seen)| seen == key) => {
                    keys.push((reach, key.clone()));
                }
                Some(_) => {}
                None => *keyless = true,
            }
        }
        Ok(coverage)
    }

    /// Every pair of records the relation joins, on any side.
    fn ends(&self, relation: RelationId) -> Result<BTreeSet<(EntityId, EntityId)>, Denial> {
        let mut ends = BTreeSet::new();
        for view in self.views {
            if let Some(held) = view.relation(relation)? {
                ends.insert((held.from, held.to));
            }
        }
        Ok(ends)
    }
}

/// Every covered record under each key it is held by. A keyless one was counted
/// uncovered where it was touched.
fn subjects_of(
    found: BTreeMap<EntityId, Coverage>,
    uncovered: usize,
    keys: &[(KindId, FieldRef)],
) -> WorthQueryTouchedSubjects {
    let mut subjects = Vec::new();
    let mut keyless = BTreeSet::new();
    for (id, coverage) in found {
        let Coverage::Covered {
            keys,
            keyless: none,
        } = coverage
        else {
            continue;
        };
        if none {
            keyless.insert(id);
        }
        subjects.extend(
            keys.into_iter()
                .map(|(reach, key)| WorthQueryTouchedSubject { reach, key, id }),
        );
    }
    WorthQueryTouchedSubjects {
        subjects,
        uncovered,
        keyless,
        covered: keys.iter().map(|(kind, _)| *kind).collect(),
    }
}
