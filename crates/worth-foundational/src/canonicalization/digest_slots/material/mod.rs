mod algorithm;
#[cfg(test)]
mod borrowed_tests;
mod domain_tokens;
mod input_id;
mod scalar_view;
mod sequence;
#[cfg(test)]
mod sha256_hash;
mod sink;
mod token_writer;
mod value;
mod writer;

pub(crate) use sequence::basis_sequence_material;
pub use sink::{
    CanonicalMaterialByteCount, CanonicalMaterialLengthOverflow, CanonicalMaterialSink,
};
#[cfg(test)]
use value::value_material;
pub(crate) use value::{aspect_value_material, struct_value_material};
pub use value::{
    write_aspect_value_identity_material, write_struct_aspect_value_identity_material,
};

pub(super) use input_id::digest_input_id;
#[cfg(test)]
pub(super) use sha256_hash::sha256_digest;

// Versioned independently of the semantic source rule version. Buffered
// material consumers cross this grammar boundary without a hash slot.
pub(super) const CANONICAL_MATERIAL_VERSION: &str = "2";

use algorithm::append_algorithm_material;
use sequence::{append_bundle_material, append_sequence_parts};
use token_writer::append_token;

use super::algorithm::CanonicalDigestAlgorithmMetadata;
use super::evidence::CanonicalDigestInputEvidence;
use super::resource_admission::CanonicalResourceAdmission;
#[cfg(test)]
use writer::CanonicalEncodedMaterial;
use writer::{CanonicalMaterialResult, CanonicalMaterialWriter};

pub(super) fn stream_canonical_digest(
    algorithm: &CanonicalDigestAlgorithmMetadata,
    evidence: &CanonicalDigestInputEvidence,
    maximum_encoded_bytes: Option<usize>,
    admission: Option<&mut CanonicalResourceAdmission<'_>>,
) -> CanonicalMaterialResult<writer::CanonicalHashedMaterial> {
    let mut material = match admission {
        Some(admission) => CanonicalMaterialWriter::admitted(
            maximum_encoded_bytes.unwrap_or(usize::MAX),
            admission,
        ),
        None => match maximum_encoded_bytes {
            Some(maximum) => CanonicalMaterialWriter::bounded(maximum),
            None => CanonicalMaterialWriter::owned(),
        },
    }
    .into_streaming();
    append_algorithm_material(&mut material, algorithm)?;
    append_input_evidence_material(&mut material, evidence)?;
    material.finish_digest()
}

#[cfg(test)]
pub(super) fn canonical_digest_material(
    algorithm: &CanonicalDigestAlgorithmMetadata,
    evidence: &CanonicalDigestInputEvidence,
    maximum_encoded_bytes: Option<usize>,
    admission: Option<&mut CanonicalResourceAdmission<'_>>,
) -> CanonicalMaterialResult<CanonicalEncodedMaterial> {
    let mut material = match (maximum_encoded_bytes, admission) {
        (Some(maximum), Some(admission)) => CanonicalMaterialWriter::admitted(maximum, admission),
        (Some(maximum), None) => CanonicalMaterialWriter::bounded(maximum),
        (None, None) => CanonicalMaterialWriter::owned(),
        (None, Some(_)) => unreachable!("explicit admission supplies its declared budget"),
    };
    append_algorithm_material(&mut material, algorithm)?;
    append_input_evidence_material(&mut material, evidence)?;
    Ok(material.finish())
}

fn append_input_evidence_material(
    material: &mut CanonicalMaterialWriter,
    evidence: &CanonicalDigestInputEvidence,
) -> CanonicalMaterialResult {
    match evidence {
        CanonicalDigestInputEvidence::SingleSequence(sequence) => {
            append_single_sequence_material(
                material,
                sequence.version(),
                sequence.domain(),
                sequence.entries(),
            )?;
        }
        CanonicalDigestInputEvidence::DomainBundle(bundle) => {
            append_token(material, "input", "domain-bundle")?;
            append_bundle_material(material, bundle)?;
        }
        CanonicalDigestInputEvidence::ExportBundle(bundle) => {
            append_token(material, "input", "export-bundle")?;
            append_bundle_material(material, bundle)?;
        }
    }
    Ok(())
}

pub(super) fn stream_canonical_sequence_digest(
    algorithm: &CanonicalDigestAlgorithmMetadata,
    sequence: &crate::canonicalization::CanonicalBasisSequence,
    maximum_encoded_bytes: usize,
) -> CanonicalMaterialResult<writer::CanonicalHashedMaterial> {
    let mut material = CanonicalMaterialWriter::bounded(maximum_encoded_bytes).into_streaming();
    append_algorithm_material(&mut material, algorithm)?;
    append_single_sequence_material(
        &mut material,
        sequence.version(),
        sequence.domain(),
        sequence.entries(),
    )?;
    material.finish_digest()
}

fn append_single_sequence_material(
    material: &mut CanonicalMaterialWriter,
    version: &crate::canonicalization::CanonicalizationRuleVersion,
    domain: crate::canonicalization::CanonicalBasisDomain,
    entries: &[crate::canonicalization::CanonicalBasisEntry],
) -> CanonicalMaterialResult {
    append_token(material, "input", "single")?;
    append_sequence_parts(material, version, domain, entries)
}
