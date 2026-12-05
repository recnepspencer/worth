//! A sandbox's own clock is the time its operations are admitted at: it stands
//! still until the creator moves it, only forward, and keeps its reading when
//! the Home opens again.
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::time::{controlled_at, unix_nanos};
use worth_query_host::facade::admission::authenticated_principal::{
    WorthQueryAdmissionClock, WorthQueryCancellationSource, WorthQueryRequestScope,
};
use worth_query_host::facade::forks::{AuthContext, Fork, ForkDenial, ForkSpec, Sandboxed};
use worth_query_host::facade::WorthQueryHomeCloseOptions;
use worth_query_host::Session;

use super::program::{open, open_directory, owner, DatedHome, DatedProgram};
use super::schema::{DatedSchema, LotView, ReadLot, StampLot};
use super::*;

type Sandbox = Fork<DatedProgram, Sandboxed>;

const TEN_DAYS: Duration = Duration::from_secs(10 * 86_400);

struct World {
    home: DatedHome,
    time: Arc<ControlledTime>,
    path: Option<PathBuf>,
}

/// Run `court` once on a Memory Home and once on a Directory Home.
fn on_each_medium(label: &str, court: impl Fn(World)) {
    let mut directory =
        PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("fork-clock-{label}"));
    directory.set_extension(std::process::id().to_string());
    let _ = std::fs::remove_dir_all(&directory);
    for path in [None, Some(directory)] {
        let time = controlled_at(at(2026, 11, 27, 12, 0));
        let home = match &path {
            None => open(Some(Arc::clone(&time))),
            Some(path) => open_directory(path, Arc::clone(&time)),
        };
        court(World { home, time, path });
    }
}

fn scope() -> WorthQueryRequestScope {
    WorthQueryRequestScope::new(
        None,
        WorthQueryCancellationSource::new().token(),
        WorthQueryAdmissionClock::system(),
    )
}

impl World {
    fn auth(&self) -> AuthContext<DatedSchema> {
        AuthContext::new(owner(&self.home), &scope())
    }

    fn fork(&self, spec: ForkSpec<Sandboxed>) -> Sandbox {
        self.home
            .session(owner(&self.home))
            .branches()
            .fork_environment(spec)
            .expect("the owner forks")
    }

    fn reopened(self) -> Self {
        let Some(path) = self.path else {
            return self;
        };
        self.home
            .close_with(WorthQueryHomeCloseOptions::DEFAULT)
            .expect("the Home closes");
        Self {
            home: open_directory(&path, Arc::clone(&self.time)),
            time: self.time,
            path: Some(path),
        }
    }
}

/// Stamp lot 1 as effective on `day`, then read when that was admitted.
fn stamp(session: &Session<'_, DatedProgram>, day: CanonicalDate) -> Option<CanonicalTimestamp> {
    session
        .run(StampLot {
            lot: 1,
            effective_on: day,
            expires_on: date(2099, 12, 31),
        })
        .ok()?;
    let mut rows: Vec<LotView> = session.query(ReadLot { lot: 1 }).expect("the owner reads");
    Some(rows.remove(0).stamped_at)
}

fn stamp_in(world: &World, fork: &Sandbox, day: CanonicalDate) -> Option<CanonicalTimestamp> {
    let session = fork
        .session(&owner(&world.home), &scope())
        .expect("an open fork admits its creator");
    stamp(&session, day)
}

fn system_time(at: CanonicalTimestamp) -> SystemTime {
    UNIX_EPOCH + Duration::from_nanos(unix_nanos(at))
}

#[test]
fn a_frozen_fork_admits_at_its_origin_while_the_home_moves_on() {
    on_each_medium("frozen", |world| {
        let origin = at(2026, 11, 27, 12, 0);
        let fork = world.fork(ForkSpec::sandbox("frozen").clock_frozen_at_origin());
        assert_eq!(format!("{fork:?}"), "Fork { .. }");
        world.time.advance(TEN_DAYS);
        assert_eq!(fork.clock().now().unwrap(), system_time(origin));
        let day = date(2026, 11, 27);
        // The handler and the commit invariant both read the fork's clock.
        assert_eq!(stamp_in(&world, &fork, day), Some(origin));
        let home = world.home.session(owner(&world.home));
        assert_eq!(
            stamp(&home, day),
            None,
            "ten days ago is backdated in the Home"
        );
        assert_eq!(
            stamp(&home, date(2026, 12, 7)),
            Some(at(2026, 12, 7, 12, 0)),
            "the Home's clock never stopped"
        );
    });
}

#[test]
fn a_fork_clock_moves_only_forward_and_keeps_its_reading() {
    on_each_medium("durable", |world| {
        let fork = world.fork(ForkSpec::sandbox("kept").clock_frozen_at_origin());
        let later = at(2027, 3, 1, 9, 30);
        fork.clock()
            .advance_to(system_time(later), &world.auth())
            .expect("the creator moves the clock");
        let refused = fork
            .clock()
            .advance_to(system_time(at(2027, 1, 1, 0, 0)), &world.auth())
            .err();
        assert!(matches!(refused, Some(ForkDenial::Catalog(_))));
        drop(fork);

        world.time.advance(TEN_DAYS);
        let world = world.reopened();
        let fork: Sandbox = world
            .home
            .session(owner(&world.home))
            .branches()
            .open_fork("kept")
            .expect("the fork reopens");
        assert_eq!(fork.clock().now().unwrap(), system_time(later));
        assert_eq!(stamp_in(&world, &fork, date(2027, 3, 1)), Some(later));
    });
}

#[test]
fn a_fork_without_a_clock_follows_the_home() {
    on_each_medium("follows", |world| {
        let fork = world.fork(ForkSpec::sandbox("follows"));
        assert!(matches!(fork.clock().now(), Err(ForkDenial::Catalog(_))));
        world.time.advance(TEN_DAYS);
        assert_eq!(
            stamp_in(&world, &fork, date(2026, 12, 7)),
            Some(at(2026, 12, 7, 12, 0))
        );
    });
}
