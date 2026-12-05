use std::collections::BTreeSet;

use crate::application_query::{
    ApplicationQueryAuthorizationRequirement, ApplicationQueryDisclosurePosture,
    ApplicationQueryDisclosureSelector,
};
use crate::application_resource::{
    ApplicationResourceAction, ApplicationResourceDisclosureFacet, AsyncResourcePolicies,
    ResourceCancellationDisposition, ResourceRetryBackoff, ResourceRevalidationPolicy,
    ResourceStaleAfterPolicy,
};

use super::{
    ApplicationResourceDefinitionDenial as Denial, WorthQueryPortableApplicationResourceParts,
};

pub(super) fn validate(parts: &WorthQueryPortableApplicationResourceParts) -> Result<(), Denial> {
    if !name_is_valid(&parts.name)
        || !parts.resource_type.is_valid()
        || !parts.provider_role.is_valid()
    {
        return Err(Denial::InvalidIdentity);
    }
    if parts
        .access
        .canonical_fields()
        .iter()
        .any(|(_, value)| value.is_empty())
    {
        return Err(Denial::InvalidAccess);
    }
    if [&parts.input, &parts.result, &parts.failure]
        .into_iter()
        .any(|value| !value.has_supported_profile())
    {
        return Err(Denial::UnsupportedValueProfile);
    }
    validate_temporal_policies(&parts.policies)?;
    if !parts.limits.is_valid() {
        return Err(Denial::InvalidLimits);
    }
    for action in ApplicationResourceAction::ALL {
        if matches!(
            parts.authorization.requirement(action),
            ApplicationQueryAuthorizationRequirement::RowAbility { .. },
        ) {
            return Err(Denial::InvalidAuthorization);
        }
        if let ApplicationQueryAuthorizationRequirement::Ability {
            ability,
            scope_entity,
        } = parts.authorization.requirement(action)
            && (!name_is_valid(ability) || scope_entity != &parts.access.parts().scope_entity)
        {
            return Err(Denial::InvalidAuthorization);
        }
    }
    validate_disclosure(parts)
}

fn validate_disclosure(parts: &WorthQueryPortableApplicationResourceParts) -> Result<(), Denial> {
    let contract = &parts.disclosure;
    if contract.classification().trim().is_empty() {
        return Err(Denial::InvalidDisclosure);
    }
    match contract.posture() {
        ApplicationQueryDisclosurePosture::Public
            if contract.rules().is_empty()
                && contract.capability_name().is_none()
                && contract.capability_type().is_none() =>
        {
            return Ok(())
        }
        ApplicationQueryDisclosurePosture::Governed
            if contract.capability_name().is_some_and(name_is_valid)
                && contract
                    .capability_identity()
                    .is_some_and(|identity| identity.is_valid()) => {}
        _ => return Err(Denial::InvalidDisclosure),
    }
    let mut seen = BTreeSet::new();
    for rule in contract.rules() {
        let ApplicationQueryDisclosureSelector::Resource(meaning) = rule.selector() else {
            return Err(Denial::InvalidDisclosure);
        };
        if meaning.resource_identity() != parts.resource_type
            || meaning
                .facet()
                .required_influences()
                .iter()
                .any(|influence| !rule.influence().permits(*influence))
            || !seen.insert(meaning.facet())
        {
            return Err(Denial::InvalidDisclosure);
        }
    }
    if seen.len() != ApplicationResourceDisclosureFacet::ALL.len() {
        return Err(Denial::InvalidDisclosure);
    }
    Ok(())
}

fn name_is_valid(value: &str) -> bool {
    worth_foundational_identities::facade::is_valid_identifier_text(value)
}

fn validate_temporal_policies(policies: &AsyncResourcePolicies) -> Result<(), Denial> {
    let retry = policies.retry;
    let cancellation = policies.cancellation;
    let stale_revalidation = matches!(
        policies.revalidation,
        ResourceRevalidationPolicy::ExplicitOrStaleAfterFulfilled
            | ResourceRevalidationPolicy::ExplicitOrStaleAfterFulfilledOrActiveHandleForced
    );
    if (stale_revalidation && policies.stale_after == ResourceStaleAfterPolicy::Disabled)
        || (retry.backoff == ResourceRetryBackoff::Disabled
            && (retry.maximum_attempts.get() > 1 || retry.deterministic_jitter.is_some()))
        || (cancellation.disposition == ResourceCancellationDisposition::RuntimeDenialOnly
            && cancellation.grace_period.is_some())
    {
        return Err(Denial::InvalidTemporalPolicy);
    }
    validate_backoff(retry.backoff)
}

fn validate_backoff(backoff: ResourceRetryBackoff) -> Result<(), Denial> {
    match backoff {
        ResourceRetryBackoff::ExponentialBackoff { multiplier, .. } if multiplier < 2 => {
            Err(Denial::InvalidTemporalPolicy)
        }
        ResourceRetryBackoff::CappedExponentialBackoff {
            initial_delay,
            multiplier,
            max_delay,
        } if multiplier < 2 || max_delay < initial_delay => Err(Denial::InvalidTemporalPolicy),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use worth_foundational::resource_policy::ResourcePolicyDuration;

    #[test]
    fn capped_backoff_requires_a_cap_at_or_above_its_initial_delay() {
        let duration =
            |ns| ResourcePolicyDuration::try_from(core::time::Duration::from_nanos(ns)).unwrap();
        let backoff = |max_delay, multiplier| ResourceRetryBackoff::CappedExponentialBackoff {
            initial_delay: duration(2),
            multiplier,
            max_delay: duration(max_delay),
        };
        assert_eq!(
            validate_backoff(backoff(1, 2)),
            Err(Denial::InvalidTemporalPolicy)
        );
        assert_eq!(
            validate_backoff(backoff(2, 1)),
            Err(Denial::InvalidTemporalPolicy)
        );
        assert_eq!(validate_backoff(backoff(2, 2)), Ok(()));
        assert_eq!(validate_backoff(backoff(3, 2)), Ok(()));
    }
}
