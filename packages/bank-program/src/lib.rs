//! Shared application declarations for the two transport suites.
#![forbid(unsafe_code)]
use worth_query_decl::{
    worth_program, BranchAuthorization, RebacPolicy, SecretField, WorthBinaryValue, WorthEffect,
    WorthEntity,
};
pub use worth_query_decl::{BoundedString, EntityRef, Label};
use worth_query_host::{Answer, Draft, Error, Reads, StagedBlobId, Tick, TickSpan};
use worth_query_ops::{MissedTicks, OpsDraftExt, Temporal};

/// A clerk can work on accounts while sensitive columns stay withheld.
#[worth_query_decl::role(name = "bank.clerk", main(Enter, Commit), Account(Read, Write))]
pub struct Clerk;

#[worth_query_decl::entity(name = "bank.customer", edits(insert), structural)]
pub struct Customer {
    pub number: i64,
}

#[worth_query_decl::entity(
    name = "bank.account",
    edits(insert, delete, set(balance, note, tax, region))
)]
pub struct Account {
    #[worth(weak_ref = "customer of record when the account was opened")]
    pub owner: EntityRef<Customer>,
    pub region: i64,
    pub balance: i64,
    pub note: i64,
    #[worth(sensitive)]
    pub tax: i64,
}

#[worth_query_host::read(program = Bank, name = "bank.account_balance")]
pub fn account_balance(r: &Reads, account: EntityRef<Account>) -> Answer<i64> {
    r.at(account).balance()
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "bank.backed_by",edits(link,unlink), from = Account, to = Account)]
pub struct BackedBy;

#[derive(Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "bank.document", structural)]
pub struct Document {
    pub pages: u32,
}
#[derive(WorthEntity)]
#[worth(name = "bank.attachment", edits(insert, delete))]
pub struct Attachment {
    pub file: Option<worth_query_decl::BlobField<Document>>,
}

/// Optional target account + delta for scheduled rate updates.
pub type RatesTarget = std::sync::Arc<std::sync::Mutex<Option<(EntityRef<Account>, i64)>>>;

/// Optional call-index pause gate for schedule-interleaving tests.
pub type RatesPauseGate = std::sync::Arc<
    std::sync::Mutex<
        Option<(
            usize,
            EntityRef<Account>,
            std::sync::mpsc::Sender<()>,
            std::sync::mpsc::Receiver<()>,
        )>,
    >,
>;

/// Optional callback-free schedule hook resource for `worth-net` schedule tests.
#[derive(Clone, Default)]
pub struct RatesHook {
    pub target: RatesTarget,
    pub calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    pub fail: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub fail_on_call: std::sync::Arc<std::sync::Mutex<Option<usize>>>,
    pub notify: std::sync::Arc<std::sync::Mutex<Option<std::sync::mpsc::Sender<()>>>>,
    pub pause_on_call: RatesPauseGate,
}

#[worth_query_decl::listing(name="bank.board",from=Account,public,order_by(region),select(region,balance,tax),limit=20)]
pub struct Board;

#[worth_query_decl::listing(name="bank.minimum",from=Account,public,order_by(region),select(region,balance,tax),limit=20)]
pub struct Minimum {
    #[worth(on=balance,cmp=">=")]
    pub amount: i64,
}

#[derive(WorthBinaryValue, WorthEffect)]
#[worth(name = "bank.alert_one", destination = 7, operation = 1)]
pub struct AlertOne {
    pub sequence: u64,
}

#[derive(WorthBinaryValue, WorthEffect)]
#[worth(name = "bank.alert_two", destination = 7, operation = 2)]
pub struct AlertTwo {
    pub sequence: u64,
}

#[derive(WorthEntity)]
#[worth(name = "bank.statement")]
pub struct Statement {
    pub detail: Label<16384>,
}

#[worth_query_decl::listing(name="bank.statements",from=Statement,public,limit=2)]
pub struct Statements;

/// A safe deposit box: its combination is sealed, and revealed only to a
/// caller who proves a fresh authentication.
#[derive(WorthEntity)]
#[worth(name = "bank.safe")]
pub struct Safe {
    pub combination: Option<SecretField<BoundedString<64>>>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, worth_query_decl::WorthAbilities)]
#[worth(name = "bank.operations")]
pub enum Operations {
    Replicate,
}

#[worth_query_decl::part(
    entities(Customer, Account, Statement, Attachment, Safe),
    relations(BackedBy),
    effects(AlertOne, AlertTwo),
    questions(AccountBalance),
    queries(Board, Minimum, Statements),
    abilities(Operations)
)]
impl Banking {
    #[worth_query_host::action(name = "bank.attach_blob", writes(Attachment::FILE))]
    pub fn attach_document(
        d: &mut Draft<'_, Bank, AttachDocument>,
        attachment: EntityRef<Attachment>,
        staged: StagedBlobId,
    ) -> Result<(), Error> {
        d.attach_blob(attachment, Attachment::FILE, staged)
    }

    #[worth_query_host::action(name = "bank.schedule_rates", writes(Account))]
    pub fn schedule_rates(
        d: &mut Draft<'_, Bank, ScheduleRates>,
        name: BoundedString<64>,
        at_tick: Option<u64>,
        interval_micros: Option<u64>,
        catch_up_all: bool,
    ) -> Result<(), Error> {
        let missed = if catch_up_all {
            MissedTicks::CatchUpAll
        } else {
            MissedTicks::CollapseToOne
        };
        let temporal = match (at_tick, interval_micros) {
            (_, Some(us)) => Temporal::Interval {
                period: TickSpan::from_whole_micros(std::time::Duration::from_micros(us))
                    .unwrap_or(TickSpan::ONE),
                missed,
            },
            (Some(t), None) => Temporal::AtOrAfter(Tick::new(t)),
            (None, None) => Temporal::AtOrAfter(Tick::ZERO),
        };
        d.schedule::<RunRates>(name.as_str().as_bytes(), temporal)?;
        Ok(())
    }

    #[worth_query_host::action(
    name = "bank.run_rates",
    writes(Account),
    schedule,
    with = RatesHook
)]
    pub fn run_rates(d: &mut Draft<'_, Banking, RunRates>, hook: &RatesHook) -> Result<(), Error> {
        let call = hook.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if let Ok(guard) = hook.notify.lock()
            && let Some(tx) = guard.as_ref()
            && tx.send(()).is_err()
        {}
        if let Ok(mut guard) = hook.pause_on_call.lock()
            && guard.as_ref().is_some_and(|(at, ..)| *at == call)
            && let Some((_, row, ready, wait)) = guard.take()
        {
            let _snapshot = d.read_field(row, Account::BALANCE)?;
            ready.send(()).map_err(|_| Error::live_closed())?;
            wait.recv_timeout(std::time::Duration::from_secs(5))
                .map_err(|_| Error::live_closed())?;
            return Ok(());
        }
        if hook.fail.load(std::sync::atomic::Ordering::SeqCst)
            || hook
                .fail_on_call
                .lock()
                .ok()
                .and_then(|g| *g)
                .is_some_and(|at| at == call)
        {
            return Err(Error::undeclared("test handler"));
        }
        let target = hook.target.lock().ok().and_then(|g| *g);
        if let Some((account, delta)) = target {
            let current = d.read_field(account, Account::BALANCE)?.unwrap_or(0);
            d.set(account, Account::BALANCE, current + delta)?;
        }
        Ok(())
    }

    #[worth_query_host::action(name = "bank.notify", subject = account, writes(Account), effect = external)]
    pub fn notify(
        d: &mut Draft<'_, Bank, Notify>,
        account: EntityRef<Account>,
        alert_one: Option<u64>,
        alert_two: Option<u64>,
    ) -> Result<(), Error> {
        let _ = account;
        if let Some(sequence) = alert_one {
            d.send(&AlertOne { sequence })?;
        }
        if let Some(sequence) = alert_two {
            d.send(&AlertTwo { sequence })?;
        }
        Ok(())
    }

    #[worth_query_host::action(name = "bank.print", writes(Statement))]
    pub fn print(
        d: &mut Draft<'_, Bank, Print>,
        replace: Option<EntityRef<Statement>>,
        detail: Label<16384>,
    ) -> Result<EntityRef<Statement>, Error> {
        if let Some(prev) = replace {
            d.delete(prev)?;
        }
        d.insert(Statement { detail })
    }

    #[worth_query_host::action(name = "bank.seal", writes(Safe))]
    pub fn seal(d: &mut Draft<'_, Bank, Seal>) -> Result<EntityRef<Safe>, Error> {
        d.insert(Safe { combination: None })
    }
}

worth_program! {
    pub struct Bank;
    name: "bank",
    resources: [RatesHook],
    parts:[Banking],
    authorization: BranchAuthorization::all_from(RebacPolicy::new().inherit_through::<BackedBy>())
}
