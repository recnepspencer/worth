//! Portable graph touch declarations and their canonical ordering.
use std::cmp::Ordering;
use worth_foundational::facade::{AspectContract, CanonicalFieldPath};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryPortableOperationTouchScope {
    InitializeRelationField {
        schema: String,
        relation: String,
        from: String,
        to: String,
        contract: AspectContract,
        field_path: CanonicalFieldPath,
    },
    WriteRelationField {
        schema: String,
        relation: String,
        from: String,
        to: String,
        contract: AspectContract,
        field_path: CanonicalFieldPath,
    },
    CreateEntity {
        schema: String,
        entity: String,
    },
    DeleteEntity {
        schema: String,
        entity: String,
    },
    WriteField {
        schema: String,
        entity: String,
        contract: AspectContract,
        field_path: CanonicalFieldPath,
    },
    InitializeField {
        schema: String,
        entity: String,
        contract: AspectContract,
        field_path: CanonicalFieldPath,
    },
    LinkRelation {
        schema: String,
        relation: String,
        from: String,
        to: String,
    },
    UnlinkRelation {
        schema: String,
        relation: String,
        from: String,
        to: String,
    },
    RemoveAspect {
        schema: String,
        entity: String,
        contract: AspectContract,
    },
}

impl WorthQueryPortableOperationTouchScope {
    pub fn schema(&self) -> &str {
        match self {
            Self::CreateEntity { schema, .. }
            | Self::DeleteEntity { schema, .. }
            | Self::WriteField { schema, .. }
            | Self::InitializeField { schema, .. }
            | Self::LinkRelation { schema, .. }
            | Self::UnlinkRelation { schema, .. } => schema,
            Self::InitializeRelationField { schema, .. }
            | Self::WriteRelationField { schema, .. }
            | Self::RemoveAspect { schema, .. } => schema,
        }
    }

    pub(crate) fn canonical_order(left: &Self, right: &Self) -> Ordering {
        portable_touch_rank(left)
            .cmp(&portable_touch_rank(right))
            .then_with(|| left.schema().cmp(right.schema()))
            .then_with(|| match (left, right) {
                (
                    Self::CreateEntity { entity: left, .. }
                    | Self::DeleteEntity { entity: left, .. },
                    Self::CreateEntity { entity: right, .. }
                    | Self::DeleteEntity { entity: right, .. },
                ) => left.cmp(right),
                (
                    Self::WriteField {
                        entity: left_entity,
                        contract: left_contract,
                        field_path: left_field,
                        ..
                    }
                    | Self::InitializeField {
                        entity: left_entity,
                        contract: left_contract,
                        field_path: left_field,
                        ..
                    },
                    Self::WriteField {
                        entity: right_entity,
                        contract: right_contract,
                        field_path: right_field,
                        ..
                    }
                    | Self::InitializeField {
                        entity: right_entity,
                        contract: right_contract,
                        field_path: right_field,
                        ..
                    },
                ) => left_entity
                    .cmp(right_entity)
                    .then_with(|| {
                        left_contract
                            .key()
                            .as_str()
                            .cmp(right_contract.key().as_str())
                    })
                    .then_with(|| left_field.cmp(right_field)),
                (
                    Self::LinkRelation {
                        relation: left_relation,
                        from: left_from,
                        to: left_to,
                        ..
                    }
                    | Self::UnlinkRelation {
                        relation: left_relation,
                        from: left_from,
                        to: left_to,
                        ..
                    },
                    Self::LinkRelation {
                        relation: right_relation,
                        from: right_from,
                        to: right_to,
                        ..
                    }
                    | Self::UnlinkRelation {
                        relation: right_relation,
                        from: right_from,
                        to: right_to,
                        ..
                    },
                ) => left_relation
                    .cmp(right_relation)
                    .then_with(|| left_from.cmp(right_from))
                    .then_with(|| left_to.cmp(right_to)),
                (
                    Self::InitializeRelationField {
                        relation: left,
                        from: left_from,
                        to: left_to,
                        contract: left_contract,
                        field_path: left_path,
                        ..
                    },
                    Self::InitializeRelationField {
                        relation: right,
                        from: right_from,
                        to: right_to,
                        contract: right_contract,
                        field_path: right_path,
                        ..
                    },
                )
                | (
                    Self::WriteRelationField {
                        relation: left,
                        from: left_from,
                        to: left_to,
                        contract: left_contract,
                        field_path: left_path,
                        ..
                    },
                    Self::WriteRelationField {
                        relation: right,
                        from: right_from,
                        to: right_to,
                        contract: right_contract,
                        field_path: right_path,
                        ..
                    },
                ) => left
                    .cmp(right)
                    .then_with(|| left_from.cmp(right_from))
                    .then_with(|| left_to.cmp(right_to))
                    .then_with(|| left_contract.key().cmp(right_contract.key()))
                    .then_with(|| left_path.cmp(right_path)),
                (
                    Self::RemoveAspect {
                        entity: a,
                        contract: ac,
                        ..
                    },
                    Self::RemoveAspect {
                        entity: b,
                        contract: bc,
                        ..
                    },
                ) => a.cmp(b).then_with(|| ac.key().cmp(bc.key())),
                _ => Ordering::Equal,
            })
    }
}

fn portable_touch_rank(scope: &WorthQueryPortableOperationTouchScope) -> u8 {
    match scope {
        WorthQueryPortableOperationTouchScope::CreateEntity { .. } => 0,
        WorthQueryPortableOperationTouchScope::DeleteEntity { .. } => 1,
        WorthQueryPortableOperationTouchScope::WriteField { .. } => 2,
        WorthQueryPortableOperationTouchScope::LinkRelation { .. } => 3,
        WorthQueryPortableOperationTouchScope::UnlinkRelation { .. } => 4,
        WorthQueryPortableOperationTouchScope::InitializeRelationField { .. } => 5,
        WorthQueryPortableOperationTouchScope::RemoveAspect { .. } => 6,
        WorthQueryPortableOperationTouchScope::WriteRelationField { .. } => 7,
        WorthQueryPortableOperationTouchScope::InitializeField { .. } => 8,
    }
}
