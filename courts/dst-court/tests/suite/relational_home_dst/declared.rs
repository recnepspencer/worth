//! The simulator's schema: cells with ordered, interval, spatial,
//! multikey and sensitive aspects, ranked documents, formulas and stages
//! whose derived results chase pointers, and alarms a schedule fires.

use std::sync::Arc;

use worth_authz::FieldPolicy;
use worth_relational::{AspectDecl, DerivedDecl, DerivedOutput, IndexDecl, Schema};
use worth_value::Value;

use super::{
    classes, int, ALARM, BOX, CELL, DOC, FIRED, FORMULA, NOTE, RESULT, SPAN, STAGE, STAGED, TAGS,
    TARGET, TEXT, UPSTREAM, VALUE,
};

fn int_in(fields: Option<Arc<[Value]>>) -> i64 {
    match fields.as_deref().and_then(<[Value]>::first) {
        Some(Value::Int(value)) => *value,
        _ => 0,
    }
}

pub(super) fn schema((low, high): (usize, usize)) -> Schema {
    let open = FieldPolicy::Open;
    classes::declare(
        Schema::builder()
            .table(CELL)
            .table(DOC)
            .table(FORMULA)
            .table(STAGE)
            .table(ALARM)
            .aspect(AspectDecl::fields(VALUE, CELL, &[open]))
            .aspect(AspectDecl::fields(SPAN, CELL, &[open; 2]))
            .aspect(AspectDecl::fields(BOX, CELL, &[open; 6]))
            .aspect(AspectDecl::fields(TAGS, CELL, &[open; 2]))
            .aspect(AspectDecl::fields(NOTE, CELL, &[FieldPolicy::Sensitive]))
            .aspect(AspectDecl::fields(TEXT, DOC, &[open]))
            .aspect(AspectDecl::fields(TARGET, FORMULA, &[open]))
            .aspect(AspectDecl::fields(RESULT, FORMULA, &[open]))
            .aspect(AspectDecl::fields(UPSTREAM, STAGE, &[open]))
            .aspect(AspectDecl::fields(STAGED, STAGE, &[open]))
            .aspect(AspectDecl::fields(FIRED, ALARM, &[open])),
    )
    .derived(DerivedDecl::tracked(RESULT, |reads, formula| {
        let result = match reads.follow(formula, TARGET, 0)? {
            Some(cell) => int_in(reads.get(cell, VALUE)?),
            None => 0,
        };
        Ok(DerivedOutput::Inline(int(result)))
    }))
    .derived(DerivedDecl::tracked(STAGED, |reads, stage| {
        let staged = match reads.follow(stage, UPSTREAM, 0)? {
            Some(formula) if reads.exists(formula)? => {
                int_in(reads.get(formula, RESULT)?) * 100 + 1
            }
            _ => -1,
        };
        Ok(DerivedOutput::Inline(int(staged)))
    }))
    .index(IndexDecl::Ordered {
        aspect: VALUE,
        field: 0,
    })
    .index(IndexDecl::Interval {
        aspect: SPAN,
        low,
        high,
    })
    .index(IndexDecl::Spatial { aspect: BOX })
    .index(IndexDecl::Multikey { aspect: TAGS })
    .index(IndexDecl::Text {
        aspect: TEXT,
        field: 0,
    })
    .build()
    .expect("the simulator schema is valid")
}
