use worth_query_admission::facade::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_declaration::facade::application_schema::fragment::RecordSelection;
use worth_query_execution_contracts::facade::runtime_time::WorthQueryRuntimeTimeReading;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial;
use super::super::super::capability::prepared::CapabilityVerdictSite;
use super::super::super::prepared::admit_asker_at;
use super::super::super::prepared::observe_ability_on;
use super::super::super::prepared::scan_abilities_on;
use super::super::super::prepared::requirement_for;
use super::super::super::prepared::PolicyDecisionSite;
use super::super::super::WorthQueryAbilityEligibility as Standing;
use super::super::super::WorthQueryAbilityEligibilityDenial as Denial;
use super::super::super::WorthQueryCapabilityEligibility;
use super::super::super::WorthQueryEligibilityBasis;
use super::super::WorthQueryAuthority;
use super::super::WorthQueryAuthorityEntry;
use super::super::WorthQueryAuthorityInventory;
use super::super::WorthQueryAuthorityQuestion;
use crate::basis::WorthQueryProductBranch;
use crate::domain_computation::authorization::admission::admit_request;
use crate::domain_computation::authorization::capability_registry::WorthQueryInstalledCapabilityPlan;
use crate::domain_computation::authorization::operation_admission::capability_admission::preparation::preflight::bridge_matches_plan;
use crate::domain_computation::authorization::retained_capability_request::WorthQueryRetainedCapabilityRequest;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;
use crate::domain_computation::primary_graph::application_query::ApplicationQueryNativeAccess;
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
use crate::domain_computation::provider_session::WorthQueryGraphWorkSessionIdentity;
use super::*;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// Every installed ability and capability the question's subject may
    /// exercise on its scope at the head of `branch`, behind the asker's
    /// disclosure.
    pub fn observe_authority_inventory<Context, Field>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        branch: WorthQueryProductBranch,
        asker: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request: &WorthQueryRequestScope,
        question: &WorthQueryAuthorityQuestion<Schema, Context, Field>,
    ) -> Result<WorthQueryAuthorityInventory, Denial>
    where
        Context: ApplicationBindingContext<Schema>,
        Field: RecordSelection,
        Field::Value: Clone,
    {
        let (field, value) = question.scope_selection();
        let execution = execution_request_for(phase, &self.product_runtime).map_err(|cause| {
            Denial::Authorization(WorthQueryOperationAuthorizationDenial::foreign_phase(
                field.entity(),
                cause,
            ))
        })?;
        admit_request(request, field.entity()).map_err(Denial::Authorization)?;
        let (head, _) =
            self.select_eligibility_bases(&execution, WorthQueryEligibilityBasis::Current(branch))?;
        let binding = self
            .installed_schema()
            .principal_binding(Context::principal_binding())
            .map_err(Denial::PrincipalBinding)?;
        let disclosure = requirement_for::<Schema, Context>(self, &binding, question.disclosure())?;
        let native = &mut ApplicationQueryNativeAccess::acquire();
        // 1. Admit the asker and 2. decide disclosure on the head scope.
        let asker =
            admit_asker_at::<Schema, Context>(&head, &execution, &binding, asker, request, native)
                .map_err(Denial::Asker)?;
        let scope = head
            .resolve_entity_admitted_with_native_access(&execution, field, value, request, native)
            .map_err(Denial::Scope)?;
        let binding_identity = self.installed_schema().binding_identity();
        let site = |selected| PolicyDecisionSite {
            runtime: self,
            execution: &execution,
            binding_identity: &binding_identity,
            selected,
        };
        let disclosed = observe_ability_on(
            site(&head),
            native,
            &scope,
            asker.principal_entity_id(),
            disclosure,
        )?;
        if !disclosed.is_allowed() {
            return Err(Denial::RosterNotDisclosed {
                disclosure: question.disclosure().ability(),
            });
        }
        // 3. Only a disclosed inventory resolves the subject.
        let selected = &head;
        let principal = selected
            .resolve_candidate_principal_with_native_access(
                &execution,
                &binding,
                question.subject(),
                native,
            )
            .map_err(Denial::Candidate)?;
        let principal = match principal {
            Ok(principal) => principal,
            Err(refusal) => {
                let standing = Standing::of_refusal(refusal);
                return Ok(WorthQueryAuthorityInventory::new(
                    standing,
                    field.entity(),
                    Vec::new(),
                ));
            }
        };
        let subject = Subject {
            selected,
            scope,
            principal,
        };
        let requirements = self
            .installed_schema()
            .installed_ability_requirements_on(field.entity())
            .filter(|requirement| starts_at::<Schema, Context>(requirement, &binding));
        let mut entries = scan_abilities_on(
            site(selected),
            native,
            &subject.scope,
            principal,
            requirements,
            |requirement, decision| WorthQueryAuthorityEntry {
                authority: WorthQueryAuthority::Ability {
                    ability: requirement.ability().to_owned(),
                    policy: requirement.policy().to_owned(),
                },
                verdict: ability_verdict(requirement, decision),
            },
        )?;
        // One trusted instant judges every capability of this inventory.
        let mut instant = None;
        for (identity, installed) in self.authorization.capability_plans() {
            let contract = installed.contract();
            if installed.request().resource_entity != field.entity()
                || contract.delegation().grantee().from() != binding.principal_entity()
                || !bridge_matches_plan(self, &binding_identity, installed)
            {
                continue;
            }
            let verdict = if installed.has_fixed_target() {
                let reading = match instant.take() {
                    Some(reading) => reading,
                    None => self.trusted_instant(installed)?,
                };
                let verdict = self.capability_verdict(
                    &execution, native, &subject, &reading, *identity, installed,
                )?;
                instant = Some(reading);
                verdict
            } else {
                Verdict::RequiresRequest
            };
            entries.push(WorthQueryAuthorityEntry {
                authority: WorthQueryAuthority::Capability {
                    capability: contract.name().to_owned(),
                    operation: contract.operation().to_owned(),
                },
                verdict,
            });
        }
        Ok(WorthQueryAuthorityInventory::new(
            Standing::Eligible,
            field.entity(),
            entries,
        ))
    }

    /// The inventory's one trusted reading, taken when its first capability
    /// needs a verdict.
    pub(super) fn trusted_instant(
        &self,
        installed: &WorthQueryInstalledCapabilityPlan,
    ) -> Result<WorthQueryRuntimeTimeReading<'_>, Denial> {
        self.authorization_clock.read().map_err(|cause| {
            Denial::Authorization(worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial::trusted_time_unavailable(installed.contract().name(), cause))
        })
    }

    /// A fixed-target capability's verdict: admission's observation of its
    /// own target request for the subject, at the inventory's instant.
    pub(super) fn capability_verdict<Scope>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        native: &mut ApplicationQueryNativeAccess<'_>,
        subject: &Subject<'_, '_, Schema, Scope>,
        reading: &WorthQueryRuntimeTimeReading<'_>,
        identity: [u8; 32],
        installed: &WorthQueryInstalledCapabilityPlan,
    ) -> Result<Verdict, Denial> {
        let name = installed.contract().name();
        let sample = reading
            .sample(installed.request().timeline)
            .map_err(|cause| Denial::Authorization(worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial::trusted_time_unavailable(name, cause)))?;
        let session = WorthQueryGraphWorkSessionIdentity::for_fact_free_observation()
            .ok_or_else(|| authorization(AuthorizationRefusal::AdmissionIdentityExhausted, name))?;
        let request = WorthQueryRetainedCapabilityRequest::for_installed_target(
            identity,
            subject.principal,
            subject.scope.entity_id(),
            installed,
        );
        let site = CapabilityVerdictSite {
            runtime: self,
            execution,
            installed,
            sample: &sample,
            session,
        };
        Ok(match site.verdict(native, subject.selected, &request)? {
            WorthQueryCapabilityEligibility::Eligible => Verdict::Allowed {
                through: vec![WorthQueryAuthorityPath {
                    relations: vec![
                        installed
                            .contract()
                            .delegation()
                            .grantee()
                            .relation()
                            .to_owned(),
                        installed
                            .contract()
                            .target()
                            .resource()
                            .relation()
                            .to_owned(),
                    ],
                }],
            },
            WorthQueryCapabilityEligibility::Denied(cause) => Verdict::Denied(Some(cause)),
            // A resolved principal is never a candidate refusal here.
            _ => Verdict::Denied(None),
        })
    }
}
