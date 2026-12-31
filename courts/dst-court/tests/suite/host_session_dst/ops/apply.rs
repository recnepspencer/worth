use super::*;
use worth_query_ops::OpsConflictReviewExt;

/// Runs `op` (anything but a crash) in `world`.
pub fn apply(world: &mut World, (plan, twin): (&Plan, usize), op: &Op) -> Answer {
    let governance = worth_query_ops::OpsHome::new(&world.home).governance();
    let (ids, editor) = (world.ids, &world.editor);
    let folder = |index: usize| ids.folders[index];
    let read = Rights::of(&[worth_query_decl::Ability::Read]);
    let now = |world: &World| worth_query_open::Clock::wall(&*world.clock).expect("a wall clock");
    match *op {
        Op::Insert {
            folder: at,
            size,
            cost,
        } => answer(
            editor
                .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
                    let doc = w.insert(Doc { size, cost })?;
                    w.relate::<FiledIn>(doc, folder(at))?;
                    Ok(doc)
                })
                .and_then(Acted::executed),
            |(doc, _)| Answer::Doc(doc),
        ),
        Op::Edit { doc, size } => done(
            editor
                .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
                    w.set(plan.doc(doc, twin), Doc::SIZE, size)
                })
                .and_then(Acted::executed),
        ),
        Op::Refile { doc, to } => {
            let from = plan.folder_of[doc];
            done(
                editor
                    .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
                        w.unrelate::<FiledIn>(plan.doc(doc, twin), folder(from))?;
                        w.relate::<FiledIn>(plan.doc(doc, twin), folder(to))
                    })
                    .and_then(Acted::executed),
            )
        }
        Op::Flag { doc, folder: at } => done(
            editor
                .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
                    w.relate::<Flagged>(plan.doc(doc, twin), folder(at))
                })
                .and_then(Acted::executed),
        ),
        Op::Delete { doc } => done(
            editor
                .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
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
                .govern(|tx| tx.set_member(ids.alice, ids.group, true))
                .map(|_| ()),
        ),
        Op::Leave => done(
            world
                .home
                .govern(|tx| tx.set_member(ids.alice, ids.group, false))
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
                    .act(Run::fresh(feature.principal(), Edit {}), |w, _| {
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
                let merged = (branches.review(worth_query_host::ReviewTarget::Merge(feature)))
                    .and_then(|review| {
                        let idle = review.up_to_date();
                        let digest = Some(review.digest()?);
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
                    feature.history().undo(&feature.branch_head()?)?;
                }
                assert_eq!(feature.pin()?.commit(), target);
                feature
                    .history()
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
            worth_query_ops::OpsHome::new(&world.home).retire_keyed_runs(Duration::from_secs(secs)),
            |n| Answer::Note(format!("retired {n}")),
        ),
        Op::Notify { doc, size } => {
            let id = plan.doc(doc, twin);
            let notified = editor.act(Run::fresh(id, Notify { doc: id }), |w, _| {
                w.send(&notice(plan.ops))?;
                w.set(id, Doc::SIZE, size)
            });
            done(notified.and_then(Acted::executed))
        }
        Op::Drive { effect, choice } => keyed::drive(world, (plan, twin), effect, choice),
        Op::Tick => answer(
            worth_query_ops::OpsHome::new(&world.home).tick_schedules(MAIN),
            |fired| Answer::Note(format!("fired {}", fired.len())),
        ),
        Op::Crash | Op::Fault { .. } => unreachable!("a crash runs on both twins at once"),
    }
}
