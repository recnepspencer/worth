use std::collections::BTreeMap;

use worth_signal::facade::{
    InstalledSignalAuthorizationPolicy, SignalAuthorizationClauseContract,
    SignalAuthorizationDenial, SignalAuthorizationObservation,
    SignalAuthorizationRequirementContract, SignalAuthorizationRequirementObservation,
    SignalAuthorizationRuleContract, SignalAuthorizationRuleObservation,
};

use super::{
    BridgeAuthorizationCorrespondenceIdentity, BridgeAuthorizationDecisionEvidence,
    BridgeAuthorizationDenial, BridgeAuthorizationDenialKind,
    BridgeAuthorizationInstallationRequest, BridgeAuthorizationObservation,
    BridgeAuthorizationRuleContract,
};
use worth_signal::facade::SignalGraph;

mod retention;
pub use retention::BridgeAuthorizationRetentionStop;

pub(super) struct BridgeInstalledAuthorizationCorrespondence {
    binding_identity: super::BridgeAuthorizationBindingIdentity,
    ability: String,
    scope_entity: String,
    policy: String,
    rules: Vec<BridgeAuthorizationRuleContract>,
    signal_policy: InstalledSignalAuthorizationPolicy,
}

impl BridgeInstalledAuthorizationCorrespondence {
    pub(super) fn from_installation(
        request: BridgeAuthorizationInstallationRequest,
        signal_policy: InstalledSignalAuthorizationPolicy,
    ) -> Self {
        Self {
            binding_identity: request.binding_identity,
            ability: request.ability,
            scope_entity: request.scope_entity,
            policy: request.policy,
            rules: request.rules,
            signal_policy,
        }
    }
}

pub struct BridgeAuthorizationRuntime {
    pub(super) signal: std::sync::Mutex<Option<Box<SignalGraph>>>,
    pub(super) correspondences: BTreeMap<
        BridgeAuthorizationCorrespondenceIdentity,
        BridgeInstalledAuthorizationCorrespondence,
    >,
}

impl BridgeAuthorizationRuntime {
    /// Installed correspondences bound the two fixed-identity ordered reads
    /// performed during one authorization evaluation.
    pub fn correspondence_count(&self) -> usize {
        self.correspondences.len()
    }

    pub fn new() -> Self {
        Self {
            signal: std::sync::Mutex::default(),
            correspondences: BTreeMap::new(),
        }
    }

    pub fn matches_installed_policy<'rule>(
        &self,
        correspondence: BridgeAuthorizationCorrespondenceIdentity,
        binding_identity: &super::BridgeAuthorizationBindingIdentity,
        ability: &str,
        scope_entity: &str,
        policy: &str,
        rules: impl IntoIterator<Item = &'rule BridgeAuthorizationRuleContract>,
    ) -> bool {
        self.correspondences
            .get(&correspondence)
            .is_some_and(|installed| {
                &installed.binding_identity == binding_identity
                    && installed.ability == ability
                    && installed.scope_entity == scope_entity
                    && installed.policy == policy
                    && installed.rules.iter().eq(rules)
            })
    }

    pub fn evaluate(
        &self,
        observation: BridgeAuthorizationObservation,
    ) -> Result<BridgeAuthorizationDecisionEvidence, BridgeAuthorizationDenial> {
        let installed = self
            .correspondences
            .get(&observation.correspondence)
            .ok_or_else(|| {
                denial(
                    BridgeAuthorizationDenialKind::UnknownCorrespondence,
                    "unknown installed authorization correspondence",
                )
            })?;
        if !observation.source_matches || !metadata_matches(&installed.rules, &observation.rules) {
            return Err(denial(
                BridgeAuthorizationDenialKind::ObservationShapeMismatch,
                &installed.policy,
            ));
        }
        let signal_observation = lower_signal_observation(&installed.signal_policy, &observation);
        self.signal
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .expect("installed policy retains its Signal graph")
            .evaluate_authorization(&installed.signal_policy, signal_observation)
            .map(BridgeAuthorizationDecisionEvidence::from_signal)
            .map_err(|cause| {
                let kind = match cause {
                    SignalAuthorizationDenial::ObservationShapeMismatch => {
                        BridgeAuthorizationDenialKind::ObservationShapeMismatch
                    }
                    _ => BridgeAuthorizationDenialKind::SignalEvaluationRejected,
                };
                BridgeAuthorizationDenial::new(kind, &installed.policy)
            })
    }
}

fn lower_signal_observation(
    policy: &InstalledSignalAuthorizationPolicy,
    observation: &BridgeAuthorizationObservation,
) -> SignalAuthorizationObservation {
    SignalAuthorizationObservation::new(
        observation.dependency_identity,
        observation.rules.iter().map(|rule| {
            SignalAuthorizationRuleObservation::all(
                rule.effect,
                rule.requirements.iter().map(|requirement| {
                    SignalAuthorizationRequirementObservation::any(requirement.clauses.iter().map(
                        |clause| {
                            policy.admit_clause_observation(
                                clause.matched(),
                                clause.exhaustive(),
                                clause.dependencies(),
                            )
                        },
                    ))
                }),
            )
        }),
    )
}

impl Default for BridgeAuthorizationRuntime {
    fn default() -> Self {
        Self::new()
    }
}

// Signal rejects structural mismatches. Bridge checks the paired clauses for
// Relational correspondence and guard posture before minting clause evidence.
fn metadata_matches(
    contracts: &[BridgeAuthorizationRuleContract],
    observations: &[super::BridgeAuthorizationRuleObservation],
) -> bool {
    contracts
        .iter()
        .zip(observations)
        .all(|(contract, observed)| {
            contract
                .requirements()
                .iter()
                .zip(&observed.requirements)
                .all(|(required, actual)| {
                    required
                        .clauses()
                        .iter()
                        .zip(&actual.clauses)
                        .all(|(expected, clause)| expected.admits(clause))
                })
        })
}

pub(super) fn lower_rule_contract(
    rule: &BridgeAuthorizationRuleContract,
) -> SignalAuthorizationRuleContract {
    SignalAuthorizationRuleContract::all(
        rule.effect(),
        rule.requirements().iter().map(|requirement| {
            SignalAuthorizationRequirementContract::any(
                requirement
                    .clauses()
                    .iter()
                    .map(|_| SignalAuthorizationClauseContract::new()),
            )
        }),
    )
}

fn denial(
    kind: BridgeAuthorizationDenialKind,
    subject: impl Into<String>,
) -> BridgeAuthorizationDenial {
    BridgeAuthorizationDenial::new(kind, subject)
}
