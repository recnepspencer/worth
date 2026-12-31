//! One cross-branch world: a governed home, an administrator who writes
//! every scope on every branch, the merger whose authority the oracle
//! judges, the branches forked so far with the denies each carries for
//! the merger, and the items written so far with the scope each lives in.
//!
//! The authority model is the generator's own record of the grants it
//! installed, never a decision read back from the home: the merger reads
//! and writes `OPEN`, reads `READONLY`, holds nothing on `SEALED`, and a
//! branch may veil reading or writing its rows from the merger.

use std::collections::BTreeMap;
use std::sync::Arc;

use worth_query_decl::{Ability, EntityId, EntityRef, ScopeKey};
use worth_query_host::{BranchId, GrantTarget, Home, Session, MAIN};
use worth_query_open::RamDisk;

use super::super::governed_home::{
    self, administer, administrator, allow, deny, enter, Gov, Item, SetClock, OPEN, READONLY,
};

/// What the merger may not do with a branch's rows.
#[derive(Clone, Copy, Debug, Default)]
pub struct Veil {
    pub read: bool,
    pub write: bool,
}

pub struct World {
    pub home: Home<Gov>,
    pub admin: EntityId,
    pub merger: EntityId,
    /// Every live branch, with the merger's veil on it.
    pub branches: BTreeMap<BranchId, Veil>,
    /// Every item ever written, with its scope.
    pub items: Vec<(EntityRef<Item>, ScopeKey)>,
    pub forks: u64,
}

impl World {
    pub fn create() -> Self {
        let clock = Arc::new(SetClock::at(governed_home::START));
        let home = governed_home::open(&RamDisk::new(), &clock);
        let admin = administrator(&home, MAIN);
        let merger = governed_home::register(&home, "merger");
        allow(
            &home,
            "merger open",
            merger,
            &[Ability::Read, Ability::Write],
            GrantTarget::Scope(OPEN),
        );
        allow(
            &home,
            "merger readonly",
            merger,
            &[Ability::Read],
            GrantTarget::Scope(READONLY),
        );
        enter(&home, merger, MAIN);
        Self {
            home,
            admin,
            merger,
            branches: BTreeMap::from([(MAIN, Veil::default())]),
            items: Vec::new(),
            forks: 0,
        }
    }

    /// `who`'s session on `branch`.
    pub fn on(&self, who: EntityId, branch: BranchId) -> Session<Gov> {
        let session = self.home.session(who).expect("a session opens");
        session.branches().switch(branch).expect("switches");
        session
    }

    /// Forks `from` as a new branch both principals may enter, veiled for
    /// the merger as `veil` says.
    pub fn fork(&mut self, from: BranchId, veil: Veil) -> BranchId {
        self.forks += 1;
        let name = format!("b{}", self.forks);
        let branch = (self.on(self.admin, from).branches().create(&name)).expect("forks");
        administer(&self.home, self.admin, branch);
        enter(&self.home, self.merger, branch);
        let target = GrantTarget::Branch(branch);
        if veil.read {
            deny(
                &self.home,
                &format!("veil read {name}"),
                self.merger,
                &[Ability::Read],
                target,
            );
        }
        if veil.write {
            deny(
                &self.home,
                &format!("veil write {name}"),
                self.merger,
                &[Ability::Write],
                target,
            );
        }
        self.branches.insert(branch, veil);
        branch
    }

    pub fn scope_of(&self, item: EntityId) -> ScopeKey {
        (self.items.iter())
            .find(|(known, _)| known.id() == item)
            .map(|(_, scope)| *scope)
            .expect("a known item")
    }

    /// Whether the model lets the merger read `item` on `branch`.
    pub fn readable(&self, item: EntityId, branch: BranchId) -> bool {
        let scope = self.scope_of(item);
        (scope == OPEN || scope == READONLY) && !self.branches[&branch].read
    }

    /// Whether the model lets the merger write `item` on `branch`.
    pub fn writable(&self, item: EntityId, branch: BranchId) -> bool {
        self.scope_of(item) == OPEN && !self.branches[&branch].write
    }
}
