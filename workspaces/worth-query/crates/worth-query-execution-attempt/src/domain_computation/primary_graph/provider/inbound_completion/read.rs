//! Decoding of Query's canonical Relational completion row.

use worth_foundational::facade::{
    AspectFieldLocator, AspectValue, BoundaryProtocolIdentity, BoundaryProtocolVersion,
    InternedString,
};
use worth_relational::facade::{
    history::{CommitId, RelationalCommitReceipt},
    runtime::RelationalRuntime,
};

use crate::domain_computation::application_aftermath::ExternalEffectCorrelationIdentity;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryInboundCompletionReadDenial {
    SourceRead(super::super::WorthQueryCommittedDispatchOutboxReadDenial),
    ReadRequest(worth_relational::facade::transactions::RelationalExecutionDenialCause),
    AmbiguousCorrelation,
    Malformed,
    CommitUnavailable,
    ReconstructionWorkExhausted,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryCanonicalCompletionRow {
    pub correlation: ExternalEffectCorrelationIdentity,
    pub family: String,
    pub operation: String,
    pub completion_operation: Option<String>,
    pub audience: String,
    pub source: String,
    pub expires_at: Option<u64>,
    pub key_epoch: Option<u64>,
    pub message_identity: Option<[u8; 32]>,
    pub protocol_identity: BoundaryProtocolIdentity,
    pub protocol_version: BoundaryProtocolVersion,
    pub signed_meaning_digest: Option<[u8; 32]>,
    pub provenance: WorthQueryCompletionProvenance,
    pub payload: Vec<u8>,
    pub original_entity: String,
    pub original_commit: RelationalCommitReceipt,
    pub original_incarnation_ordinal: u64,
    pub completion_commit: RelationalCommitReceipt,
}

const COMPLETION_FIELDS: usize = 21;

pub(super) fn decode_completion_row(
    runtime: &RelationalRuntime,
    values: &[AspectValue],
    completed: RelationalCommitReceipt,
) -> Result<WorthQueryCanonicalCompletionRow, WorthQueryInboundCompletionReadDenial> {
    decode_completion_values(values, completed, |commit| {
        runtime.history().immutable_commit_receipt(commit)
    })
}

fn decode_completion_values(
    values: &[AspectValue],
    completed: RelationalCommitReceipt,
    original_receipt: impl FnOnce(CommitId) -> Option<RelationalCommitReceipt>,
) -> Result<WorthQueryCanonicalCompletionRow, WorthQueryInboundCompletionReadDenial> {
    use WorthQueryInboundCompletionReadDenial as Denial;
    let values: &[AspectValue; COMPLETION_FIELDS] =
        values.try_into().map_err(|_| Denial::Malformed)?;
    let original_id = number(&values[12])?;
    let original = original_receipt(CommitId(original_id)).ok_or(Denial::CommitUnavailable)?;
    if original.branch_id.0 != raw_string(&values[13])? {
        return Err(Denial::Malformed);
    }
    let row_correlation = digest(&values[0])?;
    let version = u32::try_from(number(&values[9])?).map_err(|_| Denial::Malformed)?;
    let (provenance, expires_at, key_epoch, message_identity, signed_meaning_digest) =
        decode_provenance_fields(values)?;
    let marker = raw_string(&values[16])?;
    let completion_operation = raw_string(&values[20])?;
    let completion_operation = (!completion_operation.is_empty()).then_some(completion_operation);
    if completion_operation.is_some()
        && !matches!(
            provenance,
            WorthQueryCompletionProvenance::AuthenticatedInbound
        )
    {
        return Err(Denial::Malformed);
    }
    if !matches!(
        (&provenance, marker.as_str()),
        (
            WorthQueryCompletionProvenance::AuthenticatedInbound,
            "consumed-completed"
        ) | (
            WorthQueryCompletionProvenance::InstalledTransportCompletion { .. },
            "installed-transport-completed"
        )
    ) {
        return Err(Denial::Malformed);
    }
    Ok(WorthQueryCanonicalCompletionRow {
        correlation: row_correlation,
        family: raw_string(&values[1])?,
        operation: raw_string(&values[2])?,
        completion_operation,
        audience: raw_string(&values[3])?,
        source: raw_string(&values[4])?,
        expires_at,
        key_epoch,
        message_identity,
        protocol_identity: BoundaryProtocolIdentity::parse(raw_string(&values[8])?)
            .map_err(|_| Denial::Malformed)?,
        protocol_version: BoundaryProtocolVersion::try_new(version)
            .map_err(|_| Denial::Malformed)?,
        signed_meaning_digest,
        provenance,
        payload: decode_hex(&raw_string(&values[11])?)?,
        original_entity: raw_string(&values[14])?,
        original_commit: original,
        original_incarnation_ordinal: number(&values[15])?,
        completion_commit: completed,
    })
}

type DecodedProvenance = (
    WorthQueryCompletionProvenance,
    Option<u64>,
    Option<u64>,
    Option<[u8; 32]>,
    Option<[u8; 32]>,
);

fn decode_provenance_fields(
    values: &[AspectValue; COMPLETION_FIELDS],
) -> Result<DecodedProvenance, WorthQueryInboundCompletionReadDenial> {
    use WorthQueryInboundCompletionReadDenial as Denial;
    match raw_string(&values[17])?.as_str() {
        "authenticated-inbound" => {
            if !raw_string(&values[18])?.is_empty() || !raw_string(&values[19])?.is_empty() {
                return Err(Denial::Malformed);
            }
            Ok((
                WorthQueryCompletionProvenance::AuthenticatedInbound,
                Some(number(&values[5])?),
                Some(number(&values[6])?),
                Some(digest_bytes(&values[7])?),
                Some(digest_bytes(&values[10])?),
            ))
        }
        "installed-transport-completion" => {
            if number(&values[5])? != 0
                || number(&values[6])? != 0
                || !raw_string(&values[7])?.is_empty()
                || !raw_string(&values[10])?.is_empty()
            {
                return Err(Denial::Malformed);
            }
            Ok((
                WorthQueryCompletionProvenance::InstalledTransportCompletion {
                    attempt_identity: digest_bytes(&values[18])?,
                    observation_identity: digest_bytes(&values[19])?,
                },
                None,
                None,
                None,
                None,
            ))
        }
        _ => Err(Denial::Malformed),
    }
}

pub(super) fn field(
    locator: &AspectFieldLocator,
) -> Result<worth_foundational::facade::FieldKey, WorthQueryInboundCompletionReadDenial> {
    locator
        .field_path()
        .fields()
        .first()
        .cloned()
        .ok_or(WorthQueryInboundCompletionReadDenial::Malformed)
}

fn raw_string(value: &AspectValue) -> Result<String, WorthQueryInboundCompletionReadDenial> {
    match value {
        AspectValue::String(InternedString::Stored(value)) => {
            let value = value.as_string();
            Ok(value.clone())
        }
        AspectValue::String(InternedString::Raw(value)) => Ok(value.clone()),
        _ => Err(WorthQueryInboundCompletionReadDenial::Malformed),
    }
}

fn number(value: &AspectValue) -> Result<u64, WorthQueryInboundCompletionReadDenial> {
    match value {
        AspectValue::UInt64(value) => Ok(*value),
        _ => Err(WorthQueryInboundCompletionReadDenial::Malformed),
    }
}

fn digest(
    value: &AspectValue,
) -> Result<ExternalEffectCorrelationIdentity, WorthQueryInboundCompletionReadDenial> {
    let bytes = digest_bytes(value)?;
    Ok(ExternalEffectCorrelationIdentity::from_digest(
        worth_foundational::facade::CanonicalDigestId::new(bytes),
    ))
}

fn digest_bytes(value: &AspectValue) -> Result<[u8; 32], WorthQueryInboundCompletionReadDenial> {
    decode_hex(&raw_string(value)?)?
        .try_into()
        .map_err(|_| WorthQueryInboundCompletionReadDenial::Malformed)
}

fn decode_hex(value: &str) -> Result<Vec<u8>, WorthQueryInboundCompletionReadDenial> {
    use WorthQueryInboundCompletionReadDenial as Denial;
    if !value.len().is_multiple_of(2) || !value.is_ascii() {
        return Err(Denial::Malformed);
    }
    value
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            u8::from_str_radix(
                std::str::from_utf8(pair).map_err(|_| Denial::Malformed)?,
                16,
            )
            .map_err(|_| Denial::Malformed)
        })
        .collect()
}

pub(super) fn completion_locators(
    layout: &crate::domain_computation::primary_graph::schema_layout::WorthQueryInboundCompletionLayout,
) -> [&AspectFieldLocator; COMPLETION_FIELDS] {
    [
        &layout.correlation,
        &layout.family,
        &layout.operation,
        &layout.audience,
        &layout.source,
        &layout.expires_at,
        &layout.key_epoch,
        &layout.message,
        &layout.protocol,
        &layout.version,
        &layout.meaning_digest,
        &layout.payload,
        &layout.original_commit,
        &layout.original_branch,
        &layout.original_entity,
        &layout.original_incarnation,
        &layout.terminal,
        &layout.provenance_kind,
        &layout.transport_attempt,
        &layout.transport_observation,
        &layout.completion_operation,
    ]
}

#[cfg(test)]
mod provenance_tests {
    use super::super::hex;
    use super::*;

    fn text(value: &str) -> AspectValue {
        AspectValue::String(InternedString::from(value.to_owned()))
    }

    #[test]
    fn completion_operation_is_optional_and_only_authentic_inbound_may_carry_one() {
        let original = RelationalCommitReceipt {
            commit_id: CommitId(17),
            version_id: worth_relational::facade::identity::VersionId(17),
            branch_id: worth_relational::facade::history::BranchId("main".to_owned()),
            parents: worth_relational::facade::history::ReceiptParents::empty(),
        };
        let completed = RelationalCommitReceipt {
            commit_id: CommitId(18),
            ..original.clone()
        };
        let decode = |values: &[AspectValue]| {
            decode_completion_values(values, completed.clone(), |id| {
                (id == original.commit_id).then(|| original.clone())
            })
        };
        let mut values = std::array::from_fn::<_, COMPLETION_FIELDS, _>(|_| text(""));
        let digest = text(&hex(&[0x31; 32]));
        values[0] = digest.clone();
        values[5] = AspectValue::UInt64(160);
        values[6] = AspectValue::UInt64(1);
        values[7] = digest.clone();
        values[8] = text("worth.query.test.inbound");
        values[9] = AspectValue::UInt64(1);
        values[10] = digest.clone();
        values[12] = AspectValue::UInt64(17);
        values[13] = text("main");
        values[15] = AspectValue::UInt64(1);
        values[16] = text("consumed-completed");
        values[17] = text("authenticated-inbound");
        assert_eq!(decode(&values).unwrap().completion_operation, None);
        values[20] = text("ApplyInbound");
        assert_eq!(
            decode(&values).unwrap().completion_operation.as_deref(),
            Some("ApplyInbound")
        );

        values[5] = AspectValue::UInt64(0);
        values[6] = AspectValue::UInt64(0);
        values[7] = text("");
        values[10] = text("");
        values[16] = text("installed-transport-completed");
        values[17] = text("installed-transport-completion");
        values[18] = digest.clone();
        values[19] = digest;
        assert_eq!(
            decode(&values),
            Err(WorthQueryInboundCompletionReadDenial::Malformed)
        );
        values[20] = text("");
        assert!(decode(&values).is_ok());
    }

    #[test]
    fn transport_row_cannot_claim_a_signed_message_or_key_epoch() {
        let mut values = std::array::from_fn(|_| text(""));
        values[5] = AspectValue::UInt64(0);
        values[6] = AspectValue::UInt64(0);
        values[17] = text("installed-transport-completion");
        values[18] = text(&hex(&[0x31; 32]));
        values[19] = text(&hex(&[0x41; 32]));
        assert!(matches!(
            decode_provenance_fields(&values),
            Ok((
                WorthQueryCompletionProvenance::InstalledTransportCompletion { .. },
                None,
                None,
                None,
                None
            ))
        ));
        values[7] = text(&hex(&[0x51; 32]));
        assert_eq!(
            decode_provenance_fields(&values),
            Err(WorthQueryInboundCompletionReadDenial::Malformed)
        );
        values[7] = text("");
        values[6] = AspectValue::UInt64(1);
        assert_eq!(
            decode_provenance_fields(&values),
            Err(WorthQueryInboundCompletionReadDenial::Malformed)
        );
        values[6] = AspectValue::UInt64(0);
        values[10] = text(&hex(&[0x61; 32]));
        assert_eq!(
            decode_provenance_fields(&values),
            Err(WorthQueryInboundCompletionReadDenial::Malformed)
        );
    }
}

use crate::domain_computation::primary_graph::provider::completion_provenance::WorthQueryCompletionProvenance;
