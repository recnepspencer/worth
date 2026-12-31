//! A regulated ledger: home-scoped customers with sensitive identifiers,
//! accounts with scoped and global uniqueness, an exclusive account state,
//! owned postings balanced by an invariant, exact balances and BM25 search.

use worth_query_decl::lowering::{
    FieldPolicy, ValueKind, WorthAction, WorthEntity, WorthIndex, WorthInvariant, WorthProducer,
    WorthQuery, WorthRecord,
};
use worth_query_decl::{
    lowering::IndexKind, lowering::RecordPlacement, lowering::RowScope, worth_program,
    BoundedString, BranchAuthorization, CivilDate, Decimal, EntityRef, ProgramDecl, RebacPolicy,
    Scope, ScopeRows, Timestamp, Violation, WorthAction, WorthBinaryValue, WorthEntity, WorthIndex,
    WorthQuery, WorthRecord, WorthScalar,
};

#[derive(WorthEntity)]
#[worth(name = "ledger.customer", scope = home)]
pub struct Customer {
    pub legal_name: BoundedString<128>,
    #[worth(sensitive)]
    pub tax_id: BoundedString<32>,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthScalar)]
#[worth(name = "ledger.account_code", max = 16)]
pub struct AccountCode(BoundedString<16>);

#[derive(WorthEntity)]
#[worth(name = "ledger.account", unique(customer, code), unique_global(iban), one_of(state = [Open, Frozen]))]
pub struct Account {
    #[worth(weak_ref = "original account holder")]
    pub customer: EntityRef<Customer>,
    pub code: AccountCode,
    pub iban: BoundedString<34>,
    #[worth(sensitive)]
    pub balance: Decimal,
    pub opened: CivilDate,
}

#[derive(WorthRecord)]
#[worth(name = "ledger.account.open", aspect_of = Account)]
pub struct Open {
    pub since: Timestamp,
}

#[derive(WorthRecord)]
#[worth(name = "ledger.account.frozen", aspect_of = Account)]
pub struct Frozen {
    pub reason: BoundedString<256>,
    pub until: Option<CivilDate>,
}

#[derive(WorthRecord)]
#[worth(name = "ledger.rate", key(currency))]
pub struct Rate {
    pub currency: BoundedString<3>,
    pub per_mille: Decimal,
}

#[derive(WorthEntity)]
#[worth(name = "ledger.transfer")]
pub struct Transfer {
    pub booked: Timestamp,
    pub memo: BoundedString<140>,
}

#[derive(WorthEntity)]
#[worth(name = "ledger.posting", owned_by = Transfer, key = line)]
pub struct Posting {
    pub line: u16,
    #[worth(weak_ref = "posting retains the booked account")]
    pub account: EntityRef<Account>,
    pub amount: Decimal,
}

#[derive(WorthAction)]
#[worth(name = "ledger.book", writes(Transfer, Posting, Account))]
pub struct Book {
    pub from: EntityRef<Account>,
    pub to: EntityRef<Account>,
    pub amount: Decimal,
    pub memo: BoundedString<140>,
}

#[derive(WorthQuery)]
#[worth(name = "ledger.accounts_of", from = Account, ability = Read, order_by(code), limit = 100)]
pub struct AccountsOf {
    pub customer: EntityRef<Customer>,
}

#[derive(WorthQuery)]
#[worth(name = "ledger.solvent_since", from = Account, ability = ReadSensitive, filter = "balance >= decimal(\"0\")", order_by(opened = desc))]
pub struct SolventSince {
    #[worth(on = opened, cmp = ">=")]
    pub since: CivilDate,
}

#[derive(Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "ledger.totals")]
pub struct Totals {
    pub accounts: u64,
    pub sum: Decimal,
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "ledger.totals", question = worth_query_decl::EntityRef<Account>, output = Totals, memo(Account::BALANCE), reads(Account::BALANCE))]
pub struct DailyTotals;

#[derive(WorthIndex)]
#[worth(name = "ledger.accounts_by_opened", on = Account, ordered(opened, code))]
pub struct ByOpened;

#[derive(WorthIndex)]
#[worth(name = "ledger.transfer_search", on = Transfer, bm25(memo))]
pub struct TransferSearch;

/// The postings of one transfer sum to zero.
pub struct Balanced;

impl ::worth_query_decl::__macro::WorthDeclaration for Balanced {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
impl WorthInvariant for Balanced {
    const NAME: &'static str = "ledger.balanced";
    type Entity = Posting;

    fn prepare_scope(
        changed: worth_query_decl::lowering::ChangedKey<'_, Posting>,
    ) -> Scope<Posting> {
        Scope::children_of(changed.parent())
    }

    fn check(_: &Scope<Posting>, rows: ScopeRows<'_, Posting>) -> Result<(), Violation> {
        let mut cents = 0i128;
        for row in rows.iter() {
            let amount = row.get(Posting::AMOUNT)?;
            if amount.scale() != 2 {
                return Err(Violation::new("postings are booked in cents"));
            }
            cents += amount.coefficient();
        }
        match cents {
            0 => Ok(()),
            _ => Err(Violation::new(format!(
                "postings are off balance by {cents} cents"
            ))),
        }
    }
}

worth_program! {
    pub struct Ledger;
    name: "ledger.core",
    version: 3,




    declare: [Balanced, ByOpened, TransferSearch, Customer, Account, Transfer, Posting, Book, Open, Frozen, Rate, AccountsOf, SolventSince, DailyTotals],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn ledger_program_assembles_and_lowers_every_row_shape() {
    let program = ProgramDecl::of::<Ledger>().expect("the ledger assembles");
    assert_eq!((program.name(), program.version()), ("ledger.core", 3));
    let account = program.schema("ledger.account").expect("account schema");
    let kinds: Vec<_> = account
        .fields()
        .iter()
        .map(|field| (field.name.as_str(), field.kind))
        .collect();
    assert_eq!(
        kinds,
        [
            ("customer", ValueKind::Entity),
            ("code", ValueKind::Text),
            ("iban", ValueKind::Text),
            ("balance", ValueKind::Decimal),
            ("opened", ValueKind::Date),
        ]
    );
    let frozen = program
        .schema("ledger.account.frozen")
        .expect("aspect schema");
    assert!(frozen
        .field("until")
        .is_some_and(|(_, field)| field.optional));
    assert_eq!(
        program
            .schema("ledger.book")
            .map(|schema| schema.fields().len()),
        Some(4)
    );
    assert!(program.query_filter("ledger.solvent_since").is_some());
    assert!(program.query_filter("ledger.accounts_of").is_none());
}

#[test]
fn ledger_declarations_carry_scope_uniqueness_ownership_and_disclosure() {
    assert_eq!(Customer::ENTITY.scope(), RowScope::Home);
    let unique: Vec<_> = Account::ENTITY
        .unique_decls()
        .iter()
        .map(|unique| (unique.fields().collect::<Vec<_>>(), unique.is_global()))
        .collect();
    assert_eq!(unique, [(vec![0, 1], false), (vec![2], true)]);
    assert_eq!(
        Account::ENTITY.one_of_decls()[0].aspects(),
        ["ledger.account.open", "ledger.account.frozen"]
    );
    let owner = Posting::ENTITY.owner().expect("postings are owned");
    assert_eq!((owner.parent(), owner.key()), ("ledger.transfer", Some(0)));
    let program = ProgramDecl::of::<Ledger>().expect("the ledger assembles");
    let customer = program
        .row_shape("ledger.customer")
        .expect("customer shape");
    assert_eq!(customer.policy(1), Some(FieldPolicy::Sensitive));
    let account = program.row_shape("ledger.account").expect("account shape");
    assert_eq!(account.policy(3), Some(FieldPolicy::Sensitive));
    assert_eq!(account.policy(0), Some(FieldPolicy::Open));
    assert!(matches!(
        Rate::RECORD.placement(),
        RecordPlacement::Keyed {
            scope: RowScope::Home,
            key: [0]
        }
    ));
}

#[test]
fn ledger_uses_name_their_inputs_evaluation_and_keys() {
    let totals = DailyTotals::PRODUCER;
    assert_eq!(totals.output(), Totals::FINGERPRINT);
    let memo = totals.memo_footprint().expect("memoized");
    assert_eq!(memo.fields(), [Account::BALANCE.id()]);
    assert_eq!(DailyTotals::PRODUCER.name(), "ledger.totals");
    assert!(matches!(
        ByOpened::INDEX.kind(),
        IndexKind::Ordered { fields: [4, 1] }
    ));
    assert!(matches!(
        TransferSearch::INDEX.kind(),
        worth_query_decl::lowering::IndexKind::Bm25 { .. }
    ));
    let params = SolventSince::QUERY.param_decls();
    assert_eq!(
        (params[0].name(), params[0].field()),
        ("since", Account::OPENED.id())
    );
    assert_eq!(
        Book::ACTION.written(),
        ["ledger.transfer", "ledger.posting", "ledger.account"]
            .map(worth_query_decl::lowering::ActionWrite::Row)
    );
}

#[derive(WorthAction)]
#[worth(name = "ledger.correct", writes(Account::BALANCE))]
pub struct Correct {}

#[derive(WorthAction)]
#[worth(name = "ledger.reconcile", writes(Transfer), writes_from(Correct))]
pub struct Reconcile {}

worth_program! {
    pub struct IncompleteLedger;
    name: "ledger.incomplete",


    declare: [Transfer, Reconcile],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn composition_preserves_field_scope_and_validates_inherited_rows() {
    use worth_query_decl::lowering::ActionWrite;
    assert_eq!(
        Reconcile::ACTION.written(),
        [
            ActionWrite::Row("ledger.transfer"),
            ActionWrite::Field(Account::BALANCE.id())
        ]
    );
    assert!(matches!(
        ProgramDecl::of::<IncompleteLedger>(),
        Err(worth_query_decl::Error::Undeclared { by, missing, .. })
            if by == "ledger.reconcile" && missing == "ledger.account"
    ));
}
