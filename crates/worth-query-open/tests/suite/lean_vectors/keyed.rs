//! `WatermarkIdempotency.lean`'s keyed-run scripts, run through every door
//! that commits under an idempotency key.

use std::collections::BTreeMap;
use std::time::Duration;
use worth_query_ops::OpsDraftExt;

use worth_query_decl::{EntityId, Timestamp};
use worth_query_host::{Acted, Error, PreparedPreview, Run, RunKey, Session};

use super::{definition, items, numbers, vector};
use crate::suite::effects_and_schedules::{enroll, intent, ops, ticket, Notify, Ops};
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
type Door = fn(&Session<Ops>, Option<RunKey>, EntityId, u64) -> Result<Acted<()>, Error>;

fn acted(
    session: &Session<Ops>,
    run: Option<worth_query_host::RunKey>,
    subject: EntityId,
    n: u64,
) -> Result<Acted<()>, Error> {
    session.act(
        {
            let request = Run::fresh(subject, Notify {});
            match run {
                Some(key) => request.with_request_key(key),
                None => request,
            }
        },
        |w, _| (0..n).try_for_each(|operation| w.send_effect(intent(operation))),
    )
}

/// The same run settled as a preview, then published.
fn staged(
    session: &Session<Ops>,
    run: Option<worth_query_host::RunKey>,
    subject: EntityId,
    n: u64,
) -> Result<Acted<()>, Error> {
    let prepared = session.prepare_preview::<_, _, _>(
        {
            let request = Run::fresh(subject, Notify {});
            match run {
                Some(key) => request.with_request_key(key),
                None => request,
            }
        },
        |w, _| (0..n).try_for_each(|operation| w.send_effect(intent(operation))),
        |(), _| Ok(()),
    )?;
    match prepared {
        PreparedPreview::Settled((), staged) => session.publish_preview(staged),
        PreparedPreview::Answered(acted) => Ok(acted),
    }
}

/// Every door the model's `run` stands for.
const DOORS: [Door; 2] = [acted, staged];

/// Runs the Lean `Op` script `name` through `door` of a real ops home:
/// `.run p k req n true` is a keyed `Notify` run sending `n` effects as
/// principal `p`, `.retire b` retires the keys issued before `b`.
fn replay_keyed(name: &str, door: Door) -> Vec<Seen> {
    let clock = clock();
    let (home, oncall, _) = ops(&clock);
    let subject = ticket(&oncall).id();
    let (mut sessions, mut sent) = (BTreeMap::<u64, Session<Ops>>::new(), Vec::<u64>::new());
    let mut seen = Vec::new();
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
            (n[0], RunKey::windowed(issued, [n[2] as u8; 32]), &n[3..])
        } else {
            (n[0], RunKey::unbounded([n[1] as u8; 32]), &n[2..])
        };
        let session = sessions.entry(p).or_insert_with(|| {
            home.session(enroll(&home, &format!("principal {p}")))
                .unwrap()
        });
        let effects = rest[1];
        let request = [rest[0] as u8; 32];
        let outcome = door(session, Some(key.with_request(request)), subject, effects);
        if let Ok(Acted::Executed((), receipt)) = &outcome {
            sent.extend(receipt.effects());
        }
        let index = |id: u64| sent.iter().position(|&x| x == id).expect("a sent effect");
        seen.push(match outcome {
            Ok(Acted::Executed((), receipt)) => {
                Seen::Executed(receipt.effects().iter().map(|&id| index(id)).collect())
            }
            Ok(Acted::Replayed { effects, .. }) => {
                Seen::Replayed(effects.iter().map(|effect| index(effect.id())).collect())
            }
            Ok(Acted::Conflict) => Seen::Conflict,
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
