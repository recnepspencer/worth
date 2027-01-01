//! Real jobs host conformance with `proofs/quint/jobs/external_admission.qnt`.
//! Observe renewal, cancellation, feature isolation, expiry, reissue,
//! crash, delegated refusal and reclamation of unused uploads. Replay
//! webhook ordering around undo and intake review on protected MAIN.
//! The Rust trace must match the committed ITF file byte for byte.
//! Quint replays it through `ExternalAdmissionTrace`. Set
//! `WORTH_BLESS_TRACES=1` to rewrite it after an intended change.
use std::sync::mpsc::Receiver;
use std::time::Duration;

use worth_jobs::{
    Error, HmacVerifier, InboxKey, InboxStatus, JobAuthority, JobId, JobOptions, JobStatus, Parts,
    SignedJobLease, WebhookMount,
};
use worth_query_decl::InlineBytes;
use worth_query_host::{Approval, BranchId, MAIN};
use worth_query_ops::HomeWorker;

use super::output_families::{solved, Field, Solve};
use super::staging_world::{Extract, Staging, QUORATE};
use super::webhook_world::{self, paid, signed, Billing, Shop, SECRET};
use super::worker_control::{pack_of, SMALLEST};
use super::world::{quoted, Asks, Desk, Quote, Test, World, LEASE};

const TRACE: &str = include_str!("../../../../proofs/quint/jobs/external_admission.itf.json");
/// The model's tick; a lease lives two.
const TICK: Duration = Duration::from_secs(30);

#[derive(Clone, Copy)]
enum Agent {
    Feature,
    Cancelled,
    Workload,
    Delegated,
}

/// One call of the script. Leases are numbered from 1 in the order the
/// current job's were issued.
#[derive(Clone, Copy)]
enum Call {
    Enqueue(Agent),
    Dispatch,
    Upload,
    Advance,
    /// Two ticks pass and the ledger runs until it sends the job again.
    Expire,
    /// Deactivates the user who delegated to the bot.
    Deactivate,
    Crash,
    Complete(usize),
    Heartbeat,
    Cancel,
    Ack,
    /// The billing provider delivers webhook `n`, sequence `n` of one
    /// invoice.
    Webhook(usize),
    /// The shop's worker admits webhook `n`.
    AdmitWebhook(usize),
    /// Billing undoes its newest change on the shop's `MAIN`.
    Undo,
    /// A call on the quarantined desk.
    Staged(Staged),
}

/// A call on the quarantined desk.
#[derive(Clone, Copy)]
enum Staged {
    /// The desk completes staged request `r`: the first result of job
    /// `(r + 1) / 2`, asked and leased afresh.
    Complete(u64),
    /// The reviewer approves merging intake `b` as it stands.
    Approve(u64),
    /// The lead lands intake `b`, under the reviewer's approval if any.
    Land(u64),
    /// The lead rejects intake `b`.
    Reject(u64),
}

const SCRIPT: [Call; 46] = [
    Call::Enqueue(Agent::Cancelled),
    Call::Dispatch,
    Call::Upload,
    Call::Advance,
    Call::Heartbeat,
    Call::Cancel,
    Call::Heartbeat,
    Call::Complete(1),
    Call::Ack,
    Call::Enqueue(Agent::Feature),
    Call::Dispatch,
    Call::Complete(1),
    Call::Enqueue(Agent::Workload),
    Call::Dispatch,
    Call::Upload,
    Call::Advance,
    Call::Expire,
    Call::Complete(1),
    Call::Crash,
    Call::Complete(2),
    Call::Expire,
    Call::Complete(3),
    Call::Complete(2),
    Call::Enqueue(Agent::Delegated),
    Call::Dispatch,
    Call::Upload,
    Call::Advance,
    Call::Deactivate,
    Call::Complete(1),
    Call::Complete(1),
    Call::Advance,
    Call::Complete(1),
    Call::Webhook(2),
    Call::Webhook(2),
    Call::Webhook(1),
    Call::AdmitWebhook(2),
    Call::Undo,
    Call::Webhook(2),
    Call::AdmitWebhook(2),
    Call::AdmitWebhook(1),
    Call::Staged(Staged::Complete(1)),
    Call::Staged(Staged::Land(1)),
    Call::Staged(Staged::Approve(1)),
    Call::Staged(Staged::Land(1)),
    Call::Staged(Staged::Complete(3)),
    Call::Staged(Staged::Reject(2)),
];

fn int(value: usize) -> String {
    format!("{{ \"#bigint\": \"{value}\" }}")
}

fn string(value: &str) -> String {
    format!("\"{value}\"")
}

/// What a completion answered, as the model names it.
fn outcome<T>(answer: Result<T, Error>) -> Test<&'static str> {
    Ok(match answer {
        Ok(_) => "ok",
        Err(Error::LeaseRefused) => "lease-refused",
        Err(Error::LeaseExpired) => "expired",
        Err(Error::JobEnded) => "ended",
        Err(Error::StaleAttempt) => "stale",
        Err(other) => return Err(format!("the script expects no other answer: {other}").into()),
    })
}

mod inbox;
use inbox::Inbox;

mod quarantine;
use quarantine::Quarantine;

struct Bench {
    /// Always present; taken only while the home crashes and reopens.
    world: Option<Staging>,
    worker: Option<(HomeWorker<'static, Desk>, Receiver<SignedJobLease>)>,
    job: Option<JobId>,
    /// The current job's leases, by slot, and the fields solved before it.
    leases: Vec<SignedJobLease>,
    before: usize,
    feature: Option<BranchId>,
    ticket: usize,
    /// The tiles landed so far, each of which history keeps.
    kept: usize,
    inbox: Inbox,
    quarantine: Quarantine,
    states: Vec<String>,
}

impl Bench {
    fn w(&self) -> Test<&World> {
        Ok(&self.world.as_ref().ok_or("no home")?.w)
    }

    /// Ana's question on `branch` about quote `number`, which asks for the
    /// tile `1` alone: any other upload of its job is an orphan.
    fn ask(&self, branch: BranchId, number: u64, authority: JobAuthority) -> Test<JobId> {
        let w = self.w()?;
        let ana = w.home.session(w.people.ana)?;
        ana.branches().switch(branch)?;
        let quote = Quote {
            wanted: vec![1].into(),
            ..Quote::of(number)
        };
        let options = JobOptions {
            deadline: None,
            authority,
            timeout: LEASE,
            max_attempts: 3,
        };
        Ok(Solve::ask(&w.jobs, &ana, quoted(&ana, quote)?, options)?.1)
    }

    fn landed(&self, branch: BranchId) -> Test<usize> {
        let w = self.w()?;
        let reader = w.home.session(w.people.reader)?;
        reader.branches().switch(branch)?;
        Ok(solved(&reader)?.len())
    }

    /// Drains the ledger, or pumps it up to `span`, until it sends a lease.
    fn sent(&mut self, span: Duration) -> Test<usize> {
        let world = &self.world.as_ref().ok_or("no home")?.w;
        let (worker, received) = self.worker.as_mut().ok_or("no worker")?;
        let mut lease = None;
        world.pump_until(worker, span, || {
            lease = received.try_recv().ok();
            lease.is_some()
        })?;
        self.leases.push(lease.ok_or("the ledger sent no lease")?);
        Ok(self.leases.len())
    }

    fn call(&mut self, call: Call) -> Test<(&'static str, usize, &'static str)> {
        Ok(match call {
            Call::Enqueue(agent) => {
                self.before = self.landed(MAIN)?;
                self.feature = None;
                self.leases.clear();
                let w = self.w()?;
                // Each job solves its own quote.
                let (quote, authority) = match agent {
                    Agent::Feature => {
                        let s = self.world.as_ref().ok_or("desk")?;
                        let branch = super::staging_world::feature(s)?;
                        let job = self.ask(branch, 1, w.workload())?;
                        self.feature = Some(branch);
                        self.job = Some(job);
                        return Ok(("feature", 0, "ok"));
                    }
                    Agent::Cancelled => (3, w.workload()),
                    Agent::Workload => (1, w.workload()),
                    Agent::Delegated => (2, w.delegated()),
                };
                let job = self.ask(MAIN, quote, authority)?;
                self.job = Some(job);
                ("enqueue", 0, "ok")
            }
            Call::Dispatch => ("dispatch", self.sent(Duration::ZERO)?, "ok"),
            Call::Upload => {
                let w = self.w()?;
                let token = w.jobs.verify(self.leases.first().ok_or("lease")?)?;
                w.jobs.upload::<Solve>(&token, &pack_of(9, 7, SMALLEST)?)?;
                self.ticket = usize::try_from(token.attempt())?;
                ("upload", 1, "ok")
            }
            Call::Advance => {
                self.w()?.advance(TICK)?;
                ("advance", 0, "ok")
            }
            Call::Expire => {
                self.w()?.advance(TICK * 2)?;
                ("expire", self.sent(Duration::from_secs(600))?, "ok")
            }
            Call::Deactivate => {
                let w = self.w()?;
                worth_query_ops::OpsHome::new(&w.home)
                    .governance()
                    .deactivate_principal(w.people.bot)?;
                ("deactivate", 0, "ok")
            }
            Call::Crash => {
                self.worker = None;
                let world = self.world.take().ok_or("no home")?;
                let world = world.reopen()?;
                self.worker = Some(world.worker::<Solve>()?);
                self.world = Some(world);
                ("crash", 0, "ok")
            }
            Call::Cancel => {
                let w = self.w()?;
                w.jobs.cancel(w.people.ana, self.job.ok_or("job")?)?;
                ("cancel", 0, "ok")
            }
            Call::Heartbeat | Call::Ack => {
                let w = self.w()?;
                let token = w.jobs.verify(self.leases.first().ok_or("lease")?)?;
                if matches!(call, Call::Ack) {
                    w.jobs.acknowledge_cancel(&token)?;
                    ("ack", 1, "ok")
                } else {
                    match w
                        .jobs
                        .heartbeat(&token, Some(worth_jobs::JobProgress { basis_points: 500 }))?
                    {
                        worth_jobs::Heartbeat::Renewed(lease) => {
                            *self.leases.first_mut().ok_or("lease")? = lease;
                            ("heartbeat", 1, "ok")
                        }
                        worth_jobs::Heartbeat::Cancelling => ("heartbeat", 1, "stop"),
                    }
                }
            }
            Call::Complete(slot) => {
                let w = self.w()?;
                let lease = self.leases.get(slot - 1).ok_or("no such lease")?;
                let answer = w.jobs.verify(lease).and_then(|token| {
                    let tile = InlineBytes::new(token.job().to_bytes())?;
                    let pack = Parts::<Field>::pack(&[(1, tile)])?;
                    // An attempt that may not upload completes regardless,
                    // and is told why by the completion.
                    let sent = w.jobs.upload::<Solve>(&token, &pack);
                    let tiles = sent.map(|(blob, _)| blob).into_iter().collect();
                    w.jobs
                        .complete_with::<Solve>(token, &true, Parts::new(tiles))
                });
                let landed = answer.as_ref().is_ok_and(|done| done.stamp.is_some());
                let answered = outcome(answer)?;
                self.kept += usize::from(landed);
                ("complete", slot, answered)
            }
            Call::Webhook(n) => ("webhook", n, self.inbox.deliver(n)?),
            Call::AdmitWebhook(n) => ("admitWebhook", n, self.inbox.admit(n)?),
            Call::Undo => {
                let shop = &self.inbox.shop;
                let billing = shop.home.session(shop.people.billing)?;
                billing.history().undo(&billing.branch_head()?)?;
                ("undo", 0, "ok")
            }
            Call::Staged(call) => self.quarantine.call(call)?,
        })
    }

    fn observe(&mut self, op: &str, slot: usize, done: &str) -> Test {
        let w = self.w()?;
        // The worker may have already reclaimed the orphan during a drain.
        let storage = &w.home;
        worth_query_ops::OpsHome::new(storage)
            .reclaim_within_budget(worth_query_ops::ReclaimLimits::UNBOUNDED)?;
        let chunks = usize::try_from(
            worth_query_ops::OpsHome::new(storage)
                .scrub_step(8)?
                .chunks_checked,
        )?;
        let ticket = match chunks.checked_sub(self.kept) {
            Some(0) => 0,
            Some(1) => self.ticket,
            Some(_) | None => return Err("a blob too many or too few".into()),
        };
        let current = w
            .jobs
            .status(&w.home.session(w.people.ana)?, self.job.ok_or("no job")?)?;
        let progress = if let JobStatus::Running { progress, .. } = current {
            usize::try_from(progress.basis_points)?
        } else {
            0
        };
        let (status, attempt) = match current {
            JobStatus::Pending => ("pending", 0),
            JobStatus::Cancelling { attempt } => ("cancelling", attempt),
            JobStatus::Cancelled { attempt } => ("cancelled", attempt),
            JobStatus::Running { attempt, .. } => ("running", attempt),
            JobStatus::Completed { attempt } => ("completed", attempt),
            JobStatus::Quarantined { attempt, .. } | JobStatus::IntakeSettled { attempt, .. } => {
                ("quarantined", attempt)
            }
            JobStatus::RefusedAuthority { attempt } | JobStatus::AnswerRefused { attempt } => {
                ("refused", attempt)
            }
            JobStatus::DeadlinePassed { .. } => return Err("the script sets no deadline".into()),
            JobStatus::DeadLettered { .. } => return Err("the script exhausts no job".into()),
        };
        let main = self.landed(MAIN)? - self.before;
        let feature = match self.feature {
            Some(branch) => self.landed(branch)?,
            None => 0,
        };
        let landed = main + feature;
        let target = if main > 0 {
            0
        } else if feature > 0 {
            1
        } else {
            2
        };
        let fields = [
            ("op", string(op)),
            ("slot", int(slot)),
            ("outcome", string(done)),
            ("status", string(status)),
            ("progress", int(progress)),
            ("attempt", int(usize::try_from(attempt)?)),
            ("landed", int(landed)),
            ("ticket", int(ticket)),
            ("target", int(target)),
            ("webhooks", int(self.inbox.shop.payments()?.len())),
            ("intakes", int(self.quarantine.desk.open(QUORATE)?.len())),
            ("merged", int(self.quarantine.desk.pages_on(MAIN)?.len())),
            ("disposition", string(self.quarantine.disposition()?)),
        ];
        let fields: Vec<String> = fields
            .iter()
            .map(|(k, v)| format!("\"{k}\": {v}"))
            .collect();
        let index = self.states.len();
        self.states.push(format!(
            "    {{ \"#meta\": {{ \"index\": {index} }}, {} }}",
            fields.join(", ")
        ));
        Ok(())
    }
}

#[test]
fn a_real_jobs_host_follows_the_external_admission_model() -> Test {
    let world = Staging::new()?;
    let worker = world.worker::<Solve>()?;
    let mut bench = Bench {
        world: Some(world),
        worker: Some(worker),
        job: None,
        leases: Vec::new(),
        before: 0,
        inbox: Inbox::new()?,
        quarantine: Quarantine::new()?,
        feature: None,
        ticket: 0,
        kept: 0,
        states: Vec::new(),
    };
    for call in SCRIPT {
        let (op, slot, done) = bench.call(call)?;
        bench.observe(op, slot, done)?;
    }
    use super::answers::{direct, staged, Landing, Meanwhile};
    for (op, accepted) in [
        ("direct", direct(Meanwhile::Nothing)?),
        ("aba", direct(Meanwhile::ThereAndBack)?),
        ("undone", direct(Meanwhile::EditedAndUndone)?),
        ("expiredLand", staged(Landing::Clean)?),
        ("changedOrigin", staged(Landing::OriginChanged)?),
        ("changedMerge", staged(Landing::CandidateChanged)?),
        ("withdrawn", staged(Landing::Revoked)?),
    ] {
        bench.observe(op, 0, if accepted { "ok" } else { "ended" })?;
    }
    let quiet = super::answers::transcript(true)? == super::answers::transcript(false)?;
    bench.observe("hiddenProbe", 0, if quiet { "quiet" } else { "leak" })?;
    let produced = format!(
        "{{\n  \"#meta\": {{ \"format\": \"ITF\" }},\n  \"vars\": [\"trace\"],\n  \"states\": [\n{}\n  ]\n}}\n",
        bench.states.join(",\n")
    );
    if std::env::var_os("WORTH_BLESS_TRACES").is_some() {
        let committed = "../../proofs/quint/jobs/external_admission.itf.json";
        std::fs::write(
            format!("{}/{committed}", env!("CARGO_MANIFEST_DIR")),
            &produced,
        )?;
        return Ok(());
    }
    assert_eq!(
        produced, TRACE,
        "external_admission.itf.json no longer matches production; replay it through the model and bless"
    );
    Ok(())
}
