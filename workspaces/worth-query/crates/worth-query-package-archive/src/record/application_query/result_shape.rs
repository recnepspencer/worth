use worth_query_declaration::archive_decode_authority::ARCHIVE_DECODE;
use worth_query_declaration::facade::application_query::{
    ApplicationQueryPredicate, ApplicationQueryRelationPredicate, ApplicationQueryResultField,
    ApplicationQueryResultRelation, ApplicationQueryResultShape,
    ApplicationQueryResultTraversalDirection, WorthQueryPortableApplicationQueryResultFieldParts,
    WorthQueryPortableApplicationQueryResultRelationParts,
    WorthQueryPortableApplicationQueryResultShapeParts,
};

use crate::binary_encoding::BinaryEncodingSink;
use crate::binary_input::BinaryInput;
use crate::denial::{
    WorthQueryPackageArchiveDenial as Denial, WorthQueryPackageArchiveDenialKind as Kind,
};

use crate::record::application_schema::wire_vocabulary::{decode_optional, write_optional};
use crate::record::application_schema::wire_vocabulary::{
    decode_type_identity, write_type_identity,
};
use crate::record::decode_budget::RecordDecodeAttempt;
use crate::record::foundational_aspect;
use crate::record::sequence::{decode_sequence, write_sequence};

pub(super) fn write(
    output: &mut dyn BinaryEncodingSink,
    shape: &ApplicationQueryResultShape,
) -> Result<(), Denial> {
    write_type_identity(output, &shape.query_identity())?;
    output.text(shape.root_entity())?;
    write_type_identity(output, &shape.result_identity())?;
    write_sequence(output, shape.fields(), write_field)?;
    write_sequence(output, shape.relations(), write_relation)
}

pub(super) fn decode_at_depth(
    input: &mut BinaryInput<'_>,
    budget: &mut RecordDecodeAttempt,
    depth: u32,
) -> Result<ApplicationQueryResultShape, Denial> {
    budget.require_nesting_depth(depth)?;
    let query_type = decode_type_identity(input)?;
    let root_entity = input.text()?.to_owned();
    let result_type = decode_type_identity(input)?;
    let fields = decode_sequence(input, budget, 24, |input, _| decode_field(input))?;
    let relations = decode_sequence(input, budget, 24, |input, budget| {
        decode_relation(input, budget, depth)
    })?;
    Ok(ApplicationQueryResultShape::from_untrusted_parts(
        ARCHIVE_DECODE,
        WorthQueryPortableApplicationQueryResultShapeParts {
            query_type,
            root_entity,
            result_type,
            fields,
            relations,
        },
    ))
}

fn write_field(
    output: &mut dyn BinaryEncodingSink,
    field: &ApplicationQueryResultField,
) -> Result<(), Denial> {
    write_type_identity(output, &field.query_identity())?;
    write_type_identity(output, &field.slot_identity())?;
    output.text(field.entity())?;
    output.text(field.aspect())?;
    output.text(field.field())?;
    output.text(field.output_name())?;
    foundational_aspect::write_scalar_type(output, field.scalar_family())?;
    output.text(field.value_type())?;
    if field.is_relation_field() {
        if field.presence() != worth_query_declaration::facade::application_query::ApplicationQueryResultFieldPresence::Required {
            return Err(Denial::new(Kind::InvalidRecordShape));
        }
        output.u16(4)
    } else {
        super::field_presence::write(output, field.presence())
    }
}

fn decode_field(input: &mut BinaryInput<'_>) -> Result<ApplicationQueryResultField, Denial> {
    use worth_query_declaration::facade::application_query::ApplicationQueryResultFieldPresence as Presence;
    let query_type = decode_type_identity(input)?;
    let slot_type = decode_type_identity(input)?;
    let entity = input.text()?.to_owned();
    let aspect = input.text()?.to_owned();
    let field = input.text()?.to_owned();
    let output_name = input.text()?.to_owned();
    let scalar_family = foundational_aspect::decode_scalar_type(input)?;
    let value_type = decode_type_identity(input)?;
    let (presence, relation_field) = match input.u16()? {
        1 => (Presence::Required, false),
        2 => (Presence::Optional, false),
        3 => (Presence::OptionalAspect, false),
        4 => (Presence::Required, true),
        _ => return Err(Denial::new(Kind::UnsupportedRecordVariant)),
    };
    Ok(ApplicationQueryResultField::from_untrusted_parts(
        ARCHIVE_DECODE,
        WorthQueryPortableApplicationQueryResultFieldParts {
            query_type, slot_type, entity, aspect, field, output_name, scalar_family,
            value_type, presence, relation_field,
        },
    ))
}

fn write_relation(
    output: &mut dyn BinaryEncodingSink,
    relation: &ApplicationQueryResultRelation,
) -> Result<(), Denial> {
    write_type_identity(output, &relation.query_identity())?;
    write_type_identity(output, &relation.slot_identity())?;
    output.text(relation.relation())?;
    output.text(relation.from())?;
    output.text(relation.to())?;
    write_traversal_direction(output, relation.direction())?;
    output.text(relation.output_name())?;
    super::controls::write_cardinality(output, relation.cardinality())?;
    write_optional(output, relation.predicate(), write_relation_predicate)?;
    write(output, relation.nested_shape())
}

fn write_relation_predicate(
    output: &mut dyn BinaryEncodingSink,
    predicate: &ApplicationQueryRelationPredicate,
) -> Result<(), Denial> {
    match predicate {
        ApplicationQueryRelationPredicate::EqualParameter(equal) => {
            let parameter = equal
                .parameter()
                .ok_or_else(|| Denial::new(Kind::InvalidRecordShape))?;
            output.u8(1)?;
            let (entity, aspect, field) = equal.field();
            output.text(entity)?;
            output.text(aspect)?;
            output.text(field)?;
            output.text(parameter)?;
            foundational_aspect::write_scalar_type(output, equal.scalar_family())
        }
        ApplicationQueryRelationPredicate::FieldAbsent {
            entity,
            aspect,
            field,
            scalar_family,
        } => {
            output.u8(2)?;
            output.text(entity)?;
            output.text(aspect)?;
            output.text(field)?;
            foundational_aspect::write_scalar_type(output, *scalar_family)
        }
        ApplicationQueryRelationPredicate::EntityEqualParameter { entity, parameter } => {
            output.u8(3)?;
            output.text(entity)?;
            output.text(parameter)
        }
    }
}

fn decode_relation_predicate(
    input: &mut BinaryInput<'_>,
) -> Result<ApplicationQueryRelationPredicate, Denial> {
    let operator = input.u8()?;
    if operator == 3 {
        return Ok(ApplicationQueryRelationPredicate::EntityEqualParameter {
            entity: input.text()?.to_owned(),
            parameter: input.text()?.to_owned(),
        });
    }
    if !matches!(operator, 1 | 2) {
        return Err(Denial::new(Kind::UnsupportedRecordVariant));
    }
    let entity = input.text()?.to_owned();
    let aspect = input.text()?.to_owned();
    let field = input.text()?.to_owned();
    if operator == 1 {
        Ok(ApplicationQueryRelationPredicate::EqualParameter(
            ApplicationQueryPredicate::from_untrusted_fields(
                ARCHIVE_DECODE,
                entity,
                aspect,
                field,
                input.text()?.to_owned(),
                foundational_aspect::decode_scalar_type(input)?,
            ),
        ))
    } else {
        Ok(ApplicationQueryRelationPredicate::FieldAbsent {
            entity,
            aspect,
            field,
            scalar_family: foundational_aspect::decode_scalar_type(input)?,
        })
    }
}

fn decode_relation(
    input: &mut BinaryInput<'_>,
    budget: &mut RecordDecodeAttempt,
    parent_depth: u32,
) -> Result<ApplicationQueryResultRelation, Denial> {
    let query_type = decode_type_identity(input)?;
    let slot_type = decode_type_identity(input)?;
    let relation = input.text()?.to_owned();
    let from = input.text()?.to_owned();
    let to = input.text()?.to_owned();
    let direction = decode_traversal_direction(input)?;
    let output_name = input.text()?.to_owned();
    let cardinality = super::controls::decode_cardinality(input)?;
    let predicate = decode_optional(input, decode_relation_predicate)?;
    let nested_depth = parent_depth
        .checked_add(1)
        .ok_or_else(|| Denial::new(Kind::NestingDepthBudgetExceeded))?;
    let nested_shape = decode_at_depth(input, budget, nested_depth)?;
    Ok(ApplicationQueryResultRelation::from_untrusted_parts(
        ARCHIVE_DECODE,
        WorthQueryPortableApplicationQueryResultRelationParts {
            query_type,
            slot_type,
            relation,
            from,
            to,
            direction,
            output_name,
            cardinality,
            predicate,
            nested_shape,
        },
    ))
}

pub(super) fn require_nesting_depth(
    shape: &ApplicationQueryResultShape,
    maximum_depth: u32,
) -> Result<(), Denial> {
    require_nesting_depth_at(shape, maximum_depth, 1)
}

fn require_nesting_depth_at(
    shape: &ApplicationQueryResultShape,
    maximum_depth: u32,
    depth: u32,
) -> Result<(), Denial> {
    if depth > maximum_depth {
        return Err(Denial::new(Kind::NestingDepthBudgetExceeded));
    }
    let nested_depth = depth
        .checked_add(1)
        .ok_or_else(|| Denial::new(Kind::NestingDepthBudgetExceeded))?;
    for relation in shape.relations() {
        require_nesting_depth_at(relation.nested_shape(), maximum_depth, nested_depth)?;
    }
    Ok(())
}

pub(in crate::record) fn write_traversal_direction(
    output: &mut dyn BinaryEncodingSink,
    value: ApplicationQueryResultTraversalDirection,
) -> Result<(), Denial> {
    output.u16(match value {
        ApplicationQueryResultTraversalDirection::Forward => 1,
        ApplicationQueryResultTraversalDirection::Reverse => 2,
    })
}
pub(in crate::record) fn decode_traversal_direction(
    input: &mut BinaryInput<'_>,
) -> Result<ApplicationQueryResultTraversalDirection, Denial> {
    match input.u16()? {
        1 => Ok(ApplicationQueryResultTraversalDirection::Forward),
        2 => Ok(ApplicationQueryResultTraversalDirection::Reverse),
        _ => Err(Denial::new(Kind::UnsupportedRecordVariant)),
    }
}

#[cfg(test)]
mod tests;
