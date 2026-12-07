//! The active fixture principal may dispatch and settle effects for its own account.
use super::{
    audit::NotifyAudit,
    inbound_source::{AtomicNotice, InboundNotice, InboundSibling, OtherSourceNotice},
    notify::NotifyBalance,
    recoverable::RecoverableNotice,
    schema::{Account, AccountOwner, DispatchHomeSchema, HomeRecords, Principal},
};
use worth_query_decl::facade::application_schema::{
    fragment::{self, Registration},
    *,
};

pub struct DispatchAuthorization;
pub(super) struct OperateAccount;
struct AccountOwnerPolicy;

impl OperationRequiresAbility<NotifyBalance> for OperateAccount {}
impl OperationRequiresAbility<NotifyAudit> for OperateAccount {}
impl OperationRequiresAbility<RecoverableNotice> for OperateAccount {}
impl OperationRequiresAbility<InboundNotice> for OperateAccount {}
impl OperationRequiresAbility<InboundSibling> for OperateAccount {}
impl OperationRequiresAbility<OtherSourceNotice> for OperateAccount {}
impl OperationRequiresAbility<AtomicNotice> for OperateAccount {}

pub(super) fn operate_account() -> ApplicationAbilityRef<DispatchHomeSchema, OperateAccount, Account>
{
    let account: ApplicationEntityRef<DispatchHomeSchema, Account> =
        fragment::entity(HomeRecords, Account);
    ApplicationAbilityRef::from_schema_identifiers("OperateDispatchAccount", account.name())
}

impl Registration<DispatchHomeSchema> for DispatchAuthorization {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<DispatchHomeSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<DispatchHomeSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        let account: ApplicationEntityRef<DispatchHomeSchema, Account> =
            fragment::entity(HomeRecords, Account);
        let ability = operate_account();
        let policy = ApplicationPolicyRef::<_, AccountOwnerPolicy>::from_schema_identifier(
            "DispatchAccountOwner",
        );
        let principal: ApplicationEntityRef<DispatchHomeSchema, Principal> =
            fragment::entity(HomeRecords, Principal);
        let owner = ApplicationAuthorizationPathBuilder::from_principal(principal)
            .forward(fragment::relation(HomeRecords, Principal, AccountOwner))
            .allow(account);
        Ok(builder
            .policy(policy)
            .ability(ability)
            .ability_policy(ability, policy, [owner])
            .operation_requires_ability(NotifyBalance::reference(), ability)
            .operation_requires_ability(NotifyAudit::reference(), ability)
            .operation_requires_ability(RecoverableNotice::reference(), ability)
            .operation_requires_ability(InboundNotice::reference(), ability)
            .operation_requires_ability(InboundSibling::reference(), ability)
            .operation_requires_ability(OtherSourceNotice::reference(), ability)
            .operation_requires_ability(AtomicNotice::reference(), ability))
    }
}
