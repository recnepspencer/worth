//! A born instance is ended, migrated and continued by the instance-start
//! capability at its subject. A vocabulary whose start capability is scoped
//! to the company a request is born at, rather than to the request, would
//! start instances nothing could end, so it is refused when installed, in
//! either order of declaration.
use crate::time::controlled_at;
use worth_query_host::facade::domain::{
    WorthQueryApplicationWorkflowInstallationDenial as Denial,
    WorthQueryApplicationWorkflowInstallationDenialKind as Kind,
    WorthQueryApplicationWorkflowSpecInstallation as Installation,
};

use super::at;
use super::control::{AuthorOp, CompanyControl};
use super::creator::{CreatedRequest, OpenRequestBinding};
use super::grants::AuthorCapability;
use super::program::{self, BirthProgram};
use super::schema::BirthSchema;
use super::workflow::{resources, RequestWorkflow};
use worth_query_decl::facade::application_operation::ApplicationMutationBinding;

fn refusal<T>(installed: Result<T, Denial>) -> Denial {
    match installed {
        Err(denial) => denial,
        Ok(_) => panic!("a company-scoped start capability cannot end a born request"),
    }
}

#[test]
fn a_start_capability_scoped_above_the_birth_subject_is_refused_at_installation() {
    let home = program::open(controlled_at(at(2026, 12, 2, 9, 0)), None);
    let begin = || {
        Installation::<BirthSchema, RequestWorkflow, BirthProgram>::begin(
            home.runtime().installed_schema(),
            home.runtime().installed_program(),
            resources(),
        )
    };
    let birth_first = refusal(
        begin()
            .birth_operation::<OpenRequestBinding, CreatedRequest>()
            .expect("the creator installs as a birth")
            .instance_start_capability::<AuthorCapability, AuthorOp, CompanyControl>(),
    );
    let start_first = refusal(
        begin()
            .instance_start_capability::<AuthorCapability, AuthorOp, CompanyControl>()
            .expect("a company-scoped start capability installs alone")
            .birth_operation::<OpenRequestBinding, CreatedRequest>(),
    );
    for denial in [birth_first, start_first] {
        assert_eq!(denial.kind(), Kind::InstanceStartScopeExcludesBirthSubject);
        assert_eq!(denial.subject(), OpenRequestBinding::IDENTITY);
    }
}
