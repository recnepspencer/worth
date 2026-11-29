use bank_domain::model::AccountJournalRevision;
use bank_domain::proposals::BankProposalDenial;
use bank_domain::schema::{
    Account, AccountDisplayName, AccountIdentity, AccountKind, AccountStatus, AccountingRevision,
    BankSchema, CreatePersonalAccount, CreatePersonalAccountDecision,
    CreatePersonalAccountMutationBinding, CreatePersonalAccountResult,
    CreatedPersonalAccountOutput, InstitutionAccount, InstitutionIdentityField, Kind,
    PersonalOwner, PrincipalIdentityField, Status,
};
use bank_domain::schema::{
    AccountProfile, AccountRecords, AccountState, Identity, Institution, InstitutionIdentity,
    Principal, PrincipalIdentity,
};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};

use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
    WorthQueryApplicationEntityKey,
};

use crate::bank_projection::project_personal_account_creation;
use crate::graph_bootstrap::account_key;

pub(crate) struct CreatePersonalAccountHandler;

impl OperationHandler<BankSchema, CreatePersonalAccountMutationBinding>
    for CreatePersonalAccountHandler
{
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        use worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability as Capability;
        Some(&[Capability::RelationalMutation])
    }

    fn decide(
        &self,
        input: &CreatePersonalAccount,
        reader: &mut DecisionReader<'_, '_, '_, BankSchema, CreatePersonalAccountMutationBinding>,
    ) -> Result<CreatePersonalAccountDecision, HandlerFailure<BankProposalDenial>> {
        reader.checkpoint()?;
        let scope = reader.scope().clone();
        let snapshot = match project_personal_account_creation(reader.reader(), &scope, input) {
            Ok(snapshot) => snapshot,
            Err(error) => return execution_denied(error),
        };
        if !snapshot.is_known_institution(input.institution) {
            return Err(HandlerFailure::Domain(
                BankProposalDenial::UnknownInstitution,
            ));
        }
        if !snapshot.is_known_principal(input.owner) {
            return Err(HandlerFailure::Domain(BankProposalDenial::UnknownPrincipal));
        }
        if snapshot.primary_account(input.owner).is_some() {
            return Err(HandlerFailure::Domain(
                BankProposalDenial::DuplicatePersonalAccount,
            ));
        }
        Ok(CreatePersonalAccountDecision::from_admitted_identities(
            reader.key_identity(),
            reader.input_identity(),
            input,
        ))
    }

    fn build_candidate(
        &self,
        _input: &CreatePersonalAccount,
        decision: CreatePersonalAccountDecision,
        candidate: &mut CandidateWriter<'_, BankSchema, CreatePersonalAccountMutationBinding>,
    ) -> Result<CreatePersonalAccountResult, HandlerFailure<BankProposalDenial>> {
        candidate.checkpoint()?;
        match author_candidate(decision, candidate) {
            Ok(result) => Ok(result),
            Err(error) => Err(HandlerFailure::Execution(error)),
        }
    }
}

fn author_candidate(
    decision: CreatePersonalAccountDecision,
    candidate: &mut CandidateWriter<'_, BankSchema, CreatePersonalAccountMutationBinding>,
) -> Result<CreatePersonalAccountResult, HandlerExecutionDenial> {
    let (account_id, institution_id, owner_id, display_name) = decision.into_parts();
    let institution = candidate
        .resolve_entity(
            select_field::<_, _, _, <InstitutionIdentityField as RecordSelection>::Value, _, _>(
                AccountRecords,
                Institution,
                InstitutionIdentity,
                "InstitutionIdentityField",
            ),
            institution_id,
        )
        .map_err(HandlerExecutionDenial::new)?;
    let owner = candidate
        .resolve_entity(
            select_field::<_, _, _, <PrincipalIdentityField as RecordSelection>::Value, _, _>(
                AccountRecords,
                Principal,
                PrincipalIdentity,
                "PrincipalIdentityField",
            ),
            owner_id,
        )
        .map_err(HandlerExecutionDenial::new)?;
    let key = WorthQueryApplicationEntityKey::<BankSchema, Account>::new(
        account_key(account_id).into_boxed_str().into_string(),
    )
    .map_err(HandlerExecutionDenial::new)?;
    let created = candidate
        .create_entity_in_context(&institution, Account::reference(), key)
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
            account_id,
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
            display_name,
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
            AccountKind::Personal,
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
            format!("institution-account:{}", account_id.canonical_text())
                .into_boxed_str()
                .into_string(),
            &institution,
            &created,
        )
        .map_err(HandlerExecutionDenial::new)?;
    candidate
        .link(
            PersonalOwner::reference(),
            format!("personal-owner:{}", account_id.canonical_text())
                .into_boxed_str()
                .into_string(),
            &owner,
            &created,
        )
        .map_err(HandlerExecutionDenial::new)?;
    candidate
        .create_output::<CreatedPersonalAccountOutput>(&created)
        .map_err(HandlerExecutionDenial::new)?;
    Ok(CreatePersonalAccountResult {
        account: account_id,
    })
}

fn execution_denied<Value, Denial>(
    error: impl std::error::Error + Send + Sync + 'static,
) -> Result<Value, HandlerFailure<Denial>> {
    Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
        error,
    )))
}
