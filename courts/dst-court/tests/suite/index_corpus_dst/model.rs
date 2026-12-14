//! What a home holds, who sees it, and the edits that change either.

use std::collections::BTreeMap;

use dst_court::Rng;
use worth_authz::{Ability, Grant, GrantTarget, Rights};
use worth_id::{EntityId, SchemaAspectId, ScopeKey, TableId};
use worth_relational::{Error, Tx};
use worth_value::Value;

use super::declared::cell;
use super::{ASPECTS, AUDITOR, CARD, OPEN, PARTIAL, SCOPES, SECRET, TENANT};

#[derive(Clone, Debug)]
pub(super) struct Row {
    pub(super) cluster: u64,
    pub(super) scope: ScopeKey,
    cells: BTreeMap<SchemaAspectId, Vec<Value>>,
}

#[derive(Clone, Default)]
pub(super) struct Model {
    pub(super) rows: BTreeMap<EntityId, Row>,
    /// What the tenant is allowed or denied.
    rules: BTreeMap<GrantTarget, bool>,
}

#[derive(Clone, Debug)]
pub(super) enum Edit {
    Insert(EntityId, Row),
    Put(EntityId, SchemaAspectId, Vec<Value>),
    Remove(EntityId, SchemaAspectId),
    Move(EntityId, ScopeKey),
    Delete(EntityId),
    /// Allows or denies the tenant a target, or takes back what did.
    Rule(GrantTarget, Option<bool>),
}

/// The rows one hand writes, and where it may put them.
pub(super) struct Pool {
    entities: Vec<EntityId>,
    scopes: Vec<ScopeKey>,
    longest: u64,
    /// Whether it also decides what the tenant sees.
    rules: bool,
}

fn card(slot: u64) -> EntityId {
    EntityId::new(CARD, slot, 0)
}

impl Pool {
    /// Rows both homes hold, between the hidden ones in entity order.
    pub(super) fn shared() -> Self {
        Self {
            entities: (0..12).map(|at| card(2 * at + 1)).collect(),
            scopes: SCOPES.to_vec(),
            longest: 8,
            rules: true,
        }
    }

    /// Rows the tenant never sees: each denied to it, so that they may be
    /// anywhere, or else only where it is allowed no row it was not granted.
    pub(super) fn hidden(denied: bool) -> Self {
        Self {
            entities: (1..=10).map(|at| card(2 * at)).collect(),
            scopes: if denied {
                SCOPES.to_vec()
            } else {
                vec![PARTIAL, SECRET]
            },
            longest: 24,
            rules: false,
        }
    }

    pub(super) fn denials(&self) -> impl Iterator<Item = Edit> + '_ {
        (self.entities.iter()).map(|entity| Edit::Rule(GrantTarget::Entity(*entity), Some(false)))
    }

    /// The next edit of this pool's rows in a home holding `model`.
    pub(super) fn draw(&self, rng: &mut Rng, model: &Model) -> Edit {
        let entity = *rng.pick(&self.entities).expect("a pool has rows");
        if self.rules && rng.chance(1, 6) {
            return rule(rng, entity);
        }
        let Some(row) = model.rows.get(&entity) else {
            return self.insert(rng, entity);
        };
        let aspect = *rng.pick(&ASPECTS).expect("there are aspects");
        match rng.weighted(&[6, 2, 4, 2]) {
            0 => Edit::Put(entity, aspect, cell(rng, aspect, self.longest)),
            1 if row.cells.contains_key(&aspect) => Edit::Remove(entity, aspect),
            1 | 2 => Edit::Move(entity, self.scope(rng)),
            _ => Edit::Delete(entity),
        }
    }

    fn scope(&self, rng: &mut Rng) -> ScopeKey {
        *rng.pick(&self.scopes).expect("a pool has scopes")
    }

    /// Placed in any cluster, so that a move may or may not leave it.
    fn insert(&self, rng: &mut Rng, entity: EntityId) -> Edit {
        let mut cells = BTreeMap::new();
        for aspect in ASPECTS {
            if rng.chance(5, 6) {
                cells.insert(aspect, cell(rng, aspect, self.longest));
            }
        }
        let row = Row {
            cluster: rng.range(1, 6),
            scope: self.scope(rng),
            cells,
        };
        Edit::Insert(entity, row)
    }
}

/// A change to what the tenant sees: one shared row, or a whole scope.
fn rule(rng: &mut Rng, entity: EntityId) -> Edit {
    if rng.chance(2, 3) {
        let stance = [Some(true), Some(true), Some(false), None][rng.index(4)];
        return Edit::Rule(GrantTarget::Entity(entity), stance);
    }
    let scope = SCOPES[rng.index(SCOPES.len())];
    let stance = if OPEN.contains(&scope) {
        [Some(true), Some(true), Some(true), Some(false), None][rng.index(5)]
    } else {
        [Some(false), None][rng.index(2)]
    };
    Edit::Rule(GrantTarget::Scope(scope), stance)
}

impl Model {
    pub(super) fn sees(&self, principal: EntityId, entity: EntityId) -> bool {
        let Some(row) = self.rows.get(&entity) else {
            return false;
        };
        if principal == AUDITOR {
            return true;
        }
        let rules = [GrantTarget::Scope(row.scope), GrantTarget::Entity(entity)]
            .map(|target| self.rules.get(&target).copied());
        rules.contains(&Some(true)) && !rules.contains(&Some(false))
    }

    /// What `principal` sees of `aspect`, in entity order.
    pub(super) fn visible(
        &self,
        principal: EntityId,
        aspect: SchemaAspectId,
    ) -> Vec<(EntityId, Vec<Value>)> {
        (self.rows.iter())
            .filter(|(entity, _)| self.sees(principal, **entity))
            .filter_map(|(entity, row)| Some((*entity, row.cells.get(&aspect)?.clone())))
            .collect()
    }

    pub(super) fn apply(&mut self, edit: &Edit) {
        match edit {
            Edit::Insert(entity, row) => {
                self.rows.insert(*entity, row.clone());
            }
            Edit::Put(entity, aspect, fields) => {
                self.row(*entity).cells.insert(*aspect, fields.clone());
            }
            Edit::Remove(entity, aspect) => {
                self.row(*entity).cells.remove(aspect);
            }
            Edit::Move(entity, scope) => {
                let row = self.row(*entity);
                if row.scope != *scope {
                    // A row of no class goes to its new scope's own cluster.
                    (row.cluster, row.scope) = (scope.get(), *scope);
                }
            }
            Edit::Delete(entity) => {
                self.rows.remove(entity);
            }
            Edit::Rule(target, Some(allowed)) => {
                self.rules.insert(*target, *allowed);
            }
            Edit::Rule(target, None) => {
                self.rules.remove(target);
            }
        }
    }

    fn row(&mut self, entity: EntityId) -> &mut Row {
        self.rows.get_mut(&entity).expect("an edited row is there")
    }
}

/// Each target has one grant, whichever way it decides.
fn grant_of(target: GrantTarget) -> EntityId {
    let (table, slot) = match target {
        GrantTarget::Entity(entity) => (95, entity.slot()),
        GrantTarget::Scope(scope) => (96, scope.get()),
        GrantTarget::Branch(branch) => unreachable!("no rule on {branch:?}"),
    };
    EntityId::new(TableId::new(table), slot, 0)
}

pub(super) fn write(tx: &mut Tx, edit: &Edit) -> Result<(), Error> {
    match edit {
        Edit::Insert(entity, row) => {
            tx.insert(*entity, row.cluster, row.scope)?;
            (row.cells.iter())
                .try_for_each(|(aspect, fields)| tx.put(*entity, *aspect, fields.clone()))
        }
        Edit::Put(entity, aspect, fields) => tx.put(*entity, *aspect, fields.clone()),
        Edit::Remove(entity, aspect) => tx.remove(*entity, *aspect).map(drop),
        Edit::Move(entity, scope) => tx.move_scope(*entity, *scope).map(drop),
        Edit::Delete(entity) => tx.delete(*entity).map(drop),
        Edit::Rule(target, stance) => {
            let (id, read) = (grant_of(*target), Rights::of(&[Ability::Read]));
            match stance {
                Some(true) => tx.grant(&Grant::allow(id, TENANT, read, *target)),
                Some(false) => tx.grant(&Grant::deny(id, TENANT, read, *target)),
                None => tx.revoke(*target, id),
            }
        }
    }
}

/// Both readers, and the auditor's right to every scope.
pub(super) fn admit(tx: &mut Tx) -> Result<(), Error> {
    for principal in [AUDITOR, TENANT] {
        tx.set_principal(principal, true)?;
    }
    for scope in SCOPES {
        tx.grant(&Grant::allow(
            EntityId::new(TableId::new(97), scope.get(), 0),
            AUDITOR,
            Rights::of(&[Ability::Read]),
            GrantTarget::Scope(scope),
        ))?;
    }
    Ok(())
}

/// What the tenant is allowed before the first step.
pub(super) fn opening() -> Vec<Edit> {
    let allowed = OPEN.map(|scope| Edit::Rule(GrantTarget::Scope(scope), Some(true)));
    let denied = Edit::Rule(GrantTarget::Scope(SECRET), Some(false));
    allowed.into_iter().chain([denied]).collect()
}
