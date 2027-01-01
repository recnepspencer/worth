use super::*;

pub fn home() -> Home<Bank> {
    home_with_hooks(BankHooks::default())
}

pub fn home_with_hooks(hooks: BankHooks) -> Home<Bank> {
    let config = HomeConfig::new(HOME, clock(), worth_query_open::CursorKey::new([7; 32]))
        .birth_key(crate::suite::fixture::paired_key());
    let home = pricing(worth_query_open::HomeBuilder::<Bank>::new(
        RamMedia::new(&RamDisk::new()),
        config,
    ))
    .provide(hooks.clone())
    .open()
    .expect("the bank home opens")
    .0;
    let _ = hooks.home.set(home.clone());
    home
}

/// Registers `name` holding `rights` on every partition and on `main`.
pub fn member(home: &Home<Bank>, name: &str, rights: &[Ability]) -> Session<Bank> {
    let who: EntityId = home
        .govern(|tx| tx.set_principal(name.as_bytes(), true))
        .unwrap()
        .0;
    for scope in [NORTH, SOUTH, HUB] {
        let label = format!("{name}@{}", scope.get());
        grant(home, (&label, who), rights, GrantTarget::Scope(scope));
    }
    let main = GrantTarget::Branch(MAIN);
    grant(home, (&format!("{name}@main"), who), rights, main);
    home.session(who).unwrap()
}

pub fn account(owner: EntityRef<Customer>, hub: EntityRef<ClearingHub>, label: &str) -> Account {
    Account {
        owner,
        clearing_hub: hub,
        label: text(label),
        region: text("north"),
        balance: Counter::new(100),
        credit_limit: 500,
        tags: BTreeSet::from([text("retail")]),
        signers: BTreeSet::from([owner]),
        tax_id: text("TX-1"),
        ssn: None,
        pin: None,
        collateral: None,
        note: None,
        rate: decimal("0.05"),
        available_credit: 0,
        fee: FormulaField::new(r#"=decimal("0")"#),
    }
}

pub fn decimal(text: &str) -> Decimal {
    text.parse().expect("a decimal literal")
}

/// One bank's opening rows: a customer and their account in `scope`,
/// settling through `hub`.
pub struct Opened {
    pub customer: EntityRef<Customer>,
    pub account: EntityRef<Account>,
}

/// The clearing hub, opened in its own partition.
pub fn open_hub(teller: &Session<Bank>) -> EntityRef<ClearingHub> {
    act_teller(
        teller,
        [
            BankOp::InScope { scope: HUB },
            BankOp::InsertHub { code: text("CHX") },
        ],
    )
    .unwrap()
    .hubs[0]
}

/// A customer and their account, both in partition `scope`.
pub fn open_account(
    teller: &Session<Bank>,
    scope: ScopeKey,
    hub: EntityRef<ClearingHub>,
    label: &str,
) -> Opened {
    let out = act_teller(
        teller,
        [
            BankOp::InScope { scope },
            BankOp::InsertCustomer { name: text(label) },
            BankOp::InsertAccountOnLastCustomer {
                hub,
                label: text(label),
                region: text("north"),
                balance: 100,
                credit_limit: 500,
                keyed: None,
            },
        ],
    )
    .unwrap();
    Opened {
        customer: out.customers[0],
        account: out.accounts[0],
    }
}

/// Runs installed action `A` once and commits it.
pub fn act<A>(session: &Session<Bank>, action: A) -> Result<A::Made, A::Refusal>
where
    A: worth_query_host::InstalledAction<Bank>
        + WorthAction<Basis = worth_query_decl::lowering::Latest>,
    Bank: Declares<Action, A>,
{
    session.execute_checked(
        &session
            .plan(action)
            .map_err(worth_query_host::Error::from)?,
        None,
        |_| Ok::<(), A::Refusal>(()),
    )
}

/// Runs `Teller` with the given operations and commits it.
pub fn act_teller(session: &Session<Bank>, ops: impl Into<Vec<BankOp>>) -> Result<BankOut, Error> {
    act(session, Teller::ops(ops))
}

/// Writes `theirs` as a teller on a fork of `main` and then `ours` on
/// `main`, and leaves the session on `main` with the fork's review.
pub fn diverge(
    teller: &Session<Bank>,
    theirs: impl Into<Vec<BankOp>>,
    ours: impl Into<Vec<BankOp>>,
) -> (BranchId, ConflictReview<Bank>) {
    let fork = teller.branches().create("fork").unwrap();
    teller.branches().switch(fork).unwrap();
    act_teller(teller, theirs).unwrap();
    teller.branches().switch(MAIN).unwrap();
    act_teller(teller, ours).unwrap();
    let review = teller
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(fork));
    (fork, review.unwrap())
}

/// Land the reviewed plan on the teller's branch.
pub fn merge(
    teller: &Session<Bank>,
    fork: BranchId,
    review: Option<&worth_query_host::ConflictReview<Bank>>,
) {
    let branches = teller.branches();
    let review = review.map(|r| r.clone_merge().unwrap()).unwrap_or_else(|| {
        branches
            .review(worth_query_host::ReviewTarget::Merge(fork))
            .unwrap()
    });
    assert_eq!(review.source().unwrap(), fork);
    branches
        .ref_transaction()
        .unwrap()
        .land(review, None)
        .unwrap();
}
