//! Verified footprint registration checks each installed Parent.
use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::{
    application_query::*, worth_query_application_query, worth_query_query_binding,
    worth_query_structured_value_binding,
};

#[derive(Clone)]
pub struct UntrackedTitle {
    workspace: String,
    prefix: String,
}

impl UntrackedTitle {
    fn into_workspace(self) -> String {
        self.workspace
    }
}

worth_query_structured_value_binding!(pub UntrackedTitleInput for UntrackedTitle {
    identity: "ordered-index-adapter.untracked-title-input.v1"
});
worth_query_application_query!(pub UntrackedTitleQuery for DaymarkSchema,
    identity "ordered-index-adapter.untracked-title.v1", parameters ParamsBinding, result TaskRowBinding,
    scope Workspace => "Workspace", name "daymark_untracked_title");

fn prefix(
) -> ApplicationQueryParameterRef<UntrackedTitleQuery, PrefixProbeSlot, StringApplicationValueBinding>
{
    ApplicationQueryParameterRef::from_query_identifier("prefix")
}

struct ExtraSlot;
fn extra(
) -> ApplicationQueryParameterRef<UntrackedTitleQuery, ExtraSlot, StringApplicationValueBinding> {
    ApplicationQueryParameterRef::from_query_identifier("extra")
}

pub(super) fn untracked_parent(
) -> ApplicationQueryDefinitionBuilder<DaymarkSchema, UntrackedTitleQuery, Params, TaskRow, Workspace>
{
    base_query(
        UntrackedTitleQuery::reference(),
        ApplicationQueryLaneEligibility::one_shot(),
    )
    .managed_index(TitlePrefixIndex::reference(), prefix())
    .parameter(extra())
    .order_by(task_key(), ApplicationQueryOrderingDirection::Ascending)
}

worth_query_query_binding!(pub UntrackedTitleBinding for UntrackedTitle, schema DaymarkSchema,
    identity "ordered-index-adapter.untracked-title-binding.v1", input UntrackedTitleInput,
    query UntrackedTitleQuery, parameters ParamsBinding => |input: &UntrackedTitle| ApplicationQueryParameterSet::new()
        .bind(prefix(), input.prefix.clone()).unwrap()
        .bind(extra(), "ignored".into()).unwrap(),
    result TaskRowBinding, principal PrincipalBinding, mapping ExternalMapping, principal_entity Principal,
    principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope WorkspaceKeyField, field select_field::<_, _, _, String, _, _>(Daymark, Workspace, WorkspaceFacts, "WorkspaceKey"), value UntrackedTitle::into_workspace,
    limits results 64);

#[test]
fn footprint_opt_in_refuses_a_parent_with_an_untracked_parameter_at_installation() {
    let result = install_configured(
        &[],
        limits(None, None),
        Configuration {
            require_title_footprint: true,
            ..Default::default()
        },
    );
    let denial = match result {
        Err(WorthQueryApplicationPreparationDenial::Contributions(denial)) => denial,
        Err(other) => panic!("expected provider registration refusal, got {other:?}"),
        Ok(_) => panic!("the provider accepted its untracked Parent"),
    };
    assert_eq!(
        denial.kind(),
        WorthQueryPrimaryGraphInstallationDenialKind::ManagedIndexProviderMeaningMismatch
    );
    assert_eq!(
        denial.subject(),
        "ordered-index-adapter.untracked-title-binding.v1"
    );
}
