use std::collections::BTreeMap;
use worth_query_declaration::facade::application_schema::ApplicationOperationMarkerIdentity;
use worth_query_installation::facade::{
    ApplicationSchema, WorthQueryInstalledApplicationCapability,
    WorthQueryInstalledApplicationSchema,
};
use worth_runtime_bridge::facade::BridgeAuthorizationInstallationBatch;

use super::capability_lowering::compile_capability_plan;
pub use super::capability_lowering::WorthQueryInstalledCapabilityPlan;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphLayout;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial;

pub mod delegation;
pub use delegation::{
    WorthQueryCapabilityDelegationActivationBindings, WorthQueryCapabilityDelegationBindings,
    WorthQueryCapabilityLineageBindings, WorthQueryCapabilityRevocationBindings,
};

pub mod elevation;
pub use elevation::{
    WorthQueryCapabilityElevationBindings, WorthQueryCapabilityElevationLifecycleBindings,
    WorthQueryCapabilityElevationTemporalBindings, WorthQueryCapabilityUpperBoundBindings,
};
pub mod elevation_lifecycle;
pub use elevation_lifecycle::WorthQueryElevationLifecycleOperationRole;
use elevation_lifecycle::WorthQueryInstalledElevationLifecycleRegistry;
pub mod bindings;
pub use bindings::*;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WorthQueryCapabilityPlanCompilationEvidence {
    capability_count: usize,
    path_count: usize,
    rule_count: usize,
    clause_count: usize,
    guard_count: usize,
    context_anchor_count: usize,
    elevation_lifecycle_operation_count: usize,
    canonical_basis_preparations: usize,
    digest_derivations: usize,
    digest_text_materializations: usize,
}

impl WorthQueryCapabilityPlanCompilationEvidence {
    pub const fn capability_count(self) -> usize {
        self.capability_count
    }

    pub const fn path_count(self) -> usize {
        self.path_count
    }

    pub const fn rule_count(self) -> usize {
        self.rule_count
    }

    pub const fn clause_count(self) -> usize {
        self.clause_count
    }

    pub const fn guard_count(self) -> usize {
        self.guard_count
    }

    pub const fn context_anchor_count(self) -> usize {
        self.context_anchor_count
    }

    pub const fn elevation_lifecycle_operation_count(self) -> usize {
        self.elevation_lifecycle_operation_count
    }

    pub const fn canonical_basis_preparations(self) -> usize {
        self.canonical_basis_preparations
    }

    pub const fn digest_derivations(self) -> usize {
        self.digest_derivations
    }

    pub const fn digest_text_materializations(self) -> usize {
        self.digest_text_materializations
    }

    pub fn record(&mut self, plan: &WorthQueryInstalledCapabilityPlan) {
        self.capability_count += 1;
        self.path_count += plan.paths().len();
        self.rule_count += plan.rules().len();
        self.clause_count += plan.paths().len();
        self.guard_count += plan
            .paths()
            .iter()
            .filter(|path| !matches!(path.guard, WorthQueryCapabilityRequestGuard::Unconditional))
            .count();
        self.context_anchor_count += plan
            .paths()
            .iter()
            .map(|path| path.context_anchors.len())
            .sum::<usize>();
    }
}

pub struct WorthQueryInstalledCapabilityRegistry {
    plans: BTreeMap<[u8; 32], WorthQueryInstalledCapabilityPlan>,
    elevation_lifecycles: WorthQueryInstalledElevationLifecycleRegistry,
    compilation: WorthQueryCapabilityPlanCompilationEvidence,
    requires_capability_calendar: bool,
}

impl WorthQueryInstalledCapabilityRegistry {
    pub fn compile<Schema>(
        schema: &WorthQueryInstalledApplicationSchema<Schema>,
        layout: &WorthQueryPrimaryGraphLayout,
        bridge_installation: &mut BridgeAuthorizationInstallationBatch,
    ) -> Result<Self, WorthQueryOperationAuthorizationDenial>
    where
        Schema: ApplicationSchema,
    {
        let mut plans = BTreeMap::new();
        let mut elevation_lifecycles = WorthQueryInstalledElevationLifecycleRegistry::default();
        let mut compilation = WorthQueryCapabilityPlanCompilationEvidence::default();
        for source in schema.capability_plan_sources() {
            let plan = compile_capability_plan(schema, source, layout, bridge_installation)?;
            compilation.record(&plan);
            if plans.insert(*source.identity().bytes(), plan).is_some() {
                return Err(super::authorization_denial(
                    source.contract().name(),
                    "duplicate installed capability plan",
                ));
            }
        }
        for (capability_identity, plan) in &plans {
            elevation_lifecycles
                .install(*capability_identity, &plans, plan.contract())
                .map_err(|()| {
                    super::authorization_denial(
                        plan.contract().name(),
                        "invalid or competing installed elevation lifecycle transition",
                    )
                })?;
        }
        compilation.elevation_lifecycle_operation_count = elevation_lifecycles.len();
        let requires_capability_calendar = plans
            .values()
            .any(|plan| plan.request().timeline.requires_calendar());
        Ok(Self {
            plans,
            elevation_lifecycles,
            compilation,
            requires_capability_calendar,
        })
    }

    /// Whether an installed grant's validity is on the local-date timeline,
    /// so the Home must supply a capability calendar to open.
    pub const fn requires_capability_calendar(&self) -> bool {
        self.requires_capability_calendar
    }

    pub fn plan<Schema, Capability, Operation, Input>(
        &self,
        capability: &WorthQueryInstalledApplicationCapability<Schema, Capability, Operation, Input>,
    ) -> Option<&WorthQueryInstalledCapabilityPlan> {
        self.plans.get(capability.identity().bytes())
    }

    /// Every installed capability plan with its identity, in identity order.
    pub fn plans(&self) -> impl Iterator<Item = (&[u8; 32], &WorthQueryInstalledCapabilityPlan)> {
        self.plans.iter()
    }

    pub fn plan_by_identity(
        &self,
        capability_identity: &[u8; 32],
    ) -> Option<&WorthQueryInstalledCapabilityPlan> {
        self.plans.get(capability_identity)
    }

    pub fn elevation_lifecycle_operation<Schema, Operation>(
        &self,
        operation: &str,
        input_type: &str,
    ) -> Result<
        Option<(
            [u8; 32],
            [u8; 32],
            WorthQueryElevationLifecycleOperationRole,
        )>,
        (),
    >
    where
        Operation: ApplicationOperationMarkerIdentity<Schema>,
    {
        self.elevation_lifecycles
            .operation::<Schema, Operation>(operation, input_type)
    }

    pub const fn compilation(&self) -> WorthQueryCapabilityPlanCompilationEvidence {
        self.compilation
    }
}
