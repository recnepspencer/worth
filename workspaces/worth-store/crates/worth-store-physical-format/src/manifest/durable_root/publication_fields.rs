use super::*;

pub(super) type DecodedPublicationFields = (
    Option<IndexedThroughBlobPublication>,
    Option<DerivedFamilyRootDirectoryBinding>,
    Option<PersistedRecordIdentity>,
);

/// The blob publication, derived-family directory and quarantine fields of
/// the one root manifest payload.
pub(super) fn decode(payload: &[u8]) -> Result<DecodedPublicationFields, RootManifestDenial> {
    if !(MINIMUM_ROOT_PAYLOAD_BYTES..=MAXIMUM_ROOT_PAYLOAD_BYTES).contains(&payload.len()) {
        return Err(RootManifestDenial::MalformedPrefix);
    }
    if payload[402..408] != [0; 6] || payload[497..504] != [0; 7] {
        return Err(RootManifestDenial::ReservedFieldNonZero);
    }
    let latest = match payload[401] {
        0 if payload[336..400] == [0; 64] => None,
        1 => Some(
            super::super::derived_family_directory::decode_publication(&payload[336..400])
                .ok_or(RootManifestDenial::InvalidRecordIdentity)?,
        ),
        _ => return Err(RootManifestDenial::MalformedPrefix),
    };
    let directory = match payload[400] {
        0 if payload[408..496] == [0; 88] => None,
        1 => Some(
            super::super::derived_family_directory::decode_root_binding(&payload[408..496])
                .ok_or(RootManifestDenial::InvalidRecordIdentity)?,
        ),
        _ => return Err(RootManifestDenial::MalformedPrefix),
    };
    let quarantine = match payload[496] {
        0 if payload[504..528] == [0; 24] => None,
        1 => Some(
            decode_identity(&payload[504..528]).ok_or(RootManifestDenial::InvalidRecordIdentity)?,
        ),
        _ => return Err(RootManifestDenial::MalformedPrefix),
    };
    Ok((latest, directory, quarantine))
}
