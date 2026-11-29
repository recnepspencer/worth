use crate::schema::{
    Account, AccountRecords, Identity, Institution, InstitutionIdentity, JournalEntry,
    JournalIdentity, JournalState, PaymentRecords, Posting, PostingIdentity, PostingValue,
};
use worth_query_decl::facade::application_query::ApplicationQueryResultFieldRef;
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};

use crate::schema::{
    AccountIdentity, BankSchema, InstitutionIdentityField, JournalIdentityField, JournalPurpose,
    PostingAccountSequence, PostingAmount, PostingIdentityField, Purpose,
};

use super::InstitutionAuditQuery;

pub(super) struct InstitutionIdentitySlot;
worth_query_decl::facade::worth_query_portable_type!(InstitutionIdentitySlot => "InstitutionIdentitySlot");
pub(super) struct AccountIdentitySlot;
worth_query_decl::facade::worth_query_portable_type!(AccountIdentitySlot => "AccountIdentitySlot");
pub(super) struct PostingSequenceSlot;
worth_query_decl::facade::worth_query_portable_type!(PostingSequenceSlot => "PostingSequenceSlot");
pub(super) struct PostingIdentitySlot;
worth_query_decl::facade::worth_query_portable_type!(PostingIdentitySlot => "PostingIdentitySlot");
pub(super) struct PostingAmountSlot;
worth_query_decl::facade::worth_query_portable_type!(PostingAmountSlot => "PostingAmountSlot");
pub(super) struct PostingPurposeSlot;
worth_query_decl::facade::worth_query_portable_type!(PostingPurposeSlot => "PostingPurposeSlot");
pub(super) struct JournalIdentitySlot;
worth_query_decl::facade::worth_query_portable_type!(JournalIdentitySlot => "JournalIdentitySlot");
pub(super) struct JournalPurposeSlot;
worth_query_decl::facade::worth_query_portable_type!(JournalPurposeSlot => "JournalPurposeSlot");
pub(super) struct ReversalIdentitySlot;
worth_query_decl::facade::worth_query_portable_type!(ReversalIdentitySlot => "ReversalIdentitySlot");

pub(super) fn institution_identity() -> ApplicationQueryResultFieldRef<
    InstitutionAuditQuery,
    InstitutionIdentitySlot,
    BankSchema,
    InstitutionIdentityField,
> {
    ApplicationQueryResultFieldRef::new(
        "institution",
        select_field::<_, _, _, <InstitutionIdentityField as RecordSelection>::Value, _, _>(
            AccountRecords,
            Institution,
            InstitutionIdentity,
            "InstitutionIdentityField",
        ),
    )
}

pub(super) fn account_identity() -> ApplicationQueryResultFieldRef<
    InstitutionAuditQuery,
    AccountIdentitySlot,
    BankSchema,
    AccountIdentity,
> {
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

pub(super) fn posting_sequence() -> ApplicationQueryResultFieldRef<
    InstitutionAuditQuery,
    PostingSequenceSlot,
    BankSchema,
    PostingAccountSequence,
> {
    ApplicationQueryResultFieldRef::new(
        "sequence",
        select_field::<_, _, _, <PostingAccountSequence as RecordSelection>::Value, _, _>(
            PaymentRecords,
            Posting,
            PostingValue,
            "PostingAccountSequence",
        ),
    )
}

pub(super) fn posting_identity() -> ApplicationQueryResultFieldRef<
    InstitutionAuditQuery,
    PostingIdentitySlot,
    BankSchema,
    PostingIdentityField,
> {
    ApplicationQueryResultFieldRef::new(
        "posting",
        select_field::<_, _, _, <PostingIdentityField as RecordSelection>::Value, _, _>(
            PaymentRecords,
            Posting,
            PostingIdentity,
            "PostingIdentityField",
        ),
    )
}

pub(super) fn posting_amount() -> ApplicationQueryResultFieldRef<
    InstitutionAuditQuery,
    PostingAmountSlot,
    BankSchema,
    PostingAmount,
> {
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

pub(super) fn posting_purpose(
) -> ApplicationQueryResultFieldRef<InstitutionAuditQuery, PostingPurposeSlot, BankSchema, Purpose>
{
    ApplicationQueryResultFieldRef::new(
        "purpose",
        select_field::<_, _, _, <Purpose as RecordSelection>::Value, _, _>(
            PaymentRecords,
            Posting,
            PostingValue,
            "Purpose",
        ),
    )
}

pub(super) fn journal_identity<Slot: 'static>(
    name: &'static str,
) -> ApplicationQueryResultFieldRef<InstitutionAuditQuery, Slot, BankSchema, JournalIdentityField> {
    ApplicationQueryResultFieldRef::new(
        name,
        select_field::<_, _, _, <JournalIdentityField as RecordSelection>::Value, _, _>(
            PaymentRecords,
            JournalEntry,
            JournalIdentity,
            "JournalIdentityField",
        ),
    )
}

pub(super) fn journal_purpose() -> ApplicationQueryResultFieldRef<
    InstitutionAuditQuery,
    JournalPurposeSlot,
    BankSchema,
    JournalPurpose,
> {
    ApplicationQueryResultFieldRef::new(
        "purpose",
        select_field::<_, _, _, <JournalPurpose as RecordSelection>::Value, _, _>(
            PaymentRecords,
            JournalEntry,
            JournalState,
            "JournalPurpose",
        ),
    )
}
