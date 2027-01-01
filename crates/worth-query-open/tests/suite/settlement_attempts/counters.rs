use super::*;
use worth_query_ops::OpsSessionExt;

#[test]
fn refused_and_stopped_attempts_say_how_each_callback_ended() {
    let world = world();
    let (refused, delta, _) = world.counted(|| world.put(world.bay, CURSED));
    assert!(refused.unwrap_err().interruption().is_none());
    assert_eq!(
        delta.settlement.attempts.canonical,
        AttemptStats {
            declined: 1,
            discarded: 1,
            ..ran(1)
        }
    );
    world.script.greedy.store(true, Ordering::SeqCst);
    let (stopped, delta, _) = world.counted(|| {
        world
            .session
            .execute(
                &world
                    .session
                    .plan(SetBayPallets {
                        row: world.bay,
                        value: 60,
                    })
                    .unwrap()
                    .limit_settlement(budget(1 << 20, 1), CancellationSource::new().token()),
                None,
            )
            .map_err(worth_query_host::Error::from)
            .map(drop)
    });
    assert!(stopped.unwrap_err().interruption().is_some());
    assert_eq!(
        (told(delta).0, delta.settlement.attempts.canonical),
        (
            (0, 0),
            AttemptStats {
                stopped: 1,
                ..AttemptStats::default()
            }
        )
    );
}

#[test]
fn samples_of_different_counters_never_subtract() {
    let disk = RamDisk::new();
    let script = Script::default();
    let world = world();
    let before = world.sample();
    world.put(world.bay, 60).unwrap();
    let after = world.sample();
    assert_eq!(after.since(before).unwrap().settlement.executions, 1);
    assert!(
        before.since(after).is_err(),
        "the later sample is not earlier"
    );

    let diagnostics = worth_query_ops::OpsHome::new(&world.home).diagnostics();
    let all = diagnostics.settlement_stats::<Busy>(None).unwrap();
    let insured = diagnostics.settlement_stats::<Insured>(None).unwrap();
    assert!(all.since(before).is_err(), "another selection");
    assert!(insured.since(all).is_err(), "another producer");

    worth_query_ops::OpsHome::new(&world.home)
        .reset_producer_stats()
        .unwrap();
    let fresh = world.sample();
    assert!(fresh.since(before).is_err(), "counters were reset");
    assert!(after.since(fresh).is_err(), "counters were reset");
    assert_eq!(world.sample().since(fresh).unwrap(), Default::default());

    // The same directory opened twice, and another home, count apart even
    // when every count agrees.
    let one = open(&disk, &script);
    let sample = |home: &Home<Depot>| {
        let diagnostics = worth_query_ops::OpsHome::new(home).diagnostics();
        diagnostics.settlement_stats::<Busy>(None).unwrap()
    };
    let first = sample(&one);
    drop(one);
    let again = sample(&open(&disk, &script));
    let elsewhere = sample(&open(&RamDisk::new(), &script));
    assert_eq!((first, first), (again, elsewhere));
    assert!(again.since(first).is_err(), "another open of one directory");
    assert!(elsewhere.since(again).is_err(), "another home");
}

#[test]
fn a_home_and_its_environment_fork_count_only_their_own_commits() {
    let world = world();
    let home = world.sample();
    let (fork, session) = forked(&world);
    let trial = sampled(&fork, world.bay);

    session
        .act(SetBayPallets {
            row: world.bay,
            value: 60,
        })
        .unwrap();
    let ran_in_fork = sampled(&fork, world.bay).since(trial).unwrap();
    assert_eq!(told(ran_in_fork).0, (1, 0));
    let unmoved = world.sample().since(home).unwrap();
    assert_eq!(unmoved, ProducerStats::default(), "the trial's commit");

    let trial = sampled(&fork, world.bay);
    world.put(world.bay, 70).unwrap();
    assert_eq!(told(world.sample().since(home).unwrap()).0, (1, 0));
    let unmoved = sampled(&fork, world.bay).since(trial).unwrap();
    assert_eq!(unmoved, ProducerStats::default(), "the home's commit");
}

#[test]
fn resetting_a_home_or_its_environment_fork_leaves_the_other_counting() {
    let world = world();
    let home = world.sample();
    let (fork, session) = forked(&world);
    let trial = sampled(&fork, world.bay);

    worth_query_ops::OpsHome::new(&fork)
        .reset_producer_stats()
        .unwrap();
    world.put(world.bay, 60).unwrap();
    assert_eq!(world.sample().since(home).unwrap().settlement.executions, 1);
    assert!(sampled(&fork, world.bay).since(trial).is_err());

    let trial = sampled(&fork, world.bay);
    worth_query_ops::OpsHome::new(&world.home)
        .reset_producer_stats()
        .unwrap();
    session
        .act(SetBayPallets {
            row: world.bay,
            value: 60,
        })
        .unwrap();
    let counted = sampled(&fork, world.bay).since(trial).unwrap();
    assert_eq!(counted.settlement.executions, 1);
    assert!(world.sample().since(home).is_err());
}

#[test]
fn samples_of_a_home_and_its_environment_fork_never_subtract() {
    let world = world();
    let home = world.sample();
    let (fork, _) = forked(&world);
    let trial = sampled(&fork, world.bay);
    assert_eq!(trial, home, "nothing counted yet in either");
    assert!(trial.since(home).is_err());
    assert!(home.since(trial).is_err());
}

/// A callback that got hold of the operator's counters is refused them, and
/// refused itself even if it carries on.
#[test]
fn a_producer_cannot_read_the_counters() {
    let world = world();
    assert!(world
        .script
        .leaked
        .set(worth_query_ops::OpsHome::new(&world.home).diagnostics())
        .is_ok());
    let refused = world.put(world.bay, 60).unwrap_err();
    let leaks = std::mem::take(&mut *world.script.leaks.lock().unwrap());
    assert!(!leaks.is_empty());
    for leak in leaks {
        assert!(leak.contains("UnconfinedRead"), "{leak}");
    }
    assert!(
        matches!(
            worth_query_runtime::error_inner(&refused),
            worth_query_runtime::ErrorInner::ProducerDefect {
                producer: "depot.busy",
                defect: ProducerDefect::Undeclared,
                ..
            }
        ),
        "{refused:?}"
    );
    let head = world.session.pin().unwrap();
    assert_eq!(head.view(world.bay).unwrap().pallets, 1);
}

/// Twin homes differ only in what an operator counts and what others
/// previewed, dragged or had stopped. A viewer sees one and the same thing.
#[test]
fn a_viewer_sees_no_trace_of_counted_previews() {
    let twins = [world(), world()];
    let viewers = twins.each_ref().map(|world| {
        let viewer = principal(&world.home, "viewer", VIEWER);
        world.home.session(viewer).unwrap()
    });
    let feeds = viewers.each_ref().map(|viewer| {
        let mut feed = viewer.changes().unwrap();
        let _opening = feed.poll().unwrap();
        feed
    });
    let busy = &twins[0];
    busy.sample();
    worth_query_ops::OpsHome::new(&busy.home)
        .diagnostics()
        .settlement_stats::<Insured>(None)
        .unwrap();
    for pallets in [60, 70, CURSED] {
        let _refused = busy
            .session
            .with(SetBayValueAndPallets {
                row: busy.bay,
                pallets,
            })
            .and_then(|staged| staged.into_inspected(|(), head| head.output::<Insured>(busy.bay)));
    }
    busy.script.greedy.store(true, Ordering::SeqCst);
    let stopped = busy
        .session
        .with((
            &busy
                .session
                .plan(SetBayPallets {
                    row: busy.bay,
                    value: 80,
                })
                .unwrap()
                .limit_settlement(budget(1 << 20, 1), CancellationSource::new().token()),
            None,
        ))
        .and_then(|proposal| proposal.settled()?.1.into_inspected(|(), _| Ok(())));
    assert!(stopped.unwrap_err().interruption().is_some());
    busy.script.greedy.store(false, Ordering::SeqCst);
    assert!(busy.sample().settlement.preview_executions >= 3);

    let seen = |at: usize| transcript(&twins[at], &viewers[at]);
    assert_eq!(seen(0), seen(1));
    let polled = feeds.map(|mut feed| format!("{:?}", feed.poll().unwrap()));
    assert_eq!(polled[0], polled[1]);
    for world in &twins {
        world.put(world.other, 90).unwrap();
    }
    assert_eq!(seen(0), seen(1));
}
