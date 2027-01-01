use serde::Serialize;
use serde_json::Value;
use std::{
    io::{self, Write},
    sync::{Arc, OnceLock},
};
use worth_http::*;
use worth_query_decl::lowering::{BranchGateDecl, BranchPolicyDecl, WorthBranchPolicy, WorthGate};
use worth_query_decl::{
    worth_program, Ability, BoundedString, BoundedVec, BranchAuthorization, EntityId, EntityRef,
    Landing, PurposeId, RebacPolicy, Rights, Scope, ScopeKey, ScopeRows, Timestamp, Violation,
    WorthAction, WorthBranch, WorthEntity, WorthKey, WorthQuery,
};
use worth_query_host::{
    Draft, Error as HostError, Grant, GrantTarget, Home, HomeId, Live, LiveGroup, Pace, Session,
    MAIN,
};
use worth_query_open::{CursorKey, HomeConfig, ManualClock, RamDisk, RamMedia};

pub type Test<T = ()> = Result<T, Box<dyn std::error::Error>>;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthKey)]
#[worth(name = "bank.customer_key", version = 1, life = owner)]
pub struct CustomerKey(pub BoundedString<16>);

#[derive(WorthEntity)]
#[worth(name = "bank.customer", keyed = CustomerKey)]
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
    #[worth(sensitive)]
    pub r#type: bool,
    pub r#class: Option<bool>,
    pub file: Option<worth_query_decl::BlobField<i64>>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "bank.backed_by", from = Account, to = Account)]
pub struct BackedBy;

#[derive(Clone, Default)]
pub struct BankContext {
    pub account: Arc<OnceLock<EntityRef<Account>>>,
    pub before: Arc<OnceLock<Arc<dyn Fn() + Send + Sync>>>,
}

impl BankContext {
    fn account(&self) -> Result<EntityRef<Account>, HostError> {
        self.account
            .get()
            .copied()
            .ok_or_else(|| HostError::unsupported("bank", "account not initialized"))
    }
}

#[derive(Serialize, Clone, Eq, PartialEq, PartialOrd, Ord, worth_query_decl::WorthKey)]
#[worth(name="bank.flagreceipt", version=1, life=owner)]
pub struct FlagReceipt {
    pub applied: bool,
    pub revision: u32,
}

#[derive(Serialize, Clone, Eq, PartialEq, PartialOrd, Ord, worth_query_decl::WorthKey)]
#[worth(name="bank.widereceipt", version=1, life=owner)]
pub struct WideReceipt {
    pub signed: i64,
    pub unsigned: u64,
}

#[derive(Serialize, Clone, Eq, PartialEq, PartialOrd, Ord, worth_query_decl::WorthKey)]
#[worth(name="bank.changereceipt", version=1, life=owner)]
pub struct ChangeReceipt {
    pub enabled: bool,
}

#[derive(Serialize, Clone, Eq, PartialEq, PartialOrd, Ord, worth_query_decl::WorthKey)]
#[worth(name="bank.sequencereceipt", version=1, life=owner)]
pub struct SequenceReceipt {
    pub next: u64,
}

#[derive(WorthAction)]
#[worth(name = "bank.update", writes(Customer, Account, BackedBy))]
pub struct Update {}

#[worth_query_host::action(
    name = "bank.deposit",
    writes(Account::BALANCE),
    with = BankContext
)]
pub fn deposit(
    d: &mut Draft<'_, Bank, Deposit>,
    ctx: &BankContext,
    amount: i64,
) -> Result<(), HostError> {
    if let Some(before) = ctx.before.get() {
        before();
    }
    let account = ctx.account()?;
    let balance = d
        .read_field(account, Account::BALANCE)?
        .ok_or_else(|| HostError::not_found_entity(account.id()))?
        + amount;
    d.set(account, Account::BALANCE, balance)?;
    Ok(())
}

#[worth_query_host::action(name = "bank.refuse", writes(Account))]
pub fn refuse(_d: &mut Draft<'_, Bank, Refuse>, amount: i64) -> Result<(), HostError> {
    let _ = amount;
    Err(HostError::invariant_violation("hidden", "hidden"))
}

#[worth_query_host::action(name = "bank.deposit_customer", writes(Customer))]
pub fn deposit_customer(
    d: &mut Draft<'_, Bank, DepositCustomer>,
    amount: i64,
) -> Result<(), HostError> {
    let key = CustomerKey(
        BoundedString::new("visible").map_err(|_| HostError::unsupported("key", "invalid"))?,
    );
    d.insert_keyed(&key, Customer { number: amount })?;
    Ok(())
}

#[worth_query_host::action(
    name = "bank.set_flag",
    as = SetFlagAction,
    writes(Account::CLASS),
    with = BankContext
)]
pub fn set_flag(
    d: &mut Draft<'_, Bank, SetFlagAction>,
    ctx: &BankContext,
    enabled: bool,
    revision: u32,
) -> Result<FlagReceipt, HostError> {
    let account = ctx.account()?;
    d.set(account, Account::CLASS, Some(enabled))?;
    Ok(FlagReceipt {
        applied: enabled,
        revision,
    })
}

#[worth_query_host::action(
    name = "bank.wide",
    as = WideAction,
    writes(Account::NOTE),
    with = BankContext
)]
pub fn wide_action(
    d: &mut Draft<'_, Bank, WideAction>,
    ctx: &BankContext,
    signed: i64,
    unsigned: u64,
) -> Result<WideReceipt, HostError> {
    let account = ctx.account()?;
    d.set(account, Account::NOTE, signed)?;
    Ok(WideReceipt { signed, unsigned })
}

#[worth_query_host::action(
    name = "bank.change",
    as = ChangeAction,
    writes(Account::CLASS, Account::BALANCE),
    with = BankContext
)]
pub fn change_action(
    d: &mut Draft<'_, Bank, ChangeAction>,
    ctx: &BankContext,
    enabled: bool,
) -> Result<ChangeReceipt, HostError> {
    let account = ctx.account()?;
    d.set(account, Account::CLASS, enabled.then_some(true))?;
    d.set(account, Account::BALANCE, i64::MAX - 1)?;
    Ok(ChangeReceipt { enabled })
}

#[worth_query_host::action(name = "bank.advance_sequence", writes(Account))]
pub fn advance_sequence(
    _d: &mut Draft<'_, Bank, AdvanceSequence>,
    enabled: bool,
    revision: u32,
) -> Result<SequenceReceipt, HostError> {
    let _ = (enabled, revision);
    Ok(SequenceReceipt { next: u64::MAX })
}

#[worth_query_host::action(name = "bank.create_account", writes(Customer, Account))]
pub fn create_account(
    d: &mut Draft<'_, Bank, CreateAccount>,
    hidden: bool,
    balance: i64,
) -> Result<EntityRef<Account>, HostError> {
    d.in_scope(if hidden { HIDDEN } else { MAIN_SCOPE });
    let owner = d.insert(Customer { number: 7 })?;
    d.insert(Account {
        owner,
        region: 4,
        balance,
        note: 9,
        tax: 42,
        r#type: true,
        r#class: None,
        file: None,
    })
}

#[worth_query_host::action(name = "bank.set_balance", writes(Account::BALANCE))]
pub fn set_balance(
    d: &mut Draft<'_, Bank, SetBalance>,
    account: EntityRef<Account>,
    balance: i64,
) -> Result<(), HostError> {
    d.set(account, Account::BALANCE, balance)
}

#[worth_query_host::action(name = "bank.set_note_and_tax", writes(Account::NOTE, Account::TAX))]
pub fn set_note_and_tax(
    d: &mut Draft<'_, Bank, SetNoteAndTax>,
    account: EntityRef<Account>,
    note: i64,
    tax: i64,
) -> Result<(), HostError> {
    d.set(account, Account::NOTE, note)?;
    d.set(account, Account::TAX, tax)
}

#[worth_query_host::action(name = "bank.relate_backed_by", writes(Account::BALANCE, BackedBy))]
pub fn relate_backed_by(
    d: &mut Draft<'_, Bank, RelateBackedBy>,
    a: EntityRef<Account>,
    b: EntityRef<Account>,
    balance_a: Option<i64>,
) -> Result<(), HostError> {
    if let Some(balance) = balance_a {
        d.set(a, Account::BALANCE, balance)?;
    }
    d.relate::<BackedBy>(a, b)
}

#[worth_query_host::action(name = "bank.move_account_scope", writes(Account))]
pub fn move_account_scope(
    d: &mut Draft<'_, Bank, MoveAccountScope>,
    account: EntityRef<Account>,
    hidden: bool,
) -> Result<(), HostError> {
    d.move_scope(account, if hidden { HIDDEN } else { MAIN_SCOPE })
}

#[worth_query_host::action(name = "bank.bulk_accounts", writes(Customer, Account))]
pub fn bulk_accounts(
    d: &mut Draft<'_, Bank, BulkAccounts>,
    start: i64,
    end: i64,
) -> Result<(), HostError> {
    let owner = d.insert(Customer { number: 8 })?;
    for balance in start..end {
        d.insert(Account {
            owner,
            region: 4,
            balance,
            note: 9,
            tax: 42,
            r#type: true,
            r#class: None,
            file: None,
        })?;
    }
    Ok(())
}

#[worth_query_host::action(name = "bank.seed_hidden_customers", writes(Customer))]
pub fn seed_hidden_customers(
    d: &mut Draft<'_, Bank, SeedHiddenCustomers>,
    keys: BoundedVec<BoundedString<16>, 32>,
) -> Result<(), HostError> {
    for key in keys.as_slice() {
        d.in_scope(HIDDEN)
            .insert_keyed(&CustomerKey(key.clone()), Customer { number: -11 })?;
    }
    Ok(())
}

#[derive(Default, WorthQuery)]
#[worth(name="bank.board",from=Account,public,order_by(region),select(region,balance,tax),limit=20)]
pub struct Board;

#[derive(Default, WorthQuery)]
#[worth(name="bank.owners",from=Account,public,order_by(region),select(owner),limit=20)]
pub struct Owners;

#[derive(Default, WorthQuery)]
#[worth(name="bank.flags",from=Account,public,order_by(region),select(r#type,r#class),limit=20)]
pub struct Flags;

pub struct BalanceLimit;

impl WorthGate for BalanceLimit {
    const NAME: &'static str = "bank.balance_limit";
    const REASONS: &'static [&'static str] = &["overdraft"];
    type Entity = Account;

    fn prepare_scope(_: &Landing) -> Scope<Account> {
        Scope::changed()
    }

    fn check(
        _: &Landing,
        _: &Scope<Account>,
        rows: ScopeRows<'_, Account>,
    ) -> Result<(), Violation> {
        for row in rows.iter().filter(|row| row.exists()) {
            if row.get(Account::BALANCE)? < 0 {
                return Err(Violation::new("private gate detail").with_reason("overdraft"));
            }
        }
        Ok(())
    }
}

pub struct BankPolicy;
impl ::worth_query_decl::__macro::WorthDeclaration for BankPolicy {
    type Kind = ::worth_query_decl::lowering::Policy;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Policy(
            <Self as ::worth_query_decl::lowering::WorthBranchPolicy>::POLICY,
        );
}
impl WorthBranchPolicy for BankPolicy {
    const POLICY: BranchPolicyDecl = BranchPolicyDecl::new(
        "bank.policy",
        &[
            BranchGateDecl::of::<BalanceLimit>(),
            BranchGateDecl::of::<super::gate_subjects::Number<true>>(),
            BranchGateDecl::of::<super::gate_subjects::Number<false>>(),
        ],
        &[],
    );
}

#[derive(WorthBranch)]
#[worth(name = "main", policy = BankPolicy)]
pub struct Main;

worth_program! {
    pub struct Bank;
    name: "bank",
    resources: [BankContext],
    declare: [
        BankPolicy,
        Main,
        Customer,
        Account,
        Update,
        Deposit,
        Refuse,
        DepositCustomer,
        SetFlagAction,
        WideAction,
        ChangeAction,
        AdvanceSequence,
        CreateAccount,
        SetBalance,
        SetNoteAndTax,
        RelateBackedBy,
        MoveAccountScope,
        BulkAccounts,
        SeedHiddenCustomers,
        Board,
        Owners,
        Flags,
        BackedBy,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new().inherit_through::<BackedBy>())
}

pub struct Json;
impl QueryCodec<Board> for Json {
    fn decode(params: &Value) -> Result<Board, Error> {
        if params.is_null() {
            Ok(Board)
        } else {
            Err(Error::Invalid)
        }
    }
}
impl GroupCodec<Board> for Json {
    type Key = i64;
    fn group<P>(live: Live<P, Board>) -> LiveGroup<P, Board, i64> {
        live.grouped(Account::REGION, Account::BALANCE)
    }
    const KEY: JsonGroupKey<i64> = JsonGroupKey::scalar();
}
fn decode_amount(json: &Value) -> Result<i64, Error> {
    if let Some(amount) = json.as_i64() {
        Ok(amount)
    } else {
        let map = json.as_object().ok_or(Error::Invalid)?;
        if map.len() != 1 {
            return Err(Error::Invalid);
        }
        map.get("amount")
            .and_then(Value::as_i64)
            .ok_or(Error::Invalid)
    }
}

impl ActionCodec<Deposit> for Json {
    type Output = ();
    fn decode_input(json: &Value) -> Result<Deposit, Error> {
        Ok(Deposit {
            amount: decode_amount(json)?,
        })
    }
}

impl ActionCodec<Refuse> for Json {
    type Output = ();
    fn decode_input(json: &Value) -> Result<Refuse, Error> {
        Ok(Refuse {
            amount: decode_amount(json)?,
        })
    }
}

impl ActionCodec<DepositCustomer> for Json {
    type Output = ();
    fn decode_input(json: &Value) -> Result<DepositCustomer, Error> {
        Ok(DepositCustomer {
            amount: decode_amount(json)?,
        })
    }
}

pub struct Auth;
impl HttpAuthenticator for Auth {
    fn authenticate(&self, headers: &http::HeaderMap, _: Timestamp) -> Option<AuthenticatedCaller> {
        match headers.get("authorization")?.as_bytes() {
            b"Bearer verified" => Some(caller(b"clerk")),
            b"Bearer auditing" => Some(AuthenticatedCaller {
                purpose: Some(AUDIT),
                ..caller(b"clerk")
            }),
            b"Bearer staff" => Some(caller(b"teller")),
            b"Bearer unknown" => Some(caller(b"ghost")),
            _ => None,
        }
    }
}

/// A credential that names a directory key and nothing else.
pub fn caller(key: &[u8]) -> AuthenticatedCaller {
    AuthenticatedCaller {
        principal_key: key.into(),
        purpose: None,
        session_id: None,
        expires_at: None,
        standing: None,
    }
}

/// What the clerk's other credential acts for.
pub const AUDIT: PurposeId = PurposeId::new(3);
pub const AUTH: &str = "Authorization: Bearer verified\r\n";
pub const MAIN_SCOPE: ScopeKey = ScopeKey::DEFAULT;
pub const HIDDEN: ScopeKey = ScopeKey::__from_raw_storage(9);

pub struct World {
    pub server: WorthHttpServer<Bank>,
    pub home: Home<Bank>,
    pub clock: Arc<ManualClock>,
    pub clerk: EntityId,
    pub teller: EntityId,
    pub account: EntityRef<Account>,
}

pub fn open() -> Test<World> {
    world(HttpLimits::default(), Pace::immediate(), || {})
}

pub fn world(
    limits: HttpLimits,
    pace: Pace,
    before: impl Fn() + Send + Sync + 'static,
) -> Test<World> {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(100)));
    let config = HomeConfig::new(
        HomeId::from_bytes([9; 16]),
        clock.clone(),
        CursorKey::new([3; 32]),
    )
    .birth_key(crate::suite::paired_key()?);
    let ctx = BankContext::default();
    ctx.before.get_or_init(|| Arc::new(before));
    let (home, _) =
        worth_query_open::HomeBuilder::<Bank>::new(RamMedia::new(&RamDisk::new()), config)
            .provide(ctx.clone())
            .open()?;
    let clerk = home.govern(|tx| tx.set_principal(b"clerk", true))?.0;
    let teller = home.govern(|tx| tx.set_principal(b"teller", true))?.0;
    for (who, branch, scope) in [(clerk, b"enter", b"scope"), (teller, b"other", b"staff")] {
        let mut rights = vec![Ability::Enter, Ability::Commit];
        if who == teller {
            rights.push(Ability::Fork);
        }
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(branch),
                who,
                Rights::of(&rights),
                GrantTarget::Branch(MAIN),
            ))
        })?;
        let mut rights = vec![Ability::Read, Ability::Write];
        if who == teller {
            rights.push(Ability::ReadSensitive);
        }
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(scope),
                who,
                Rights::of(&rights),
                GrantTarget::Scope(MAIN_SCOPE),
            ))
        })?;
    }
    home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"hidden"),
            teller,
            Rights::of(&[Ability::Read, Ability::Write, Ability::ReadSensitive]),
            GrantTarget::Scope(HIDDEN),
        ))
    })?;
    let account = create(&home.session(teller)?, MAIN_SCOPE, 50)?;
    ctx.account.get_or_init(|| account);
    let mut routes = WorthHttpRouter::<Bank>::new();
    routes.paced_query::<Board, Json>("/board", pace)?;
    routes.grouped::<Board, Json>("/regions", Pace::immediate())?;
    routes.conditional_action::<Deposit, Json, Board, Json>("/deposit", |_| Board)?;
    routes.action::<Refuse, Json>("/refuse")?;
    let server = WorthHttpServer::new(home.clone(), routes, Auth, limits)?;
    Ok(World {
        server,
        home,
        clock,
        clerk,
        teller,
        account,
    })
}

pub fn create(session: &Session<Bank>, scope: ScopeKey, balance: i64) -> Test<EntityRef<Account>> {
    Ok(session.act(CreateAccount {
        hidden: scope == HIDDEN,
        balance,
    })?)
}

impl World {
    pub fn balance(&self, n: i64) -> Test {
        self.home.session(self.teller)?.act(SetBalance {
            account: self.account,
            balance: n,
        })?;
        Ok(())
    }
}

pub fn request(method: &str, path: &str, headers: &str, body: &str) -> Vec<u8> {
    format!(
        "{method} {path} HTTP/1.1\r\nHost: bank\r\n{AUTH}{headers}Content-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}
pub fn step(r: &mut Reactor<'_, Bank>, id: ConnectionId, input: &[u8]) -> Test<Vec<u8>> {
    let mut out = Vec::new();
    let result = r.step(id, input, &mut out)?;
    assert_eq!(result.consumed, input.len());
    Ok(out)
}
pub fn upgrade() -> Vec<u8> {
    request("GET","/ws","Connection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n","")
}

pub fn subscribe() -> WorthFrame {
    WorthFrame::Subscribe {
        path: "/board".into(),
        params: Value::Null,
    }
}

pub fn masked(op: u8, body: &[u8]) -> Test<Vec<u8>> {
    assert!(body.len() < 126);
    let mut out = vec![op, 128 | u8::try_from(body.len())?, 1, 2, 3, 4];
    out.extend(
        body.iter()
            .zip([1, 2, 3, 4].into_iter().cycle())
            .map(|(b, k)| b ^ k),
    );
    Ok(out)
}
pub fn binary(frame: &WorthFrame) -> Test<Vec<u8>> {
    masked(0x82, &WorthBin::encode(frame)?)
}

pub fn payload(bytes: &[u8]) -> Test<&[u8]> {
    let (n, data) = match bytes {
        [0x82, 126, a, b, data @ ..] => (usize::from(u16::from_be_bytes([*a, *b])), data),
        [0x82, n, data @ ..] => (usize::from(*n), data),
        _ => return Err("missing binary frame".into()),
    };
    assert_eq!(data.len(), n);
    Ok(data)
}
pub fn ws(r: &mut Reactor<'_, Bank>) -> Test<(ConnectionId, Vec<u8>)> {
    let id = r.connect(None)?;
    let accepted = step(r, id, &upgrade())?;
    assert!(
        String::from_utf8(accepted)?.contains("Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=")
    );
    Ok((id, step(r, id, &binary(&subscribe())?)?))
}

pub fn sse(r: &mut Reactor<'_, Bank>) -> Test<(ConnectionId, Vec<u8>)> {
    let id = r.connect(None)?;
    Ok((
        id,
        step(
            r,
            id,
            &request("GET", "/board", "Accept: text/event-stream\r\n", ""),
        )?,
    ))
}

pub struct Stalled;
impl Write for Stalled {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::ErrorKind::WouldBlock.into())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
