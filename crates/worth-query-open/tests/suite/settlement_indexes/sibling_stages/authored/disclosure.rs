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
    let ((mut visible, public, private), _) = s
        .act(Run::fresh(who, Change {}), |d, _| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            let parent = d.insert(marker(track, 3, 0.1))?;
            let a = d.insert_child(track, b"visible a", task(track, parent, 11))?;
            let b = d.insert_child(track, b"visible b", task(track, parent, 22))?;
            let mut private = None;
            if hidden_count > 0 {
                d.in_scope(hidden);
                let track = d.insert(Track {
                    calendar: 2,
                    support: 1,
                })?;
                let parent = d.insert(marker(track, 1, 0.1))?;
                private = Some(parent);
                for value in 1..=hidden_count {
                    d.insert(task(track, parent, value))?;
                }
            }
            Ok(([a, b], parent, private))
        })?
        .executed()?;
    let branches = s.branches();
    let fork = branches.create("proposal")?;
    grant(
        &home,
        ("review", reviewer),
        VIEWER,
        GrantTarget::Branch(fork),
    );
    s.act(Run::fresh(who, Change {}), |d, _| {
        d.insert(Track {
            calendar: 3,
            support: 1,
        })
    })?
    .executed()?;
    branches.switch(fork)?;
    s.act(Run::fresh(who, Change {}), |d, _| {
        d.set(public, Booking::POSITION, 4)?;
        if let Some(parent) = private {
            d.set(parent, Booking::POSITION, 2)?;
        }
        Ok(())
    })?
    .executed()?;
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
    let (tasks, _) = s
        .act(Run::fresh(who, Change {}), |d, _| {
            let mut tasks = Vec::new();
            for calendar in [1, 2] {
                if calendar == 2 {
                    d.in_scope(hidden);
                }
                let track = d.insert(Track {
                    calendar,
                    support: 1,
                })?;
                for rank in 1..5 {
                    let parent = d.insert(marker(track, rank, 0.1))?;
                    tasks.push(d.insert(task(track, parent, rank))?);
                }
            }
            Ok(tasks)
        })?
        .executed()?;
    let branches = s.branches();
    let fork = branches.create("proposal")?;
    grant(
        &home,
        ("review", reviewer),
        VIEWER,
        GrantTarget::Branch(fork),
    );
    s.act(Run::fresh(who, Change {}), |d, _| {
        d.insert(Track {
            calendar: 3,
            support: 1,
        })
    })?
    .executed()?;
    branches.switch(fork)?;
    s.act(Run::fresh(who, Change {}), |d, _| {
        let (shown, private) = tasks.split_at(4);
        for (&id, value) in shown.iter().zip(11..) {
            d.set(id, Task::VALUE, value)?;
        }
        for &id in private {
            d.set(id, Task::VALUE, WITHHELD)?;
        }
        Ok(())
    })?
    .executed()?;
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
