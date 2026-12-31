use super::*;

// A disclosure class shares one audience. Vary both the existence of
// a withheld parent and sibling cardinality within its partition.
fn review(hidden_count: u64) -> Result<(Vec<u8>, Vec<EntityRef<Task>>), Error> {
    use crate::suite::fixture::{grant, OWNER, VIEWER};
    use worth_query_decl::{Ability, ScopeKey};
    use worth_query_host::{GrantTarget, SnapshotRead};
    let hidden = ScopeKey::__from_raw_storage(7);
    let runs = Runs::default();
    let home = open_tasks(&RamDisk::new(), runs.clone());
    let who = principal(&home, "owner", OWNER);
    grant(&home, ("private", who), OWNER, GrantTarget::Scope(hidden));
    let reviewer = principal(&home, "reviewer", &[VIEWER, &[Ability::Merge]].concat());
    let s = home.session(who)?;
    let mut ops = vec![
        TaskOp::InsertTrack {
            calendar: 1,
            support: 1,
        },
        TaskOp::InsertMarkerOnLastTrack { position: 3 },
        TaskOp::InsertChildTaskOnLast {
            key: worth_query_decl::BoundedString::new("visible a").unwrap(),
            value: 11,
        },
        TaskOp::InsertChildTaskOnLast {
            key: worth_query_decl::BoundedString::new("visible b").unwrap(),
            value: 22,
        },
    ];
    if hidden_count > 0 {
        ops.push(TaskOp::InScope { scope: hidden });
        ops.push(TaskOp::InsertTrack {
            calendar: 2,
            support: 1,
        });
        ops.push(TaskOp::InsertMarkerOnLastTrack { position: 1 });
        ops.push(TaskOp::InsertTaskRangeOnLast {
            start: 1,
            end: hidden_count,
            keyed: false,
        });
    }
    let (seeded, _) = s.act(Run::fresh(Change::ops(ops)))?.executed()?;
    let mut visible = [seeded.tasks[0], seeded.tasks[1]];
    let public = seeded.bookings[0];
    let private = seeded.bookings.get(1).copied();
    let branches = s.branches();
    let fork = branches.create("proposal")?;
    grant(
        &home,
        ("review", reviewer),
        VIEWER,
        GrantTarget::Branch(fork),
    );
    s.act(Run::fresh(Change::ops([TaskOp::InsertTrack {
        calendar: 3,
        support: 1,
    }])))?
    .executed()?;
    branches.switch(fork)?;
    let mut fork_ops = vec![TaskOp::SetBookingPosition {
        booking: public,
        position: 4,
    }];
    if let Some(parent) = private {
        fork_ops.push(TaskOp::SetBookingPosition {
            booking: parent,
            position: 2,
        });
    }
    s.act(Run::fresh(Change::ops(fork_ops)))?.executed()?;
    visible.sort();
    branches.switch(MAIN)?;
    let preview = || -> Result<_, Error> {
        drain(&runs);
        let shown = home
            .session(reviewer)?
            .branches()
            .review(worth_query_host::ReviewTarget::Merge(fork))?;
        assert!(shown.conflicts().is_empty());
        let preview_runs = drain(&runs);
        let bytes = shown.with_candidate(|pin| {
            Ok(pin
                .query(Markers)?
                .rows()
                .iter()
                .flat_map(|row| row.decode().unwrap().time.to_le_bytes())
                .collect::<Vec<_>>())
        })?;
        assert_eq!(drain(&runs), [], "already run for the review");
        Ok((bytes, preview_runs))
    };
    let restricted = preview()?;
    assert_eq!(restricted.1, visible);
    assert_eq!(
        restricted.0,
        [11_i64.to_le_bytes(), 22_i64.to_le_bytes()].concat()
    );
    if hidden_count > 0 {
        grant(
            &home,
            ("reveal", reviewer),
            VIEWER,
            GrantTarget::Scope(hidden),
        );
        let revealed = preview()?;
        assert_ne!(revealed.0, restricted.0);
        // The visible two still answer from the reviewer's own last look.
        assert_eq!(revealed.1.len(), hidden_count as usize);
    }
    Ok(restricted)
}

#[test]
fn withheld_families_leave_visible_bytes_and_execution_order_unchanged() -> Result<(), Error> {
    let visible = review(0)?;
    assert_eq!(visible, review(1)?);
    assert_eq!(visible, review(2)?);
    Ok(())
}

/// Each visible rank runs three stages, and what the first one emits wakes
/// readers the preview had not loaded. Growing the graph for them must not
/// let a worker take up the withheld child of the same rank.
#[test]
fn ranked_previews_never_run_a_withheld_child_after_the_graph_grows() -> Result<(), Error> {
    use super::descendants::pipeline;
    use crate::suite::fixture::{grant, OWNER, VIEWER};
    use worth_query_decl::{Ability, ScopeKey};
    use worth_query_host::GrantTarget;
    const WITHHELD: u64 = 77;
    let hidden = ScopeKey::__from_raw_storage(7);
    let calls = <[Calls; 3]>::default();
    let take = || {
        calls.each_ref().map(|c| {
            let mut values = std::mem::take(&mut *c.lock().unwrap());
            values.sort_unstable();
            values.dedup();
            values
        })
    };
    let home = pipeline(&RamDisk::new(), 8, calls.clone());
    let who = principal(&home, "owner", OWNER);
    grant(&home, ("private", who), OWNER, GrantTarget::Scope(hidden));
    let reviewer = principal(&home, "reviewer", &[VIEWER, &[Ability::Merge]].concat());
    let s = home.session(who)?;
    let mut ops = Vec::new();
    for calendar in [1, 2] {
        if calendar == 2 {
            ops.push(TaskOp::InScope { scope: hidden });
        }
        ops.push(TaskOp::InsertTrack {
            calendar,
            support: 1,
        });
        for rank in 1..5 {
            ops.push(TaskOp::InsertMarkerOnLastTrack { position: rank });
            ops.push(TaskOp::InsertTaskOnLast { value: rank });
        }
    }
    let (seeded, _) = s.act(Run::fresh(Change::ops(ops)))?.executed()?;
    let tasks = seeded.tasks;
    let branches = s.branches();
    let fork = branches.create("proposal")?;
    grant(
        &home,
        ("review", reviewer),
        VIEWER,
        GrantTarget::Branch(fork),
    );
    s.act(Run::fresh(Change::ops([TaskOp::InsertTrack {
        calendar: 3,
        support: 1,
    }])))?
    .executed()?;
    branches.switch(fork)?;
    let (shown, private) = tasks.split_at(4);
    let mut fork_ops = Vec::new();
    for (&id, value) in shown.iter().zip(11..) {
        fork_ops.push(TaskOp::SetTaskValue { task: id, value });
    }
    for &id in private {
        fork_ops.push(TaskOp::SetTaskValue {
            task: id,
            value: WITHHELD,
        });
    }
    s.act(Run::fresh(Change::ops(fork_ops)))?.executed()?;
    branches.switch(MAIN)?;
    let preview = || -> Result<_, Error> {
        take();
        let shown = home
            .session(reviewer)?
            .branches()
            .review(worth_query_host::ReviewTarget::Merge(fork))?;
        assert!(shown.conflicts().is_empty());
        Ok(take())
    };
    let visible = [11, 12, 13, 14].to_vec();
    assert_eq!(preview()?, [visible.clone(), visible.clone(), visible]);
    grant(
        &home,
        ("reveal", reviewer),
        VIEWER,
        GrantTarget::Scope(hidden),
    );
    assert!(preview()?.iter().all(|values| values.contains(&WITHHELD)));
    Ok(())
}
