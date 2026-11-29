use crate::schema::{
    AccountProfile, AccountRecords, AccountState, Identity, PaymentRecords, PostingValue,
};
use worth_query_decl::facade::application_query::{
    ApplicationQueryResultFieldRef, ApplicationQueryResultRelationRef,
    ApplicationQueryResultShapeBuilder, ManyResults, ReverseResultTraversal,
};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_host::facade::primary_graph::{
    WorthQueryApplicationProjectionDenial, WorthQueryApplicationProjectionRow,
};

use crate::model::SignedMoney;
use crate::reads::AccountSummary;
use crate::schema::{
    Account, AccountDisplayName, AccountIdentity, AccountingRevision, BankSchema, Kind, Posting,
    PostingAccount, PostingAmount, Status,
};

struct AccountIdentitySlot;
worth_query_decl::facade::worth_query_portable_type!(AccountIdentitySlot => "AccountIdentitySlot");
struct AccountDisplayNameSlot;
worth_query_decl::facade::worth_query_portable_type!(AccountDisplayNameSlot => "AccountDisplayNameSlot");
struct AccountKindSlot;
worth_query_decl::facade::worth_query_portable_type!(AccountKindSlot => "AccountKindSlot");
struct AccountStatusSlot;
worth_query_decl::facade::worth_query_portable_type!(AccountStatusSlot => "AccountStatusSlot");
struct AccountRevisionSlot;
worth_query_decl::facade::worth_query_portable_type!(AccountRevisionSlot => "AccountRevisionSlot");
struct AccountPostingsSlot;
worth_query_decl::facade::worth_query_portable_type!(AccountPostingsSlot => "AccountPostingsSlot");
struct PostingAmountSlot;
worth_query_decl::facade::worth_query_portable_type!(PostingAmountSlot => "PostingAmountSlot");

type AccountIdentitySelector<Query> =
    ApplicationQueryResultFieldRef<Query, AccountIdentitySlot, BankSchema, AccountIdentity>;

type AccountDisplayNameSelector<Query> =
    ApplicationQueryResultFieldRef<Query, AccountDisplayNameSlot, BankSchema, AccountDisplayName>;

type AccountKindSelector<Query> =
    ApplicationQueryResultFieldRef<Query, AccountKindSlot, BankSchema, Kind>;

type AccountStatusSelector<Query> =
    ApplicationQueryResultFieldRef<Query, AccountStatusSlot, BankSchema, Status>;

type AccountRevisionSelector<Query> =
    ApplicationQueryResultFieldRef<Query, AccountRevisionSlot, BankSchema, AccountingRevision>;

type PostingAmountSelector<Query> =
    ApplicationQueryResultFieldRef<Query, PostingAmountSlot, BankSchema, PostingAmount>;

pub(super) fn account_summary_shape<Query, Result, ShapeBinding>(
) -> ApplicationQueryResultShapeBuilder<BankSchema, Query, Account, Result, ShapeBinding>
where
    Query: worth_query_decl::facade::application_query::ApplicationQueryMarkerIdentity<BankSchema>,
    ShapeBinding: worth_query_decl::facade::application_schema::ApplicationStructuredValueBinding<
        Value = Result,
    >,
{
    let posting = ApplicationQueryResultShapeBuilder::<
        BankSchema,
        Query,
        Posting,
        (),
        crate::queries::UnitQueryResultBinding,
    >::new(Posting::reference())
    .field(posting_amount());
    ApplicationQueryResultShapeBuilder::new(Account::reference())
        .field(account_identity())
        .field(account_display_name())
        .field(account_kind())
        .field(account_status())
        .field(account_revision())
        .relation(account_postings(), posting)
}

pub(super) fn project_account_summary<Query>(
    row: &WorthQueryApplicationProjectionRow<'_, BankSchema, Query>,
) -> Result<AccountSummary, WorthQueryApplicationProjectionDenial>
where
    Query: worth_query_decl::facade::application_query::ApplicationQueryMarkerIdentity<BankSchema>,
{
    let account = row.field(account_identity())?;
    let revision = row.field(account_revision())?;
    let postings = row.many(account_postings())?;
    if u64::try_from(postings.len()).ok() != Some(revision.get()) {
        return Err(WorthQueryApplicationProjectionDenial::reject(
            "account posting count disagrees with accounting revision",
        ));
    }
    let balance = postings.iter().try_fold(0_i64, |balance, posting| {
        balance
            .checked_add(posting.field(posting_amount())?.minor_units())
            .ok_or_else(|| {
                WorthQueryApplicationProjectionDenial::reject(
                    "account balance exceeds signed money range",
                )
            })
    })?;
    Ok(AccountSummary::from_projection(
        account,
        row.field(account_display_name())?,
        row.field(account_kind())?,
        row.field(account_status())?,
        revision,
        SignedMoney::from_minor(balance),
        SignedMoney::from_minor(balance),
    ))
}

fn account_identity<Query>() -> AccountIdentitySelector<Query> {
    ApplicationQueryResultFieldRef::new(
        "account",
        select_field::<_, _, _, <AccountIdentity as RecordSelection>::Value, _, _>(
            AccountRecords,
            Account,
            Identity,
            "AccountIdentity",
        ),
    )
}

fn account_display_name<Query>() -> AccountDisplayNameSelector<Query> {
    ApplicationQueryResultFieldRef::new(
        "display_name",
        select_field::<_, _, _, <AccountDisplayName as RecordSelection>::Value, _, _>(
            AccountRecords,
            Account,
            AccountProfile,
            "AccountDisplayName",
        ),
    )
}

fn account_kind<Query>() -> AccountKindSelector<Query> {
    ApplicationQueryResultFieldRef::new(
        "kind",
        select_field::<_, _, _, <Kind as RecordSelection>::Value, _, _>(
            AccountRecords,
            Account,
            AccountProfile,
            "Kind",
        ),
    )
}

fn account_status<Query>() -> AccountStatusSelector<Query> {
    ApplicationQueryResultFieldRef::new(
        "status",
        select_field::<_, _, _, <Status as RecordSelection>::Value, _, _>(
            AccountRecords,
            Account,
            AccountState,
            "Status",
        ),
    )
}

fn account_revision<Query>() -> AccountRevisionSelector<Query> {
    ApplicationQueryResultFieldRef::new(
        "accounting_revision",
        select_field::<_, _, _, <AccountingRevision as RecordSelection>::Value, _, _>(
            AccountRecords,
            Account,
            AccountState,
            "AccountingRevision",
        ),
    )
}

fn posting_amount<Query>() -> PostingAmountSelector<Query> {
    ApplicationQueryResultFieldRef::new(
        "amount",
        select_field::<_, _, _, <PostingAmount as RecordSelection>::Value, _, _>(
            PaymentRecords,
            Posting,
            PostingValue,
            "PostingAmount",
        ),
    )
}

fn account_postings<Query>() -> ApplicationQueryResultRelationRef<
    Query,
    AccountPostingsSlot,
    BankSchema,
    PostingAccount,
    Posting,
    Account,
    ReverseResultTraversal,
    ManyResults,
> {
    ApplicationQueryResultRelationRef::reverse_many("postings", PostingAccount::reference())
}
