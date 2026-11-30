//! Outside a program action, an operation holds only the authorization its
//! contribution installs. Stating a principal-only mode installs nothing.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{application_schema::*, WorthQueryAction};
use worth_query_host::facade::domain::{
    WorthQueryApplicationOperationInstallationDenialKind as Denial,
    WorthQueryInstalledApplicationOperationAuthorization as Authorization,
};

use super::cut::{FirstCutOp, RecutOp};
use super::schema::*;
use super::Workshop;

/// States its mode, but no contribution installs a requirement for it.
#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = PanelSchema, context = Desktop, namespace = PANELS, member,
    input = ScrapInput, operation = ScrapOp, binding = ScrapBinding,
    result = UnitApplicationValueBinding, decision = (),
    access(
        read_entities: [Panel];
        read_fields: [PanelRow::COL.id];
        deletes: [Panel];
    )
)]
pub struct Scrap {
    #[worth_query(scope = PanelRow::COL.id)]
    pub panel: u64,
}
impl ApplicationOperationAuthorization<PanelSchema> for ScrapOp {
    type Mode = PrincipalOnly;
}

#[test]
fn a_standalone_operation_installs_only_with_its_principal_requirement() {
    let workshop = Workshop::open();
    let installed = workshop.home.runtime().installed_schema();
    for authorization in [
        installed
            .installed_operation(FirstCutOp::reference())
            .expect("the first cut installs")
            .contracts()
            .authorization(),
        installed
            .installed_operation(RecutOp::reference())
            .expect("the recut installs")
            .contracts()
            .authorization(),
    ] {
        assert_eq!(authorization, Authorization::Principal);
    }
    let denial = installed
        .installed_operation(ScrapOp::reference())
        .err()
        .expect("an operation without an authorization contract does not install");
    assert_eq!(denial.kind(), Denial::MissingAuthorizationContract);
    assert_eq!(denial.operation(), ScrapOp::reference().name());
}
