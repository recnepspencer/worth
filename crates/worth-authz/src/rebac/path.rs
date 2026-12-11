//! Declarative, bounded multi-hop path rules: a row's entity grants or
//! withholds rights to whoever a fixed chain of relation hops leads to.
//!
//! A rule starts at the row's entity and follows each [`Hop`] in order, out
//! along a relation or back against it, keeping only the entities the hop's
//! optional [`HopPredicate`] admits. It matches when the last hop reaches
//! one of the audience's subjects. Its [`PathEffect`] then allows or denies
//! rights on the row; a matching deny dominates every allow, so a four-eyes
//! rule ("the initiator of a payment may not approve it") holds against any
//! grant, inherited allow or other path rule.

use std::cmp::Ordering;

use worth_value::Value;

use crate::facts::{compare_values, FieldRef, PurposeId, RelationKind, Rights};

/// Which way a hop follows a relation.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum HopDirection {
    /// From an entity to the entities it points at.
    Out,
    /// From an entity to the entities that point at it.
    In,
}

/// How a hop predicate compares a field with its operand.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Comparison {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    /// Text that begins with the operand's text, compared byte by byte:
    /// every text begins with the empty text.
    StartsWith,
}

impl Comparison {
    /// Whether `stored` compares with `operand` as this comparison asks.
    /// Values of different kinds, and sealed secrets, never do.
    pub fn holds(self, stored: &Value, operand: &Value) -> bool {
        if stored.kind() != operand.kind() || matches!(stored, Value::Secret(_)) {
            return false;
        }
        if let (Self::StartsWith, Value::Text(stored), Value::Text(prefix)) =
            (self, stored, operand)
        {
            return stored.starts_with(&**prefix);
        }
        let ordering = compare_values(stored, operand);
        match self {
            Self::Eq => ordering == Ordering::Equal,
            Self::Ne => ordering != Ordering::Equal,
            Self::Lt => ordering == Ordering::Less,
            Self::Le => ordering != Ordering::Greater,
            Self::Gt => ordering == Ordering::Greater,
            Self::Ge => ordering != Ordering::Less,
            // Only text has a prefix.
            Self::StartsWith => false,
        }
    }
}

/// A condition on the entity one hop reaches: its `field`, compared with
/// `operand`. An absent field, or one of another kind than the operand, does
/// not satisfy it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HopPredicate {
    field: FieldRef,
    comparison: Comparison,
    operand: Value,
}

impl HopPredicate {
    pub fn new(field: FieldRef, comparison: Comparison, operand: Value) -> Self {
        Self {
            field,
            comparison,
            operand,
        }
    }

    pub fn field(&self) -> FieldRef {
        self.field
    }

    /// Whether `stored` satisfies the predicate.
    pub(crate) fn admits(&self, stored: Option<&Value>) -> bool {
        stored.is_some_and(|stored| self.comparison.holds(stored, &self.operand))
    }
}

/// One step of a path rule.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Hop {
    relation: RelationKind,
    direction: HopDirection,
    predicate: Option<HopPredicate>,
}

impl Hop {
    /// Out along `relation`.
    pub fn out(relation: RelationKind) -> Self {
        Self {
            relation,
            direction: HopDirection::Out,
            predicate: None,
        }
    }

    /// Back against `relation`: to the entities pointing through it.
    pub fn back(relation: RelationKind) -> Self {
        Self {
            relation,
            direction: HopDirection::In,
            predicate: None,
        }
    }

    /// Keeps only the reached entities `predicate` admits.
    #[must_use]
    pub fn when(mut self, predicate: HopPredicate) -> Self {
        self.predicate = Some(predicate);
        self
    }

    pub fn relation(&self) -> RelationKind {
        self.relation
    }

    pub fn direction(&self) -> HopDirection {
        self.direction
    }

    pub fn predicate(&self) -> Option<&HopPredicate> {
        self.predicate.as_ref()
    }
}

/// What a matching path rule does to the row's rights.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum PathEffect {
    Allow(Rights),
    /// Withholds the rights whatever else allows them.
    Deny(Rights),
}

/// A bounded chain of hops from a row's entity to the audience, and what
/// reaching it does.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PathRule {
    hops: Vec<Hop>,
    effect: PathEffect,
    purpose: Option<PurposeId>,
}

impl PathRule {
    /// A rule allowing `rights` once its hops reach the audience.
    pub fn allow(rights: Rights) -> Self {
        Self::with_effect(PathEffect::Allow(rights))
    }

    /// A rule denying `rights` once its hops reach the audience.
    pub fn deny(rights: Rights) -> Self {
        Self::with_effect(PathEffect::Deny(rights))
    }

    fn with_effect(effect: PathEffect) -> Self {
        Self {
            hops: Vec::new(),
            effect,
            purpose: None,
        }
    }

    /// Then follows `hop`.
    #[must_use]
    pub fn hop(mut self, hop: Hop) -> Self {
        self.hops.push(hop);
        self
    }

    /// An allow rule applies only to an audience acting for `purpose`; a
    /// deny rule binds every audience, since the purpose is the caller's
    /// own declaration.
    #[must_use]
    pub fn for_purpose(mut self, purpose: PurposeId) -> Self {
        self.purpose = Some(purpose);
        self
    }

    pub fn hops(&self) -> &[Hop] {
        &self.hops
    }

    pub fn effect(&self) -> PathEffect {
        self.effect
    }

    pub fn purpose(&self) -> Option<PurposeId> {
        self.purpose
    }
}
