//! A binding catches an application up in transactions of at most 256
//! standings each, every one landing whole or not at all: more managed
//! principals than one transaction holds all reach the application, and a
//! catch-up cut off between two transactions leaves the first landed and
//! the second absent, and binding again converges on every standing.
use super::{
    cohosted_approvals::App,
    fixture::{Idp, Test, NOW},
    standing_catch_up::{bind, APP},
};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use worth_query_decl::EntityId;
use worth_query_host::{Home, PrincipalStatus};
use worth_query_open::{CursorKey, HomeConfig, RamDisk, RamMedia};
use worth_sso::SubjectId;
use worth_value::{Clock, Error as ValueError, ManualClock, MonotonicInstant, Timestamp};

/// The standings one catch-up transaction holds.
const BATCH: usize = 256;
/// More managed principals than one transaction holds.
const MANAGED: u16 = 260;

/// A clock whose one armed reading fails, as a time source cut off in the
/// middle of a call. It counts every reading.
pub(super) struct CutOff {
    clock: ManualClock,
    /// Readings so far, and the one that fails.
    readings: Mutex<(u32, Option<u32>)>,
}

impl CutOff {
    pub(super) fn new() -> Arc<Self> {
        let (clock, readings) = (ManualClock::new(NOW), Mutex::new((0, None)));
        Arc::new(Self { clock, readings })
    }

    fn lock(&self) -> MutexGuard<'_, (u32, Option<u32>)> {
        self.readings.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Fails the first reading after the next `after`.
    pub(super) fn cut_after(&self, after: u32) {
        let mut readings = self.lock();
        readings.1 = Some(readings.0 + after + 1);
    }

    /// How many readings `run` takes.
    fn readings<T>(&self, run: impl FnOnce() -> T) -> (T, u32) {
        let before = self.lock().0;
        let answer = run();
        (answer, self.lock().0 - before)
    }
}

impl Clock for CutOff {
    fn monotonic(&self) -> MonotonicInstant {
        self.clock.monotonic()
    }

    fn wall(&self) -> Result<Timestamp, ValueError> {
        let mut readings = self.lock();
        readings.0 += 1;
        if readings.1 == Some(readings.0) {
            readings.1 = None;
            let what = "a cut-off clock";
            return Err(ValueError::OutOfRange { what });
        }
        self.clock.wall()
    }
}

fn managed(n: u16) -> SubjectId {
    let mut sub = [2; 16];
    sub[..2].copy_from_slice(&n.to_le_bytes());
    SubjectId::new([1; 16], sub)
}

fn keys() -> Vec<Box<[u8]>> {
    (0..MANAGED).map(|n| managed(n).principal_key()).collect()
}

/// The application home on `disk`, on a clock the test can cut off.
pub(super) fn open(disk: &RamDisk, clock: &Arc<CutOff>) -> Test<Home<App>> {
    let config = HomeConfig::new(APP, clock.clone(), CursorKey::new([17; 32]));
    Ok(
        worth_query_open::HomeBuilder::<App>::new(RamMedia::new(disk), config)
            .open()?
            .0,
    )
}

/// Each managed principal, registered active in `app`.
fn register(app: &Home<App>) -> Test<Vec<EntityId>> {
    let members = keys().into_iter().map(|key| {
        app.govern(|tx| tx.set_principal(&key, true))
            .map(|(answer, _)| answer)
    });
    Ok(members.collect::<Result<_, _>>()?)
}

fn suspended(app: &Home<App>, members: &[EntityId]) -> Test<usize> {
    let g = worth_query_ops::OpsHome::new(app).governance();
    let mut count = 0;
    for &member in members {
        count += usize::from(g.principal_status(member)? == PrincipalStatus::Suspended);
    }
    Ok(count)
}

/// The application home on `disk` with every managed principal
/// registered, reopened and past its first commit since, so each catch-up
/// transaction after it reads the clock as every later one does.
fn reopened(disk: &RamDisk, clock: &Arc<CutOff>) -> Test<(Home<App>, Vec<EntityId>)> {
    let members = register(&open(disk, clock)?)?;
    let app = open(disk, clock)?;
    app.govern(|tx| tx.set_principal(b"warm", true))?;
    Ok((app, members))
}

/// How many clock readings one catch-up transaction of `BATCH`
/// deactivations takes, on a twin of the application.
fn batch_readings() -> Test<u32> {
    let clock = CutOff::new();
    let (twin, _) = reopened(&RamDisk::new(), &clock)?;
    let (keys, binding) = (
        keys(),
        worth_query_ops::OpsHome::new(&twin).standing_binding(),
    );
    let standings = keys.iter().take(BATCH).map(|key| (&**key, false));
    let (published, readings) = clock.readings(|| binding.set_standings(standings));
    assert!(published?, "the twin is open");
    Ok(readings)
}

#[test]
fn a_catch_up_past_one_transaction_reaches_every_principal_and_converges_once_cut_off() -> Test {
    let batch = batch_readings()?;
    let idp = Idp::new()?;
    let (disk, clock) = (RamDisk::new(), CutOff::new());
    for n in 0..MANAGED {
        idp.idp.deactivate_subject(managed(n))?;
    }

    let (app, members) = reopened(&disk, &clock)?;
    assert_eq!(suspended(&app, &members)?, 0, "not yet told");
    clock.cut_after(batch);
    let (cut, readings) = clock.readings(|| bind(&idp.idp, &app));
    assert!(cut.is_err(), "the second transaction is refused");
    assert_eq!(readings, batch + 1, "cut off at its first reading");
    let first = suspended(&app, &members)?;
    assert_eq!(
        first, BATCH,
        "the first landed whole, the second not at all"
    );
    drop(app);

    let app = open(&disk, &clock)?;
    assert_eq!(suspended(&app, &members)?, BATCH, "as durable as it landed");
    let verifier = bind(&idp.idp, &app)?;
    assert_eq!(
        suspended(&app, &members)?,
        members.len(),
        "every one converged"
    );
    drop(verifier);
    let _verifier = bind(&idp.idp, &app)?;
    assert_eq!(
        suspended(&app, &members)?,
        members.len(),
        "binding again moves nothing"
    );
    Ok(())
}
