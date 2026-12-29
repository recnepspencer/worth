//! A home holding everything a lifecycle operation can act on — diverged
//! branches, a gesture over a workspace branch, pending and claimed effects, a due schedule — on
//! media whose manifest publication can be failed, so a close can be left
//! sealed (the failure fuses the store until the home reopens). A world is built for one principal and brought to one state.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use cad_graph_court::{clock, config, reader, SCOPE};
use worth_authz::{
    Ability, AbilityId, BranchProtection, FieldPolicy, Grant, GrantTarget, RebacPolicy, Rights,
};
use worth_home::EffectPin;
use worth_home::{ForkNote, Home, MergeOptions};
use worth_id::{BranchId, CommitId, EntityId, SchemaAspectId, TableId};
use worth_relational::{
    AspectDecl, DurabilityPolicy, EffectIntent, EffectPayload, Error, HomeLifecycle, ScheduleSpec,
    Schema, Sharing, Tx, MAIN,
};
use worth_signal::{MissedTicks, Temporal, TickSpan};
use worth_store::{
    AchievedDurability, Error as StoreError, Media, MediaCounterObserver, MediaOp, RamDisk,
    RamMedia, SyncStrength,
};
use worth_value::{InlineBytes, ManualClock, Value};

pub(super) const ITEM: TableId = TableId::new(80);
pub(super) const VALUE: SchemaAspectId = SchemaAspectId::new(80);
/// Holds rights on `SCOPE` and on `MAIN` (and so on its forks).
pub(super) const GRANTED: EntityId = EntityId::new(TableId::new(81), 1, 0);
/// Active, and holds no right at all.
pub(super) const STRANGER: EntityId = EntityId::new(TableId::new(81), 2, 0);
/// Holds write and merge on `SCOPE` and on `MAIN`, may commit to `MAIN`
/// (and so to its forks), and may read or enter nowhere.
pub(super) const UNREAD: EntityId = EntityId::new(TableId::new(81), 3, 0);
/// The ability a program transition needs.
pub(super) const TRANSITION: Ability =
    Ability::Custom(AbilityId::named("cad.lifecycle", "transition"));
pub(super) const ACTION: u64 = 4;
const SCHEDULE: EntityId = EntityId::new(TableId::new(83), 1, 0);

fn schema() -> Schema {
    Schema::builder()
        .table(ITEM)
        .aspect(AspectDecl::fields(VALUE, ITEM, &[FieldPolicy::Open]))
        .program_transitions(TRANSITION)
        .policy(RebacPolicy::new().with_abilities(Rights::NONE.with(TRANSITION)))
        .build()
        .expect("the lifecycle schema is valid")
}

/// RAM media whose manifest publication fails while armed.
struct Faulting {
    inner: RamMedia,
    armed: Arc<AtomicBool>,
}

impl Media for Faulting {
    fn lock(&self) -> Result<worth_store::WriterLease, StoreError> {
        self.inner.lock()
    }
    fn exclude_readers(
        &self,
        name: &str,
    ) -> Result<Option<worth_store::ReaderExclusion>, StoreError> {
        self.inner.exclude_readers(name)
    }

    fn read_range(&self, name: &str, offset: u64, len: usize) -> Result<Vec<u8>, StoreError> {
        self.inner.read_range(name, offset, len)
    }
    fn write_at(&self, name: &str, offset: u64, bytes: &[u8]) -> Result<(), StoreError> {
        self.inner.write_at(name, offset, bytes)
    }
    fn append(&self, name: &str, bytes: &[u8]) -> Result<u64, StoreError> {
        self.inner.append(name, bytes)
    }
    fn sync(&self, name: &str, strength: SyncStrength) -> Result<AchievedDurability, StoreError> {
        self.inner.sync(name, strength)
    }
    fn sync_namespace(&self, dir: &str) -> Result<(), StoreError> {
        self.inner.sync_namespace(dir)
    }
    fn atomic_replace(&self, name: &str, bytes: &[u8]) -> Result<(), StoreError> {
        if name == "manifest" && self.armed.load(Ordering::SeqCst) {
            return Err(StoreError::Media {
                op: MediaOp::AtomicReplace,
                name: name.to_owned(),
                kind: std::io::ErrorKind::Other,
                detail: "the court failed the manifest publication".to_owned(),
            });
        }
        self.inner.atomic_replace(name, bytes)
    }
    fn truncate(&self, name: &str, len: u64) -> Result<(), StoreError> {
        self.inner.truncate(name, len)
    }
    fn remove(&self, name: &str) -> Result<(), StoreError> {
        self.inner.remove(name)
    }
    fn list(&self, dir: &str) -> Result<Vec<String>, StoreError> {
        self.inner.list(dir)
    }
    fn stat(&self, name: &str) -> Result<Option<u64>, StoreError> {
        self.inner.stat(name)
    }
    fn observer(&self) -> MediaCounterObserver {
        self.inner.observer()
    }
}

pub(super) struct World {
    pub(super) home: Home,
    /// What the home's media holds, to reopen it on.
    disk: RamDisk,
    pub(super) clock: Arc<ManualClock>,
    /// The principal principal-bound operations run as.
    pub(super) who: EntityId,
    pub(super) item: EntityId,
    pub(super) feature: BranchId,
    pub(super) spare: BranchId,
    pub(super) feature_commit: CommitId,
    pub(super) main_commit: CommitId,
    /// A merge of `feature` into `MAIN`, undone on `MAIN`.
    pub(super) undone_merge: CommitId,
    /// A fork of `MAIN` taken while the undone merge was its head, so its
    /// history holds the merge whatever later commits do to `MAIN`.
    pub(super) merged_line: BranchId,
    pub(super) gesture: BranchId,
    pub(super) pending: u64,
    pub(super) claim: EffectPin,
    /// Holders the closing state waits for, kept to act on there.
    pub(super) session_as: Option<Tx>,
}

fn write(tx: &mut Tx, item: EntityId, value: i64) -> Result<(), Error> {
    tx.put(item, VALUE, vec![Value::Int(value)])
}

fn grant(tx: &mut Tx, slot: u64, who: EntityId, rights: &[Ability], target: GrantTarget) {
    let id = EntityId::new(TableId::new(82), slot, 0);
    tx.grant(&Grant::allow(id, who, Rights::of(rights), target))
        .expect("the grant is written");
}

/// Commits an enqueued effect on `MAIN`; answers its id.
fn enqueue(home: &Home, item: EntityId) -> u64 {
    let (_, receipt) = home
        .act(MAIN, |tx| {
            write(tx, item, 5)?;
            tx.enqueue_effect(EffectIntent {
                destination: 7,
                operation: 1,
                payload: EffectPayload::Inline(InlineBytes::from_array(&[1])),
                max_sends: None,
            });
            Ok(())
        })
        .expect("the effect is enqueued");
    *receipt.effects().first().expect("one effect")
}

impl World {
    /// A world whose principal-bound operations run as `who`, brought to
    /// `state`.
    pub(super) fn new(state: HomeLifecycle, who: EntityId) -> Self {
        let (armed, clock) = (Arc::new(AtomicBool::new(false)), clock());
        let disk = RamDisk::new();
        let media = Faulting {
            inner: RamMedia::new(&disk),
            armed: armed.clone(),
        };
        let home = Home::open(media, schema(), config(&clock))
            .expect("opens")
            .0;
        let rights = [Ability::Read, Ability::Write, Ability::Merge, TRANSITION];
        let ((item, other), _) = home
            .act(MAIN, |tx| {
                reader(tx)?;
                tx.set_principal(GRANTED, true)?;
                tx.set_principal(STRANGER, true)?;
                tx.set_principal(UNREAD, true)?;
                grant(tx, 1, GRANTED, &rights, GrantTarget::Scope(SCOPE));
                let lifecycle = [Ability::Enter, Ability::Commit, Ability::Fork];
                let on_main = [&rights[..], &lifecycle].concat();
                grant(tx, 2, GRANTED, &on_main, GrantTarget::Branch(MAIN));
                let unread = [Ability::Write, Ability::Merge];
                grant(tx, 3, UNREAD, &unread, GrantTarget::Scope(SCOPE));
                let unread_on_main = [&unread[..], &[Ability::Commit]].concat();
                grant(tx, 4, UNREAD, &unread_on_main, GrantTarget::Branch(MAIN));
                let (item, other) = (tx.create(ITEM, 1, SCOPE)?, tx.create(ITEM, 1, SCOPE)?);
                write(tx, item, 0)?;
                write(tx, other, 0)?;
                Ok((item, other))
            })
            .expect("the world is seeded");
        let feature = home
            .fork(MAIN, DurabilityPolicy::MemoryOnly, ForkNote::None)
            .expect("forks");
        let spare = home
            .fork(MAIN, DurabilityPolicy::MemoryOnly, ForkNote::None)
            .expect("forks");
        let (_, on_feature) = home
            .act(feature, |tx| write(tx, other, 1))
            .expect("commits");
        let (claimed, pending) = (enqueue(&home, item), enqueue(&home, item));
        let claim = super::super::effect_reports::abandon(&home);
        assert_eq!(claim.effect(), claimed);
        let mut world = Self {
            home,
            disk,
            clock,
            who,
            item,
            feature,
            spare,
            feature_commit: on_feature.commit().expect("a commit"),
            main_commit: on_feature.commit().expect("a commit"),
            undone_merge: on_feature.commit().expect("a commit"),
            merged_line: spare,
            gesture: feature,
            pending,
            claim,
            session_as: None,
        };
        world.schedule_as(who);
        let (_, on_main) = world
            .home
            .act(MAIN, |tx| write(tx, item, 1))
            .expect("commits");
        world.main_commit = on_main.commit().expect("a commit");
        (world.undone_merge, world.merged_line) = world.merge_and_undo();
        let workspace = world
            .home
            .fork(MAIN, DurabilityPolicy::MemoryOnly, ForkNote::None);
        let workspace = workspace.expect("forks");
        world.gesture = world
            .home
            .begin_gesture(workspace, None)
            .expect("opens a gesture");
        let gesture = world.gesture;
        let drawn = world.home.act(gesture, |tx| write(tx, other, 7));
        drawn.expect("draws on the gesture");
        world.bring_to(state, &armed);
        world
    }

    /// Defines the due schedule as `definer`, whose rights its firings run
    /// under, and lets one period pass so it is due. The definer may commit
    /// only while defining and activating it: that grant is revoked before
    /// the first occurrence fires.
    fn schedule_as(&self, definer: EntityId) {
        let item = self.item;
        self.home
            .register_action(ACTION, move |tx, _| write(tx, item, 9))
            .expect("registers");
        let period = TickSpan::new(1_000_000).expect("a period");
        let every = Temporal::Interval {
            period,
            missed: MissedTicks::CollapseToOne,
        };
        let defining = EntityId::new(TableId::new(82), 5, 0);
        let on_main = GrantTarget::Branch(MAIN);
        (self.home)
            .act(MAIN, |tx| {
                grant(tx, 5, definer, &[Ability::Commit], on_main);
                Ok(())
            })
            .expect("the definer may commit");
        let mut tx = self.home.begin(MAIN, Some(definer.into())).expect("begins");
        tx.define_schedule(ScheduleSpec::new(SCHEDULE, every, ACTION))
            .expect("defines");
        self.home
            .commit(tx)
            .into_result()
            .expect("the definition commits");
        self.home.fire_due(MAIN).expect("the schedule activates");
        (self.home)
            .act(MAIN, |tx| tx.revoke(on_main, defining))
            .expect("the definer's commit grant is revoked");
        self.clock
            .advance(Duration::from_secs(1))
            .expect("advances");
    }

    /// Merges `feature` into `MAIN`, forks the merged line, and undoes the
    /// merge on `MAIN`; answers the merge and the line.
    fn merge_and_undo(&self) -> (CommitId, BranchId) {
        let options = MergeOptions::default();
        let merged = self.home.merge_branch(MAIN, self.feature, &options, None);
        let merge = merged.expect("merges").commit().expect("a merge commit");
        let line = self
            .home
            .fork(MAIN, DurabilityPolicy::MemoryOnly, ForkNote::None);
        let line = line.expect("forks the merged line");
        self.home
            .undo(&self.home.expected_head(MAIN).unwrap(), None)
            .expect("undoes the merge");
        (merge, line)
    }

    fn bring_to(&mut self, state: HomeLifecycle, armed: &AtomicBool) {
        match state {
            HomeLifecycle::Open => {}
            HomeLifecycle::Closing => {
                self.session_as = Some(
                    self.home
                        .begin(MAIN, Some(self.who.into()))
                        .expect("begins"),
                );
                assert!(matches!(self.home.close(), Err(Error::HoldersRemain(_))));
            }
            HomeLifecycle::Sealed => {
                self.release();
                armed.store(true, Ordering::SeqCst);
                let failed = self.home.close();
                armed.store(false, Ordering::SeqCst);
                assert!(failed.is_err(), "the final checkpoint failed");
            }
            HomeLifecycle::Closed => {
                self.release();
                self.home.close().expect("closes");
            }
        }
        assert_eq!(self.home.lifecycle(), state);
    }

    /// The home reopened on what its media holds.
    pub(super) fn reopened(self) -> Home {
        let Self {
            home, disk, clock, ..
        } = self;
        drop(home);
        Home::open(RamMedia::new(&disk), schema(), config(&clock))
            .expect("reopens")
            .0
    }

    /// Lets go of every holder, keeping their (now stale) handles.
    fn release(&self) {
        self.home.cancel_gesture(self.gesture).expect("cancels");
        let completed = worth_relational::ReconcileOutcome::Confirmed;
        self.home.report(self.claim, completed).expect("settles");
    }

    /// Shares `branch` under `protection`.
    pub(super) fn protect(&self, branch: BranchId, protection: BranchProtection) {
        let shared = Sharing::Shared(protection);
        self.home.set_sharing(branch, shared, None).expect("shares");
    }

    /// The item's value on `MAIN`.
    pub(super) fn value(&self) -> Option<Vec<Value>> {
        let mut tx = self.home.begin(MAIN, None).expect("begins");
        tx.get(self.item, VALUE).expect("reads")
    }
}
