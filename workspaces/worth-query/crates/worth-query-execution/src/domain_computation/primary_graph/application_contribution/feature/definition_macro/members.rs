//! Member accumulation for `worth_query_application_program!`.
//!
//! The header is `[vis Definition [names] [declared generics] [where] Schema,
//! Feature, Runtime, schema body]`. Members accumulate, in this order, into
//! actions (schema and output roots), handler fields, body bindings, required
//! pairs, bound queries, readings, managed indexes, invariants, action-reference aliases
//! and the feature spec, then lower through
//! `__worth_query_complete_feature_lowering!` to the same public traits a
//! hand-written feature implements.

#[doc(hidden)]
#[macro_export]
macro_rules! __worth_query_complete_feature {
    (@where $generics:tt [$($tail:tt)*] [$($where:tt)*] { $($block:tt)* }) => {
        $crate::__worth_query_complete_feature!(@where_block $generics [$($where)*] [$($tail)*]
            $($block)*);
    };
    (@where $generics:tt $tail:tt [$($where:tt)*] $next:tt $($rest:tt)+) => {
        $crate::__worth_query_complete_feature!(@where $generics $tail [$($where)* $next] $($rest)+);
    };
    (@where_block [$vis:vis $Definition:ident $names:tt $declared:tt] $where:tt
        [$Schema:ty, $Feature:ty, $Runtime:ident] $($block:tt)*
    ) => {
        $crate::__worth_query_complete_feature!(@block
            [$vis $Definition $names $declared $where $Schema, $Feature, $Runtime] $($block)*);
    };
    (@block [$($head:tt)*] schema: |$schema:ident| $body:block; $($members:tt)*) => {
        $crate::__worth_query_complete_feature!(@members [$($head)*, $schema $body]
            [] [] [] [] [] [] [] [] [] []; $($members)*
        );
    };
    (@block [$($head:tt)*] $($members:tt)*) => {
        $crate::__worth_query_complete_feature!(@members
            [$($head)*, __worth_query_schema { __worth_query_schema }]
            [] [] [] [] [] [] [] [] [] []; $($members)*
        );
    };
    (@members $head:tt [$($actions:tt)*] [$($handlers:tt)*] $bodies:tt $roles:tt $queries:tt $readings:tt
        $indexes:tt $invariants:tt [$($aliases:tt)*] [$($spec:tt)*];
        action $field:ident($Binding:ty, $Delivery:ty, $Handler:ty) $(as $Alias:ident $(<$($AliasGen:ident),* $(,)?>)?)? {
            operation: $operation:expr; $($clauses:tt)*
        }; $($rest:tt)*
    ) => {
        $crate::__worth_query_complete_feature!(@members $head
            [$($actions)* ($Binding, $Delivery, [declare $operation])]
            [$($handlers)* ($field, $Binding, $Handler)] $bodies $roles $queries $readings $indexes $invariants
            [$($aliases)* $(($Alias, [$($($AliasGen),*)?], $Binding, $Delivery))?]
            [$($spec)* action($Binding, $Delivery) { $($clauses)* };]; $($rest)*
        );
    };
    (@members $head:tt [$($actions:tt)*] [$($handlers:tt)*] $bodies:tt $roles:tt $queries:tt $readings:tt
        $indexes:tt $invariants:tt [$($aliases:tt)*] [$($spec:tt)*];
        action $field:ident($Binding:ty, $Delivery:ty, $Handler:ty) $(as $Alias:ident $(<$($AliasGen:ident),* $(,)?>)?)? {
            $($clauses:tt)*
        }; $($rest:tt)*
    ) => {
        $crate::__worth_query_complete_feature!(@members $head
            [$($actions)* ($Binding, $Delivery, [declare_pure])]
            [$($handlers)* ($field, $Binding, $Handler)] $bodies $roles $queries $readings $indexes $invariants
            [$($aliases)* $(($Alias, [$($($AliasGen),*)?], $Binding, $Delivery))?]
            [$($spec)* action($Binding, $Delivery) { $($clauses)* };]; $($rest)*
        );
    };
    (@members $head:tt [$($actions:tt)*] [$($handlers:tt)*] $bodies:tt $roles:tt $queries:tt $readings:tt
        $indexes:tt $invariants:tt [$($aliases:tt)*] [$($spec:tt)*];
        action_ref $field:ident($Binding:ty, $Delivery:ty, $Handler:ty) $(as $Alias:ident $(<$($AliasGen:ident),* $(,)?>)?)? {
            $($clauses:tt)*
        }; $($rest:tt)*
    ) => {
        $crate::__worth_query_complete_feature!(@members $head
            [$($actions)* ($Binding, $Delivery, [owned])]
            [$($handlers)* ($field, $Binding, $Handler)] $bodies $roles $queries $readings $indexes $invariants
            [$($aliases)* $(($Alias, [$($($AliasGen),*)?], $Binding, $Delivery))?]
            [$($spec)* action($Binding, $Delivery) { $($clauses)* };]; $($rest)*
        );
    };
    (@members $head:tt [$($actions:tt)*] $handlers:tt [$($bodies:tt)*] $roles:tt $queries:tt $readings:tt
        $indexes:tt $invariants:tt [$($aliases:tt)*] [$($spec:tt)*];
        body_action($Binding:ty, $Delivery:ty) $(as $Alias:ident $(<$($AliasGen:ident),* $(,)?>)?)? {
            operation: $operation:expr; $($clauses:tt)*
        }; $($rest:tt)*
    ) => {
        $crate::__worth_query_complete_feature!(@members $head
            [$($actions)* ($Binding, $Delivery, [declare_body $operation])]
            $handlers [$($bodies)* ($Binding)] $roles $queries $readings $indexes $invariants
            [$($aliases)* $(($Alias, [$($($AliasGen),*)?], $Binding, $Delivery))?]
            [$($spec)* action($Binding, $Delivery) { $($clauses)* };]; $($rest)*
        );
    };
    (@members $head:tt [$($actions:tt)*] $handlers:tt [$($bodies:tt)*] $roles:tt $queries:tt $readings:tt
        $indexes:tt $invariants:tt [$($aliases:tt)*] [$($spec:tt)*];
        body_action_ref($Binding:ty, $Delivery:ty) $(as $Alias:ident $(<$($AliasGen:ident),* $(,)?>)?)? {
            $($clauses:tt)*
        }; $($rest:tt)*
    ) => {
        $crate::__worth_query_complete_feature!(@members $head
            [$($actions)* ($Binding, $Delivery, [owned])]
            $handlers [$($bodies)* ($Binding)] $roles $queries $readings $indexes $invariants
            [$($aliases)* $(($Alias, [$($($AliasGen),*)?], $Binding, $Delivery))?]
            [$($spec)* action($Binding, $Delivery) { $($clauses)* };]; $($rest)*
        );
    };
    (@members $head:tt $actions:tt $handlers:tt $bodies:tt $roles:tt [$($queries:tt)*] $readings:tt $indexes:tt
        $invariants:tt $aliases:tt $spec:tt;
        query($QueryBinding:ty) { definition: $definition:expr; }; $($rest:tt)*
    ) => {
        $crate::__worth_query_complete_feature!(@members $head $actions $handlers $bodies $roles
            [$($queries)* ($QueryBinding, $definition)] $readings $indexes $invariants $aliases $spec; $($rest)*
        );
    };
    (@members $head:tt $actions:tt $handlers:tt $bodies:tt $roles:tt $queries:tt
        [$($readings:tt)*] $indexes:tt $invariants:tt $aliases:tt $spec:tt;
        reading($Reading:ty) { value: $value:expr; }; $($rest:tt)*
    ) => {
        $crate::__worth_query_complete_feature!(@members $head $actions $handlers $bodies $roles
            $queries [$($readings)* ($Reading, $value, declare)] $indexes $invariants $aliases $spec;
            $($rest)*
        );
    };
    (@members $head:tt $actions:tt $handlers:tt $bodies:tt $roles:tt $queries:tt
        [$($readings:tt)*] $indexes:tt $invariants:tt $aliases:tt $spec:tt;
        reading_ref($Reading:ty) { value: $value:expr; }; $($rest:tt)*
    ) => {
        $crate::__worth_query_complete_feature!(@members $head $actions $handlers $bodies $roles
            $queries [$($readings)* ($Reading, $value, owned)] $indexes $invariants $aliases $spec;
            $($rest)*
        );
    };
    (@members $head:tt $actions:tt $handlers:tt $bodies:tt $roles:tt $queries:tt $readings:tt [$($indexes:tt)*]
        $invariants:tt $aliases:tt $spec:tt;
        managed_indexes: [$($Index:ty),* $(,)?]; $($rest:tt)*
    ) => {
        $crate::__worth_query_complete_feature!(@members $head $actions $handlers $bodies $roles
            $queries $readings [$($indexes)* $(($Index, [auto]))*] $invariants $aliases $spec; $($rest)*
        );
    };
    (@members $head:tt $actions:tt $handlers:tt $bodies:tt $roles:tt $queries:tt $readings:tt [$($indexes:tt)*]
        $invariants:tt $aliases:tt $spec:tt;
        managed_index($Index:ty) { provider: $provider:expr; watches: true; }; $($rest:tt)*
    ) => {
        $crate::__worth_query_complete_feature!(@members $head $actions $handlers $bodies $roles
            $queries $readings [$($indexes)* ($Index, [custom_watches $provider])] $invariants $aliases $spec;
            $($rest)*
        );
    };
    (@members $head:tt $actions:tt $handlers:tt $bodies:tt $roles:tt $queries:tt $readings:tt [$($indexes:tt)*]
        $invariants:tt $aliases:tt $spec:tt;
        managed_index($Index:ty) { provider: $provider:expr; }; $($rest:tt)*
    ) => {
        $crate::__worth_query_complete_feature!(@members $head $actions $handlers $bodies $roles
            $queries $readings [$($indexes)* ($Index, [custom $provider])] $invariants $aliases $spec;
            $($rest)*
        );
    };
    (@members $head:tt $actions:tt $handlers:tt $bodies:tt $roles:tt $queries:tt $readings:tt [$($indexes:tt)*]
        $invariants:tt $aliases:tt $spec:tt;
        managed_index $field:ident($Index:ty, $Provider:ty) {
            install: |$registration:ident| $install:expr;
        }; $($rest:tt)*
    ) => {
        $crate::__worth_query_complete_feature!(@members $head $actions $handlers $bodies $roles
            $queries $readings
            [$($indexes)* ($Index, [configured $field, $Index, $Provider, $registration, $install])]
            $invariants $aliases $spec; $($rest)*
        );
    };
    (@members $head:tt $actions:tt $handlers:tt $bodies:tt $roles:tt $queries:tt $readings:tt $indexes:tt
        [$($invariants:tt)*] $aliases:tt $spec:tt;
        invariant($Invariant:ty) {
            definition: $definition:expr; rule: $rule:expr; configured: $field:ident: $Value:ty;
        }; $($rest:tt)*
    ) => {
        $crate::__worth_query_complete_feature!(@members $head $actions $handlers $bodies $roles
            $queries $readings $indexes
            [$($invariants)* ($Invariant, $definition, [configured_rule $field, $Value, $rule])]
            $aliases $spec; $($rest)*
        );
    };
    (@members $head:tt $actions:tt $handlers:tt $bodies:tt $roles:tt $queries:tt $readings:tt $indexes:tt
        [$($invariants:tt)*] $aliases:tt $spec:tt;
        invariant($Invariant:ty) { definition: $definition:expr; rule: $rule:expr; }; $($rest:tt)*
    ) => {
        $crate::__worth_query_complete_feature!(@members $head $actions $handlers $bodies $roles
            $queries $readings $indexes [$($invariants)* ($Invariant, $definition, [static_rule $rule])]
            $aliases $spec; $($rest)*
        );
    };
    (@members $head:tt $actions:tt $handlers:tt $bodies:tt [$($roles:tt)*] $queries:tt $readings:tt $indexes:tt
        $invariants:tt $aliases:tt [$($spec:tt)*];
        required_pair $field:ident($Roles:ty, $InitialHandler:ty, $PreserveHandler:ty) {
            initial_operation: $initial:expr;
            preserve_operation: $preserve:expr;
        }; $($rest:tt)*
    ) => {
        $crate::__worth_query_complete_feature!(@members $head $actions $handlers $bodies
            [$($roles)* ($field, $Roles, $InitialHandler, $PreserveHandler, $initial, $preserve)]
            $queries $readings $indexes $invariants $aliases
            [$($spec)* required_pair($Roles);]; $($rest)*
        );
    };
    (@members $head:tt $actions:tt $handlers:tt $bodies:tt $roles:tt $queries:tt $readings:tt $indexes:tt
        $invariants:tt $aliases:tt [$($spec:tt)*];
        provides($Member:ty); $($rest:tt)*
    ) => {
        $crate::__worth_query_complete_feature!(@members $head $actions $handlers $bodies $roles
            $queries $readings $indexes $invariants $aliases
            [$($spec)* provides($Member);]; $($rest)*
        );
    };
    (@members $head:tt $actions:tt $handlers:tt $bodies:tt $roles:tt $queries:tt $readings:tt $indexes:tt
        $invariants:tt $aliases:tt [$($spec:tt)*];
        derived_artifact($Member:ty); $($rest:tt)*
    ) => {
        $crate::__worth_query_complete_feature!(@members $head $actions $handlers $bodies $roles
            $queries $readings $indexes $invariants $aliases
            [$($spec)* derived_artifact($Member);]; $($rest)*
        );
    };
    (@members $head:tt $actions:tt $handlers:tt $bodies:tt $roles:tt $queries:tt $readings:tt $indexes:tt
        $invariants:tt $aliases:tt [$($spec:tt)*];
        derived_collection($Member:ty); $($rest:tt)*
    ) => {
        $crate::__worth_query_complete_feature!(@members $head $actions $handlers $bodies $roles
            $queries $readings $indexes $invariants $aliases
            [$($spec)* derived_collection($Member);]; $($rest)*
        );
    };
    (@members $head:tt $actions:tt $handlers:tt $bodies:tt $roles:tt $queries:tt $readings:tt $indexes:tt
        $invariants:tt $aliases:tt [$($spec:tt)*];
        managed_computation($Member:ty); $($rest:tt)*
    ) => {
        $crate::__worth_query_complete_feature!(@members $head $actions $handlers $bodies $roles
            $queries $readings $indexes $invariants $aliases
            [$($spec)* managed_computation($Member);]; $($rest)*
        );
    };
    (@members $head:tt $actions:tt $handlers:tt $bodies:tt $roles:tt $queries:tt $readings:tt $indexes:tt
        $invariants:tt $aliases:tt $spec:tt;
    ) => {
        $crate::__worth_query_complete_feature_lowering!($head $actions $handlers $bodies $roles
            $queries $readings $indexes $invariants $aliases $spec);
    };
}
