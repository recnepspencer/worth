//! The scope clause of `worth_query_mutation_binding!`, written with a record
//! column or a nameable selection type.
//!
//! `scope Row::COL.field, value read,` scopes by a record column exactly as
//! `#[derive(WorthQueryAction)]`'s `scope = Row::COL.field` does, and
//! `scope Row::COL.field, principal,` scopes by the principal's own column.
//! Each lowers to the selection-type spelling (`scope Selected, field F,
//! value read,` or `scope Selected, principal_field F,`), whose selection type
//! is the record's generated column selector, so both produce one binding.
//! The record is named by its type in scope, as `worth_query_principal_binding!`
//! takes its principal column.

/// Lowers one mutation scope clause for `operation`.
///
/// `@selected` yields the selection type, `@binding` the scope binding type,
/// `@field` the selected column, and `@intent [Binding, Input, Schema,
/// [intent]]` the intent's scope implementation.
#[doc(hidden)]
#[macro_export]
macro_rules! __worth_query_mutation_scope {
    (@intent [$($arguments:tt)*] $Row:ident :: COL . $field:ident, value $value:path $(,)?) => {
        $crate::__worth_query_binding_context!(
            @mutation_intent $($arguments)*; field $Row::COL.$field, value $value
        );
    };
    (@intent [$($arguments:tt)*] $Row:ident :: COL . $field:ident, principal $(,)?) => {
        $crate::__worth_query_binding_context!(
            @mutation_intent $($arguments)*; principal_field $Row::COL.$field
        );
    };
    (@$operation:ident [$($arguments:tt)*]
        $Row:ident :: COL . $field:ident, value $value:path $(,)?
    ) => {
        $crate::__worth_query_mutation_scope!(@$operation [$($arguments)*]
            $crate::__worth_query_mutation_scope!(@column $Row, $field),
            field $Row::COL.$field, value $value,
        )
    };
    (@$operation:ident [$($arguments:tt)*]
        $Row:ident :: COL . $field:ident, principal $(,)?
    ) => {
        $crate::__worth_query_mutation_scope!(@$operation [$($arguments)*]
            $crate::__worth_query_mutation_scope!(@column $Row, $field),
            principal_field $Row::COL.$field,
        )
    };
    (@column $Row:ident, $field:ident) => {
        <$Row as $crate::facade::application_schema::fragment::RecordColumnMember<
            { $crate::facade::application_schema::fragment::column_member(::core::stringify!($field)) },
        >>::Selector
    };
    (@selected [] $Selected:ty, $($scope:tt)*) => { $Selected };
    (@binding [] $Selected:ty, $($scope:tt)*) => {
        $crate::__worth_query_binding_context!(@mutation_scope [$Selected] $($scope)*)
    };
    (@field [] $Selected:ty, $($scope:tt)*) => {
        $crate::__worth_query_binding_context!(@scope_field $($scope)*)
    };
    (@intent [$($arguments:tt)*] $Selected:ty, $($scope:tt)*) => {
        $crate::__worth_query_binding_context!(@mutation_intent $($arguments)*; $($scope)*);
    };
}
