//! Authority-free conditional descriptors shared at declaration boundaries.

use crate::facade::AspectValue;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConditionalConditionClass {
    AlwaysEligible,
    AspectFiltered,
    DeltaThreshold,
    OnDemand,
    Temporal,
    DomainSpecific,
}

#[derive(
    Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, serde::Serialize, serde::Deserialize,
)]
pub enum QuantityValueFamily {
    Integer,
    Float32,
    Float64,
}

#[derive(
    Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, serde::Serialize, serde::Deserialize,
)]
pub enum DeltaComparisonDomain {
    AbsoluteDifference,
    RelativeRatio,
}

#[derive(
    Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, serde::Serialize, serde::Deserialize,
)]
pub enum ThresholdBoundary {
    Inclusive,
    Exclusive,
}

/// Nonempty authored dependency filter. The owning declaration canonicalizes
/// dependency order when it binds the filter.
pub fn aspect_filtered<Dependency>(
    dependencies: impl IntoIterator<Item = Dependency>,
) -> Result<AspectFilterSpec<Dependency>, EmptyAspectFilter> {
    let dependencies = dependencies.into_iter().collect::<Vec<_>>();
    if dependencies.is_empty() {
        return Err(EmptyAspectFilter);
    }
    Ok(AspectFilterSpec(dependencies))
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AspectFilterSpec<Dependency>(Vec<Dependency>);

impl<Dependency> AspectFilterSpec<Dependency> {
    pub fn into_dependencies(self) -> Vec<Dependency> {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EmptyAspectFilter;

/// Numeric threshold meaning, with the unit vocabulary supplied by its caller.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DeltaThresholdSpec<Unit> {
    pub value: AspectValue,
    pub unit: Unit,
    pub value_family: QuantityValueFamily,
    pub comparison_domain: DeltaComparisonDomain,
    pub boundary: ThresholdBoundary,
}

pub fn delta_threshold<Unit>(
    spec: DeltaThresholdSpec<Unit>,
) -> Result<DeltaThresholdSpec<Unit>, DeltaThresholdSpecDenial> {
    spec.validate()?;
    Ok(spec)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeltaThresholdSpecDenial {
    InvalidNumericValue,
    ValueFamilyMismatch,
}

impl<Unit> DeltaThresholdSpec<Unit> {
    pub fn validate(&self) -> Result<(), DeltaThresholdSpecDenial> {
        use AspectValue::*;
        let family = match &self.value {
            UInt8(_) | UInt16(_) | UInt32(_) | UInt64(_) => QuantityValueFamily::Integer,
            Int8(value) if *value >= 0 => QuantityValueFamily::Integer,
            Int16(value) if *value >= 0 => QuantityValueFamily::Integer,
            Int32(value) if *value >= 0 => QuantityValueFamily::Integer,
            Int64(value) if *value >= 0 => QuantityValueFamily::Integer,
            Float32(value) if value.as_f32().is_finite() && value.as_f32() >= 0.0 => {
                QuantityValueFamily::Float32
            }
            Float64(value) if value.as_f64().is_finite() && value.as_f64() >= 0.0 => {
                QuantityValueFamily::Float64
            }
            _ => return Err(DeltaThresholdSpecDenial::InvalidNumericValue),
        };
        if family != self.value_family {
            return Err(DeltaThresholdSpecDenial::ValueFamilyMismatch);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ComparatorRequirement<Family> {
    ExactCanonicalValue,
    FoundationalContractEquivalence,
    Registered(Family),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ArtifactReuseEquivalence<Family> {
    NotReusable,
    DependencyAndOutputEquivalent,
    OutputEquivalent,
    Registered(Family),
}

/// Selects the retained previous value of a declared conditional dependency.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PreviousValue(usize);

impl PreviousValue {
    pub const fn dependency_ordinal(self) -> usize {
        self.0
    }
}

pub const fn previous_value(dependency_ordinal: usize) -> PreviousValue {
    PreviousValue(dependency_ordinal)
}
