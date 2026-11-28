use std::{num::NonZeroU32, sync::Arc};

use crate::domain_operation::{
    WorthQueryDecisionFactFamily, WorthQueryDecisionFactKind,
    WorthQueryInstalledInvariantExecutionRequirement, WorthQueryInvariantEnforcement,
    WorthQueryInvariantExecutionContract,
};
use crate::generation::WorthQueryInstallationRuntimeIdentity;
use crate::installed_graph_participation::WorthQueryInstalledGraphParticipationAuthority;

#[test]
fn installation_identities_reject_embedded_control_characters() {
    let fact = |identity| {
        WorthQueryDecisionFactFamily::new(identity, WorthQueryDecisionFactKind::ObservedValue)
    };
    let invariant = |slot, family, role, state| {
        WorthQueryInvariantExecutionContract::declared([
            WorthQueryInstalledInvariantExecutionRequirement::new(
                slot,
                family,
                NonZeroU32::MIN,
                WorthQueryInvariantEnforcement::Blocking,
                role,
                [state],
                4,
                8,
            )?,
        ])
    };
    let runtime = WorthQueryInstallationRuntimeIdentity::fresh();
    let provider = Arc::new(());
    let participation = |role, identity| {
        WorthQueryInstalledGraphParticipationAuthority::install(
            &runtime,
            role,
            identity,
            false,
            None::<&str>,
            Arc::clone(&provider),
        )
    };

    assert!(fact("a-b").is_ok());
    assert!(invariant("slot", "family", "graph", "state").is_ok());
    assert!(participation("graph", "provider.v1").is_ok());
    for invalid in ["a\0b", "a\x1fb", "a\x7fb", "a\u{9f}b"] {
        assert_eq!(fact(invalid), Err("invalid-decision-fact-family-identity"));
        for result in [
            invariant(invalid, "family", "graph", "state"),
            invariant("slot", invalid, "graph", "state"),
            invariant("slot", "family", invalid, "state"),
            invariant("slot", "family", "graph", invalid),
        ] {
            assert_eq!(result.unwrap_err(), "invalid-invariant-execution-identity");
        }
        assert_eq!(
            participation(invalid, "provider.v1").unwrap_err(),
            "invalid-installed-graph-participation-role"
        );
        assert_eq!(
            participation("graph", invalid).unwrap_err(),
            "invalid-installed-graph-provider-identity"
        );
    }
}
