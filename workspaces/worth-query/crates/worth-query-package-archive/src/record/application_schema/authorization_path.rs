use worth_query_declaration::archive_decode_authority::ARCHIVE_DECODE;
use worth_query_declaration::facade::application_schema::{
    ApplicationAuthorizationComparison, ApplicationAuthorizationPath,
    ApplicationAuthorizationPathEffect, ApplicationAuthorizationPredicate,
    ApplicationAuthorizationTransitiveDepth, ApplicationAuthorizationTraversal,
    ApplicationAuthorizationTraversalDirection, ApplicationAuthorizationTraversalMode,
    WorthQueryPortableApplicationAuthorizationPathParts,
    WorthQueryPortableApplicationAuthorizationPredicateParts,
    WorthQueryPortableApplicationAuthorizationTraversalParts,
};

use crate::binary_encoding::BinaryEncodingSink;
use crate::binary_input::BinaryInput;
use crate::denial::{
    WorthQueryPackageArchiveDenial as Denial, WorthQueryPackageArchiveDenialKind as Kind,
};

use super::super::decode_budget::RecordDecodeAttempt;
use super::super::foundational_value;
use super::super::sequence::{decode_sequence, write_sequence};

#[path = "authorization_constraint.rs"]
mod authorization_constraint;
#[cfg(test)]
#[path = "authorization_path_tests.rs"]
mod tests;

/// Paths using only equality predicates and single-hop traversals keep legacy
/// tags 1 (allow) and 2 (deny) and their exact bytes. Paths with extended
/// comparisons or principal-field constraints use tags 3 (allow) and 4 (deny).
/// Paths with transitive or universal (`all`) traversals use tags 5 (allow) and
/// 6 (deny) and append one mode record per traversal plus extended conditions.
pub(super) fn write(
    output: &mut dyn BinaryEncodingSink,
    path: &ApplicationAuthorizationPath,
) -> Result<(), Denial> {
    let parts = path.parts();
    let extended_traversals = path.uses_extended_traversals();
    let extended_conditions = path.uses_extended_conditions();
    output.u16(effect_tag(
        parts.effect,
        extended_conditions,
        extended_traversals,
    ))?;
    output.text(&parts.principal_entity)?;
    output.text(&parts.scope_entity)?;
    write_sequence(output, &parts.traversals, |output, traversal| {
        write_traversal(output, traversal)
    })?;
    write_sequence(output, &parts.predicates, |output, predicate| {
        write_predicate(output, predicate)
    })?;
    if extended_conditions || extended_traversals {
        write_sequence(output, &parts.predicates, |output, predicate| {
            output.u16(comparison_tag(predicate.comparison()))
        })?;
        write_sequence(output, &parts.field_constraints, |output, constraint| {
            authorization_constraint::write(output, constraint)
        })?;
    }
    if extended_traversals {
        write_sequence(output, &parts.traversals, |output, traversal| {
            write_traversal_mode(output, traversal.mode())
        })?;
    }
    Ok(())
}

pub(super) fn decode(
    input: &mut BinaryInput<'_>,
    budget: &mut RecordDecodeAttempt,
) -> Result<ApplicationAuthorizationPath, Denial> {
    let (effect, extended_conditions, extended_traversals) = effect_from_tag(input.u16()?)?;
    let principal_entity = input.text()?.to_owned();
    let scope_entity = input.text()?.to_owned();
    let mut traversals = decode_sequence(input, budget, 16, |input, _| decode_traversal(input))?;
    let mut predicates = decode_sequence(input, budget, 18, |input, _| decode_predicate(input))?;
    let mut field_constraints = Vec::new();
    if extended_conditions || extended_traversals {
        let comparisons = decode_sequence(input, budget, 2, |input, _| {
            comparison_from_tag(input.u16()?)
        })?;
        if comparisons.len() != predicates.len() {
            return Err(Denial::new(Kind::UnsupportedRecordVariant));
        }
        predicates = predicates
            .into_iter()
            .zip(comparisons)
            .map(|(predicate, comparison)| {
                let mut parts = predicate.parts();
                parts.comparison = comparison;
                ApplicationAuthorizationPredicate::from_untrusted_parts(ARCHIVE_DECODE, parts)
            })
            .collect();
        field_constraints = decode_sequence(input, budget, 16, |input, _| {
            authorization_constraint::decode(input)
        })?;
    }
    if extended_traversals {
        let modes = decode_sequence(input, budget, 2, |input, _| decode_traversal_mode(input))?;
        if modes.len() != traversals.len() {
            return Err(Denial::new(Kind::UnsupportedRecordVariant));
        }
        traversals = traversals
            .into_iter()
            .zip(modes)
            .map(|(traversal, mode)| {
                let mut parts = traversal.parts();
                parts.mode = mode;
                ApplicationAuthorizationTraversal::from_untrusted_parts(ARCHIVE_DECODE, parts)
            })
            .collect();
    }
    let path = ApplicationAuthorizationPath::from_untrusted_parts(
        ARCHIVE_DECODE,
        WorthQueryPortableApplicationAuthorizationPathParts {
            effect,
            principal_entity,
            scope_entity,
            traversals,
            predicates,
            field_constraints,
        },
    );
    // One meaning, one encoding: the decoded path must select the exact tag.
    let expected_tag = effect_tag(
        path.effect(),
        path.uses_extended_conditions(),
        path.uses_extended_traversals(),
    );
    let actual_tag = effect_tag(effect, extended_conditions, extended_traversals);
    if expected_tag != actual_tag {
        return Err(Denial::new(Kind::UnsupportedRecordVariant));
    }
    Ok(path)
}

pub(super) fn write_traversal(
    output: &mut dyn BinaryEncodingSink,
    traversal: &ApplicationAuthorizationTraversal,
) -> Result<(), Denial> {
    let parts = traversal.parts();
    output.text(&parts.relation)?;
    output.text(&parts.from)?;
    output.text(&parts.to)?;
    write_direction(output, parts.direction)
}

pub(super) fn decode_traversal(
    input: &mut BinaryInput<'_>,
) -> Result<ApplicationAuthorizationTraversal, Denial> {
    Ok(ApplicationAuthorizationTraversal::from_untrusted_parts(
        ARCHIVE_DECODE,
        WorthQueryPortableApplicationAuthorizationTraversalParts {
            relation: input.text()?.to_owned(),
            from: input.text()?.to_owned(),
            to: input.text()?.to_owned(),
            direction: decode_direction(input)?,
            mode: ApplicationAuthorizationTraversalMode::Single,
        },
    ))
}

fn write_traversal_mode(
    output: &mut dyn BinaryEncodingSink,
    mode: ApplicationAuthorizationTraversalMode,
) -> Result<(), Denial> {
    match mode {
        ApplicationAuthorizationTraversalMode::Single => output.u16(1),
        ApplicationAuthorizationTraversalMode::Transitive {
            include_self: true,
            max_depth,
        } => {
            output.u16(2)?;
            output.u32(max_depth.maximum())
        }
        ApplicationAuthorizationTraversalMode::Transitive {
            include_self: false,
            max_depth,
        } => {
            output.u16(3)?;
            output.u32(max_depth.maximum())
        }
        ApplicationAuthorizationTraversalMode::All => output.u16(4),
    }
}

fn decode_traversal_mode(
    input: &mut BinaryInput<'_>,
) -> Result<ApplicationAuthorizationTraversalMode, Denial> {
    match input.u16()? {
        1 => Ok(ApplicationAuthorizationTraversalMode::Single),
        2 => {
            let max_depth = ApplicationAuthorizationTransitiveDepth::new(input.u32()?)
                .ok_or_else(|| Denial::new(Kind::UnsupportedRecordVariant))?;
            Ok(ApplicationAuthorizationTraversalMode::Transitive {
                include_self: true,
                max_depth,
            })
        }
        3 => {
            let max_depth = ApplicationAuthorizationTransitiveDepth::new(input.u32()?)
                .ok_or_else(|| Denial::new(Kind::UnsupportedRecordVariant))?;
            Ok(ApplicationAuthorizationTraversalMode::Transitive {
                include_self: false,
                max_depth,
            })
        }
        4 => Ok(ApplicationAuthorizationTraversalMode::All),
        _ => Err(Denial::new(Kind::UnsupportedRecordVariant)),
    }
}

fn write_predicate(
    output: &mut dyn BinaryEncodingSink,
    predicate: &ApplicationAuthorizationPredicate,
) -> Result<(), Denial> {
    let parts = predicate.parts();
    super::wire_vocabulary::write_usize(output, parts.traversal_ordinal)?;
    output.text(&parts.entity)?;
    output.text(&parts.aspect)?;
    output.text(&parts.field)?;
    foundational_value::write_aspect_value(output, &parts.value)
}

fn decode_predicate(
    input: &mut BinaryInput<'_>,
) -> Result<ApplicationAuthorizationPredicate, Denial> {
    Ok(ApplicationAuthorizationPredicate::from_untrusted_parts(
        ARCHIVE_DECODE,
        WorthQueryPortableApplicationAuthorizationPredicateParts {
            traversal_ordinal: super::wire_vocabulary::decode_usize(input)?,
            entity: input.text()?.to_owned(),
            aspect: input.text()?.to_owned(),
            field: input.text()?.to_owned(),
            value: foundational_value::decode_aspect_value(input)?,
            comparison: ApplicationAuthorizationComparison::Equal,
        },
    ))
}

const fn effect_tag(
    value: ApplicationAuthorizationPathEffect,
    extended_conditions: bool,
    extended_traversals: bool,
) -> u16 {
    match (value, extended_conditions, extended_traversals) {
        (ApplicationAuthorizationPathEffect::Allow, false, false) => 1,
        (ApplicationAuthorizationPathEffect::Deny, false, false) => 2,
        (ApplicationAuthorizationPathEffect::Allow, true, false) => 3,
        (ApplicationAuthorizationPathEffect::Deny, true, false) => 4,
        (ApplicationAuthorizationPathEffect::Allow, _, true) => 5,
        (ApplicationAuthorizationPathEffect::Deny, _, true) => 6,
    }
}

fn effect_from_tag(tag: u16) -> Result<(ApplicationAuthorizationPathEffect, bool, bool), Denial> {
    match tag {
        1 => Ok((ApplicationAuthorizationPathEffect::Allow, false, false)),
        2 => Ok((ApplicationAuthorizationPathEffect::Deny, false, false)),
        3 => Ok((ApplicationAuthorizationPathEffect::Allow, true, false)),
        4 => Ok((ApplicationAuthorizationPathEffect::Deny, true, false)),
        5 => Ok((ApplicationAuthorizationPathEffect::Allow, false, true)),
        6 => Ok((ApplicationAuthorizationPathEffect::Deny, false, true)),
        _ => Err(Denial::new(Kind::UnsupportedRecordVariant)),
    }
}

pub(super) const fn comparison_tag(value: ApplicationAuthorizationComparison) -> u16 {
    match value {
        ApplicationAuthorizationComparison::Equal => 1,
        ApplicationAuthorizationComparison::AtMost => 2,
        ApplicationAuthorizationComparison::AtLeast => 3,
        ApplicationAuthorizationComparison::StrictlyLess => 4,
        ApplicationAuthorizationComparison::StrictlyGreater => 5,
    }
}

pub(super) fn comparison_from_tag(tag: u16) -> Result<ApplicationAuthorizationComparison, Denial> {
    match tag {
        1 => Ok(ApplicationAuthorizationComparison::Equal),
        2 => Ok(ApplicationAuthorizationComparison::AtMost),
        3 => Ok(ApplicationAuthorizationComparison::AtLeast),
        4 => Ok(ApplicationAuthorizationComparison::StrictlyLess),
        5 => Ok(ApplicationAuthorizationComparison::StrictlyGreater),
        _ => Err(Denial::new(Kind::UnsupportedRecordVariant)),
    }
}

pub(super) fn write_direction(
    output: &mut dyn BinaryEncodingSink,
    value: ApplicationAuthorizationTraversalDirection,
) -> Result<(), Denial> {
    output.u16(direction_tag(value))
}

const fn direction_tag(value: ApplicationAuthorizationTraversalDirection) -> u16 {
    match value {
        ApplicationAuthorizationTraversalDirection::Forward => 1,
        ApplicationAuthorizationTraversalDirection::Reverse => 2,
    }
}

pub(super) fn decode_direction(
    input: &mut BinaryInput<'_>,
) -> Result<ApplicationAuthorizationTraversalDirection, Denial> {
    match input.u16()? {
        1 => Ok(ApplicationAuthorizationTraversalDirection::Forward),
        2 => Ok(ApplicationAuthorizationTraversalDirection::Reverse),
        _ => Err(Denial::new(Kind::UnsupportedRecordVariant)),
    }
}
