//! Which durable work a publication may have moved, so a reader of one lane
//! sleeps through the others.

use worth_relational::{
    cell_expiry, ClusterSpec, Error, LoggedWrite, Staged, Step, SystemCluster, WorkInput,
    KEYED_RECORD_TABLE,
};
use worth_signal::{DeliveryCursor, Wakes};

use super::Home;

/// The lanes of durable work one publication may have moved.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WorkLaneMask(u8);

impl WorkLaneMask {
    /// When a schedule next fires.
    pub const SCHEDULES: Self = Self(1);
    /// When an effect next dispatches.
    pub const EFFECTS: Self = Self(1 << 1);
    /// When a lease next expires.
    pub const LEASES: Self = Self(1 << 2);
    /// How far the log can be shipped.
    pub const LOG: Self = Self(1 << 3);
    /// When a keyed record next expires.
    pub const EXPIRIES: Self = Self(1 << 4);
    /// What the home's own driver works from.
    pub const HOME_WORK: Self = Self::SCHEDULES
        .union(Self::EFFECTS)
        .union(Self::LEASES)
        .union(Self::EXPIRIES);
    const ALL: Self = Self::HOME_WORK.union(Self::LOG);

    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    /// Every lane published since `revisions` last read, which then wakes on
    /// the next publication. A reader that fell behind takes every lane.
    pub fn take(revisions: &DeliveryCursor<Self>) -> Result<Self, Error> {
        let (moved, missed) = revisions.poll()?;
        if missed > 0 {
            revisions.changed()?;
            return Ok(Self::ALL);
        }
        Ok((moved.iter()).fold(Self::default(), |lanes, moved| lanes.union(**moved)))
    }

    /// The lanes `staged` may move.
    pub(super) fn of(staged: &Staged) -> Self {
        let mut lanes = match staged.rewind.is_some() {
            true => Self::LOG.union(Self::SCHEDULES),
            false => Self::LOG,
        };
        for change in &staged.changes {
            lanes = lanes.union(Self::written(change.key.cluster()));
        }
        for step in &staged.steps {
            let moved = match step {
                Step::Home {
                    writes, effects, ..
                } => {
                    let enqueued = match effects.is_empty() {
                        true => Self::default(),
                        false => Self::EFFECTS,
                    };
                    (writes.iter()).fold(enqueued, |lanes, write| {
                        lanes.union(Self::written(deciding(write)))
                    })
                }
                // A branch's own effects are withdrawn with its plane.
                Step::DropPlane(_) | Step::Incarnation(_) => Self::ALL,
                // A commit leaves its branch's liveness alone.
                Step::Ref(..) if staged.commit.is_some() => Self::default(),
                Step::Ref(..) => Self::SCHEDULES,
                Step::Graph(_) | Step::Derived(..) | Step::Fork(..) => Self::default(),
            };
            lanes = lanes.union(moved);
        }
        lanes
    }

    /// The lanes a write in `cluster` may move, as the cluster declares.
    fn written(cluster: u64) -> Self {
        match ClusterSpec::declared(cluster).map(|laws| laws.work) {
            None | Some(WorkInput::Idle) => Self::default(),
            Some(WorkInput::Schedules) => Self::SCHEDULES,
            Some(WorkInput::Effects) => Self::EFFECTS,
            Some(WorkInput::SchedulesAndEffects) => Self::SCHEDULES.union(Self::EFFECTS),
            Some(WorkInput::Leases) => Self::LEASES,
            Some(WorkInput::Expiries) => Self::EXPIRIES,
        }
    }
}

/// The cluster whose laws say what work `write` decides. The log carries an
/// expiring record without the expiry row the row space projects from it,
/// so the record answers for that row.
fn deciding(write: &LoggedWrite) -> u64 {
    let cluster = write.key.cluster();
    let keyed =
        cluster == SystemCluster::Records.id() && write.key.entity().table() == KEYED_RECORD_TABLE;
    match write.after.as_ref().filter(|_| keyed).map(cell_expiry) {
        None | Some(Ok(None)) => cluster,
        Some(_) => SystemCluster::RecordExpiries.id(),
    }
}

impl Home {
    /// Observe the installation of a new durable work basis. Reading the
    /// cursor before the indexes ensures a concurrent publication wakes us.
    pub fn work_revisions(&self) -> DeliveryCursor<WorkLaneMask> {
        self.shared.revisions.cursor()
    }

    pub(super) fn publish_lanes(&self, lanes: WorkLaneMask) -> Option<Wakes> {
        (self.shared.revisions.observed()).then(|| self.shared.revisions.publish(lanes))
    }

    /// The durable log may reach further, though readers see no new root.
    /// Call it past every lock a reader of the log takes.
    pub(super) fn log_covered(&self) {
        if let Some(wakes) = self.publish_lanes(WorkLaneMask::LOG) {
            wakes.notify();
        }
    }
}
