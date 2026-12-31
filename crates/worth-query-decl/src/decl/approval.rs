//! Shared approval rules for actions and branch policies.

use worth_authz::{AbilityId, Bypass, QuorumExpr, RuleId};
use worth_id::ScopeKey;

use crate::decl::EntityDecl;
use crate::decl::WorthEntity;
use crate::field::FieldType;
use crate::names::name_digest;
use crate::row::FieldRef;

/// When an approval rule applies.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ApprovalTrigger {
    /// Every action execution or merge that lands changes.
    Always,
    /// A merge changing any row of this entity, exactly as declared: a
    /// same-named twin shares its table, never its declaration.
    TouchedEntity(EntityDecl),
    /// A merge changing any row placed in this disclosure scope.
    TouchedScope(ScopeKey),
    /// A merge changing this openly disclosed field of an entity's rows:
    /// the entity's exact declaration and the field's declared position.
    TouchedOpenField { entity: EntityDecl, field: u16 },
}

impl ApprovalTrigger {
    /// A merge changing any row of `E`.
    pub const fn entity<E: WorthEntity>() -> Self {
        Self::TouchedEntity(E::ENTITY)
    }

    /// A merge changing field `field` of any row of `E`, which must be
    /// disclosed whenever its row is.
    pub const fn field<E: WorthEntity, T: FieldType, const I: u16>(
        field: FieldRef<E, T, I>,
    ) -> Self {
        Self::TouchedOpenField {
            entity: E::ENTITY,
            field: field.position(),
        }
    }
}

/// One approval rule: when it applies, and the quorum it then demands.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ApprovalRule {
    name: &'static str,
    trigger: ApprovalTrigger,
    quorum: QuorumExpr,
    bypass: Bypass,
}

impl ApprovalRule {
    pub const fn new(name: &'static str, trigger: ApprovalTrigger, quorum: QuorumExpr) -> Self {
        Self {
            name,
            trigger,
            quorum,
            bypass: Bypass::Never,
        }
    }

    /// A principal with this branch ability may bypass an unmet quorum.
    /// The commit records the bypassed rule.
    pub const fn bypassable_by(self, ability: AbilityId) -> Self {
        Self {
            bypass: Bypass::By(ability),
            ..self
        }
    }

    pub const fn name(&self) -> &'static str {
        self.name
    }

    pub const fn id(&self) -> RuleId {
        RuleId::new(name_digest(self.name))
    }

    pub const fn trigger(&self) -> ApprovalTrigger {
        self.trigger
    }

    pub const fn quorum(&self) -> QuorumExpr {
        self.quorum
    }

    pub const fn bypass(&self) -> Bypass {
        self.bypass
    }
}
