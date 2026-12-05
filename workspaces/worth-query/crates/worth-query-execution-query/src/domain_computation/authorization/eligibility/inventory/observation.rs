//! Admit the asker and decide disclosure at the head, then resolve the
//! subject and read every installed authority on the scope there. The
//! disclosure order is the roster's: nothing about the subject is read
//! before disclosure is decided. The inventory reads the head only: its
//! capability entries judge grant validity at one trusted instant of now.

use worth_query_declaration::facade::application_schema::{
    ApplicationAuthorizationPath, ApplicationBindingContext, ApplicationSchema,
};
use worth_query_execution_attempt::facade::ports::AuthenticatedPrincipalInternalPort as _;

use worth_query_installation::facade::WorthQueryInstalledAbilityRequirement;
use worth_relational::facade::identity::EntityId;

use super::super::prepared::authorization;
use super::super::prepared::InstalledBinding;

use super::WorthQueryAuthorityPath;
use super::WorthQueryAuthorityVerdict as Verdict;

use crate::domain_computation::primary_graph::WorthQueryApplicationEntityIdentity;
use crate::domain_computation::primary_graph::WorthQuerySelectedProductOperation;

/// The subject's basis: the selected operation and the scope resolved on it.
struct Subject<'a, 'runtime, Schema, Scope> {
    selected: &'a WorthQuerySelectedProductOperation<'runtime, Schema>,
    scope: WorthQueryApplicationEntityIdentity<Schema, Scope>,
    principal: EntityId,
}

/// Whether every policy path of `requirement` starts at the binding's
/// principal entity: the abilities this principal binding can hold.
fn starts_at<Schema, Context>(
    requirement: &WorthQueryInstalledAbilityRequirement,
    binding: &InstalledBinding<Schema, Context>,
) -> bool
where
    Schema: ApplicationSchema,
    Context: ApplicationBindingContext<Schema>,
{
    let paths = requirement.policy_paths();
    !paths.is_empty()
        && paths
            .iter()
            .all(|installed| installed.path().principal_entity() == binding.principal_entity())
}

/// The ability verdict, naming the installed allowing paths that held.
fn ability_verdict(
    requirement: &WorthQueryInstalledAbilityRequirement,
    decision: crate::domain_computation::authorization::admission::policy_decision::WorthQueryInstalledPolicyDecision,
) -> Verdict {
    if !decision.is_allowed() {
        return Verdict::Denied(None);
    }
    let (relational, _) = decision.into_evidence();
    let held = relational.paths().iter().map(|path| path.matched());
    let mut through: Vec<WorthQueryAuthorityPath> = Vec::new();
    // Several rules may allow over the same relation chain; each chain is
    // one path, first-held order kept.
    for (installed, _) in requirement
        .policy_paths()
        .iter()
        .zip(held)
        .filter(|(installed, held)| *held && allows(installed.path()))
    {
        let path = WorthQueryAuthorityPath {
            relations: installed
                .path()
                .traversals()
                .iter()
                .map(|traversal| traversal.relation().to_owned())
                .collect(),
        };
        if !through.contains(&path) {
            through.push(path);
        }
    }
    Verdict::Allowed { through }
}

fn allows(path: &ApplicationAuthorizationPath) -> bool {
    matches!(
        path.effect(),
        worth_query_declaration::facade::application_schema::ApplicationAuthorizationPathEffect::Allow
    )
}

mod coordination;
