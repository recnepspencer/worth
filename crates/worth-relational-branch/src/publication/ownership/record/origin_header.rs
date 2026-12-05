//! Scalar publication meaning and references to its immutable member commitments.
use super::*;
use crate::branch::basis_descriptor::RelationalBranchBasisDescriptor;
use crate::history::data::canonical_commit_envelope::required_output_origin::CanonicalOutputPublication;
use crate::history::data::RelationalCommitReceipt;
use std::borrow::Cow;
use worth_foundational_identities::facade::CanonicalDigestId;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OriginHeader<'a> {
    inputs: Cow<'a, [RequiredOutputPublicationMeaning]>,
    pub commit: Cow<'a, RelationalCommitReceipt>,
    basis: Cow<'a, RelationalBranchBasisDescriptor>,
    producer: Cow<'a, str>,
    source_scope_owned: bool,
    dependency_identity: CanonicalDigestId,
    pub meaning: Cow<'a, RequiredOutputPublicationMeaning>,
    publication: Cow<'a, CanonicalOutputPublication>,
    birth: CommitId,
    birth_producer: Cow<'a, str>,
    birth_dependency: CanonicalDigestId,
}

impl<'a> OriginHeader<'a> {
    pub fn from_origin(origin: &'a CanonicalRequiredOutputOrigin) -> Self {
        Self {
            inputs: Cow::Borrowed(&origin.inputs),
            commit: Cow::Borrowed(&origin.commit),
            basis: Cow::Borrowed(&origin.basis),
            producer: Cow::Borrowed(&origin.producer),
            source_scope_owned: origin.source_scope_owned,
            dependency_identity: origin.dependency_identity,
            meaning: Cow::Borrowed(&origin.meaning),
            publication: Cow::Borrowed(&origin.publication),
            birth: origin.birth,
            birth_producer: Cow::Borrowed(&origin.birth_producer),
            birth_dependency: origin.birth_dependency,
        }
    }

    pub fn resolve(
        self,
        entries: super::origin_entries::OriginEntries,
    ) -> CanonicalRequiredOutputOrigin {
        let outputs = entries.members.iter().map(|member| member.id).collect();
        CanonicalRequiredOutputOrigin {
            inputs: self.inputs.into_owned(),
            _input_memory: None,
            commit: self.commit.into_owned(),
            basis: self.basis.into_owned(),
            producer: self.producer.into_owned(),
            source_scope_owned: self.source_scope_owned,
            dependency_identity: self.dependency_identity,
            outputs,
            relations: entries.relations,
            meaning: self.meaning.into_owned(),
            publication: self.publication.into_owned(),
            birth: self.birth,
            birth_producer: self.birth_producer.into_owned(),
            birth_dependency: self.birth_dependency,
            members: entries.members,
            issuer: None,
            _funding: None,
            _cascade_memory: None,
        }
    }
}
