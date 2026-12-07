//! The runtime a complete feature definition is configured from: one optional
//! handler per handler-taking action, one configuration per required pair and
//! one optional provider per index the feature leaves to its configuration.

#[doc(hidden)]
#[macro_export]
macro_rules! __worth_query_feature_runtime {
    (@missing $field:ident) => {
        $crate::facade::primary_graph::WorthQueryPrimaryGraphInstallationDenial::new(
            $crate::facade::primary_graph::WorthQueryPrimaryGraphInstallationDenialKind::MissingInvariantFactory,
            ::core::stringify!($field),
        )
    };
    ($head:tt $handlers:tt $roles:tt [$($providers:tt)*] $values:tt
        [configured $field:ident, $Index:ty, $Provider:ty, $registration:ident, $install:expr]
        $($rest:tt)*
    ) => {
        $crate::__worth_query_feature_runtime!($head $handlers $roles
            [$($providers)* ($field, $Index, $Provider)] $values $($rest)*);
    };
    ($head:tt $handlers:tt $roles:tt $providers:tt [$($values:tt)*]
        [configured_rule $field:ident, $Value:ty, $rule:expr]
        $($rest:tt)*
    ) => {
        $crate::__worth_query_feature_runtime!($head $handlers $roles $providers
            [$($values)* ($field, $Value)] $($rest)*);
    };
    ($head:tt $handlers:tt $roles:tt $providers:tt $values:tt $installed_by_type:tt $($rest:tt)*) => {
        $crate::__worth_query_feature_runtime!($head $handlers $roles $providers $values $($rest)*);
    };
    (
        [$vis:vis $Runtime:ident [$($names:tt)*] [$($declared:tt)*] [$($where:tt)*] $Schema:ty]
        [$(($field:ident, $Binding:ty, $Handler:ty))*]
        [$(($role:ident, $Roles:ty, $IH:ty, $PH:ty))*]
        [$(($index:ident, $Index:ty, $Provider:ty))*]
        [$(($value:ident, $Value:ty))*]
    ) => {
        /// The handlers, required-pair configurations and index providers this
        /// feature installs.
        ///
        /// Build it by member name with [`Self::builder`], one setter per
        /// action or configured index, or positionally with `new`. `Default`
        /// exists when every handler, pair configuration and provider is.
        $vis struct $Runtime<$($declared)*> where $($where)* {
            $(pub $field: ::core::option::Option<$Handler>,)*
            $(pub $role: $crate::facade::application_contribution::WorthQueryFeaturePairConfiguration<$Schema, $Roles, $IH, $PH>,)*
            $(pub $index: ::core::option::Option<$Provider>,)*
            $(pub $value: ::core::option::Option<$Value>,)*
            schema: ::std::marker::PhantomData<fn() -> ($($names)*)>,
        }
        impl<$($declared)*> $Runtime<$($names)*> where $($where)* {
            /// Every handler, then every required-pair configuration, then every
            /// configured index provider, in member order. Kept for existing callers; prefer
            /// [`Self::builder`], which names each handler.
            #[allow(clippy::too_many_arguments)]
            pub fn new(
                $($field: $Handler,)*
                $($role: $crate::facade::application_contribution::WorthQueryFeaturePairConfiguration<$Schema, $Roles, $IH, $PH>,)*
                $($index: $Provider,)*
                $($value: $Value,)*
            ) -> Self {
                Self {
                    $($field: ::core::option::Option::Some($field),)*
                    $($role,)*
                    $($index: ::core::option::Option::Some($index),)*
                    $($value: ::core::option::Option::Some($value),)*
                    schema: ::std::marker::PhantomData,
                }
            }

            /// A runtime holding no handler yet, plus each required-pair
            /// configuration. Supply each handler with the setter named after
            /// its action, then [`Self::build`].
            pub fn builder(
                $($role: $crate::facade::application_contribution::WorthQueryFeaturePairConfiguration<$Schema, $Roles, $IH, $PH>,)*
            ) -> Self {
                Self {
                    $($field: ::core::option::Option::None,)*
                    $($role,)*
                    $($index: ::core::option::Option::None,)*
                    $($value: ::core::option::Option::None,)*
                    schema: ::std::marker::PhantomData,
                }
            }

            $(
                /// Supplies this action's handler, replacing any earlier one.
                pub fn $field(mut self, handler: $Handler) -> Self {
                    self.$field = ::core::option::Option::Some(handler);
                    self
                }
            )*

            $(
                /// Supplies this index's provider, replacing any earlier one.
                pub fn $index(mut self, provider: $Provider) -> Self {
                    self.$index = ::core::option::Option::Some(provider);
                    self
                }
            )*

            $(
                /// Supplies the value this invariant's rule is resolved with.
                pub fn $value(mut self, value: $Value) -> Self {
                    self.$value = ::core::option::Option::Some(value);
                    self
                }
            )*

            /// Refuses the first action still lacking a handler or index still
            /// lacking a provider, with the same denial installation would
            /// return, so it is reported where the runtime is built.
            pub fn build(
                self,
            ) -> ::core::result::Result<Self, $crate::facade::primary_graph::WorthQueryPrimaryGraphInstallationDenial> {
                $(if self.$field.is_none() {
                    return ::core::result::Result::Err(
                        $crate::facade::primary_graph::WorthQueryPrimaryGraphInstallationDenial::missing_mutation_handler::<$Schema, $Binding>(),
                    );
                })*
                $(if self.$index.is_none() {
                    return ::core::result::Result::Err(
                        $crate::facade::primary_graph::WorthQueryPrimaryGraphInstallationDenial::missing_managed_index_provider::<$Schema, $Index>(),
                    );
                })*
                $(if self.$value.is_none() {
                    return ::core::result::Result::Err($crate::__worth_query_feature_runtime!(@missing $value));
                })*
                ::core::result::Result::Ok(self)
            }
        }
        // Higher-ranked bounds keep a non-`Default` handler from refusing the
        // impl itself: the impl then simply does not apply.
        impl<$($declared)*> ::core::default::Default for $Runtime<$($names)*>
        where
            $(for<'__worth_handler> $Handler: ::core::default::Default,)*
            $(for<'__worth_handler> $crate::facade::application_contribution::WorthQueryFeaturePairConfiguration<$Schema, $Roles, $IH, $PH>: ::core::default::Default,)*
            $(for<'__worth_handler> $Provider: ::core::default::Default,)*
            $(for<'__worth_handler> $Value: ::core::default::Default,)*
            $($where)*
        {
            fn default() -> Self {
                Self::new(
                    $(<$Handler as ::core::default::Default>::default(),)*
                    $(<$crate::facade::application_contribution::WorthQueryFeaturePairConfiguration<
                        $Schema, $Roles, $IH, $PH,
                    > as ::core::default::Default>::default(),)*
                    $(<$Provider as ::core::default::Default>::default(),)*
                    $(<$Value as ::core::default::Default>::default(),)*
                )
            }
        }
    };
}
