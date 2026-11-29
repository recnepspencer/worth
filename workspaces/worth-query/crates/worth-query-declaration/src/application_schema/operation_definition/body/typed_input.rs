//! Nominal input member selectors used by authored operation bodies.

use std::{any::TypeId, marker::PhantomData};

use crate::application_query::ApplicationQueryRootPath;
use crate::application_schema::{
    fragment::RecordSelection, ApplicationIdentityScalarValueBinding,
    ApplicationOperationMarkerIdentity, ApplicationRelationRef, ApplicationStructuredValueBinding,
    OperationLinks, OperationReads, OperationUnlinks,
};

use super::{
    ApplicationOperationBodyAuthoringDenial as Denial, ApplicationOperationBodyBuilder,
    ApplicationOperationBodyCreationBuilder,
};

/// A canonical input member typed by its issuing binding, scalar and presence.
///
/// An otherwise identical binding cannot supply this selector.
/// ```compile_fail,E0308
/// use worth_query_declaration::facade::application_schema::InputMember;
/// enum Original {}
/// enum Other {}
/// fn original(_: InputMember<Original, u64>) {}
/// fn substitute(member: InputMember<Other, u64>) { original(member); }
/// ```
#[derive(Debug)]
pub struct InputMember<Binding, Value, const OPTIONAL: bool = false> {
    member: &'static str,
    marker: PhantomData<fn(Binding) -> Value>,
}
impl<B, V, const OPTIONAL: bool> Copy for InputMember<B, V, OPTIONAL> {}
impl<B, V, const OPTIONAL: bool> Clone for InputMember<B, V, OPTIONAL> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<B, V, const OPTIONAL: bool> InputMember<B, V, OPTIONAL> {
    pub const fn member(self) -> &'static str {
        self.member
    }
}
impl<B: ApplicationStructuredValueBinding, V: 'static, const OPTIONAL: bool>
    InputMember<B, V, OPTIONAL>
{
    fn checked_member(self) -> Result<&'static str, Denial> {
        let member = self.member;
        if member.is_empty() || member.trim() != member {
            return Err(Denial::InvalidInputMember);
        }

        let mut matches = B::DECLARED_INPUT_FIELDS
            .iter()
            .filter(|declared| declared.member() == member);
        let declared = matches.next().ok_or(Denial::InvalidInputMember)?;
        if declared.value_type_id() != TypeId::of::<V>()
            || declared.is_optional() != OPTIONAL
            || matches.next().is_some()
        {
            return Err(Denial::InvalidInputMember);
        }
        Ok(member)
    }
}

impl<B: ApplicationStructuredValueBinding, V> InputMember<B, V> {
    /// Declares the wire name of a required member. The field selection is
    /// checked by the compiler and is never invoked when an operation runs.
    pub const fn required(member: &'static str, _: fn(&B::Value) -> &V) -> Self {
        Self {
            member,
            marker: PhantomData,
        }
    }
}
impl<B: ApplicationStructuredValueBinding, V> InputMember<B, V, true> {
    /// Declares the wire name of an optional member with scalar type `V`.
    pub const fn optional(member: &'static str, _: fn(&B::Value) -> &Option<V>) -> Self {
        Self {
            member,
            marker: PhantomData,
        }
    }
}

/// Stable logical key of a relationship authored by an operation body.
#[derive(Clone, Copy)]
pub struct ApplicationBodyRelationKey(&'static str);
impl ApplicationBodyRelationKey {
    pub const fn new(key: &'static str) -> Self {
        Self(key)
    }
    pub(super) const fn as_str(self) -> &'static str {
        self.0
    }
}

impl<Schema, Operation, Input> ApplicationOperationBodyBuilder<Schema, Operation, Input>
where
    Operation: ApplicationOperationMarkerIdentity<Schema>,
    Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
{
    /// Requires a present scope field equal to one typed required input field.
    pub fn expect_input<Field: RecordSelection>(
        self,
        field: Field,
        input: InputMember<Operation::InputBinding, Field::Value>,
    ) -> Result<Self, Denial> {
        self.expect_member(field, input.checked_member()?)
    }

    /// Assigns a scope scalar from one typed required input field.
    pub fn assign_input<Field: RecordSelection>(
        self,
        field: Field,
        input: InputMember<Operation::InputBinding, Field::Value>,
    ) -> Result<Self, Denial> {
        self.assign_member(field, input.checked_member()?)
    }

    /// Sets an optional scope scalar from one typed required input field.
    pub fn set_typed_optional_input<Field: RecordSelection>(
        self,
        field: Field,
        input: InputMember<Operation::InputBinding, Field::Value>,
    ) -> Result<Self, Denial> {
        self.set_optional_input(field, input.checked_member()?)
    }

    /// Replaces an optional scope scalar from one typed `Option<T>` input field.
    pub fn assign_typed_optional_input<Field: RecordSelection>(
        self,
        field: Field,
        input: InputMember<Operation::InputBinding, Field::Value, true>,
    ) -> Result<Self, Denial> {
        self.assign_optional_input(field, input.checked_member()?)
    }

    pub fn expect_typed_optional_input<Field: RecordSelection>(
        self,
        field: Field,
        input: InputMember<Operation::InputBinding, Field::Value, true>,
    ) -> Result<Self, Denial> {
        self.expect_optional_input(field, input.checked_member()?)
    }

    /// Requires a present terminal field along `path` equal to one typed input field.
    pub fn expect_typed_input_from_path<Root, Selected, F>(
        self,
        path: ApplicationQueryRootPath<Schema, Root, Selected>,
        field: F,
        input: InputMember<Operation::InputBinding, F::Value>,
    ) -> Result<Self, Denial>
    where
        Root: OperationReads<Operation>,
        Selected: OperationReads<Operation>,
        F: RecordSelection<Entity = Selected>,
    {
        self.expect_input_from_path(path, field, input.checked_member()?)
    }

    /// Replaces a nullable at-most-one outgoing reference from a typed `Option<T>` input field.
    pub fn replace_relation_from_typed_input<R, Root, Selected, F>(
        self,
        relation: ApplicationRelationRef<Schema, R, Root, Selected>,
        identity: F,
        input: InputMember<Operation::InputBinding, F::Value, true>,
        key: ApplicationBodyRelationKey,
    ) -> Result<Self, Denial>
    where
        Root: OperationReads<Operation>,
        Selected: OperationReads<Operation>,
        R: OperationReads<Operation> + OperationLinks<Operation> + OperationUnlinks<Operation>,
        F: RecordSelection<Entity = Selected>,
        F::Binding: ApplicationIdentityScalarValueBinding,
    {
        self.replace_relation_from_input(relation, identity, input.checked_member()?, key.as_str())
    }

    /// Links or unlinks one exact edge from a typed required identity and a typed bool input.
    pub fn toggle_relation_from_typed_input<R, Root, Selected, F>(
        self,
        relation: ApplicationRelationRef<Schema, R, Root, Selected>,
        identity: F,
        target: InputMember<Operation::InputBinding, F::Value>,
        linked: InputMember<Operation::InputBinding, bool>,
        key: ApplicationBodyRelationKey,
    ) -> Result<Self, Denial>
    where
        Root: OperationReads<Operation>,
        Selected: OperationReads<Operation>,
        R: OperationReads<Operation> + OperationLinks<Operation> + OperationUnlinks<Operation>,
        F: RecordSelection<Entity = Selected>,
        F::Binding: ApplicationIdentityScalarValueBinding,
    {
        self.toggle_relation_from_input(
            relation,
            identity,
            target.checked_member()?,
            linked.checked_member()?,
            key.as_str(),
        )
    }
}

impl<Schema, Operation, Input, Entity>
    ApplicationOperationBodyCreationBuilder<Schema, Operation, Input, Entity>
where
    Operation: ApplicationOperationMarkerIdentity<Schema>,
    Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
{
    /// Initializes a created field from one typed required input field.
    pub fn initialize_typed_input<Selection: RecordSelection<Entity = Entity>>(
        self,
        field: Selection,
        input: InputMember<Operation::InputBinding, Selection::Value>,
    ) -> Result<Self, Denial> {
        self.initialize_input(field, input.checked_member()?)
    }

    /// Initializes an optional created field from one typed `Option<T>` input field.
    pub fn initialize_typed_optional_input<Selection: RecordSelection<Entity = Entity>>(
        self,
        field: Selection,
        input: InputMember<Operation::InputBinding, Selection::Value, true>,
    ) -> Result<Self, Denial> {
        self.initialize_optional_input(field, input.checked_member()?)
    }
}
