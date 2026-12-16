//! Conformance with `proofs/quint/jobs/external_admission.qnt`. One script
//! drives a real home and jobs host through two jobs: a workload's, whose
//! lease expires and is reissued, whose zombie and pre-crash workers come
//! back, and whose live attempt lands; then a delegated one, whose grantor
//! is deactivated mid-flight; then a shop's billing webhooks, repeated,
//! admitted out of order, undone on `MAIN` and retried by their sender.
//! Its ITF trace must equal the committed file,
//! which `run_quint.py trace` replays through `ExternalAdmissionTrace`. Set
//! `WORTH_BLESS_TRACES=1` to rewrite it after an intended change.
use std::sync::mpsc::Receiver;
use std::time::Duration;

use worth_jobs::{
    Error, HmacVerifier, InboxKey, InboxStatus, JobId, JobStatus, LeasedJob, WebhookMount,
};
use worth_query_host::HomeWorker;

use super::webhook_world::{self, paid, signed, Billing, Shop, SECRET};
use super::world::{attach, Desk, Render, RenderOutput, Test, World};

const TRACE: &str = include_str!("../../../../proofs/quint/jobs/external_admission.itf.json");
/// The model's tick; a lease lives two.
const TICK: Duration = Duration::from_secs(30);
const OUT: RenderOutput = RenderOutput { pages: 4 };

#[derive(Clone, Copy)]
enum Agent {
    Workload,
    Delegated,
}

/// One call of the script. Leases are numbered from 1 in the order the
/// current job's were issued.
#[derive(Clone, Copy)]
enum Call {
    Enqueue(Agent),
    Dispatch,
    Advance,
    /// Two ticks pass and the ledger runs until it sends the job again.
    Expire,
    /// Deactivates the user who delegated to the bot.
    Deactivate,
    Crash,
    Complete(usize),
    /// The billing provider delivers webhook `n`, sequence `n` of one
    /// invoice.
    Webhook(usize),
    /// The shop's worker admits webhook `n`.
    AdmitWebhook(usize),
    /// Billing undoes its newest change on the shop's `MAIN`.
    Undo,
}

const SCRIPT: [Call; 26] = [
    Call::Enqueue(Agent::Workload),
    Call::Dispatch,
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
        Err(Error::RefusedAuthority) => "refused",
        Err(other) => return Err(format!("the script expects no other answer: {other}").into()),
    })
}

/// The shop whose billing webhooks the script delivers.
struct Inbox {
    shop: webhook_world::World,
    mount: WebhookMount<Shop, Billing, HmacVerifier>,
    keys: Vec<(usize, InboxKey)>,
}

impl Inbox {
    fn new() -> Test<Self> {
        let shop = webhook_world::World::new()?;
        let mount = shop.billing(shop.hmac(SECRET, None)?)?;
        Ok(Self {
            shop,
            mount,
            keys: Vec::new(),
        })
    }

    fn deliver(&mut self, n: usize) -> Test<&'static str> {
        let seq = u64::try_from(n)?;
        let body = paid(1, seq)?;
        let sent = signed(SECRET, &format!("inv1_seq{n}"), self.shop.seconds()?, &body)?;
        let receipt = self.mount.receive(&sent, &body)?;
        self.keys.push((n, receipt.key));
        Ok(match receipt.status {
            InboxStatus::Accepted => "ok",
            InboxStatus::Deduplicated => "dedup",
            other @ (InboxStatus::Superseded { .. }
            | InboxStatus::Admitted { .. }
            | InboxStatus::Quarantined { .. }
            | InboxStatus::Rejected { .. }) => {
                return Err(format!("a delivery answered {other:?}").into())
            }
        })
    }

    fn admit(&self, n: usize) -> Test<&'static str> {
        let key = self
            .keys
            .iter()
            .find(|(m, _)| *m == n)
            .ok_or("no delivery")?
            .1;
        Ok(match self.mount.admit(key)? {
            InboxStatus::Admitted { .. } => "admitted",
            InboxStatus::Superseded { .. } => "superseded",
            other @ (InboxStatus::Accepted
            | InboxStatus::Deduplicated
            | InboxStatus::Quarantined { .. }
            | InboxStatus::Rejected { .. }) => {
                return Err(format!("an admission answered {other:?}").into())
            }
        })
    }
}

struct Bench {
    /// Always present; taken only while the home crashes and reopens.
    world: Option<World>,
    worker: Option<(HomeWorker<'static, Desk>, Receiver<LeasedJob<Render>>)>,
    job: Option<JobId>,
    /// The current job's leases, by slot, and the renderings before it.
    leases: Vec<LeasedJob<Render>>,
    before: usize,
    inbox: Inbox,
    states: Vec<String>,
}

impl Bench {
    fn w(&self) -> Test<&World> {
        Ok(self.world.as_ref().ok_or("no home")?)
    }

    /// Drains the ledger, or pumps it up to `span`, until it sends a lease.
    fn sent(&mut self, span: Duration) -> Test<usize> {
        let world = self.world.as_ref().ok_or("no home")?;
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
                let w = self.w()?;
                // Each job renders its own quote: a job is its input.
                let (quote, authority) = match agent {
                    Agent::Workload => (1, w.workload()),
                    Agent::Delegated => (2, w.delegated()),
                };
                let job = w.request(quote, authority)?;
                self.before = w.renderings()?;
                self.job = Some(job);
                self.leases.clear();
                ("enqueue", 0, "ok")
            }
            Call::Dispatch => ("dispatch", self.sent(Duration::ZERO)?, "ok"),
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
                w.home.governance().deactivate_principal(w.people.ana)?;
                ("deactivate", 0, "ok")
            }
            Call::Crash => {
                self.worker = None;
                let world = self.world.take().ok_or("no home")?;
                let world = world.crash_and_reopen()?;
                self.worker = Some(world.worker()?);
                self.world = Some(world);
                ("crash", 0, "ok")
            }
            Call::Complete(slot) => {
                let w = self.w()?;
                let leased = self.leases.get(slot - 1).ok_or("no such lease")?;
                let answer = w
                    .jobs
                    .verify(&leased.lease)
                    .and_then(|token| w.jobs.complete_job::<Render>(token, &OUT, attach));
                ("complete", slot, outcome(answer)?)
            }
            Call::Webhook(n) => ("webhook", n, self.inbox.deliver(n)?),
            Call::AdmitWebhook(n) => ("admitWebhook", n, self.inbox.admit(n)?),
            Call::Undo => {
                let shop = &self.inbox.shop;
                shop.home.session(shop.people.billing)?.history().undo()?;
                ("undo", 0, "ok")
            }
        })
    }

    fn observe(&mut self, op: &str, slot: usize, done: &str) -> Test {
        let w = self.w()?;
        let (status, attempt) = match w.jobs.status(self.job.ok_or("no job")?)? {
            JobStatus::Pending => ("pending", 0),
            JobStatus::Running { attempt } => ("running", attempt),
            JobStatus::Completed { attempt } => ("completed", attempt),
            JobStatus::RefusedAuthority { attempt } => ("refused", attempt),
            JobStatus::DeadLettered { .. } => return Err("the script exhausts no job".into()),
        };
        let landed = w.renderings()? - self.before;
        let fields = [
            ("op", string(op)),
            ("slot", int(slot)),
            ("outcome", string(done)),
            ("status", string(status)),
            ("attempt", int(usize::try_from(attempt)?)),
            ("landed", int(landed)),
            ("webhooks", int(self.inbox.shop.payments()?.len())),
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
    let world = World::new()?;
    let worker = world.worker()?;
    let mut bench = Bench {
        world: Some(world),
        worker: Some(worker),
        job: None,
        leases: Vec::new(),
        before: 0,
        inbox: Inbox::new()?,
        states: Vec::new(),
    };
    for call in SCRIPT {
        let (op, slot, done) = bench.call(call)?;
        bench.observe(op, slot, done)?;
    }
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
