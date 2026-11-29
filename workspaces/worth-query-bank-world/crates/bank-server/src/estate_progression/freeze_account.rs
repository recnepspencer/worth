use bank_domain::schema::{Account, AccountRecords, AccountState, Identity};
use bank_domain::{
    estate::EstateAction,
    model::AccountId,
    schema::{
        AccountIdentity, AccountStatus, BankSchema, EstateAccount, EstateCase,
        FreezeEstateAccountOperation, Status,
    },
};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_host::facade::primary_graph::{
    WorthQueryApplicationOperationInvariantProjectionReader, WorthQueryInvariantDecisionPlanDenial,
    WorthQueryInvariantEntityIdentity, WorthQueryInvariantProjectionTraversalDenial,
};

use super::BankEstateProgressionDenial;

#[derive(Debug)]
pub enum BankEstateFreezeProjectionDenial {
    RelationCardinality { expected: usize, observed: usize },
    MissingAccountIdentity,
    RelatedAccountMismatch,
    MissingAccountStatus,
    AccountNotOpen,
    DecisionPlan(WorthQueryInvariantDecisionPlanDenial),
    Traversal(WorthQueryInvariantProjectionTraversalDenial),
}

pub(crate) fn freeze_command_account(
    action: EstateAction,
) -> Result<AccountId, BankEstateProgressionDenial> {
    match action {
        EstateAction::FreezeAccount { account, .. } => Ok(account),
        _ => Err(BankEstateProgressionDenial::CommandInput(
            "FreezeEstateAccountOperation",
        )),
    }
}

pub(crate) fn project_freeze_account(
    reader: &mut WorthQueryApplicationOperationInvariantProjectionReader<
        BankSchema,
        FreezeEstateAccountOperation,
    >,
    estate: &WorthQueryInvariantEntityIdentity<BankSchema, EstateCase>,
    expected_account: AccountId,
) -> Result<(), BankEstateFreezeProjectionDenial> {
    let relations = reader.decision_relations_from(EstateAccount::reference(), estate)?;
    let [relation] = relations.as_slice() else {
        return Err(BankEstateFreezeProjectionDenial::RelationCardinality {
            expected: 1,
            observed: relations.len(),
        });
    };
    let account = relation.to().clone();
    let observed_account = reader
        .decision_field(
            &account,
            select_field::<_, _, _, <AccountIdentity as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                Identity,
                "AccountIdentity",
            ),
        )?
        .ok_or(BankEstateFreezeProjectionDenial::MissingAccountIdentity)?;
    if observed_account != expected_account {
        return Err(BankEstateFreezeProjectionDenial::RelatedAccountMismatch);
    }
    let status = reader
        .decision_field(
            &account,
            select_field::<_, _, _, <Status as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                AccountState,
                "Status",
            ),
        )?
        .ok_or(BankEstateFreezeProjectionDenial::MissingAccountStatus)?;
    if status != AccountStatus::Open {
        return Err(BankEstateFreezeProjectionDenial::AccountNotOpen);
    }
    Ok(())
}

crate::bank_projection::projection_sources!(
    BankEstateFreezeProjectionDenial,
    InvalidInput,
    worth_query_host::facade::Disposition::CorrectInput
);

impl std::fmt::Display for BankEstateFreezeProjectionDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::RelationCardinality { expected, observed } => write!(
                formatter,
                "estate account relation expected {expected} target, observed {observed}"
            ),
            Self::MissingAccountIdentity => {
                write!(formatter, "estate account is missing its typed identity")
            }
            Self::RelatedAccountMismatch => {
                formatter.write_str("freeze command account does not match estate account")
            }
            Self::MissingAccountStatus => {
                write!(formatter, "estate account is missing its current status")
            }
            Self::AccountNotOpen => formatter.write_str("estate account is not open"),
            Self::DecisionPlan(denial) => denial.fmt(formatter),
            Self::Traversal(denial) => denial.fmt(formatter),
        }
    }
}
