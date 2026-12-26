use super::{outcome, Approval, BranchId, Error, Extract, Staged, Staging, Test, MAIN, QUORATE};
use worth_jobs::SignedJobLease;

/// The quarantined desk whose staged jobs the script completes.
pub(super) struct Quarantine {
    leases: Vec<SignedJobLease>,
    pub(super) desk: Staging,
    approvals: Vec<(u64, Approval)>,
}

impl Quarantine {
    pub(super) fn new() -> Test<Self> {
        let desk = Staging::new()?;
        desk.require_approval()?;
        let leases = desk.imported::<Extract>(&[1, 2])?;
        let g = desk.w.home.governance();
        g.protect(MAIN, g.protection(MAIN)?.forbid_direct_writes())?;
        Ok(Self {
            desk,
            leases,
            approvals: Vec::new(),
        })
    }

    pub(super) fn call(&mut self, call: Staged) -> Test<(&'static str, usize, &'static str)> {
        let d = &self.desk;
        let intakes = d.w.jobs.intakes();
        let lead = d.session(d.lead)?;
        Ok(match call {
            Staged::Complete(r) => {
                let lease = self
                    .leases
                    .get(usize::try_from(r / 2)?)
                    .ok_or("staged lease")?;
                (
                    "stagedComplete",
                    usize::try_from(r)?,
                    outcome(d.complete::<Extract>(lease, 4))?,
                )
            }
            Staged::Approve(b) => {
                self.approvals.push((b, d.approve(BranchId::new(b), None)?));
                ("approve", usize::try_from(b)?, "ok")
            }
            Staged::Land(b) => {
                let approval = self.approvals.iter().find(|(a, _)| *a == b).map(|(_, a)| a);
                let landed = intakes.land(QUORATE, &lead, (BranchId::new(b), None), approval);
                let done = match landed {
                    Ok(_) => "ok",
                    Err(Error::QuorumRequired) => "quorum",
                    Err(Error::UnknownIntake) => "unknown",
                    Err(other) => return Err(format!("a landing answered {other}").into()),
                };
                ("land", usize::try_from(b)?, done)
            }
            Staged::Reject(b) => {
                intakes.reject(QUORATE, &lead, BranchId::new(b))?;
                ("reject", usize::try_from(b)?, "ok")
            }
        })
    }
}
