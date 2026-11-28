use super::super::{
    query_binding_reference,
    wire_vocabulary::{decode_type_identity, write_type_identity},
};
use super::resource_value;
use crate::denial::{
    WorthQueryPackageArchiveDenial as Denial, WorthQueryPackageArchiveDenialKind as Kind,
};
use crate::record::{application_query, decode_budget::RecordDecodeAttempt};
use crate::{binary_encoding::BinaryEncodingSink, binary_input::BinaryInput};
use core::{num::NonZeroU32, time::Duration};
use worth_query_declaration::archive_decode_authority::ARCHIVE_DECODE;
use worth_query_declaration::facade::application_resource::{
    ApplicationResourceAction, ApplicationResourceAuthorization,
    ApplicationResourceFixedDelayRetry, ApplicationResourceLimits, AsyncResourcePolicies,
    ErasedApplicationResourceDefinition, WorthQueryPortableApplicationResourceParts,
};

pub(super) const FIXED_DELAY_TAG: u16 = 39;
pub(super) const POLICY_BUNDLE_TAG: u16 = 60;

pub(super) fn tag(definition: &ErasedApplicationResourceDefinition) -> u16 {
    if definition
        .parts()
        .policies
        .fixed_delay_archive_profile()
        .is_some()
    {
        FIXED_DELAY_TAG
    } else {
        POLICY_BUNDLE_TAG
    }
}

pub(super) fn require_encoding_contract(
    definition: &ErasedApplicationResourceDefinition,
) -> Result<(), Denial> {
    definition
        .validate()
        .map_err(|_| Denial::new(Kind::InvalidRecordShape))
}

pub(super) fn write(
    output: &mut dyn BinaryEncodingSink,
    definition: &ErasedApplicationResourceDefinition,
) -> Result<(), Denial> {
    let parts = definition.parts();
    output.text(&parts.name)?;
    write_type_identity(output, &parts.resource_type)?;
    write_type_identity(output, &parts.provider_role)?;
    query_binding_reference::write(output, &parts.access)?;
    for value in [&parts.input, &parts.result, &parts.failure] {
        resource_value::write(output, value)?;
    }
    if let Some((maximum_attempts, delay_ms, timeout_ms)) =
        parts.policies.fixed_delay_archive_profile()
    {
        output.u32(maximum_attempts)?;
        output.u64(delay_ms)?;
        output.u64(timeout_ms)?;
    } else {
        output.text(&encode_policies(&parts.policies)?)?;
    }
    output.u32(parts.limits.maximum_live)?;
    output.u32(parts.limits.maximum_retained_results)?;
    output.u32(parts.limits.ingress_slots_per_request)?;
    output.u64(parts.limits.maximum_input_bytes)?;
    output.u64(parts.limits.maximum_frame_bytes)?;
    for action in ApplicationResourceAction::ALL {
        application_query::controls::write_authorization(
            output,
            parts.authorization.requirement(action),
        )?;
    }
    application_query::disclosure::write(output, &parts.disclosure)
}

pub(super) fn decode(
    tag: u16,
    input: &mut BinaryInput<'_>,
    budget: &mut RecordDecodeAttempt,
) -> Result<ErasedApplicationResourceDefinition, Denial> {
    let name = input.text()?.to_owned();
    let resource_type = decode_type_identity(input)?;
    let provider_role = decode_type_identity(input)?;
    let access = query_binding_reference::decode(input)?;
    let input_binding = resource_value::decode(input)?;
    let result = resource_value::decode(input)?;
    let failure = resource_value::decode(input)?;
    let policies = if tag == FIXED_DELAY_TAG {
        let retry = ApplicationResourceFixedDelayRetry {
            maximum_attempts: NonZeroU32::new(input.u32()?)
                .ok_or_else(|| Denial::new(Kind::InvalidRecordShape))?,
            delay: Duration::from_millis(input.u64()?),
        };
        retry
            .request_response_policies(Duration::from_millis(input.u64()?))
            .map_err(|_| Denial::new(Kind::InvalidRecordShape))?
    } else {
        decode_policies(input.text()?)?
    };
    let limits = ApplicationResourceLimits {
        maximum_live: input.u32()?,
        maximum_retained_results: input.u32()?,
        ingress_slots_per_request: input.u32()?,
        maximum_input_bytes: input.u64()?,
        maximum_frame_bytes: input.u64()?,
    };
    let authorization = ApplicationResourceAuthorization::from_untrusted_requirements(
        ARCHIVE_DECODE,
        [
            application_query::controls::decode_authorization(input)?,
            application_query::controls::decode_authorization(input)?,
            application_query::controls::decode_authorization(input)?,
            application_query::controls::decode_authorization(input)?,
        ],
    );
    let disclosure = application_query::disclosure::decode(input, budget)?;
    let definition = ErasedApplicationResourceDefinition::from_untrusted_parts(
        ARCHIVE_DECODE,
        WorthQueryPortableApplicationResourceParts {
            name,
            resource_type,
            provider_role,
            access,
            input: input_binding,
            result,
            failure,
            policies,
            limits,
            authorization,
            disclosure,
        },
    );
    definition
        .validate()
        .map_err(|_| Denial::new(Kind::InvalidRecordShape))?;
    Ok(definition)
}

fn encode_policies(policies: &AsyncResourcePolicies) -> Result<String, Denial> {
    serde_json::to_string(policies).map_err(|_| Denial::new(Kind::InvalidRecordShape))
}

fn decode_policies(text: &str) -> Result<AsyncResourcePolicies, Denial> {
    // All variants contain fixed-size data and short, fixed field names.
    if text.len() > 2048 {
        return Err(Denial::new(Kind::InvalidRecordShape));
    }
    let policies: AsyncResourcePolicies =
        serde_json::from_str(text).map_err(|_| Denial::new(Kind::InvalidRecordShape))?;
    if policies.fixed_delay_archive_profile().is_some() || encode_policies(&policies)? != text {
        return Err(Denial::new(Kind::InvalidRecordShape));
    }
    Ok(policies)
}
