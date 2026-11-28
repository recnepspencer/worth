use worth_foundational::facade::{prepare_aspect_value_identity_basis, AspectValue};

use super::{
    WorthQueryDomainConditionFamily, WorthQueryPortableConditionParameter,
    WorthQueryQuantityValueFamily, WorthQuerySemanticTruthDependency, WorthQueryTemporalCondition,
    WorthQueryTypedFamilyIdentity,
};

mod portable_parts;
pub use portable_parts::{
    WorthQueryPortableConditionalConditionParts, WorthQueryPortableDeltaThresholdDenial,
    WorthQueryPortableDeltaThresholdParts,
};

use worth_foundational::facade::DeltaThresholdSpec;
pub use worth_foundational::facade::{
    ConditionalConditionClass as WorthQueryConditionalConditionClass,
    DeltaComparisonDomain as WorthQueryDeltaComparisonDomain,
    ThresholdBoundary as WorthQueryThresholdBoundary,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryDeltaThreshold(DeltaThresholdSpec<WorthQueryTypedFamilyIdentity>);

impl WorthQueryDeltaThreshold {
    pub fn new<Unit: super::WorthQueryQuantityUnit>(
        value: AspectValue,
        comparison_domain: WorthQueryDeltaComparisonDomain,
        boundary: WorthQueryThresholdBoundary,
    ) -> Result<Self, &'static str> {
        let unit = WorthQueryTypedFamilyIdentity::declared(Unit::PORTABLE_IDENTITY);
        let spec = DeltaThresholdSpec {
            value,
            unit,
            value_family: Unit::VALUE_FAMILY,
            comparison_domain,
            boundary,
        };
        spec.validate().map_err(|denial| match denial {
            worth_foundational::facade::DeltaThresholdSpecDenial::InvalidNumericValue => {
                "invalid-delta-threshold"
            }
            worth_foundational::facade::DeltaThresholdSpecDenial::ValueFamilyMismatch => {
                "delta-threshold-value-family-mismatch"
            }
        })?;
        if !spec.unit.is_portable() {
            return Err("invalid-portable-quantity-unit-identity");
        }
        Ok(Self(spec))
    }

    pub fn value(&self) -> &AspectValue {
        &self.0.value
    }

    pub fn unit(&self) -> &WorthQueryTypedFamilyIdentity {
        &self.0.unit
    }

    pub const fn comparison_domain(&self) -> WorthQueryDeltaComparisonDomain {
        self.0.comparison_domain
    }

    pub const fn boundary(&self) -> WorthQueryThresholdBoundary {
        self.0.boundary
    }

    pub fn value_family(&self) -> WorthQueryQuantityValueFamily {
        self.0.value_family
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum ConditionalEvaluationConditionKind {
    AlwaysEligible,
    AspectFiltered(Vec<WorthQuerySemanticTruthDependency>),
    DeltaThreshold {
        dependency: Box<WorthQuerySemanticTruthDependency>,
        threshold: WorthQueryDeltaThreshold,
    },
    OnDemand,
    Temporal(WorthQueryTemporalCondition),
    DomainSpecific {
        family: WorthQueryTypedFamilyIdentity,
        parameters: Vec<WorthQueryPortableConditionParameter>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryConditionalEvaluationCondition(ConditionalEvaluationConditionKind);

impl WorthQueryConditionalEvaluationCondition {
    pub const fn class(&self) -> WorthQueryConditionalConditionClass {
        match self.0 {
            ConditionalEvaluationConditionKind::AlwaysEligible => {
                WorthQueryConditionalConditionClass::AlwaysEligible
            }
            ConditionalEvaluationConditionKind::AspectFiltered(_) => {
                WorthQueryConditionalConditionClass::AspectFiltered
            }
            ConditionalEvaluationConditionKind::DeltaThreshold { .. } => {
                WorthQueryConditionalConditionClass::DeltaThreshold
            }
            ConditionalEvaluationConditionKind::OnDemand => {
                WorthQueryConditionalConditionClass::OnDemand
            }
            ConditionalEvaluationConditionKind::Temporal(_) => {
                WorthQueryConditionalConditionClass::Temporal
            }
            ConditionalEvaluationConditionKind::DomainSpecific { .. } => {
                WorthQueryConditionalConditionClass::DomainSpecific
            }
        }
    }
    pub fn always_eligible() -> Self {
        Self(ConditionalEvaluationConditionKind::AlwaysEligible)
    }

    pub fn aspect_filtered(
        dependencies: impl IntoIterator<Item = WorthQuerySemanticTruthDependency>,
    ) -> Result<Self, &'static str> {
        let filter = worth_foundational::facade::aspect_filtered(dependencies)
            .map_err(|_| "empty-aspect-filter")?;
        Ok(Self::from_aspect_filter(filter))
    }

    pub fn from_aspect_filter(
        filter: worth_foundational::facade::AspectFilterSpec<WorthQuerySemanticTruthDependency>,
    ) -> Self {
        let mut dependencies = filter.into_dependencies();
        canonicalize_dependencies(&mut dependencies);
        Self(ConditionalEvaluationConditionKind::AspectFiltered(
            dependencies,
        ))
    }

    pub fn delta_threshold(
        dependency: WorthQuerySemanticTruthDependency,
        threshold: WorthQueryDeltaThreshold,
    ) -> Self {
        Self(ConditionalEvaluationConditionKind::DeltaThreshold {
            dependency: Box::new(dependency),
            threshold,
        })
    }

    pub fn on_demand() -> Self {
        Self(ConditionalEvaluationConditionKind::OnDemand)
    }

    pub fn temporal(condition: WorthQueryTemporalCondition) -> Self {
        Self(ConditionalEvaluationConditionKind::Temporal(condition))
    }

    pub fn domain_specific<Family: WorthQueryDomainConditionFamily>(
        parameters: impl IntoIterator<Item = WorthQueryPortableConditionParameter>,
    ) -> Result<Self, &'static str> {
        let family = WorthQueryTypedFamilyIdentity::declared(Family::PORTABLE_IDENTITY);
        if !family.is_portable() {
            return Err("invalid-portable-conditional-family-identity");
        }
        let mut parameters = parameters.into_iter().collect::<Vec<_>>();
        parameters.sort_by(|left, right| left.name().cmp(right.name()));
        if parameters
            .windows(2)
            .any(|pair| pair[0].name() == pair[1].name())
        {
            return Err("duplicate-portable-condition-parameter-name");
        }
        Ok(Self(ConditionalEvaluationConditionKind::DomainSpecific {
            family,
            parameters,
        }))
    }

    pub(crate) fn canonicalize(&mut self) {
        match &mut self.0 {
            ConditionalEvaluationConditionKind::AspectFiltered(dependencies) => {
                canonicalize_dependencies(dependencies)
            }
            ConditionalEvaluationConditionKind::DomainSpecific { parameters, .. } => {
                parameters.sort_by(|left, right| left.name().cmp(right.name()));
            }
            ConditionalEvaluationConditionKind::AlwaysEligible
            | ConditionalEvaluationConditionKind::DeltaThreshold { .. }
            | ConditionalEvaluationConditionKind::OnDemand
            | ConditionalEvaluationConditionKind::Temporal(_) => {}
        }
    }

    pub fn dependencies(&self) -> &[WorthQuerySemanticTruthDependency] {
        match &self.0 {
            ConditionalEvaluationConditionKind::AspectFiltered(dependencies) => dependencies,
            ConditionalEvaluationConditionKind::DeltaThreshold { dependency, .. } => {
                std::slice::from_ref(dependency.as_ref())
            }
            _ => &[],
        }
    }

    pub(crate) fn trigger_class(&self) -> ConditionalTriggerClass {
        match self.0 {
            ConditionalEvaluationConditionKind::OnDemand => ConditionalTriggerClass::OnDemand,
            ConditionalEvaluationConditionKind::Temporal(_) => ConditionalTriggerClass::Temporal,
            ConditionalEvaluationConditionKind::AlwaysEligible
            | ConditionalEvaluationConditionKind::AspectFiltered(_)
            | ConditionalEvaluationConditionKind::DeltaThreshold { .. }
            | ConditionalEvaluationConditionKind::DomainSpecific { .. } => {
                ConditionalTriggerClass::DependencyOrExternal
            }
        }
    }

    pub(crate) fn canonical_token(&self) -> String {
        match &self.0 {
            ConditionalEvaluationConditionKind::AlwaysEligible => "always".to_string(),
            ConditionalEvaluationConditionKind::AspectFiltered(dependencies) => {
                let mut material = "aspect-filtered;".to_string();
                for dependency in dependencies {
                    super::push_token(
                        &mut material,
                        "dependency",
                        &super::dependency_token(dependency),
                    );
                }
                material
            }
            ConditionalEvaluationConditionKind::DeltaThreshold {
                dependency,
                threshold,
            } => {
                let mut material = "delta-threshold;".to_string();
                super::push_token(
                    &mut material,
                    "dependency",
                    &super::dependency_token(dependency),
                );
                super::push_token(
                    &mut material,
                    "value",
                    prepare_aspect_value_identity_basis(&threshold.0.value).as_str(),
                );
                super::push_token(
                    &mut material,
                    "comparison-domain",
                    match threshold.0.comparison_domain {
                        WorthQueryDeltaComparisonDomain::AbsoluteDifference => {
                            "absolute-difference"
                        }
                        WorthQueryDeltaComparisonDomain::RelativeRatio => "relative-ratio",
                    },
                );
                super::push_token(
                    &mut material,
                    "boundary",
                    match threshold.0.boundary {
                        WorthQueryThresholdBoundary::Inclusive => "inclusive",
                        WorthQueryThresholdBoundary::Exclusive => "exclusive",
                    },
                );
                super::push_token(&mut material, "unit", threshold.0.unit.as_str());
                material
            }
            ConditionalEvaluationConditionKind::OnDemand => "on-demand".to_string(),
            ConditionalEvaluationConditionKind::Temporal(condition) => {
                format!(
                    "temporal:{}",
                    super::temporal::temporal_condition_token(*condition)
                )
            }
            ConditionalEvaluationConditionKind::DomainSpecific { family, parameters } => {
                let mut material = "domain-specific;".to_string();
                super::push_token(&mut material, "family", family.as_str());
                for parameter in parameters {
                    super::push_token(
                        &mut material,
                        "parameter",
                        &super::condition_parameter::parameter_token(parameter),
                    );
                }
                material
            }
        }
    }

    pub fn portable_family_identity(&self) -> Option<&WorthQueryTypedFamilyIdentity> {
        match &self.0 {
            ConditionalEvaluationConditionKind::DomainSpecific { family, .. } => Some(family),
            _ => None,
        }
    }

    pub fn delta_threshold_contract(
        &self,
    ) -> Option<(
        &WorthQuerySemanticTruthDependency,
        &WorthQueryDeltaThreshold,
    )> {
        match &self.0 {
            ConditionalEvaluationConditionKind::DeltaThreshold {
                dependency,
                threshold,
            } => Some((dependency.as_ref(), threshold)),
            _ => None,
        }
    }

    pub fn domain_specific_parameters(&self) -> &[WorthQueryPortableConditionParameter] {
        match &self.0 {
            ConditionalEvaluationConditionKind::DomainSpecific { parameters, .. } => parameters,
            _ => &[],
        }
    }

    pub fn temporal_condition(&self) -> Option<WorthQueryTemporalCondition> {
        match self.0 {
            ConditionalEvaluationConditionKind::Temporal(condition) => Some(condition),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ConditionalTriggerClass {
    DependencyOrExternal,
    OnDemand,
    Temporal,
}

fn canonicalize_dependencies(dependencies: &mut Vec<WorthQuerySemanticTruthDependency>) {
    dependencies.sort_by_key(super::dependency_token);
    dependencies.dedup();
}
