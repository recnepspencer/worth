use super::*;

pub fn home() -> Home<Bank> {
    let config = HomeConfig::new(HOME, clock(), worth_query_open::CursorKey::new([7; 32]))
        .birth_key(crate::suite::fixture::paired_key());
    pricing(worth_query_open::HomeBuilder::<Bank>::new(
        RamMedia::new(&RamDisk::new()),
        config,
    ))
    .open()
    .expect("the bank home opens")
    .0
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
    act::<Teller, _>(teller, |w| {
        w.in_scope(HUB);
        w.insert(ClearingHub { code: text("CHX") })
    })
    .unwrap()
}

/// A customer and their account, both in partition `scope`.
pub fn open_account(
    teller: &Session<Bank>,
    scope: ScopeKey,
    hub: EntityRef<ClearingHub>,
    label: &str,
) -> Opened {
    act::<Teller, _>(teller, |w| {
        w.in_scope(scope);
        let customer = w.insert(Customer { name: text(label) })?;
        let account = w.insert(account(customer, hub, label))?;
        Ok(Opened { customer, account })
    })
    .unwrap()
}

/// Runs action `A` once as the session's own principal and commits it.
pub fn act<
    A: WorthAction<Basis = worth_query_decl::lowering::Latest> + worth_query_decl::WorthEmptyAction,
    R,
>(
    session: &Session<Bank>,
    mut write: impl FnMut(&mut Draft<'_, Bank, A>) -> Result<R, Error>,
) -> Result<R, Error>
where
    Bank: Declares<Action, A>,
{
    (session.act(Run::fresh(session.principal(), A::empty()), |draft, _| {
        write(draft)
    }))
    .and_then(Acted::executed)
    .map(|(answer, _)| answer)
}

/// Writes `theirs` as a teller on a fork of `main` and then `ours` on
/// `main`, and leaves the session on `main` with the fork's review.
pub fn diverge(
    teller: &Session<Bank>,
    theirs: impl FnMut(&mut Draft<'_, Bank, Teller>) -> Result<(), Error>,
    ours: impl FnMut(&mut Draft<'_, Bank, Teller>) -> Result<(), Error>,
) -> (BranchId, ConflictReview<Bank>) {
    let fork = teller.branches().create("fork").unwrap();
    teller.branches().switch(fork).unwrap();
    act::<Teller, _>(teller, theirs).unwrap();
    teller.branches().switch(MAIN).unwrap();
    act::<Teller, _>(teller, ours).unwrap();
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
