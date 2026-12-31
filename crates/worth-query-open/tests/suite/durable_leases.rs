//! Public lease CAS, disclosure and co-publication on real Home rows.

use std::sync::Arc;
use std::time::Duration;
use worth_query_ops::LeaseState;
use worth_query_ops::PinnedSnapshotOpsExt;

use worth_query_decl::{Ability, EntityId, EntityRef, Timestamp};
use worth_query_host::{Error, GrantTarget, Home, HomeId, Session, SnapshotRead};
use worth_query_open::{CursorKey, HomeConfig, ManualClock, RamDisk, RamMedia};

use super::fixture::org::{
    organize, owner_grant, staff, Employee, Org, OrgHooks, OrgOp, Organize, STAFF,
};
use super::fixture::{clock, text, HOME};

mod authority;
mod deadlines;
mod recovery;
mod work;

const TTL: Duration = Duration::from_secs(10);

fn config(id: HomeId, time: &Arc<ManualClock>) -> HomeConfig {
    HomeConfig::new(id, time.clone(), CursorKey::new([3; 32]))
}

pub(super) fn acquire_op(
    subject: EntityId,
    holder: EntityId,
    prior: Option<u64>,
    ttl: Duration,
) -> OrgOp {
    OrgOp::AcquireLease {
        subject_bytes: subject.to_le_bytes(),
        holder_bytes: holder.to_le_bytes(),
        prior,
        ttl_secs: ttl.as_secs(),
        ttl_nanos: ttl.subsec_nanos(),
    }
}

pub(super) fn renew_op(subject: EntityId, generation: u64, ttl: Duration) -> OrgOp {
    OrgOp::RenewLease {
        subject_bytes: subject.to_le_bytes(),
        generation,
        ttl_secs: ttl.as_secs(),
        ttl_nanos: ttl.subsec_nanos(),
    }
}

pub(super) fn release_op(subject: EntityId, generation: u64) -> OrgOp {
    OrgOp::ReleaseLease {
        subject_bytes: subject.to_le_bytes(),
        generation,
    }
}

struct Office {
    home: Home<Org>,
    hooks: OrgHooks,
    time: Arc<ManualClock>,
    admin: Session<Org>,
    subject: EntityRef<Employee>,
    holder: EntityId,
}

impl Office {
    fn open(disk: &RamDisk, time: Arc<ManualClock>) -> Self {
        let hooks = OrgHooks::default();
        let home = worth_query_open::HomeBuilder::new(RamMedia::new(disk), config(HOME, &time))
            .provide(hooks.clone())
            .open()
            .unwrap()
            .0;
        let admin = home
            .session(staff(&home, "admin", &[Ability::Read, Ability::Write]))
            .unwrap();
        let subject = place(&home, &admin, "unassigned");
        let holder = staff(&home, "holder", &[Ability::Read]);
        Self {
            home,
            hooks,
            time,
            admin,
            subject,
            holder,
        }
    }

    fn acquire(&self, prior: Option<u64>) -> Result<LeaseState, Error> {
        organize(
            &self.admin,
            Organize::one(acquire_op(self.subject.id(), self.holder, prior, TTL)),
        )
        .map(|res| res.leases[0])
    }

    fn state(&self) -> Option<LeaseState> {
        self.admin
            .pin()
            .and_then(|pin| pin.lease(self.subject.id()))
            .unwrap()
    }
}

fn place(home: &Home<Org>, admin: &Session<Org>, name: &str) -> EntityRef<Employee> {
    let who = staff(home, name, &[]);
    organize(
        admin,
        Organize::one(OrgOp::PlaceEmployee {
            scope: None,
            who_bytes: who.to_le_bytes(),
            name: text(name),
        }),
    )
    .unwrap()
    .employees[0]
}

fn office() -> Office {
    Office::open(&RamDisk::new(), clock())
}

fn changed<T>(result: Result<T, Error>) {
    assert!(matches!(result, Err(ref e) if e.code() == "REL_LEASE_CHANGED"));
}

#[test]
fn only_first_creation_accepts_none_and_release_preserves_the_generation() {
    let o = office();
    let s = o.subject.id();
    let pin = o.admin.pin().unwrap();
    assert_eq!(pin.lease(s).unwrap(), None);
    changed(o.acquire(Some(0)));
    let first = o.acquire(None).unwrap();
    assert_eq!(
        first,
        LeaseState {
            subject: s,
            holder: o.holder,
            generation: 1,
            revision: 1,
            term: 0,
            released: false,
            expires_at: Timestamp::from_unix_micros(11_000_000),
        }
    );
    assert_eq!(pin.lease(s).unwrap(), Some(first));
    changed(o.acquire(None));
    changed(o.acquire(Some(1)));
    changed(organize(&o.admin, Organize::one(release_op(s, 2))));
    let holder = o.home.session(o.holder).unwrap();
    organize(&holder, Organize::one(release_op(s, 1))).unwrap();
    assert_eq!(
        o.state(),
        Some(LeaseState {
            released: true,
            revision: 2,
            ..first
        })
    );
    changed(organize(&holder, Organize::one(release_op(s, 1))));
    changed(organize(&o.admin, Organize::one(renew_op(s, 1, TTL * 2))));
    changed(o.acquire(None));
    changed(o.acquire(Some(2)));
    let second = o.acquire(Some(1)).unwrap();
    assert_eq!(
        (second.generation, second.revision, second.released),
        (2, 3, false)
    );
    changed(organize(&o.admin, Organize::one(release_op(s, 1))));
    assert_eq!(o.state(), Some(second));
}

#[test]
fn renewal_and_takeover_have_disjoint_deadline_boundaries() {
    let o = office();
    let s = o.subject.id();
    let first = o.acquire(None).unwrap();
    let holder = o.home.session(o.holder).unwrap();
    changed(organize(&holder, Organize::one(renew_op(s, 2, TTL * 2))));
    o.time.advance(TTL / 2).unwrap();
    let renewed = organize(&holder, Organize::one(renew_op(s, 1, TTL)))
        .unwrap()
        .leases[0];
    assert_eq!(
        renewed,
        LeaseState {
            revision: 2,
            expires_at: Timestamp::from_unix_micros(16_000_000),
            ..first
        }
    );
    let tick = Duration::from_micros(1);
    o.time.advance(TTL - tick).unwrap();
    changed(o.acquire(Some(1)));
    o.time.advance(tick).unwrap();
    assert_eq!(o.home.clock().unwrap(), renewed.expires_at);
    changed(organize(&holder, Organize::one(renew_op(s, 1, TTL))));
    changed(o.acquire(None));
    assert_eq!(o.state(), Some(renewed));
    let other = o.admin.principal();
    let next = organize(&o.admin, Organize::one(acquire_op(s, other, Some(1), TTL)))
        .unwrap()
        .leases[0];
    assert_eq!((next.holder, next.generation, next.revision), (other, 2, 3));
    assert!(organize(&holder, Organize::one(release_op(s, 2))).is_err());
}

#[test]
fn wake_tracks_ties_renewal_release_and_expired_prefixes() {
    let o = office();
    let a = o.subject.id();
    let b = place(&o.home, &o.admin, "b").id();
    let c = place(&o.home, &o.admin, "c").id();
    let wake = || {
        worth_query_ops::OpsHome::new(&o.home)
            .next_lease_expiry()
            .unwrap()
    };
    assert_eq!(wake(), None);
    let first = o.acquire(None).unwrap();
    let later = organize(
        &o.admin,
        Organize::ops(vec![
            acquire_op(b, o.holder, None, TTL),
            acquire_op(c, o.holder, None, TTL * 2),
        ]),
    )
    .unwrap()
    .leases[1];
    assert_eq!(wake(), Some(first.expires_at));
    let last = organize(&o.admin, Organize::one(renew_op(a, 1, TTL * 3)))
        .unwrap()
        .leases[0];
    assert_eq!(wake(), Some(first.expires_at));
    organize(&o.admin, Organize::one(release_op(b, 1))).unwrap();
    assert_eq!(wake(), Some(later.expires_at));
    o.time.advance(TTL * 2).unwrap();
    assert_eq!(wake(), Some(last.expires_at));
    o.time.advance(TTL).unwrap();
    assert_eq!(wake(), None);
    assert_eq!(o.state(), Some(last));
}

#[test]
fn hidden_subjects_answer_alike_before_during_and_after_a_grant() {
    let o = office();
    let s = o.subject.id();
    let stranger = staff(&o.home, "stranger", &[]);
    let hidden = o.home.session(stranger).unwrap();
    let pin = hidden.pin().unwrap();
    let probes = || {
        let absent =
            |r: Result<(), Error>| assert!(matches!(r, Err(ref __e) if __e.not_found() == Some(s)));
        absent(hidden.pin().and_then(|pin| pin.lease(s)).map(drop));
        absent(pin.lease(s).map(drop));
        absent(organize(&hidden, Organize::one(acquire_op(s, stranger, None, TTL))).map(drop));
        absent(organize(&hidden, Organize::one(renew_op(s, 1, TTL))).map(drop));
        absent(organize(&hidden, Organize::one(release_op(s, 1))).map(drop));
    };
    probes();
    let first = o.acquire(None).unwrap();
    probes();
    let grant = owner_grant(
        &o.home,
        "read",
        stranger,
        &[Ability::Read],
        GrantTarget::Scope(STAFF),
    );
    assert_eq!(
        hidden.pin().and_then(|pin| pin.lease(s)).unwrap(),
        Some(first)
    );
    assert_eq!(pin.lease(s).unwrap(), Some(first));
    assert!(organize(&hidden, Organize::one(renew_op(s, 1, TTL * 2))).is_err());
    assert!(organize(&hidden, Organize::one(release_op(s, 1))).is_err());
    o.home
        .govern(|tx| tx.revoke(grant.target(), grant.id()))
        .unwrap();
    o.time.advance(TTL).unwrap();
    probes();
    assert_eq!(o.state(), Some(first));
}

#[test]
fn suspension_refuses_renewal_even_by_a_controller_and_fences_pending_writes() {
    let o = office();
    let s = o.subject.id();
    let first = o.acquire(None).unwrap();
    let holder = o.home.session(o.holder).unwrap();
    let renewal = std::thread::scope(|scope| {
        let acting = scope.spawn(|| {
            organize(
                &o.admin,
                Organize::ops(vec![renew_op(s, 1, TTL * 2), OrgOp::Pause]),
            )
        });
        o.hooks.pause.wait_entered();
        worth_query_ops::OpsHome::new(&o.home)
            .governance()
            .deactivate_principal(o.holder)
            .unwrap();
        o.hooks.pause.release();
        acting.join().unwrap()
    });
    assert!(renewal.is_err());
    assert!(organize(&holder, Organize::one(renew_op(s, 1, TTL * 2))).is_err());
    assert_eq!(o.state(), Some(first));
    organize(&o.admin, Organize::one(release_op(s, 1))).unwrap();
    assert!(o.acquire(Some(1)).is_err());
    worth_query_ops::OpsHome::new(&o.home)
        .governance()
        .deactivate_principal(s)
        .unwrap();
    assert!(organize(
        &o.admin,
        Organize::one(acquire_op(s, o.admin.principal(), Some(1), TTL))
    )
    .is_err());
}

#[test]
fn a_losing_first_create_retries_on_the_winners_home_row() {
    let o = office();
    let s = o.subject.id();
    let (race, winner) = std::thread::scope(|scope| {
        let acting = scope.spawn(|| {
            organize(
                &o.admin,
                Organize::ops(vec![
                    acquire_op(s, o.admin.principal(), None, TTL),
                    OrgOp::Pause,
                    OrgOp::SetEmployeeName {
                        employee: o.subject,
                        name: text("lost"),
                    },
                ]),
            )
        });
        o.hooks.pause.wait_entered();
        let winner = o.acquire(None).unwrap();
        o.hooks.pause.release();
        (acting.join().unwrap(), winner)
    });
    changed(race);
    assert_eq!(o.state(), Some(winner));
    assert_eq!(
        o.admin.pin().unwrap().view(o.subject).unwrap().name,
        text("unassigned")
    );
}

#[test]
fn refusals_and_elapsed_deadlines_roll_back_assignment_and_lease_together() {
    let o = office();
    let s = o.subject.id();
    let missing = EntityRef::<Employee>::new(o.holder).unwrap();
    let failed = organize(
        &o.admin,
        Organize::ops(vec![
            acquire_op(s, o.holder, None, TTL),
            OrgOp::SetEmployeeName {
                employee: missing,
                name: text("assigned"),
            },
        ]),
    );
    assert!(matches!(failed, Err(ref __e) if __e.not_found() == Some(o.holder)));
    assert_eq!(o.state(), None);
    *o.hooks.clock_advance.lock().unwrap() = Some((o.time.clone(), TTL));
    let slow = |renew| {
        organize(
            &o.admin,
            Organize::ops(vec![
                if renew {
                    renew_op(s, 1, TTL * 2)
                } else {
                    acquire_op(s, o.holder, None, TTL)
                },
                OrgOp::SetEmployeeName {
                    employee: o.subject,
                    name: text("assigned"),
                },
                OrgOp::AdvanceHookClock,
            ]),
        )
    };
    changed(slow(false));
    assert_eq!(o.state(), None);
    assert_eq!(
        worth_query_ops::OpsHome::new(&o.home)
            .next_lease_expiry()
            .unwrap(),
        None
    );
    let first = o.acquire(None).unwrap();
    changed(slow(true));
    assert_eq!(o.state(), Some(first));
    assert_eq!(
        o.admin.pin().unwrap().view(o.subject).unwrap().name,
        text("unassigned")
    );
}

#[test]
fn unrepresentable_ttls_never_create_or_extend_a_lease() {
    let o = office();
    let s = o.subject.id();
    let invalid = [
        Duration::ZERO,
        Duration::from_nanos(1),
        Duration::MAX,
        Duration::from_micros(i64::MAX.cast_unsigned()),
    ];
    for ttl in invalid {
        assert!(organize(&o.admin, Organize::one(acquire_op(s, o.holder, None, ttl))).is_err());
    }
    let first = o.acquire(None).unwrap();
    for ttl in invalid {
        assert!(organize(&o.admin, Organize::one(renew_op(s, 1, ttl))).is_err());
    }
    assert_eq!(o.state(), Some(first));
}

#[test]
fn a_pin_cannot_extend_a_lease_at_its_deadline() {
    let o = office();
    let first = o.acquire(None).unwrap();
    let pin = o.admin.pin().unwrap();
    let subject = o.subject.id();
    assert_eq!(pin.lease(subject).unwrap(), Some(first));
    o.time.advance(TTL).unwrap();
    changed(organize(
        &o.admin,
        Organize::one(renew_op(subject, first.generation, TTL)),
    ));
    assert_eq!(o.state(), Some(first));
    let next = o.acquire(Some(first.generation)).unwrap();
    assert_eq!(next.generation, first.generation + 1);
    assert_eq!(pin.lease(subject).unwrap(), Some(next));
}

#[test]
fn a_renewal_behind_the_writer_loses_at_exact_equality() {
    use super::{bookmark_races::race_clock, fixture::config_at};
    use std::sync::Barrier;

    let clock = race_clock();
    let hooks = OrgHooks::default();
    let home = worth_query_open::HomeBuilder::new(
        RamMedia::new(&RamDisk::new()),
        config_at(clock.clone()),
    )
    .provide(hooks.clone())
    .open()
    .unwrap()
    .0;
    let admin = home
        .session(staff(&home, "admin", &[Ability::Read, Ability::Write]))
        .unwrap();
    let subject = place(&home, &admin, "unassigned").id();
    let other = place(&home, &admin, "other");
    let holder = staff(&home, "holder", &[Ability::Read]);
    let first = organize(
        &admin,
        Organize::one(acquire_op(subject, holder, None, TTL)),
    )
    .unwrap()
    .leases[0];
    let pin = admin.pin().unwrap();
    let gate = Arc::new(Barrier::new(2));
    {
        let gate = gate.clone();
        let time = clock.clone();
        *hooks.race_hook.lock().unwrap() = Some(Box::new(move || {
            let inner_time = time.clone();
            time.arm(1, move || {
                gate.wait();
                gate.wait();
                inner_time.advance(TTL);
                gate.wait();
            });
        }));
    }
    std::thread::scope(|scope| {
        let writer = scope.spawn(|| {
            organize(
                &admin,
                Organize::ops(vec![
                    OrgOp::SetEmployeeName {
                        employee: other,
                        name: text("changed"),
                    },
                    OrgOp::RunRaceHook,
                ]),
            )
        });
        gate.wait();
        {
            let gate = gate.clone();
            let time = clock.clone();
            *hooks.race_hook.lock().unwrap() = Some(Box::new(move || {
                time.arm(0, move || {
                    gate.wait();
                    gate.wait();
                });
            }));
        }
        changed(organize(
            &admin,
            Organize::ops(vec![
                renew_op(subject, first.generation, TTL * 2),
                OrgOp::RunRaceHook,
            ]),
        ));
        writer.join().unwrap().unwrap();
    });
    assert!(clock.ran());
    assert_eq!(pin.lease(subject).unwrap(), Some(first));
}
