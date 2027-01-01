//! Shared application declarations for the two transport suites.
#![forbid(unsafe_code)]
use worth_query_decl::{
    worth_program, BranchAuthorization, RebacPolicy, ScopeKey, SecretField, WorthBinaryValue,
    WorthEffect, WorthEntity, WorthQuery,
};
pub use worth_query_decl::{BoundedString, EntityRef, Label};
use worth_query_host::{Draft, Error, StagedBlobId, Tick, TickSpan};
use worth_query_ops::{MissedTicks, OpsDraftExt, Temporal};

#[derive(WorthEntity)]
#[worth(name = "bank.customer", structural)]
pub struct Customer {
    pub number: i64,
}

#[derive(WorthEntity)]
#[worth(name = "bank.account")]
pub struct Account {
    #[worth(weak_ref = "customer of record when the account was opened")]
    pub owner: EntityRef<Customer>,
    pub region: i64,
    pub balance: i64,
    pub note: i64,
    #[worth(sensitive)]
    pub tax: i64,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "bank.backed_by", from = Account, to = Account)]
pub struct BackedBy;

#[derive(Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "bank.document", structural)]
pub struct Document {
    pub pages: u32,
}
#[derive(WorthEntity)]
#[worth(name = "bank.attachment")]
pub struct Attachment {
    pub file: Option<worth_query_decl::BlobField<Document>>,
}

#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "bank.update_op")]
#[repr(u8)]
pub enum BankOp {
    InsertCustomer {
        number: i64,
    } = 0,
    InsertAccount {
        owner: EntityRef<Customer>,
        region: i64,
        balance: i64,
        note: i64,
        tax: i64,
    } = 1,
    SetBalance {
        account: EntityRef<Account>,
        balance: i64,
    } = 2,
    SetNote {
        account: EntityRef<Account>,
        note: i64,
    } = 3,
    SetTax {
        account: EntityRef<Account>,
        tax: i64,
    } = 4,
    SetRegion {
        account: EntityRef<Account>,
        region: i64,
    } = 5,
    DeleteAccount {
        account: EntityRef<Account>,
    } = 6,
    RelateBackedBy {
        from: EntityRef<Account>,
        to: EntityRef<Account>,
    } = 7,
    UnrelateBackedBy {
        from: EntityRef<Account>,
        to: EntityRef<Account>,
    } = 8,
    InsertAttachment = 9,
    DeleteAttachment {
        attachment: EntityRef<Attachment>,
    } = 10,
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

/// Identity of a row created by a heterogeneous batch.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="bank.created",version=1,life=owner)]
pub struct Created([u8; 16]);
impl Created {
    pub(crate) fn row(id: worth_query_decl::EntityId) -> Self {
        Self(id.to_le_bytes())
    }
    pub fn id(self) -> worth_query_decl::EntityId {
        worth_query_decl::EntityId::from_le_bytes(self.0)
    }
}

#[worth_query_host::action(name = "bank.update", writes(Customer, Account, BackedBy, Attachment))]
pub fn update(
    d: &mut Draft<'_, Bank, Update>,
    scope: Option<BoundedString<64>>,
    ops: worth_query_decl::BoundedVec<BankOp, 32>,
) -> Result<worth_query_decl::BoundedVec<Created, 32>, Error> {
    if let Some(name) = scope {
        d.in_scope(ScopeKey::named(name.as_str()));
    }
    let mut created = Vec::new();
    for op in ops.as_slice().iter().cloned() {
        match op {
            BankOp::InsertCustomer { number } => {
                created.push(d.insert(Customer { number })?.id());
            }
            BankOp::InsertAccount {
                owner,
                region,
                balance,
                note,
                tax,
            } => {
                created.push(
                    d.insert(Account {
                        owner,
                        region,
                        balance,
                        note,
                        tax,
                    })?
                    .id(),
                );
            }
            BankOp::SetBalance { account, balance } => {
                d.set(account, Account::BALANCE, balance)?;
            }
            BankOp::SetNote { account, note } => {
                d.set(account, Account::NOTE, note)?;
            }
            BankOp::SetTax { account, tax } => {
                d.set(account, Account::TAX, tax)?;
            }
            BankOp::SetRegion { account, region } => {
                d.set(account, Account::REGION, region)?;
            }
            BankOp::DeleteAccount { account } => {
                d.delete(account)?;
            }
            BankOp::RelateBackedBy { from, to } => {
                d.relate::<BackedBy>(from, to)?;
            }
            BankOp::UnrelateBackedBy { from, to } => {
                d.unrelate::<BackedBy>(from, to)?;
            }
            BankOp::InsertAttachment => {
                created.push(d.insert(Attachment { file: None })?.id());
            }
            BankOp::DeleteAttachment { attachment } => {
                d.delete(attachment)?;
            }
        }
    }
    Ok(worth_query_decl::BoundedVec::new(
        created.into_iter().map(Created::row).collect(),
    )?)
}

#[worth_query_host::action(name = "bank.attach_blob", writes(Attachment::FILE))]
pub fn attach_document(
    d: &mut Draft<'_, Bank, AttachDocument>,
    attachment: EntityRef<Attachment>,
    staged_bytes: worth_query_decl::InlineBytes<64>,
) -> Result<(), Error> {
    let staged: StagedBlobId = worth_query_ops::decode_admitted(
        staged_bytes.as_bytes(),
        worth_query_ops::DecodeBudget::STORED,
    )
    .map_err(|_| Error::unsupported("staged", "invalid staged blob id"))?;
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
pub fn run_rates(d: &mut Draft<'_, Bank, RunRates>, hook: &RatesHook) -> Result<(), Error> {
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

#[derive(WorthQuery)]
#[worth(name="bank.board",from=Account,public,order_by(region),select(region,balance,tax),limit=20)]
pub struct Board;

#[derive(WorthQuery)]
#[worth(name="bank.minimum",from=Account,public,order_by(region),select(region,balance,tax),limit=20)]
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

#[derive(WorthEntity)]
#[worth(name = "bank.statement")]
pub struct Statement {
    pub detail: Label<16384>,
}

#[derive(WorthQuery)]
#[worth(name="bank.statements",from=Statement,public,limit=2)]
pub struct Statements;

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

/// A safe deposit box: its combination is sealed, and revealed only to a
/// caller who proves a fresh authentication.
#[derive(WorthEntity)]
#[worth(name = "bank.safe")]
pub struct Safe {
    pub combination: Option<SecretField<BoundedString<64>>>,
}

#[worth_query_host::action(name = "bank.seal", writes(Safe))]
pub fn seal(d: &mut Draft<'_, Bank, Seal>) -> Result<EntityRef<Safe>, Error> {
    d.insert(Safe { combination: None })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, worth_query_decl::WorthAbilities)]
#[worth(name = "bank.operations")]
pub enum Operations {
    Replicate,
}

worth_program! {
    pub struct Bank;
    name: "bank",
    resources: [RatesHook],
    declare: [
        Customer, Account, Statement, Attachment, Safe,
        BackedBy,
        Update, AttachDocument, ScheduleRates, RunRates, Notify, Print, Seal,
        AlertOne, AlertTwo,
        Board, Minimum, Statements,
        Operations,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new().inherit_through::<BackedBy>())
}
