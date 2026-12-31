use super::*;

#[test]
fn runtime_cap_expiry_releases_orphans_and_progress_resets_on_reissue() -> Test {
    let s = Staging::new()?;
    let lease = s.leases::<Export>(&[1], s.w.workload())?.remove(0);
    let token = s.w.jobs.verify(&lease)?;
    s.w.jobs
        .upload::<Export>(&token, &pack_of(1, 1, SMALLEST)?)?;
    s.w.advance(Duration::from_secs(45))?;
    let progress = JobProgress { basis_points: 90 };
    let Heartbeat::Renewed(next) = s.w.jobs.heartbeat(&token, Some(progress))? else {
        return Err("cancelled".into());
    };
    assert!(matches!(
        s.w.jobs.upload::<Export>(&token, &pack_of(2, 1, SMALLEST)?),
        Err(Error::StaleAttempt)
    ));
    let current = s.w.jobs.verify(&next)?;
    assert_eq!(
        current.expires_at().unix_micros() - token.expires_at().unix_micros(),
        30_000_000
    );
    s.w.advance(Duration::from_secs(45))?;
    assert!(matches!(
        s.w.jobs.heartbeat(&current, None),
        Err(Error::LeaseExpired)
    ));
    assert!(matches!(
        s.w.jobs
            .upload::<Export>(&current, &pack_of(2, 1, SMALLEST)?),
        Err(Error::LeaseExpired)
    ));
    let s = s.reopen()?;
    assert_eq!(
        s.status(token.job())?,
        JobStatus::Running {
            attempt: 1,
            progress
        }
    );
    let (mut worker, rx) = s.worker::<Export>()?;
    s.w.pump(&mut worker, Duration::from_secs(2))?;
    let new = s.w.jobs.verify(&rx.try_recv()?)?;
    assert_eq!(new.attempt(), 2);
    assert_eq!(
        s.status(token.job())?,
        JobStatus::Running {
            attempt: 2,
            progress: JobProgress::default()
        }
    );
    assert_eq!(
        s.w.home
            .storage()
            .reclaim_within_budget(ReclaimLimits::UNBOUNDED)?
            .chunks_removed,
        1
    );
    Ok(())
}

#[test]
fn revoked_delegation_and_inactive_workload_block_both_worker_doors() -> Test {
    for delegated in [true, false] {
        let s = Staging::new()?;
        let w = &s.w;
        let authority = if delegated {
            w.delegated()
        } else {
            w.workload()
        };
        let lease = s.leases::<Export>(&[1], authority)?.remove(0);
        let token = w.jobs.verify(&lease)?;
        let pack = pack_of(1, 1, SMALLEST)?;
        w.jobs.upload::<Export>(&token, &pack)?;
        let g = w.home.governance();
        if delegated {
            g.revoke(
                worth_query_host::GrantTarget::Scope(SCOPE),
                g.grant_id(b"bot<-ana"),
            )?;
        } else {
            g.deactivate_principal(w.people.robot)?;
        }
        assert!(matches!(
            w.jobs.upload::<Export>(&token, &pack),
            Err(Error::JobEnded)
        ));
        assert!(matches!(
            w.jobs.heartbeat(&token, None),
            Err(Error::JobEnded)
        ));
    }
    Ok(())
}

#[test]
fn the_same_maximum_output_lands_locally_and_over_http() -> Test {
    let s = Staging::new()?;
    let w = &s.w;
    let leases = s.leases::<Archive>(&[1, 2], w.workload())?;
    let [local, remote] = leases.as_slice() else {
        return Err("two leases".into());
    };
    let mut router = WorthHttpRouter::new();
    w.jobs.completions().kind::<Archive>()?.mount(&mut router)?;
    let largest = encode_column(&JobCompletion {
        lease: RawBytes::try_new(vec![0; 8192])?,
        output: RawBytes::try_new(vec![0; 1 << 20])?,
    })?;
    assert_eq!(largest.as_bytes().len(), MAX_COMPLETION_BODY_BYTES);
    assert_eq!(router.required_body_bytes(), MAX_COMPLETION_BODY_BYTES);
    let limits = HttpLimits {
        max_body_bytes: router.required_body_bytes(),
        ..Default::default()
    };
    let server = WorthHttpServer::new(w.home.clone(), router, Nobody, limits)?;
    let overhead = encode_column(&RawBytes::from_array(&[]))?.as_bytes().len();
    for extra in [1, 0] {
        let output = RawBytes::try_new(vec![7; (1 << 20) + extra - overhead])?;
        let encoded = encode_column(&output)?.into_vec();
        assert_eq!(encoded.len(), (1 << 20) + extra);
        let body = encode_column(&JobCompletion {
            lease: RawBytes::try_new(remote.as_bytes())?,
            output: RawBytes::try_new(encoded)?,
        })?;
        assert!(body.as_bytes().len() > 1 << 20);
        let result = w.jobs.complete::<Archive>(w.jobs.verify(local)?, &output);
        let status = post(&server, COMPLETE_PATH, body.as_bytes())?.0;
        if extra == 1 {
            assert!(matches!(result, Err(Error::BodyTooLarge)));
            assert_eq!(status, 413);
        } else {
            assert!(result?.stamp.is_some());
            assert_eq!(status, 200);
            assert_eq!(
                w.jobs
                    .status(&w.home.session(w.people.ana)?, w.jobs.verify(remote)?.job())?,
                JobStatus::Completed { attempt: 1 }
            );
        }
    }
    Ok(())
}

#[test]
fn upload_framing_must_fit_the_server_at_startup() -> Test {
    let w = World::new()?;
    let mut router = WorthHttpRouter::new();
    w.jobs
        .completions()
        .family::<Export>()?
        .mount(&mut router)?;
    assert_eq!(router.required_body_bytes(), (4 << 20) + 8194);
    let limits = HttpLimits {
        max_body_bytes: router.required_body_bytes() - 1,
        ..Default::default()
    };
    assert!(matches!(
        WorthHttpServer::new(w.home.clone(), router, Nobody, limits),
        Err(worth_http::Error::Configuration)
    ));
    Ok(())
}
