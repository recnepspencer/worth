//! A model home on a RAM disk, and the small acts the courts repeat.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use cad_graph_court::{clock, config, face_box, reader, schema, BOUNDS, FACE, SCOPE, TAG};
use worth_authz::{Ability, Grant, GrantTarget, Rights};
use worth_home::{CommitOutcome, Home};
use worth_id::{EntityId, ScopeKey, TableId};
use worth_relational::{ConflictReason, Error, Tx, MAIN};
use worth_store::{RamDisk, RamMedia};
use worth_value::{ManualClock, Value};

pub(crate) struct Court {
    pub(crate) disk: RamDisk,
    pub(crate) clock: Arc<ManualClock>,
    pub(crate) calls: Arc<AtomicUsize>,
    pub(crate) home: Home,
}

impl Court {
    /// A fresh home whose reader may read `SCOPE`.
    pub(crate) fn new() -> Self {
        let (disk, clock, calls) = (RamDisk::new(), clock(), Arc::new(AtomicUsize::new(0)));
        let home = Self::open_on(&disk, &clock, &calls);
        home.act(MAIN, reader).unwrap();
        Self {
            disk,
            clock,
            calls,
            home,
        }
    }

    fn open_on(disk: &RamDisk, clock: &Arc<ManualClock>, calls: &Arc<AtomicUsize>) -> Home {
        Home::open(RamMedia::new(disk), schema(calls.clone()), config(clock))
            .unwrap()
            .0
    }

    /// Power loss, then a reopen of the same disk.
    pub(crate) fn crash_and_reopen(self) -> Self {
        let Self {
            disk,
            clock,
            calls,
            home,
        } = self;
        disk.crash();
        drop(home);
        let home = Self::open_on(&disk, &clock, &calls);
        Self {
            disk,
            clock,
            calls,
            home,
        }
    }

    pub(crate) fn producer_calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    /// Commits a face tagged `tag` and returns it.
    pub(crate) fn face(&self, tag: i64) -> EntityId {
        self.home.act(MAIN, |tx| face_in(tx, SCOPE, tag)).unwrap().0
    }

    pub(crate) fn tag_of(&self, face: EntityId) -> Option<i64> {
        match self
            .home
            .begin(MAIN, None)
            .unwrap()
            .get(face, TAG)
            .unwrap()?
            .first()
        {
            Some(Value::Int(tag)) => Some(*tag),
            _ => None,
        }
    }

    /// Activates `who` with `abilities` on `SCOPE`, able to enter and
    /// commit to `MAIN`; returns the `SCOPE` grant.
    pub(crate) fn admit(&self, who: EntityId, abilities: &[Ability]) -> EntityId {
        let grant = EntityId::new(TableId::new(97), who.slot(), 0);
        self.home
            .act(MAIN, |tx| {
                tx.set_principal(who, true)?;
                tx.grant(&Grant::allow(
                    grant,
                    who,
                    Rights::of(abilities),
                    GrantTarget::Scope(SCOPE),
                ))?;
                tx.grant(&Grant::allow(
                    EntityId::new(TableId::new(76), who.slot(), 0),
                    who,
                    Rights::of(&[Ability::Enter, Ability::Commit]),
                    GrantTarget::Branch(MAIN),
                ))?;
                Ok(())
            })
            .unwrap();
        grant
    }

    pub(crate) fn revoke(&self, grant: EntityId) {
        self.home
            .act(MAIN, |tx| {
                tx.revoke(GrantTarget::Scope(SCOPE), grant)?;
                Ok(())
            })
            .unwrap();
    }
}

pub(crate) fn face_in(tx: &mut Tx, scope: ScopeKey, tag: i64) -> Result<EntityId, Error> {
    let face = tx.create(FACE, 0, scope)?;
    tx.put(face, BOUNDS, face_box(0, tag.unsigned_abs() as usize))?;
    tx.put(face, TAG, vec![Value::Int(tag)])?;
    Ok(face)
}

pub(crate) fn conflict(outcome: CommitOutcome) -> ConflictReason {
    match outcome {
        CommitOutcome::ProvenNoEffect(Error::Conflict(reason)) => reason,
        other => panic!("expected a refused conflict, got {other:?}"),
    }
}

pub(crate) fn person(slot: u64) -> EntityId {
    EntityId::new(TableId::new(96), slot, 0)
}
