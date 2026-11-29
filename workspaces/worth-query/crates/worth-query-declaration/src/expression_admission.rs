//! Shared declaration admission over Foundational's expression compiler.
use crate::archive_decode_authority::ArchiveDecodeAuthority;
use worth_foundational::expression_api::{
    expressions, AdmittedExpression, ExpressionDenial, ExpressionDraft, ExpressionFunctionCatalog,
    ExpressionProfile, ExpressionSchema, ExpressionType,
};

pub(crate) const PROFILE: ExpressionProfile = ExpressionProfile::interactive();

pub(crate) fn parse(source: &str) -> Result<ExpressionDraft, ExpressionDenial> {
    expressions().reading_within(PROFILE).parse(source)
}

pub(crate) fn decode_draft(
    _: ArchiveDecodeAuthority,
    bytes: &[u8],
) -> Result<ExpressionDraft, ExpressionDenial> {
    expressions().reading_within(PROFILE).decode(bytes)
}

pub(crate) fn admit_draft(
    draft: &ExpressionDraft,
    schema: &ExpressionSchema,
    result_type: &ExpressionType,
) -> Result<AdmittedExpression, ExpressionDenial> {
    let catalog = ExpressionFunctionCatalog::builder(schema, PROFILE).build();
    draft.admit_as(schema, &catalog, PROFILE, result_type)
}

pub(crate) fn reads(expression: &AdmittedExpression, name: &str) -> bool {
    expression.slots().any(|(slot, _)| slot == name)
}

pub(crate) fn require_used_operands<'a, Denial>(
    mut names: impl Iterator<Item = &'a str>,
    mut reads: impl FnMut(&str) -> bool,
    unused_operand: Denial,
) -> Result<(), Denial> {
    if names.all(|name| reads(name)) {
        Ok(())
    } else {
        Err(unused_operand)
    }
}
