//! The adversarial clock operations: expiring grants and elevations,
//! clock steps forward and back, durable writes, a close or a crash with
//! the clock stepped back before the reopen, and a write whose grant
//! lapses between its transaction's begin and its commit fence.

use std::fmt::{self, Display};
use std::time::Duration;
use worth_query_ops::BreakGlassReason;

use dst_court::Rng;
use worth_query_decl::{Ability, Rights, Timestamp};
use worth_query_host::{Acted, Error, GrantTarget, Run, SnapshotRead, MAIN};
use worth_query_ops::BreakGlassRequest;

use super::super::governed_home::{allow_until, Edit, Item, OPEN, SEALED};
use super::world::World;

pub const SECOND: u64 = 1_000_000;

#[derive(Clone, Copy, Debug)]
pub enum Op {
    /// The reader may read the sealed scope for `secs` seconds.
    Grant {
        secs: u64,
    },
    /// The reader breaks glass on the sealed scope for `secs` seconds.
    Elevate {
        secs: u64,
    },
    Forward {
        micros: u64,
    },
    Back {
        micros: u64,
    },
    /// A durable administrator write.
    Write,
    /// The home closes (or crashes), the clock steps back, it reopens.
    Restart {
        crash: bool,
        back: u64,
    },
    /// The writer may write the open scope for one second; its write
    /// begins, and the clock passes the second before it commits when
    /// `late`.
    Delayed {
        late: bool,
    },
}

impl Display for Op {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl Op {
    pub fn draw(rng: &mut Rng) -> Self {
        match rng.weighted(&[6, 4, 8, 5, 4, 5, 4]) {
            0 => Self::Grant {
                secs: rng.range(1, 8),
            },
            1 => Self::Elevate {
                secs: rng.range(1, 8),
            },
            2 => Self::Forward {
                micros: rng.range(1, 6 * SECOND),
            },
            3 => Self::Back {
                micros: rng.range(1, 10 * SECOND),
            },
            4 => Self::Write,
            5 => Self::Restart {
                crash: rng.chance(1, 2),
                back: rng.range(1, 20 * SECOND),
            },
            _ => Self::Delayed {
                late: rng.chance(1, 2),
            },
        }
    }
}

/// What applying an operation established for the model.
pub enum Applied {
    Nothing,
    /// The reader may see the sealed item until this home instant.
    Until(i64),
    /// A delayed write landed (`true`) or was refused at its fence.
    Delayed {
        late: bool,
        landed: bool,
        before: i64,
        after: i64,
    },
}

pub fn apply(world: &mut World, op: Op, step: usize) -> Result<Applied, Error> {
    let micros = |secs: u64| i64::try_from(secs * SECOND).expect("fits");
    Ok(match op {
        Op::Grant { secs } => {
            let until = world.now() + micros(secs);
            let target = (
                GrantTarget::Scope(SEALED),
                Timestamp::from_unix_micros(until),
            );
            let label = format!("reader sealed {step}");
            allow_until(world.home(), &label, world.reader, &[Ability::Read], target);
            Applied::Until(until)
        }
        Op::Elevate { secs } => {
            let request = BreakGlassRequest {
                principal: world.reader,
                branch: MAIN,
                target: GrantTarget::Scope(SEALED),
                rights: Rights::of(&[Ability::Read]),
                purpose: None,
                ttl: Duration::from_secs(secs),
                reason: BreakGlassReason::new("pager: sealed item").expect("a reason"),
            };
            let elevation = worth_query_ops::OpsHome::new(world.home())
                .governance()
                .activate_break_glass(&request)?;
            let until = elevation.grant.expires_at().expect("an elevation lapses");
            Applied::Until(until.unix_micros())
        }
        Op::Forward { micros } => {
            world.clock.forward(Duration::from_micros(micros));
            Applied::Nothing
        }
        Op::Back { micros } => {
            world.clock.back(Duration::from_micros(micros));
            Applied::Nothing
        }
        Op::Write => {
            let session = world.home().session(world.admin)?;
            // A distinct amount every time, so the write is never elided.
            let (open, amount) = (world.open, 100 + i64::try_from(step).expect("fits"));
            session
                .act(Run::fresh(session.principal(), Edit {}), |w, _| {
                    w.set(open, Item::AMOUNT, amount)
                })?
                .executed()?;
            Applied::Nothing
        }
        Op::Restart { crash, back } => {
            let home = world.home.take().expect("an open home");
            if !crash {
                home.close()?;
            }
            drop(home);
            world.clock.back(Duration::from_micros(back));
            world.reopen();
            Applied::Nothing
        }
        Op::Delayed { late } => delayed(world, late, step)?,
    })
}

/// Grants the writer a second on the open scope, then writes, stepping
/// the clock past the second inside the transaction when `late`.
fn delayed(world: &World, late: bool, step: usize) -> Result<Applied, Error> {
    let before = world.now();
    let until = Timestamp::from_unix_micros(before + i64::try_from(SECOND).expect("fits"));
    let label = format!("writer open {step}");
    allow_until(
        world.home(),
        &label,
        world.writer,
        &[Ability::Write],
        (GrantTarget::Scope(OPEN), until),
    );
    let session = world
        .home()
        .session(world.writer)
        .expect("a writer session opens");
    let (open, clock) = (world.open, &world.clock);
    // Past the second on the home's clock, whatever the wall says: a wall
    // stepped back below the latch must first catch up with it.
    let behind = u64::try_from(before - clock.now_micros()).unwrap_or(0);
    let head = session.branch_head().expect("read the head before writing");
    let written = session
        .act(Run::fresh(session.principal(), Edit {}), |w, _| {
            if late {
                clock.forward(Duration::from_micros(behind + 2 * SECOND));
            }
            w.set(open, Item::AMOUNT, -1 - i64::try_from(step).expect("fits"))
        })
        .and_then(Acted::executed);
    if written.is_err() {
        assert_eq!(
            session.branch_head().expect("read the head after refusal"),
            head,
            "a refused write moved the head"
        );
    }
    let landed = match written {
        Ok(_) => true,
        Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized => false,
        Err(other) => return Err(other),
    };
    Ok(Applied::Delayed {
        late,
        landed,
        before,
        after: world.now(),
    })
}

/// The reader's sealed-row visibility as a pin of hers shows it, for the
/// posture to be judged with the reads.
pub fn pinned_sees(world: &World) -> Result<bool, Error> {
    let pin = world.home().session(world.reader)?.pin()?;
    pin.exists(world.sealed)
}
