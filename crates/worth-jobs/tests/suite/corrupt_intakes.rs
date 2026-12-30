//! A stored intake disposition no build writes is refused as corrupt, and
//! its intake is kept: it is never read as still waiting, nor deleted
//! without settling its job.
use worth_jobs::{Error, JobHost, JobStatus};
use worth_query_host::{Home, RamMedia};

use super::corrupt_records::{tamper_job, TamperDesk};
use super::staging_world::{Import, Staging, BULK};
use super::world::{config, Desk, Test, World, HOME};

/// An unknown code, and a landing that names no merge commit.
const CORRUPT: [u64; 2] = [0xFE, 1];

#[test]
fn a_corrupt_intake_disposition_is_refused_and_keeps_its_intake() -> Test {
    for code in CORRUPT {
        let s = Staging::new()?;
        let lease = s.imported::<Import>(&[1])?.remove(0);
        let job = s.job(&lease)?;
        s.complete::<Import>(&lease, 7)?;
        let JobStatus::Quarantined { branch, .. } = s.status(job)? else {
            return Err("expected a quarantined job".into());
        };

        let World {
            clock,
            disk,
            custody,
            home,
            jobs,
            people,
        } = s.w;
        drop(jobs);
        home.close()?;
        drop(home);
        let cfg = config(HOME, &clock);
        tamper_job::<TamperDesk>(&disk, cfg.clone(), job, |raw| {
            raw.intake_disposition = code;
        })?;
        let (home, _) = Home::<Desk>::open(RamMedia::new(&disk), cfg)?;
        let jobs = JobHost::open(home.clone(), custody.signer()?)?;
        let s = Staging {
            w: World {
                clock,
                disk,
                custody,
                home,
                jobs,
                people,
            },
            ..s
        };

        let status = s.w.jobs.status(&s.w.home.session(s.w.people.ana)?, job);
        assert!(matches!(status, Err(Error::Corrupt)), "{code}: {status:?}");
        let lead = s.session(s.lead)?;
        let rejected = s.w.jobs.intakes().reject(BULK, &lead, branch);
        assert!(matches!(rejected, Err(Error::Corrupt)), "{rejected:?}");
        assert_eq!(s.open(BULK)?, [branch]);
    }
    Ok(())
}
