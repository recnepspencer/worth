//! Pure Foundation/Native schema values, no runtime or request construction.
use super::*;
pub(super) fn text(value: &str) -> AspectValue {
    AspectValue::String(InternedString::Raw(value.into()))
}
pub(super) fn key(value: &str) -> AspectKey {
    AspectKey::new(value).unwrap()
}
pub(super) fn field(value: &str) -> FieldKey {
    FieldKey::new(value).unwrap()
}
pub(super) fn plan(wide: bool) -> LoweredAspectContractPlan {
    let scalar = AspectContract::scalar(
        key("z.scalar"),
        AspectIdentity(1),
        AspectContractRevision(1),
        ScalarAspectType::String,
    );
    let mut shape = aspects()
        .struct_fields()
        .optional("title", ScalarAspectType::String)
        .optional("status", ScalarAspectType::String);
    if wide {
        for i in 0..128 {
            shape = shape.optional(
                format!("unused-{i}-{}", "wide".repeat(32)),
                ScalarAspectType::String,
            );
        }
    }
    let structure = AspectContract::struct_aspect(
        key("a.struct"),
        AspectIdentity(2),
        AspectContractRevision(1),
        shape.finish().unwrap(),
    );
    LoweredAspectContractPlan {
        kind_id: KindId(1),
        plan_revision: AspectContractPlanRevision(1),
        exclusion_groups: Vec::new(),
        executable_bindings: smallvec::smallvec![
            LoweredAspectContractBinding {
                contract: scalar,
                target: AspectBinding::EntityField {
                    field: field("value")
                }
            },
            LoweredAspectContractBinding {
                contract: structure,
                target: AspectBinding::EntityField {
                    field: field("summary")
                }
            },
        ],
    }
}
pub(super) fn target() -> RecordAspectPatchTarget {
    RecordAspectPatchTarget::EntityCreation { kind_id: KindId(1) }
}
pub(super) fn fields() -> AspectFieldPatch {
    AspectFieldPatch::new(BTreeMap::from([
        (
            AspectFieldLocator::new(
                LocatorAuthority::Authoritative,
                key("z.scalar"),
                CanonicalFieldPath::single(field("value")),
            ),
            text("old scalar"),
        ),
        (
            planned_single_field_locator(key("z.scalar"), field("value")),
            text("winner scalar"),
        ),
        (
            planned_single_field_locator(key("a.struct"), field("status")),
            text("open"),
        ),
        (
            planned_single_field_locator(key("a.struct"), field("title")),
            text("before"),
        ),
        (
            AspectFieldLocator::new(
                LocatorAuthority::ReceiptBearing,
                key("a.struct"),
                CanonicalFieldPath::single(field("title")),
            ),
            text("winner title"),
        ),
    ]))
}

pub(super) fn copy_footprint_inputs() -> (
    AspectFieldPatch,
    LoweredAspectContractPlan,
    AspectFieldPatch,
) {
    let mut spare = String::with_capacity(64 * 1024);
    spare.push_str("ok");
    let source = AspectFieldPatch::new(BTreeMap::from([
        (
            AspectFieldLocator::new(
                LocatorAuthority::Authoritative,
                key("z.scalar"),
                CanonicalFieldPath::single(field("value")),
            ),
            text(&"discarded".repeat(8192)),
        ),
        (
            planned_single_field_locator(key("z.scalar"), field("value")),
            AspectValue::String(InternedString::Raw(spare)),
        ),
    ]));
    let mut plan = plan(false);
    let mut spare_key = String::with_capacity(64 * 1024);
    spare_key.push_str("z.scalar");
    plan.executable_bindings[0].contract = AspectContract::scalar(
        AspectKey::new(spare_key).unwrap(),
        AspectIdentity(1),
        AspectContractRevision(1),
        ScalarAspectType::String,
    );
    // c65d042399/6df49ed086 share the immutable declaration. Its retained
    // spare backing is owned; the source text/vector spare capacity is not copied.
    let AspectShape::Struct(shape) = plan.executable_bindings[1].contract.shape() else {
        panic!("actual struct plan")
    };
    let mut declarations = Vec::with_capacity(1024);
    declarations.extend(shape.fields().iter().cloned());
    plan.executable_bindings[1].contract = AspectContract::struct_aspect(
        key("a.struct"),
        AspectIdentity(2),
        AspectContractRevision(1),
        StructAspectShape::new(declarations).unwrap(),
    );
    let AspectShape::Struct(actual_shape) = plan.executable_bindings[1].contract.shape() else {
        panic!("the constructed contract preserves struct meaning")
    };
    assert!(
        actual_shape.owned_retained_bytes() > 4096,
        "the actual constructed shape must retain spare declaration capacity"
    );
    let struct_fields = AspectFieldPatch::from_locator(
        planned_single_field_locator(key("a.struct"), field("title")),
        text("ok"),
    );
    (source, plan, struct_fields)
}
