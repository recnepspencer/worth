//! Children restored from the archive, judged by what was seen at their
//! point and at the archive's end.

use std::collections::BTreeSet;
use std::sync::Arc;

use dst_court::Trace;
use worth_home::{inspect_prefix, Home, HomeConfig, LaterAuthority, PrefixReport, Restored};
use worth_id::HomeId;
use worth_relational::{Error, MAIN};
use worth_store::{FaultPlan, RamDisk, RamMedia, RecoveryLimits, StoreSource, VerifiedChain};

use super::access::{look, Access, Seen};
use super::authority::schema;
use super::world::{World, DEPLOYMENT, RELEASE};
use crate::suite::power_loss::{crash_within, crashed};

const CHILD: HomeId = HomeId::from_bytes([0xCD; 16]);

/// A report as an operator read it: for which point, with the archive
/// ending where.
pub(super) struct Inspection {
    point: u64,
    end: u64,
    report: PrefixReport,
}

/// What the oracle saw on either side of a restore.
struct Cut {
    point: u64,
    end: u64,
    then: Seen,
    /// What the archive's end left of the rights on the point's branches.
    left: Access,
    /// The step-ups spent by the archive's end.
    spent: BTreeSet<u64>,
}

impl Cut {
    fn lost(&self) -> bool {
        !self.then.access.is_subset(&self.left)
    }
}

/// How one restore ended.
enum Ended {
    /// It published a child, or was refused one.
    Decided(Option<Home>),
    /// The power failed first.
    Unpublished,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Decision {
    Refuse,
    Apply,
    Acknowledge,
}

impl Decision {
    fn published(self) -> &'static str {
        match self {
            Self::Refuse => "refuse: published",
            Self::Apply => "apply: published",
            Self::Acknowledge => "acknowledge: published",
        }
    }

    fn withheld(self) -> &'static str {
        match self {
            Self::Refuse => "refuse: withheld",
            Self::Apply => "apply: withheld",
            Self::Acknowledge => "acknowledge: withheld",
        }
    }
}

impl World {
    fn point(&mut self, end: u64) -> u64 {
        let base = self.base.cut.through;
        // Mostly a recent point: far ones have nearly always lost something.
        let reach = if self.rng.chance(1, 2) { 4 } else { end - base };
        end - self.rng.below(reach.min(end - base) + 1)
    }

    /// Reads what the archive withdraws after some point.
    pub(super) fn inspect(&mut self, step: usize, trace: &mut Trace) {
        let Some((chain, end)) = self.archived() else {
            return;
        };
        let point = self.point(end);
        trace.op(step, format_args!("inspect {point} of {end}"));
        let report = self.report(&chain, point);
        let found = report.later_revocations;
        trace.note(format_args!("{found:?}"));
        let spent = |lsn| self.sightings.at(lsn).spent.len() as u64;
        assert_eq!(found.through, end);
        assert_eq!(found.spent_nonces, spent(end) - spent(point));
        self.read = Some(Inspection { point, end, report });
    }

    fn report(&self, chain: &VerifiedChain, point: u64) -> PrefixReport {
        inspect_prefix(
            chain,
            chain.point(point).expect("the archive covers the point"),
            self.base.cut.home,
            (DEPLOYMENT, RELEASE),
            &schema(&self.policy),
            RecoveryLimits::default(),
        )
        .expect("an archived point inspects")
    }

    /// Restores an archived point and judges what came of it.
    pub(super) fn restore(&mut self, step: usize, trace: &mut Trace) {
        let Some((chain, end)) = self.archived() else {
            return;
        };
        let decision = *self
            .rng
            .pick(&[Decision::Refuse, Decision::Apply, Decision::Acknowledge])
            .expect("the pool is full");
        let (point, later, current) = match (decision, &self.read) {
            (Decision::Acknowledge, None) => return,
            (Decision::Acknowledge, Some(read)) => {
                let later = LaterAuthority::Acknowledge(Box::new(read.report));
                (read.point, later, read.end == end)
            }
            (Decision::Refuse, _) => (self.point(end), LaterAuthority::Refuse, true),
            (Decision::Apply, _) => (self.point(end), LaterAuthority::Apply, true),
        };
        trace.op(
            step,
            format_args!("restore {point} of {end}: {decision:?}, read now: {current}"),
        );
        let cut = Cut {
            point,
            end,
            then: self.sightings.at(point).clone(),
            left: self.sightings.left(point, end),
            spent: self.sightings.at(end).spent.clone(),
        };
        let found = self.report(&chain, point);
        trace.note(format_args!("{:?}", found.later_revocations));
        let disk = RamDisk::new();
        let Ended::Decided(child) = self.attempt(&chain, &disk, later, &found) else {
            self.coverage.note("restore lost power before publishing");
            return;
        };
        let later = found.later_revocations;
        let published = match decision {
            Decision::Refuse => later.is_empty(),
            Decision::Apply => later.inapplicable == 0,
            Decision::Acknowledge => later.is_empty() || current,
        };
        assert_eq!(child.is_some(), published, "{decision:?} of {later:?}");
        let Some(child) = child else {
            self.coverage.note(decision.withheld());
            return;
        };
        self.coverage.note(decision.published());
        let seen = look(&child, &self.cast).expect("a child reads");
        self.judge(decision, &cut, &seen);
        if self.rng.chance(1, 4) {
            drop(child);
            disk.crash();
            let child = self.survivor(&disk).expect("a published child reopens");
            let again = look(&child, &self.cast).expect("a reopened child reads");
            assert_eq!(again, seen, "a child changed over a restart");
            self.coverage.note("child reopened");
        }
    }

    /// Restores the point of `found` onto `disk`, which may lose power.
    fn attempt(
        &mut self,
        chain: &VerifiedChain,
        disk: &RamDisk,
        later: LaterAuthority,
        found: &PrefixReport,
    ) -> Ended {
        let fails = self.rng.chance(1, 6);
        let plan = if fails {
            crash_within(&mut self.rng, 30)
        } else {
            FaultPlan::none()
        };
        match self.publish(chain, found.point.lsn(), (disk, plan), later) {
            Ok(Restored::Child(child, report)) => {
                assert_eq!(report, *found, "a child was published under another report");
                Ended::Decided(Some(*child))
            }
            Ok(Restored::RevokedLater(report)) => {
                assert_eq!(*report, *found, "a refusal told another report");
                assert!(disk.contents("manifest").is_none(), "a refusal published");
                Ended::Decided(None)
            }
            Err(error) => {
                assert!(fails && crashed(&error), "the restore failed: {error:?}");
                disk.crash();
                let Some(child) = self.survivor(disk) else {
                    return Ended::Unpublished;
                };
                self.coverage.note("restore lost power after publishing");
                Ended::Decided(Some(child))
            }
        }
    }

    fn publish(
        &self,
        chain: &VerifiedChain,
        point: u64,
        (disk, plan): (&RamDisk, FaultPlan),
        later: LaterAuthority,
    ) -> Result<Restored, Error> {
        Home::restore(
            StoreSource::Shared(Arc::new(RamMedia::with_faults(disk, plan))),
            schema(&self.policy),
            HomeConfig::new(CHILD, self.clock.clone()).birth_key(crate::suite::birth_key()),
            (self.base.cut.home, DEPLOYMENT, RELEASE),
            (
                chain,
                chain.point(point).expect("the archive covers the point"),
                RecoveryLimits::default(),
            ),
            later,
        )
    }

    /// The child `disk` holds, if its restore got as far as publishing one.
    fn survivor(&self, disk: &RamDisk) -> Option<Home> {
        disk.contents("manifest")?;
        let child = Home::open_isolated(
            StoreSource::Shared(Arc::new(RamMedia::new(disk))),
            schema(&self.policy),
            HomeConfig::new(CHILD, self.clock.clone()).birth_key(crate::suite::birth_key()),
            (self.base.cut.home, DEPLOYMENT, RELEASE),
        );
        match child {
            Ok(child) => Some(child),
            // The store was made and its one checkpoint was not.
            Err(Error::Corrupt("missing isolated checkpoint")) => None,
            Err(error) => panic!("a published child does not open: {error:?}"),
        }
    }

    fn judge(&mut self, decision: Decision, cut: &Cut, child: &Seen) {
        assert_eq!(
            child.branches, cut.then.branches,
            "a child has other branches"
        );
        let (lost, later_spent) = (cut.lost(), cut.spent != cut.then.spent);
        let told = format!("{} of {}", cut.point, cut.end);
        if decision == Decision::Apply {
            let least = &cut.then.access & &cut.left;
            let beyond: Vec<_> = child.access.difference(&least).collect();
            assert!(beyond.is_empty(), "{told} opened {beyond:?}");
            assert_eq!(child.spent, cut.spent, "{told} takes a spent step-up");
            if lost && !child.access.is_empty() {
                self.coverage
                    .note("applied a loss and still opened something");
            }
            let on_a_fork = |right: &&_| {
                let (_, branch, _, _) = **right;
                branch != MAIN
            };
            let gone = cut.then.access.difference(&child.access);
            if gone.filter(|right| on_a_fork(right)).count() > 0 {
                self.coverage.note("applied a loss on a fork");
            }
            if later_spent {
                self.coverage.note("applied a later spend");
            }
        } else {
            assert_eq!(child.access, cut.then.access, "{told} is not the point");
            assert_eq!(child.spent, cut.then.spent, "{told} is not the point");
            if decision == Decision::Refuse {
                assert!(!lost, "{told} returned lost access unasked");
                assert!(!later_spent, "{told} returned a spent step-up unasked");
            } else if lost {
                self.coverage.note("acknowledged a loss");
            }
            if later_spent {
                self.coverage
                    .note("accepted a later spend by acknowledgement");
            }
        }
        let now = &self.sightings.at(cut.end).branches;
        if !cut.then.branches.is_subset(now) {
            self.coverage.note("restored a branch deleted since");
            let mut gone = cut.then.access.difference(&cut.left);
            if gone.any(|right| !now.contains(&right.1)) {
                self.coverage
                    .note("lost access before a branch was deleted");
            }
        }
    }
}
