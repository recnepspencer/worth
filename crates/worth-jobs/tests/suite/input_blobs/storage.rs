use super::*;

#[test]
fn feature_inputs_survive_staged_admission_without_reading_main() -> Test {
    let s = Staging::new()?;
    let branch = feature(&s)?;
    let w = &s.w;
    let id = attach(w, branch, None, b"feature")?;
    let job = request::<Import>(w, branch, &[id], JobAuthority::Workload(s.importer), 3)?;
    let (mut worker, rx) = s.worker::<Import>()?;
    worker.drain_due()?;
    let signed = rx.try_recv()?;
    let token = w.jobs.verify(&signed)?;
    let input = JobInput {
        job: job.to_bytes(),
        index: 0,
    };
    assert_eq!(
        w.jobs.download::<Import>(&token, input, 0, 7)?.0,
        b"feature"
    );
    assert!(s.complete::<Import>(&signed, 4)?.intake.is_some());
    assert!(w.jobs.download::<Import>(&token, input, 0, 7).is_err());
    Ok(())
}

#[test]
fn directory_reopen_reissues_the_original_bytes_and_fences_the_old_epoch() -> Test {
    let parent =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("input-reopen-{}", std::process::id()));
    fs::create_dir(&parent)?;
    let result = directory_retry(&parent.join("home"));
    fs::remove_dir_all(parent)?;
    result
}

fn directory_retry(path: &Path) -> Test {
    let clock = std::sync::Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
    let config = config(HOME, &clock);
    let created = worth_query_open::HomeBuilder::<Desk>::directory(
        path,
        DirectoryMode::CreateOnly,
        config.clone(),
    );
    let w = World::opened(clock, RamDisk::new(), created)?;
    let id = attach(&w, MAIN, None, b"original")?;
    let job = request::<Render>(&w, MAIN, &[id], w.workload(), 3)?;
    let leased = issue(&w)?;
    let token = w.jobs.verify(&leased.lease)?;
    let input = first(&leased)?;
    attach(&w, MAIN, None, b"unrelated")?;
    assert_eq!(
        w.jobs.download::<Render>(&token, input, 0, 8)?.0,
        b"original"
    );
    worth_query_ops::OpsHome::new(&w.home).checkpoint()?;
    w.home.close()?;
    let w = w.reopened(|_, home| {
        drop(home);
        let existing = DirectoryMode::ExistingOnly;
        Ok(worth_query_open::HomeBuilder::<Desk>::directory(
            path, existing, config,
        ))
    })?;
    assert!(matches!(
        w.jobs.download::<Render>(&token, input, 0, 8),
        Err(Error::LeaseRefused)
    ));
    assert_eq!(
        remote(&server(&w)?, &leased.lease, input, 0, 8)?,
        (401, vec![])
    );
    let (mut worker, rx) = w.worker()?;
    w.pump_to_retry(&mut worker, job, LEASE + Duration::from_secs(62))?;
    let next = rx.try_recv()?;
    assert_eq!(first(&next)?, input);
    let current = w.jobs.verify(&next.lease)?;
    assert_eq!(current.attempt(), 2);
    assert_eq!(
        w.jobs.download::<Render>(&current, input, 0, 8)?.0,
        b"original"
    );
    Ok(())
}

#[test]
fn a_missing_storage_segment_is_an_outage_when_opening_a_declared_input() -> Test {
    let w = World::new()?;
    let id = attach(&w, MAIN, None, b"input")?;
    request::<Render>(&w, MAIN, &[id], w.workload(), 3)?;
    let leased = issue(&w)?;
    let input = first(&leased)?;
    let token = w.jobs.verify(&leased.lease)?;
    let media = RamMedia::new(&w.disk);
    for file in media.list("blobs/segments")? {
        media.remove(&format!("blobs/segments/{file}"))?;
    }
    assert!(matches!(
        w.jobs.download::<Render>(&token, input, 0, 5),
        Err(Error::Home(ref err)) if err.interruption() == Some(worth_query_host::Interruption::Storage)
    ));
    assert_eq!(
        remote(&server(&w)?, &leased.lease, input, 0, 5)?,
        (503, vec![])
    );
    Ok(())
}

#[test]
fn corrupt_storage_never_returns_a_partial_range() -> Test {
    let w = World::new()?;
    let data = b"uniquely identifiable input bytes";
    let id = attach(&w, MAIN, None, data)?;
    request::<Render>(&w, MAIN, &[id], w.workload(), 3)?;
    let leased = issue(&w)?;
    let input = first(&leased)?;
    let token = w.jobs.verify(&leased.lease)?;
    let mut changed = false;
    for file in RamMedia::new(&w.disk).list("blobs/segments")? {
        let path = format!("blobs/segments/{file}");
        let bytes = w.disk.contents(&path).ok_or("missing segment")?;
        if let Some(index) = bytes.windows(data.len()).position(|chunk| chunk == data) {
            changed = w.disk.corrupt(&path, index, b"X");
            break;
        }
    }
    assert!(changed);
    assert!(matches!(
        w.jobs.download::<Render>(&token, input, 1, 8),
        Err(Error::Home(_))
    ));
    let (status, body) = remote(&server(&w)?, &leased.lease, input, 1, 8)?;
    assert_eq!((status, body), (503, vec![]));
    Ok(())
}

/// A desk whose operator allows one job request `units` of work.
fn bounded_world(units: u64) -> Test<World> {
    let budget = ExecutionBudget::bounded(
        NonZeroU64::new(units).ok_or("units")?,
        NonZeroU64::new(4).ok_or("bytes")?,
    );
    World::with(worth_store::FaultPlan::none(), |config| {
        config.execution(worth_query_open::ExecutionProfile {
            managed_jobs: budget,
            ..Default::default()
        })
    })
}

const UNITS: u64 = 256;

const OVER_BUDGET: worth_query_host::Interruption = worth_query_host::Interruption::BudgetExceeded;

#[test]
fn the_operator_budget_refuses_oversized_reads_and_stops_structural_admission() -> Test {
    let w = bounded_world(UNITS)?;
    let id = attach(&w, MAIN, None, b"five!")?;
    request::<Render>(&w, MAIN, &[id], w.workload(), 3)?;
    let leased = issue(&w)?;
    let input = first(&leased)?;
    let token = w.jobs.verify(&leased.lease)?;
    assert_eq!(w.jobs.download::<Render>(&token, input, 0, 4)?.0, b"five");
    assert!(
        matches!(w.jobs.download::<Render>(&token,input,0,5),Err(Error::Home(error)) if error.interruption() == Some(OVER_BUDGET))
    );
    // The check charges a unit for each page and swallows its stop.
    let pages = u32::try_from(UNITS)? + 1;
    let result = w.jobs.complete::<Render>(token, &pages);
    assert!(matches!(result, Err(Error::Home(error)) if error.interruption() == Some(OVER_BUDGET)));
    assert_eq!(w.renderings()?, 0);
    Ok(())
}

#[test]
fn deleting_the_origin_keeps_the_input_until_dispatch_cancellation() -> Test {
    let s = Staging::new()?;
    let w = &s.w;
    let branch = feature(&s)?;
    let id = attach(w, branch, None, b"original")?;
    request::<Render>(w, branch, &[id], w.workload(), 3)?;
    let leased = issue(w)?;
    let input = first(&leased)?;
    let token = w.jobs.verify(&leased.lease)?;
    attach(w, branch, Some(id), b"replacement")?;
    let download = || w.jobs.download::<Render>(&token, input, 0, 8);
    assert!(matches!(download(), Err(Error::JobEnded)));

    // Deletion withdraws authority immediately. Only the live dispatch
    // still roots the original until cancellation.
    s.session(w.people.ana)?.branches().delete("feature")?;
    let sweep =
        || worth_query_ops::OpsHome::new(&w.home).reclaim_within_budget(ReclaimLimits::UNBOUNDED);
    let replacement = sweep()?;
    assert_eq!(replacement.chunks_removed, 1);
    let scrub = worth_query_ops::OpsHome::new(&w.home).scrub_step(2)?;
    assert_eq!(scrub.chunks_checked, 1);
    assert!(scrub.completed_pass && scrub.corrupt_chunks.is_empty());
    assert!(matches!(download(), Err(Error::JobEnded)));

    // Stop at cancellation, before periodic maintenance can sweep the input.
    let (mut worker, _) = w.worker()?;
    assert!(
        w.pump_until(&mut worker, LEASE + Duration::from_secs(62), || {
            worth_query_ops::OpsHome::new(&w.home)
                .effect(token.effect())
                .is_ok_and(|record| record.state() == EffectState::Cancelled)
        })?
    );
    let original = sweep()?;
    assert_eq!(original.chunks_removed, 1);
    assert!(replacement.bytes_removed > original.bytes_removed);
    Ok(())
}

#[test]
fn only_live_dispatches_hold_inputs_after_the_last_history_reference_is_gone() -> Test {
    for end in ["complete", "cancel", "refuse", "dead"] {
        let s = Staging::new()?;
        let w = &s.w;
        let branch = feature(&s)?;
        let id = attach(w, branch, None, b"original")?;
        let job = request::<Render>(w, branch, &[id], w.workload(), 1)?;
        let leased = issue(w)?;
        let input = first(&leased)?;
        let token = w.jobs.verify(&leased.lease)?;
        let effect = token.effect();
        let before = worth_query_ops::OpsHome::new(&w.home).effect(effect)?;
        assert!(before.retained_input(0).is_some());
        attach(w, branch, None, b"unrelated")?;
        let sweep = || {
            worth_query_ops::OpsHome::new(&w.home).reclaim_within_budget(ReclaimLimits::UNBOUNDED)
        };
        assert_eq!(sweep()?.chunks_removed, 0);
        assert_eq!(
            w.jobs.download::<Render>(&token, input, 0, 8)?.0,
            b"original"
        );
        match end {
            "complete" => {
                s.complete::<Render>(&leased.lease, 3)?;
            }
            "cancel" => {
                w.jobs.cancel(w.people.ana, job)?;
                w.jobs.acknowledge_cancel(&token)?;
            }
            "refuse" => {
                worth_query_ops::OpsHome::new(&w.home)
                    .governance()
                    .deactivate_principal(w.people.robot)?;
                assert!(matches!(
                    s.complete::<Render>(&leased.lease, 3),
                    Err(Error::JobEnded)
                ));
            }
            "dead" => {
                let (mut worker, _) = w.worker()?;
                w.pump(&mut worker, LEASE + Duration::from_secs(62))?;
                assert!(matches!(
                    w.jobs.status(&w.home.session(w.people.ana)?, job)?,
                    JobStatus::DeadLettered { .. }
                ));
            }
            _ => return Err("unknown ending".into()),
        }
        let after = worth_query_ops::OpsHome::new(&w.home).effect(effect)?;
        assert_eq!(before.intent(), after.intent());
        assert!(after.retained_input(0).is_none(), "{end}");
        // History itself owns the old object until the feature is retired.
        s.session(w.people.ana)?.branches().delete("feature")?;
        assert_eq!(sweep()?.chunks_removed, 2, "{end}");
    }
    Ok(())
}

#[test]
fn only_the_declared_purpose_can_capture_a_field_and_replay_it_from_the_journal() -> Test {
    let w = World::new()?;
    let id = attach(&w, MAIN, None, b"journal input")?;
    super::super::purposed_agents::bind(&w, Some(worth_query_decl::PurposeId::new(99)), None)?;
    assert!(refused(request::<Render>(&w, MAIN, &[id], w.workload(), 3)));
    super::super::purposed_agents::bind(&w, Some(Render::PURPOSE), None)?;
    request::<Render>(&w, MAIN, &[id], w.workload(), 3)?;
    attach(&w, MAIN, None, b"unrelated")?;
    let w = w.crash_and_reopen()?;
    let leased = issue(&w)?;
    let input = first(&leased)?;
    let token = w.jobs.verify(&leased.lease)?;
    assert_eq!(
        w.jobs.download::<Render>(&token, input, 0, 20)?.0,
        b"journal input"
    );
    Ok(())
}

#[derive(worth_query_decl::WorthEntity)]
#[worth(name = "desk.restricted")]
pub struct Restricted {
    pub label: u64,
    #[worth(sensitive)]
    pub data: Option<worth_query_decl::BlobField<Sheet>>,
}

#[test]
fn losing_only_sensitive_field_access_hides_the_next_range_even_on_a_visible_row() -> Test {
    use worth_query_decl::{Ability, Rights};
    use worth_query_host::Grant;
    let w = World::new()?;
    let scope = GrantTarget::Scope(SCOPE);
    let rights = Rights::of(&[Ability::ReadSensitive, Ability::Reveal]);
    w.home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"author-sensitive"),
            w.people.ana,
            rights,
            scope,
        ))
    })?;
    let ana = w.home.session(w.people.ana)?;
    let mut writer = ana.blob_writer()?;
    writer.push(b"secret")?;
    let ticket = writer.commit()?;
    let id = ana
        .act(Run::fresh(w.people.ana, Edit {}), |d, _| {
            let id = d.in_scope(SCOPE).insert(Restricted {
                label: 23,
                data: None,
            })?;
            d.attach_blob(id, Restricted::DATA, ticket)?;
            Ok(id)
        })?
        .executed()?
        .0;
    let ask = || -> Test<JobId> {
        let quote = Quote {
            sealed: Some(id),
            ..Quote::of(7)
        };
        let options = JobOptions {
            authority: w.workload(),
            timeout: LEASE,
            max_attempts: 1,
        };
        Ok(w.ask::<Render>(quote, options)?.1)
    };
    assert!(refused(ask()));
    let grant = worth_query_host::grant_named(b"worker-sensitive");
    w.home.govern(|tx| {
        tx.grant(&Grant::allow(grant, w.people.robot, rights, scope).for_purpose(Render::PURPOSE))
    })?;
    ask()?;
    let leased = issue(&w)?;
    let input = first(&leased)?;
    let token = w.jobs.verify(&leased.lease)?;
    let server = server(&w)?;
    assert_eq!(
        remote(&server, &leased.lease, input, 0, 3)?,
        (200, b"sec".to_vec())
    );
    w.home.govern(|tx| tx.revoke(scope, grant))?;
    let robot = w
        .home
        .session(w.people.robot)?
        .with_purpose(Some(Render::PURPOSE));
    assert_eq!(robot.pin()?.view(id)?.label, 23);
    assert_eq!(remote(&server, &leased.lease, input, 3, 3)?, (409, vec![]));
    assert!(matches!(
        w.jobs.download::<Render>(&token, input, 3, 3),
        Err(Error::JobEnded)
    ));
    Ok(())
}
