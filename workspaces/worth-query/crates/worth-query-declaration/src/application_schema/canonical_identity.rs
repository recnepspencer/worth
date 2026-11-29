use worth_foundational::facade::{prepare_canonical_basis_sequence, CanonicalizationRuleVersion};

use super::canonical_basis::{
    ApplicationSchemaCanonicalBasis, ApplicationSchemaCanonicalBasisBudgetDenial,
    ApplicationSchemaCanonicalBasisWork, APPLICATION_SCHEMA_DOMAIN,
};
use super::{
    ApplicationSchemaContributionProvenance, ApplicationSchemaIdentity, ApplicationSchemaMember,
};

const RULE_VERSION: &str = "worth-query-application-schema-v20";

/// Reuses the schema's field emitter without the containing schema or aspect
/// revision. This is descriptive codec meaning, never installation authority.
pub(super) fn canonical_field_meaning(
    member: &ApplicationSchemaMember,
) -> ApplicationSchemaIdentity {
    let mut basis =
        ApplicationSchemaCanonicalBasis::with_capacity_and_limits(1, 0, u64::MAX, u64::MAX);
    member::append_member(&mut basis, 0, member);
    let (entries, _) = basis
        .into_entries()
        .expect("declared field meaning has finite source");
    let version = CanonicalizationRuleVersion::new("worth-query-field-meaning-v1")
        .expect("the field meaning rule is fixed");
    let basis = prepare_canonical_basis_sequence(version, APPLICATION_SCHEMA_DOMAIN, entries)
        .into_result()
        .expect("field meaning uses the schema's unique typed loci");
    ApplicationSchemaIdentity::from_canonical_basis(basis)
}

pub(super) fn canonical_relation_field_meaning(
    relation: &str,
    aspect: &str,
    field: &super::ApplicationRelationFieldDefinition,
) -> ApplicationSchemaIdentity {
    let mut basis =
        ApplicationSchemaCanonicalBasis::with_capacity_and_limits(1, 0, u64::MAX, u64::MAX);
    member::append_relation_field(&mut basis, "member[0]", relation, aspect, field);
    let (entries, _) = basis
        .into_entries()
        .expect("declared relation field meaning has finite source");
    let version = CanonicalizationRuleVersion::new("worth-query-relation-field-meaning-v1")
        .expect("the field rule is fixed");
    let basis = prepare_canonical_basis_sequence(version, APPLICATION_SCHEMA_DOMAIN, entries)
        .into_result()
        .expect("relation field meaning uses unique typed loci");
    ApplicationSchemaIdentity::from_canonical_basis(basis)
}

pub(super) struct ApplicationSchemaCanonicalHeader<'a> {
    pub owner: &'a str,
    pub name: &'a str,
    pub major: u32,
    pub minor: u32,
}

pub(super) fn canonical_identity(
    header: ApplicationSchemaCanonicalHeader<'_>,
    members: &[ApplicationSchemaMember],
    contributions: &[ApplicationSchemaContributionProvenance],
) -> ApplicationSchemaIdentity {
    canonical_identity_with_limits(header, members, contributions, u64::MAX, u64::MAX)
        .expect("ordinary schema construction uses an unbounded source observation")
        .0
}

pub(super) fn canonical_identity_with_limits(
    header: ApplicationSchemaCanonicalHeader<'_>,
    members: &[ApplicationSchemaMember],
    contributions: &[ApplicationSchemaContributionProvenance],
    maximum_source_bytes: u64,
    maximum_entries: u64,
) -> Result<
    (
        ApplicationSchemaIdentity,
        ApplicationSchemaCanonicalBasisWork,
    ),
    ApplicationSchemaCanonicalBasisBudgetDenial,
> {
    let schema_ordinals = SchemaMemberOrdinals::new(members);
    let contribution_entries = contribution_entry_capacity(contributions);
    let mut canonical = ApplicationSchemaCanonicalBasis::with_capacity_and_limits(
        schema_ordinals.len,
        contribution_entries,
        maximum_source_bytes,
        maximum_entries,
    );
    canonical.text("header.owner", header.owner);
    canonical.text("header.name", header.name);
    canonical.u32("header.major", header.major);
    canonical.u32("header.minor", header.minor);
    append_contributions(&mut canonical, contributions, &schema_ordinals);
    canonical.usize("member-count", schema_ordinals.len);
    let retained = members.iter().filter(|member| !is_query_table_entry(member));
    for (index, member) in retained.enumerate() {
        append_member(&mut canonical, index, member);
        if canonical.is_denied() {
            break;
        }
    }
    let version =
        CanonicalizationRuleVersion::new(RULE_VERSION).expect("the schema identity rule is valid");
    let (entries, work) = canonical.into_entries()?;
    let basis = prepare_canonical_basis_sequence(version, APPLICATION_SCHEMA_DOMAIN, entries)
        .into_result()
        .expect("schema identity loci are unique and typed");
    Ok((ApplicationSchemaIdentity::from_canonical_basis(basis), work))
}

fn contribution_entry_capacity(contributions: &[ApplicationSchemaContributionProvenance]) -> usize {
    contributions.iter().fold(1usize, |entries, contribution| {
        entries
            .saturating_add(2)
            .saturating_add(contribution.member_ordinals().len())
    })
}

fn append_contributions(
    canonical: &mut ApplicationSchemaCanonicalBasis,
    contributions: &[ApplicationSchemaContributionProvenance],
    members: &SchemaMemberOrdinals,
) {
    let mut contribution_index = 0;
    for contribution in contributions {
        let schema_members = contribution.member_ordinals().iter()
            .filter_map(|&ordinal| members.rank(ordinal));
        let count = schema_members.clone().count();
        if count == 0 && !contribution.member_ordinals().is_empty() {
            continue;
        }
        canonical.text(
            format!("contribution[{contribution_index}].identity"),
            contribution.identity().as_str(),
        );
        canonical.usize(format!("contribution[{contribution_index}].member-count"), count);
        for (member_index, ordinal) in schema_members.enumerate() {
            canonical.u32(
                format!("contribution[{contribution_index}].member[{member_index}].ordinal"),
                ordinal,
            );
        }
        contribution_index += 1;
    }
    canonical.usize("contribution-count", contribution_index);
}

struct SchemaMemberOrdinals {
    len: usize,
    query_ordinals: Vec<usize>,
}

impl SchemaMemberOrdinals {
    fn new(members: &[ApplicationSchemaMember]) -> Self {
        let query_ordinals: Vec<_> = members.iter().enumerate()
            .filter_map(|(ordinal, member)| is_query_table_entry(member).then_some(ordinal))
            .collect();
        Self { len: members.len() - query_ordinals.len(), query_ordinals }
    }

    fn rank(&self, ordinal: u32) -> Option<u32> {
        let preceding_queries = self.query_ordinals.binary_search(&(ordinal as usize)).err()?;
        Some(ordinal - preceding_queries as u32)
    }
}

fn is_query_table_entry(member: &ApplicationSchemaMember) -> bool {
    matches!(member, ApplicationSchemaMember::ApplicationQuery { .. })
}

mod member;
use member::append_member;

#[cfg(test)]
#[path = "canonical_identity_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "canonical_identity_version_tests.rs"]
mod version_tests;

#[cfg(test)]
#[path = "canonical_value_identity_tests.rs"]
mod canonical_value_tests;
