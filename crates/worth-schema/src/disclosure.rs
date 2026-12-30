//! Co-disclosure classes: tables whose rows are disclosed exactly with
//! their owner's. A child table is declared disclosed with an owner table
//! through one relation, its `via`; each child row points at one owner,
//! sits in its owner's scope and cluster, takes no grant or deny of its
//! own, and inherits its owner's through `via`. The policy reads no other
//! relation or field of either side, so every audience sees a child row
//! exactly when it sees the child's owner.
//!
//! That makes a tier-one output, disclosed with its own row, safe to
//! derive from any row of its class with the same owner: the owner and its
//! children. Every other row is withheld from it. A cluster holding a row
//! of a class holds only rows of one owner of it, so a producer scanning
//! its own cluster reads only its owner's rows, with one range read.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use worth_authz::{
    Ability, Disclosure, FieldAccess, PathEffect, RebacPolicy, RelationKind, Rights, RowRef,
    RowShape,
};
use worth_id::{SchemaAspectId, TableId};
use worth_value::DeleteRule;

use super::{AspectDecl, RelationDecl};
use crate::Error;

/// How a child table is disclosed with its owner.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CoDisclosed {
    /// The owner table.
    pub owner: TableId,
    /// The relation from a child row to its owner row.
    pub via: u32,
    /// Authored mirror of the via target used by measured projections.
    pub reference: Option<SchemaAspectId>,
}

/// The schema's one registry of co-disclosure classes.
#[derive(Clone, Debug, Default)]
pub struct CoDisclosure {
    children: BTreeMap<TableId, CoDisclosed>,
    owners: BTreeSet<TableId>,
    /// Whether a child table was declared with two owners.
    twice: bool,
}

impl CoDisclosure {
    /// Declares `child` disclosed with `owner` through relation `via`.
    pub fn declare(&mut self, child: TableId, owner: TableId, via: u32) {
        self.twice |= self
            .children
            .insert(
                child,
                CoDisclosed {
                    owner,
                    via,
                    reference: None,
                },
            )
            .is_some();
        self.owners.insert(owner);
    }

    pub fn bind_reference(
        &mut self,
        table: TableId,
        reference: SchemaAspectId,
    ) -> Result<TableId, Error> {
        let class = self
            .children
            .get_mut(&table)
            .ok_or(Error::Schema("group requires a co-disclosed child"))?;
        if class
            .reference
            .is_some_and(|previous| previous != reference)
        {
            return Err(Error::Schema(
                "group projections of a child must share its class reference",
            ));
        }
        class.reference = Some(reference);
        Ok(class.owner)
    }

    /// How `table` is disclosed with its owner, if it is a child table.
    pub fn child(&self, table: TableId) -> Option<CoDisclosed> {
        self.children.get(&table).copied()
    }

    /// The owner table of `table`'s class: itself for an owner table, its
    /// owner for a child table, `None` outside every class.
    pub fn class_of(&self, table: TableId) -> Option<TableId> {
        let mut root = table;
        // This lookup also runs during assembly, before cycle validation.
        for _ in 0..=self.children.len() {
            let Some(child) = self.child(root) else {
                return self.owners.contains(&root).then_some(root);
            };
            root = child.owner;
        }
        None
    }

    /// The `via` relations of the child tables disclosed with `owner`.
    pub fn vias_into(&self, owner: TableId) -> impl Iterator<Item = u32> + '_ {
        (self.children.values())
            .filter(move |child| child.owner == owner)
            .map(|child| child.via)
    }

    /// Every child table, with how it is disclosed with its owner.
    pub fn children(&self) -> impl Iterator<Item = (TableId, CoDisclosed)> + '_ {
        self.children.iter().map(|(child, class)| (*child, *class))
    }

    /// Every root table, excluding intermediate children.
    pub fn owners(&self) -> impl Iterator<Item = TableId> + '_ {
        self.owners
            .iter()
            .copied()
            .filter(|t| !self.children.contains_key(t))
    }

    /// Whether any class is declared.
    pub fn is_empty(&self) -> bool {
        self.owners.is_empty()
    }

    /// The inclusive runs of table ids `[first, last]` that are, with
    /// `classed`, inside some class, or else outside every class.
    pub fn runs(&self, classed: bool) -> Vec<[TableId; 2]> {
        let tables: BTreeSet<u32> = (self.owners.iter().chain(self.children.keys()))
            .map(|table| table.get())
            .collect();
        let mut runs = Vec::new();
        let mut next = 0_u64;
        for table in tables {
            let table = u64::from(table);
            match classed {
                true => runs.push([table, table]),
                false if next < table => runs.push([next, table - 1]),
                false => {}
            }
            next = table + 1;
        }
        if !classed && next <= u64::from(u32::MAX) {
            runs.push([next, u64::from(u32::MAX)]);
        }
        runs.into_iter()
            .map(|run| run.map(|table| TableId::new(u32::try_from(table).unwrap_or(u32::MAX))))
            .collect()
    }

    /// Refuses a class the policy or the relation laws could disclose apart:
    /// an ownership cycle, a `via` that is not a same-scope,
    /// same-cluster, at-most-one relation from the child to the owner that
    /// the policy inherits through and that leaves no child behind when
    /// its owner goes, or a policy that reads any other relation touching a
    /// class table, or any field of one.
    pub fn validate(
        &self,
        relations: &BTreeMap<u32, RelationDecl>,
        aspects: &BTreeMap<SchemaAspectId, AspectDecl>,
        policy: &RebacPolicy,
    ) -> Result<(), Error> {
        if self.twice {
            return Err(Error::Schema("a table is disclosed with one owner"));
        }
        let disclosing = || {
            (policy.path_rules().iter()).filter(|rule| match rule.effect() {
                PathEffect::Allow(rights) | PathEffect::Deny(rights) => discloses(rights),
            })
        };
        let paths: BTreeSet<RelationKind> = disclosing()
            .flat_map(|rule| rule.hops().iter().map(|hop| hop.relation()))
            .collect();
        let conflicts: BTreeSet<RelationKind> = (policy.conflict_rules().iter())
            .filter(|(_, rights)| discloses(*rights))
            .map(|(relation, _)| *relation)
            .collect();
        let vias: BTreeSet<u32> = self.children.values().map(|child| child.via).collect();
        for (child, decl) in &self.children {
            if self.class_of(*child).is_none() {
                return Err(Error::Schema("co-disclosure ownership forms a cycle"));
            }
            let via = relations
                .get(&decl.via)
                .ok_or(Error::UnknownRelation(decl.via))?;
            let kind = RelationKind::new(decl.via);
            let lawful = via.from == *child
                && via.to == decl.owner
                && via.max_out == Some(1)
                && !via.cross_context
                && via.same_partition
                && via.on_delete != DeleteRule::Detach
                && policy.inheriting().contains(&kind)
                && !paths.contains(&kind)
                && !conflicts.contains(&kind);
            if !lawful {
                return Err(Error::Schema(
                    "a co-disclosure relation leads from its child to its owner, at most one per \
                     child, in one scope and cluster, inherited through by the policy alone, and \
                     never detached",
                ));
            }
        }
        // Inheriting from an owner's own ancestors is shared by its children
        // through `via`; a path or conflict rule over a disclosing ability,
        // which no row inherits, and any other inheritance out of a child
        // would set them apart.
        for relation in relations.values() {
            let kind = RelationKind::new(relation.kind);
            let classed = |table| self.class_of(table).is_some();
            // A mandatory field bound to a distinct, non-inheriting edge
            // may reference a class root without granting writes to it.
            let owner_link = matches!(relation.linked_field(), Some((_, false)))
                && relation.on_delete == DeleteRule::Block
                && self.class_of(relation.to) == Some(relation.to)
                && !vias.contains(&relation.kind);
            if relation.target_ability.is_some()
                && (relation.symmetric
                    || relation.on_delete == DeleteRule::Cascade
                    || relation.owned
                    || relation.identified.is_some()
                    || (!owner_link && (classed(relation.from) || classed(relation.to)))
                    || policy.inheriting().contains(&kind))
            {
                return Err(Error::Schema(
                    "target_ability needs a directed anonymous link outside ownership, cascade, co-disclosure and inheritance",
                ));
            }
            let ruled = paths.contains(&kind) || conflicts.contains(&kind);
            let inherited = policy.inheriting().contains(&kind)
                && self.children.contains_key(&relation.from)
                && !vias.contains(&relation.kind);
            if (ruled && (classed(relation.from) || classed(relation.to))) || inherited {
                return Err(Error::Schema(
                    "the policy reads no relation of a co-disclosed table but what its owner shares",
                ));
            }
        }
        let deciding =
            disclosing().flat_map(|rule| rule.hops().iter().filter_map(|hop| hop.predicate()));
        for aspect in deciding.map(|predicate| predicate.field().aspect()) {
            let table = aspects.get(&aspect).map(AspectDecl::table);
            if table.is_some_and(|table| self.class_of(table).is_some()) {
                return Err(Error::Schema(
                    "the policy reads no field of a co-disclosed table",
                ));
            }
        }
        Ok(())
    }
}

/// Whether `rights` decide any part of a row's disclosure: its visibility,
/// a sensitive or secret field, or a field a capability guards. A rule
/// over other abilities alone, such as one denying writes, discloses every
/// row of a class alike.
fn discloses(rights: Rights) -> bool {
    rights.iter().any(|ability| {
        matches!(
            ability,
            Ability::Read | Ability::ReadSensitive | Ability::Reveal | Ability::Custom(_)
        )
    })
}

impl AspectDecl {
    /// A stored aspect can influence a digest or stamp only when the
    /// audience observes all its fields.
    pub fn observed_by(&self, disclosure: &Disclosure<'_>, row: RowRef) -> Result<bool, Error> {
        if self.group_slot.is_some() {
            return Ok(false);
        }
        let seen = disclosure.row(row, &self.shape())?;
        Ok((0..self.width()).all(|field| {
            matches!(
                seen.field_access(field),
                FieldAccess::Observed | FieldAccess::Revealable
            )
        }))
    }
}

/// Only complete disclosure admits a row to the action digest.
pub struct ActionSubject {
    row: RowRef,
    aspects: Arc<BTreeMap<SchemaAspectId, AspectDecl>>,
}

impl ActionSubject {
    pub fn row(&self) -> RowRef {
        self.row
    }

    /// Hash exactly the subject admitted by this schema, including presence.
    pub fn includes(&self, aspect: SchemaAspectId) -> bool {
        self.aspects
            .get(&aspect)
            .is_none_or(|decl| decl.group_slot.is_none())
    }

    /// Check the declared shape, including absent optional fields, before
    /// answering any question about the full subject digest.
    pub fn observe(
        aspects: &Arc<BTreeMap<SchemaAspectId, AspectDecl>>,
        disclosure: &Disclosure<'_>,
        row: RowRef,
    ) -> Result<Option<ActionSubject>, Error> {
        if !disclosure.row(row, &RowShape::new([]))?.is_visible() {
            return Ok(None);
        }
        for aspect in aspects.values() {
            // The measured projection is private index state. Its authored
            // inputs still pass the same disclosure check as every other field.
            if aspect.table() == row.entity().table()
                && aspect.group_slot.is_none()
                && !aspect.observed_by(disclosure, row)?
            {
                return Ok(None);
            }
        }
        Ok(Some(ActionSubject {
            row,
            aspects: Arc::clone(aspects),
        }))
    }
}
