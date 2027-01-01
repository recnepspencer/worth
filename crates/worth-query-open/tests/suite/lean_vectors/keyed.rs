//! `WatermarkIdempotency.lean`'s keyed-run scripts, run through every door
//! that commits under an idempotency key.

use std::collections::BTreeMap;
use std::time::Duration;

use worth_query_decl::{EntityId, Timestamp};
use worth_query_host::{Delivery, Error, IdempotencyKey, Proposal, Session};

use super::{definition, items, numbers, vector};
use crate::suite::effects_and_schedules::{
    enroll, ops, ticket, Ops, OpsNotifyOp, OpsOut, SendEffect,
};
use crate::suite::fixture::clock;

const KEYED: &str =
    include_str!("../../../../../proofs/lean/HostSoundness/WatermarkIdempotency.lean");

/// The retention `keyedScript`'s retirements are run with: `.retire b`
/// retires every windowed key issued before `b`, which production does at
/// `b + RETENTION` with this retention.
const RETENTION: Duration = Duration::from_secs(30);

/// A keyed-run outcome, with effect ids numbered in sending order as the
/// model numbers them.
#[derive(Debug, PartialEq)]
enum Seen {
    Executed(Vec<usize>),
    Replayed(Vec<usize>),
    Unknown,
    Conflict,
    Recorded,
}

impl Seen {
    /// The Lean model's `tag`.
    fn tag(&self) -> u64 {
        match self {
            Self::Executed(_) => 1,
            Self::Replayed(_) => 2,
            Self::Unknown => 3,
            Self::Recorded => 4,
            Self::Conflict => 0,
        }
    }

    fn parse(literal: &str) -> Self {
        let ids = || numbers(literal).into_iter().map(|id| id as usize).collect();
        match literal.split_whitespace().next() {
            Some(".executed") => Self::Executed(ids()),
            Some(".replayed") => Self::Replayed(ids()),
            Some(".unknown") => Self::Unknown,
            Some(".conflict") => Self::Conflict,
            Some(".recorded") => Self::Recorded,
            other => panic!("unmodelled outcome {other:?}"),
        }
    }
}

/// One door a keyed `Notify` run sending `n` effects passes.
type Door = fn(&Session<Ops>, Option<IdempotencyKey>, EntityId, u64) -> Result<OpsOut, Error>;

fn send_n(n: u64) -> SendEffect {
    SendEffect {
        ops: worth_query_decl::BoundedVec::new(
            (0..n)
                .map(|operation| OpsNotifyOp::SendOpsEffect { operation })
                .collect(),
        )
        .unwrap(),
    }
}

fn acted(
    session: &Session<Ops>,
    run: Option<worth_query_host::IdempotencyKey>,
    _subject: EntityId,
    n: u64,
) -> Result<OpsOut, Error> {
    let request = send_n(n);
    session.act_keyed(run.unwrap(), request)
}

/// The same run settled as a preview, then published.
fn staged<const OBSERVED: bool>(
    session: &Session<Ops>,
    run: Option<worth_query_host::IdempotencyKey>,
    _subject: EntityId,
    n: u64,
) -> Result<OpsOut, Error> {
    let request = send_n(n);
    let prepared = session
        .with((&session.plan(request)?.keyed(run.unwrap()), None))
        .and_then(|proposal| proposal.inspect(|_, _| Ok(())))?;
    match prepared {
        Proposal::Settled((), staged) if OBSERVED => {
            let (made, delivery) = staged.publish_observed()?;
            assert!(matches!(delivery, Some(Delivery::Published(_))));
            Ok(made)
        }
        Proposal::Settled((), staged) => staged.publish(),
        Proposal::Answered(acted) => Ok(acted),
    }
}

impl worth_query_host::PreparedAction<Ops> for SendEffect {
    type Prepared = ();

    fn apply_prepared(
        draft: &mut worth_query_host::Draft<'_, Ops, Self>,
        input: Self,
        _: &(),
        resources: &<Ops as worth_query_decl::lowering::ProgramScope>::Resources,
    ) -> Result<OpsOut, Error> {
        <Self as worth_query_host::InstalledAction<Ops>>::apply(draft, input, resources)
    }
}

fn prepared(
    session: &Session<Ops>,
    key: Option<IdempotencyKey>,
    _subject: EntityId,
    n: u64,
) -> Result<OpsOut, Error> {
    let plan = session.plan(send_n(n))?.keyed(key.unwrap());
    let mut called = false;
    let result = session.execute_prepared(&plan, |_| {
        called = true;
        Ok::<_, Error>(())
    });
    if result.is_err() {
        assert!(!called, "conflicting and retired keys skip preparation");
    }
    result
}

fn staged_prepared(
    session: &Session<Ops>,
    key: Option<IdempotencyKey>,
    _subject: EntityId,
    n: u64,
) -> Result<OpsOut, Error> {
    let plan = session.plan(send_n(n))?.keyed(key.unwrap());
    let mut called = false;
    let result = session.with_prepared(&plan, |_| {
        called = true;
        Ok::<_, Error>(())
    });
    assert_eq!(called, matches!(result, Ok(Proposal::Settled(..))));
    match result? {
        Proposal::Settled((), staged) => staged.publish(),
        Proposal::Answered(made) => Ok(made),
    }
}

/// Every door the model's `run` stands for.
const DOORS: [Door; 5] = [
    acted,
    staged::<false>,
    staged::<true>,
    prepared,
    staged_prepared,
];

/// Runs the Lean `Op` script `name` through `door` of a real ops home:
/// `.run p k req n true` is a keyed `Notify` run sending `n` effects as
/// principal `p`, `.retire b` retires the keys issued before `b`.
fn replay_keyed(name: &str, door: Door) -> Vec<Seen> {
    let clock = clock();
    let (home, oncall, _) = ops(&clock);
    let subject = ticket(&oncall).id();
    let (mut sessions, mut sent) = (BTreeMap::<u64, Session<Ops>>::new(), Vec::<u64>::new());
    let mut seen = Vec::new();
    let mut landed = BTreeMap::new();
    for op in items(definition(KEYED, name)) {
        let n = numbers(op);
        if op.starts_with(".retire") {
            let now = n[0] as i64 + RETENTION.as_micros() as i64;
            let ahead = now - home.clock().unwrap().unix_micros();
            clock.advance(Duration::from_micros(ahead as u64)).unwrap();
            worth_query_ops::OpsHome::new(&home)
                .retire_keyed_runs(RETENTION)
                .unwrap();
            seen.push(Seen::Recorded);
            continue;
        }
        assert!(
            op.starts_with(".run") && op.ends_with("true"),
            "unmodelled {op}"
        );
        let (p, key, rest) = if op.contains(".windowed") {
            let issued = Timestamp::from_unix_micros(n[1] as i64);
            (
                n[0],
                IdempotencyKey::windowed(issued, [n[2] as u8; 32]),
                &n[3..],
            )
        } else {
            (n[0], IdempotencyKey::unbounded([n[1] as u8; 32]), &n[2..])
        };
        let session = sessions.entry(p).or_insert_with(|| {
            home.session(enroll(&home, &format!("principal {p}")))
                .unwrap()
        });
        let effects = rest[1];
        let address = (p, n[1], n[2], rest[0]);
        let outcome = session.observe_delivery(|s| door(s, Some(key), subject, effects));
        seen.push(match outcome {
            Ok((made, Some(Delivery::Published(receipt)))) => {
                let ids: Vec<_> = (sent.len()..sent.len() + receipt.effects().len()).collect();
                for (k, id) in receipt.effects().iter().enumerate() {
                    assert_eq!(*id, (receipt.lsn() << 16) | k as u64);
                }
                sent.extend(receipt.effects());
                landed.insert(address, (made, ids.clone()));
                Seen::Executed(ids)
            }
            Ok((made, Some(Delivery::Replayed(receipt)))) => {
                let (expected, ids) = &landed[&address];
                assert_eq!(&made, expected);
                let replayed: Vec<_> = receipt
                    .effects()
                    .iter()
                    .map(|id| {
                        assert!(worth_query_ops::OpsHome::new(&home).effect(*id).is_ok());
                        sent.iter().position(|sent_id| sent_id == id).unwrap()
                    })
                    .collect();
                assert_eq!(&replayed, ids);
                Seen::Replayed(replayed)
            }
            Err(ref e) if e.code() == "HOST_IDEMPOTENCY_CONFLICT" => Seen::Conflict,
            Err(ref e) if e.code() == "HOST_IDEMPOTENCY_UNKNOWN" => Seen::Unknown,
            other => panic!("an outcome the model has no name for: {other:?}"),
        });
    }
    seen
}

#[test]
fn the_keyed_script_matches_keyed_vector_at_every_door() {
    for door in DOORS {
        let seen = replay_keyed("keyedScript", door);
        let tags: Vec<u64> = seen.iter().map(Seen::tag).collect();
        assert_eq!(tags, numbers(vector(KEYED, "keyed_vector")));
    }
}

#[test]
fn the_reuse_script_matches_reuse_vector_at_every_door() {
    let expected: Vec<Seen> = items(vector(KEYED, "reuse_vector"))
        .into_iter()
        .map(Seen::parse)
        .collect();
    for door in DOORS {
        assert_eq!(replay_keyed("reuseScript", door), expected);
    }
}
