//! The estate rail's action can only act under the installed service principal.
use crate::schema::{AccountRecords, PrincipalIdentity};
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace,
    application_schema::{
        ApplicationAuthorizationPathBuilder, ApplicationSchemaDeclarationBuilder,
        UnitApplicationValueBinding,
    },
    worth_query_ability, worth_query_identity_namespace, worth_query_policy,
    worth_query_structured_value_binding, WorthQueryAction,
};
use worth_query_host::facade::primary_graph::{
    WorthQueryInvariantMutationTarget, WorthQueryOperationBodyDenial,
};

use crate::{
    estate::DeathNoticeId,
    model::BankPrincipalId,
    schema::{
        BankBindingContext, BankSchema, DeathNotice, DeathNoticeRecordValue,
        DeathNoticeStatusField, Principal, PrincipalIdentityField,
    },
};

const RAIL_COMPLETION: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("bank.estate.rail-completion.v1");
worth_query_structured_value_binding!(pub RailCompletionDenial for WorthQueryOperationBodyDenial {
    identity: "bank.estate.rail-completion.denial.v1"
});

pub const RAIL_COMPLETION_PRINCIPAL: BankPrincipalId = match BankPrincipalId::new(u64::MAX) {
    Some(principal) => principal,
    None => panic!("reserved rail principal identity must be nonzero"),
};

worth_query_ability!(pub VerifyRailDeathNotice scoped_to Principal, in BankSchema);
worth_query_policy!(pub RailDeathNoticeCompletionPolicy in BankSchema);

/// Completion can write the status column for the notice it observed.
///
/// ```
/// use bank_domain::schema::{DeathNoticeStatusField, VerifyDeathNoticeOp};
/// use worth_query_decl::facade::application_schema::OperationWrites;
/// fn writable<Field: OperationWrites<VerifyDeathNoticeOp>>() {}
/// writable::<DeathNoticeStatusField>();
/// ```
///
/// ```compile_fail,E0277
/// use bank_domain::schema::{DeathNoticeIdentityField, VerifyDeathNoticeOp};
/// use worth_query_decl::facade::application_schema::OperationWrites;
/// fn writable<Field: OperationWrites<VerifyDeathNoticeOp>>() {}
/// writable::<DeathNoticeIdentityField>();
/// ```
#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = BankSchema, context = BankBindingContext<RailCompletionDenial>, namespace = RAIL_COMPLETION,
    member, input = VerifyDeathNoticeInput, operation = VerifyDeathNoticeOp,
    binding = VerifyDeathNoticeBinding,
    result = UnitApplicationValueBinding,
    decision = WorthQueryInvariantMutationTarget<BankSchema, DeathNotice>, program, authorize(VerifyRailDeathNotice),
    scope = PrincipalIdentityField, scope_column = "PrincipalIdentityField",
    scope_const = RAIL_COMPLETION_PRINCIPAL, writes(DeathNoticeStatusField),
    access(
        read_entities: [DeathNotice];
        read_fields: [DeathNoticeRecordValue::COL.death_notice_identity_field, DeathNoticeRecordValue::COL.death_notice_status_field];
        writes: [DeathNoticeRecordValue::COL.death_notice_status_field];
    )
)]
pub struct VerifyDeathNotice {
    notice: u64,
}

impl VerifyDeathNotice {
    pub const fn new(notice: DeathNoticeId) -> Self {
        Self {
            notice: notice.get(),
        }
    }

    pub const fn notice(&self) -> Option<DeathNoticeId> {
        DeathNoticeId::new(self.notice)
    }
}

pub(crate) fn install_rail_completion_policy(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema> {
    let operation = VerifyDeathNoticeOp::reference();
    schema
        .declared_operation(
            operation
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_projection_work_budget(operation, 16)
        .application_mutation_binding::<VerifyDeathNoticeBinding>()
        .ability(VerifyRailDeathNotice::reference())
        .policy(RailDeathNoticeCompletionPolicy::reference())
        .ability_policy(
            VerifyRailDeathNotice::reference(),
            RailDeathNoticeCompletionPolicy::reference(),
            [
                ApplicationAuthorizationPathBuilder::from_principal(Principal::reference())
                    .where_equal(
                        select_field::<
                            _,
                            _,
                            _,
                            <PrincipalIdentityField as RecordSelection>::Value,
                            _,
                            _,
                        >(
                            AccountRecords,
                            Principal,
                            PrincipalIdentity,
                            "PrincipalIdentityField",
                        ),
                        crate::schema::encoded_bank_value(RAIL_COMPLETION_PRINCIPAL),
                    )
                    .expect("the service identity is a declared principal field")
                    .allow(Principal::reference()),
            ],
        )
}
