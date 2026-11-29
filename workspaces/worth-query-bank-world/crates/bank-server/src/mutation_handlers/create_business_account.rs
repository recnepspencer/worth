use bank_domain::accounting::BankAccount;
use bank_domain::model::AccountJournalRevision;
use bank_domain::proposals::{BankProposalDenial, BankProposalEngine, BankProposedEffect};
use bank_domain::schema::{
    Account, AccountDisplayName, AccountIdentity, AccountKind, AccountStatus, AccountingRevision,
    BankSchema, BusinessAccount, BusinessIdentityField, CreateBusinessAccount,
    CreateBusinessAccountMutationBinding, CreateBusinessAccountResult,
    CreatedBusinessAccountOutput, InstitutionAccount, InstitutionIdentityField, Kind, Status,
};
use bank_domain::schema::{
    AccountProfile, AccountRecords, AccountState, Business, BusinessIdentity, Identity,
    Institution, InstitutionIdentity,
};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};

use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
    WorthQueryApplicationEntityKey,
};

use crate::bank_projection::project_business_account_creation;
use crate::graph_bootstrap::account_key;
use crate::operation_admission::bank_operation_scope_binding;

pub(crate) struct CreateBusinessAccountHandler;

impl OperationHandler<BankSchema, CreateBusinessAccountMutationBinding>
    for CreateBusinessAccountHandler
{
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        use worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability as Capability;
        Some(&[Capability::RelationalMutation])
    }

    fn decide(
        &self,
        input: &CreateBusinessAccount,
        reader: &mut DecisionReader<'_, '_, '_, BankSchema, CreateBusinessAccountMutationBinding>,
    ) -> Result<
        bank_domain::proposals::BankInvariantApprovedProposal,
        HandlerFailure<BankProposalDenial>,
    > {
        reader.checkpoint()?;
        let institution = reader.scope().clone();
        let snapshot = match project_business_account_creation(reader.reader(), &institution, input)
        {
            Ok(snapshot) => snapshot,
            Err(error) => return execution_denied(error),
        };
        match BankProposalEngine::prepare_create_business_account(
            &snapshot,
            bank_operation_scope_binding(reader.operation_scope_binding()),
            reader.idempotency_key(),
            input,
        ) {
            Ok(proposal) => Ok(proposal),
            Err(denial) => Err(HandlerFailure::Domain(denial)),
        }
    }

    fn build_candidate(
        &self,
        _: &CreateBusinessAccount,
        decision: bank_domain::proposals::BankInvariantApprovedProposal,
        candidate: &mut CandidateWriter<'_, BankSchema, CreateBusinessAccountMutationBinding>,
    ) -> Result<CreateBusinessAccountResult, HandlerFailure<BankProposalDenial>> {
        candidate.checkpoint()?;
        match exact_account(decision.effects())
            .and_then(|account| author_account(account, candidate))
        {
            Ok(result) => Ok(result),
            Err(error) => Err(HandlerFailure::Execution(error)),
        }
    }
}

fn exact_account(effects: &[BankProposedEffect]) -> Result<&BankAccount, HandlerExecutionDenial> {
    let [BankProposedEffect::CreateAccount(account)] = effects else {
        return Err(HandlerExecutionDenial::new(InvalidBusinessAccountCandidate));
    };
    if account.business_owner().is_none() || account.personal_owner().is_some() {
        return Err(HandlerExecutionDenial::new(InvalidBusinessAccountCandidate));
    }
    Ok(account)
}

fn author_account(
    account: &BankAccount,
    candidate: &mut CandidateWriter<'_, BankSchema, CreateBusinessAccountMutationBinding>,
) -> Result<CreateBusinessAccountResult, HandlerExecutionDenial> {
    let business_id = account
        .business_owner()
        .ok_or_else(|| HandlerExecutionDenial::new(InvalidBusinessAccountCandidate))?;
    let institution = candidate
        .resolve_entity(
            select_field::<_, _, _, <InstitutionIdentityField as RecordSelection>::Value, _, _>(
                AccountRecords,
                Institution,
                InstitutionIdentity,
                "InstitutionIdentityField",
            ),
            account.institution(),
        )
        .map_err(HandlerExecutionDenial::new)?;
    let business = candidate
        .resolve_entity(
            select_field::<_, _, _, <BusinessIdentityField as RecordSelection>::Value, _, _>(
                AccountRecords,
                Business,
                BusinessIdentity,
                "BusinessIdentityField",
            ),
            business_id,
        )
        .map_err(HandlerExecutionDenial::new)?;
    let created = candidate
        .create_entity_in_context(
            &institution,
            Account::reference(),
            WorthQueryApplicationEntityKey::new(account_key(account.id()))
                .map_err(HandlerExecutionDenial::new)?,
        )
        .map_err(HandlerExecutionDenial::new)?;
    candidate
        .initialize_field(
            &created,
            select_field::<_, _, _, <AccountIdentity as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                Identity,
                "AccountIdentity",
            ),
            account.id(),
        )
        .map_err(HandlerExecutionDenial::new)?;
    candidate
        .initialize_field(
            &created,
            select_field::<_, _, _, <AccountDisplayName as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                AccountProfile,
                "AccountDisplayName",
            ),
            account.display_name().clone(),
        )
        .map_err(HandlerExecutionDenial::new)?;
    candidate
        .initialize_field(
            &created,
            select_field::<_, _, _, <AccountingRevision as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                AccountState,
                "AccountingRevision",
            ),
            AccountJournalRevision::default(),
        )
        .map_err(HandlerExecutionDenial::new)?;
    candidate
        .initialize_field(
            &created,
            select_field::<_, _, _, <Kind as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                AccountProfile,
                "Kind",
            ),
            AccountKind::Business,
        )
        .map_err(HandlerExecutionDenial::new)?;
    candidate
        .initialize_field(
            &created,
            select_field::<_, _, _, <Status as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                AccountState,
                "Status",
            ),
            AccountStatus::Open,
        )
        .map_err(HandlerExecutionDenial::new)?;
    candidate
        .link(
            InstitutionAccount::reference(),
            format!("institution-account:{}", account.id().canonical_text()),
            &institution,
            &created,
        )
        .map_err(HandlerExecutionDenial::new)?;
    candidate
        .link(
            BusinessAccount::reference(),
            format!("business-account:{}", account.id().canonical_text()),
            &business,
            &created,
        )
        .map_err(HandlerExecutionDenial::new)?;
    candidate
        .create_output::<CreatedBusinessAccountOutput>(&created)
        .map_err(HandlerExecutionDenial::new)?;
    Ok(CreateBusinessAccountResult {
        account: account.id(),
    })
}

fn execution_denied<Value, Denial>(
    error: impl std::error::Error + Send + Sync + 'static,
) -> Result<Value, HandlerFailure<Denial>> {
    Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
        error,
    )))
}

#[derive(Debug)]
struct InvalidBusinessAccountCandidate;

impl std::fmt::Display for InvalidBusinessAccountCandidate {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("business account proposal has an invalid effect shape")
    }
}

impl std::error::Error for InvalidBusinessAccountCandidate {}
