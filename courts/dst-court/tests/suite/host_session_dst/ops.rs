//! The public operations both twins run alike, drawn by weight, and what
//! each answered. Every refusal is answered by its stable error code, so
//! twins compare outcomes exactly.

use std::fmt::{self, Display};
use std::time::Duration;

use dst_court::Rng;
use worth_query_decl::{BranchProtection, EntityRef, Rights, Timestamp};
use worth_query_host::{Acted, BranchId, Error, Grant, GrantTarget, Run, MAIN};

use super::hidden::shared_tip;
use super::keyed::{self, KeyRun};
use super::plan::Plan;
use super::program::{intent, Doc, Edit, FiledIn, Flagged, Notify};
use super::world::{grant_label, World, FOLDERS};

#[derive(Clone, Debug)]
pub enum Op {
    Insert { folder: usize, size: i64, cost: i64 },
    Edit { doc: usize, size: i64 },
    Refile { doc: usize, to: usize },
    Flag { doc: usize, folder: usize },
    Delete { doc: usize },
    Grant { folder: usize },
    Revoke { folder: usize },
    Join,
    Leave,
    GroupGrant { folder: usize, lapse: u64 },
    Delegate { folder: usize },
    RevokeParent { folder: usize },
    Advance { micros: u64 },
    Fork,
    ForkWrite { folder: usize, size: i64 },
    Merge,
    Undo,
    Revert,
    Protect { forbid: bool },
    Keyed(KeyRun),
    Retire { secs: u64 },
    Notify { doc: usize, size: i64 },
    Drive { effect: usize, choice: u8 },
    Tick,
    Crash,
    Fault { after: bool, size: i64 },
}

impl Display for Op {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

const WEIGHTS: [u64; 26] = [
    20, 10, 8, 3, 4, 5, 5, 3, 3, 4, 3, 2, 8, 3, 5, 3, 3, 2, 2, 8, 3, 5, 7, 3, 2, 2,
];

impl Op {
    pub fn draw(rng: &mut Rng, plan: &Plan) -> Self {
        let doc = |rng: &mut Rng| rng.index(plan.docs.len().max(1));
        let folder = |rng: &mut Rng| rng.index(FOLDERS);
        let size = |rng: &mut Rng| rng.range(1, 1_000) as i64;
        let op = match rng.weighted(&WEIGHTS) {
            0 => Self::Insert {
                folder: folder(rng),
                size: size(rng),
                cost: size(rng),
            },
            1 => Self::Edit {
                doc: doc(rng),
                size: size(rng),
            },
            2 => Self::Refile {
                doc: doc(rng),
                to: folder(rng),
            },
            3 => Self::Flag {
                doc: doc(rng),
                folder: folder(rng),
            },
            4 => Self::Delete { doc: doc(rng) },
            5 => Self::Grant {
                folder: folder(rng),
            },
            6 => Self::Revoke {
                folder: folder(rng),
            },
            7 => Self::Join,
            8 => Self::Leave,
            9 => Self::GroupGrant {
                folder: folder(rng),
                lapse: rng.range(1, 6),
            },
            10 => Self::Delegate {
                folder: folder(rng),
            },
            11 => Self::RevokeParent {
                folder: folder(rng),
            },
            12 => Self::Advance {
                micros: rng.range(1, 3_000_000),
            },
            13 => Self::Fork,
            14 => Self::ForkWrite {
                folder: folder(rng),
                size: size(rng),
            },
            15 => Self::Merge,
            16 => Self::Undo,
            17 => Self::Revert,
            18 => Self::Protect {
                forbid: rng.chance(1, 2),
            },
            19 => Self::Keyed(KeyRun::draw(rng, plan)),
            20 => Self::Retire {
                secs: rng.range(0, 4),
            },
            21 => Self::Notify {
                doc: doc(rng),
                size: size(rng),
            },
            22 => Self::Drive {
                effect: rng.index(plan.effects.len().max(1)),
                choice: rng.below(5) as u8,
            },
            23 => Self::Tick,
            24 => Self::Crash,
            _ => Self::Fault {
                after: rng.chance(1, 2),
                size: size(rng),
            },
        };
        match op {
            Self::Edit { .. }
            | Self::Refile { .. }
            | Self::Flag { .. }
            | Self::Delete { .. }
            | Self::Notify { .. }
                if plan.docs.is_empty() =>
            {
                Self::Insert {
                    folder: 0,
                    size: 5,
                    cost: 5,
                }
            }
            other => other,
        }
    }

    pub fn moves_clock(&self) -> bool {
        matches!(self, Self::Advance { .. })
    }

    /// Whether it writes only the vault's rows and relations: no grant,
    /// membership, protection or instant, so the only posture it may move
    /// is a relation epoch.
    pub fn writes_vault_only(&self) -> bool {
        matches!(
            self,
            Self::Insert { .. }
                | Self::Edit { .. }
                | Self::Refile { .. }
                | Self::Flag { .. }
                | Self::Delete { .. }
                | Self::ForkWrite { .. }
                | Self::Merge
                | Self::Undo
                | Self::Revert
                | Self::Keyed(_)
                | Self::Notify { .. }
        )
    }
}

/// What one operation answered in one world.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Answer {
    Done,
    Doc(EntityRef<Doc>),
    Effect(u64),
    Refused(&'static str),
    Note(String),
    /// A feature branch forked; the release branch's fork answered so.
    Forked {
        feature: BranchId,
        release: Result<(), &'static str>,
    },
}

impl Answer {
    /// Whether two twins answered alike: a minted doc or branch is the
    /// same one whatever id each twin minted for it.
    pub fn alike(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Doc(_), Self::Doc(_)) | (Self::Effect(_), Self::Effect(_)) => true,
            (Self::Forked { release: a, .. }, Self::Forked { release: b, .. }) => a == b,
            (a, b) => a == b,
        }
    }
}

pub fn answer<T>(result: Result<T, Error>, done: impl FnOnce(T) -> Answer) -> Answer {
    match result {
        Ok(value) => done(value),
        Err(error) => Answer::Refused(error.spec().code),
    }
}

fn done<T>(result: Result<T, Error>) -> Answer {
    answer(result, |_| Answer::Done)
}

/// Runs `op` (anything but a crash) in `world`.
pub fn apply(world: &mut World, (plan, twin): (&Plan, usize), op: &Op) -> Answer {
    let governance = world.home.governance();
    let (ids, editor) = (world.ids, &world.editor);
    let folder = |index: usize| ids.folders[index];
    let read = Rights::of(&[worth_query_decl::Ability::Read]);
    let now = |world: &World| worth_query_host::Clock::wall(&*world.clock).expect("a wall clock");
    match *op {
        Op::Insert {
            folder: at,
            size,
            cost,
        } => answer(
            editor
                .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
                    let doc = w.insert(Doc { size, cost })?;
                    w.relate::<FiledIn>(doc, folder(at))?;
                    Ok(doc)
                })
                .and_then(Acted::executed),
            |(doc, _)| Answer::Doc(doc),
        ),
        Op::Edit { doc, size } => done(
            editor
                .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
                    w.set(plan.doc(doc, twin), Doc::SIZE, size)
                })
                .and_then(Acted::executed),
        ),
        Op::Refile { doc, to } => {
            let from = plan.folder_of[doc];
            done(
                editor
                    .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
                        w.unrelate::<FiledIn>(plan.doc(doc, twin), folder(from))?;
                        w.relate::<FiledIn>(plan.doc(doc, twin), folder(to))
                    })
                    .and_then(Acted::executed),
            )
        }
        Op::Flag { doc, folder: at } => done(
            editor
                .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
                    w.relate::<Flagged>(plan.doc(doc, twin), folder(at))
                })
                .and_then(Acted::executed),
        ),
        Op::Delete { doc } => done(
            editor
                .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
                    w.unrelate::<FiledIn>(plan.doc(doc, twin), folder(plan.folder_of[doc]))?;
                    w.delete(plan.doc(doc, twin))
                })
                .and_then(Acted::executed),
        ),
        Op::Grant { folder: at } => {
            let id = worth_query_host::grant_named(&grant_label(at));
            done(
                world
                    .home
                    .govern(|tx| {
                        tx.grant(&Grant::allow(
                            id,
                            ids.alice,
                            read,
                            GrantTarget::Entity(folder(at).id()),
                        ))
                    })
                    .map(|_| ()),
            )
        }
        Op::Revoke { folder: at } => done(
            world
                .home
                .govern(|tx| {
                    tx.revoke(
                        GrantTarget::Entity(folder(at).id()),
                        worth_query_host::grant_named(&grant_label(at)),
                    )
                })
                .map(|_| ()),
        ),
        Op::Join => done(
            world
                .home
                .govern(|tx| tx.add_member(ids.alice, ids.group))
                .map(|_| ()),
        ),
        Op::Leave => done(
            world
                .home
                .govern(|tx| tx.remove_member(ids.alice, ids.group))
                .map(|_| ()),
        ),
        Op::GroupGrant { folder: at, lapse } => {
            let id = worth_query_host::grant_named(format!("group folder {at}").as_bytes());
            let until =
                Timestamp::from_unix_micros(now(world).unix_micros() + (lapse * 1_000_000) as i64);
            let grant = Grant::allow(id, ids.group, read, GrantTarget::Entity(folder(at).id()));
            done(
                world
                    .home
                    .govern(|tx| tx.grant(&grant.expiring_at(until)))
                    .map(|_| ()),
            )
        }
        Op::Delegate { folder: at } => {
            let target = GrantTarget::Entity(folder(at).id());
            let parent = worth_query_host::grant_named(format!("group delegates {at}").as_bytes());
            let child = worth_query_host::grant_named(format!("alice delegated {at}").as_bytes());
            done(
                world
                    .home
                    .govern(|tx| {
                        tx.grant(&Grant::allow(parent, ids.group, read, target).delegable())
                    })
                    .map(|_| ())
                    .and_then(|()| {
                        world
                            .home
                            .govern(|tx| {
                                tx.grant(
                                    &Grant::allow(child, ids.alice, read, target)
                                        .delegated_from(parent),
                                )
                            })
                            .map(|_| ())
                    }),
            )
        }
        Op::RevokeParent { folder: at } => {
            let parent = worth_query_host::grant_named(format!("group delegates {at}").as_bytes());
            done(
                world
                    .home
                    .govern(|tx| tx.revoke(GrantTarget::Entity(folder(at).id()), parent))
                    .map(|_| ()),
            )
        }
        Op::Advance { micros } => {
            world.advance(micros);
            Answer::Done
        }
        Op::Fork => world.fork(plan.forks),
        Op::ForkWrite { folder: at, size } => match &world.feature {
            None => Answer::Note("no feature".into()),
            Some(feature) => answer(
                feature
                    .act::<Edit, _>(Run::Fresh, feature.principal(), None, |w| {
                        let doc = w.insert(Doc { size, cost: 1 })?;
                        w.relate::<FiledIn>(doc, folder(at))?;
                        Ok(doc)
                    })
                    .and_then(Acted::executed),
                |(doc, _)| Answer::Doc(doc),
            ),
        },
        Op::Merge => match plan.feature(twin) {
            None => Answer::Note("no feature".into()),
            Some(feature) => {
                let branches = editor.branches();
                let merged = (branches.review(feature)).and_then(|review| {
                    let idle = review.up_to_date();
                    let digest = Some(review.digest());
                    (branches.merge_branch(feature, digest, None)).map(|_| idle)
                });
                // A merge with nothing to merge lands no change.
                answer(merged, |idle| match idle {
                    true => Answer::Note("up to date".into()),
                    false => Answer::Done,
                })
            }
        },
        Op::Undo | Op::Revert => match &world.feature {
            None => Answer::Note("no feature".into()),
            Some(feature) => done(shared_tip(feature, ids.bob).and_then(|(target, private)| {
                if matches!(op, Op::Revert) {
                    return feature.branches().revert_commit(target).map(|_| ());
                }
                // Undo moves one group at a time. Each private edit is a
                // separate action, including both writes of an Unbook.
                for _ in 0..private {
                    feature.undo(&feature.branch_head()?)?;
                }
                assert_eq!(feature.pin()?.commit(), target);
                feature
                    .undo(&feature.branch_head().expect("observe history head"))
                    .map(|_| ())
            })),
        },
        Op::Protect { forbid } => {
            let protection = match forbid {
                true => BranchProtection::open().forbid_branch_from(),
                false => BranchProtection::open(),
            };
            done(governance.protect(MAIN, protection))
        }
        Op::Keyed(ref run) => keyed::run(world, plan, run),
        Op::Retire { secs } => answer(
            world.home.retire_keyed_runs(Duration::from_secs(secs)),
            |n| Answer::Note(format!("retired {n}")),
        ),
        Op::Notify { doc, size } => {
            let id = plan.doc(doc, twin);
            let notified = editor.act::<Notify, _>(Run::Fresh, id.id(), None, |w| {
                w.send_effect(intent(plan.ops))?;
                w.set(id, Doc::SIZE, size)
            });
            done(notified.and_then(Acted::executed))
        }
        Op::Drive { effect, choice } => keyed::drive(world, (plan, twin), effect, choice),
        Op::Tick => answer(world.home.tick_schedules(MAIN), |fired| {
            Answer::Note(format!("fired {}", fired.len()))
        }),
        Op::Crash | Op::Fault { .. } => unreachable!("a crash runs on both twins at once"),
    }
}
