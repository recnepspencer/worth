//! Single-declaration macro collapsing `ApplicationFeature`,
//! `ApplicationSchemaContribution`, `Registration`,
//! `WorthQueryApplicationContribution`, and `ApplicationProgramDefinition`.

/// Declares a single-contribution application program from one block,
/// lowering to the exact public feature, contribution and program traits.
///
/// Use the inline `feature: Feature => Definition / Runtime { identity: .., .. }`
/// form to declare the feature and its runtime beside the contribution and
/// program, or `feature_definition: ExistingDefinition,` to wrap a feature
/// already declared using the standalone `feature Definition<Schema>` form.
/// Standalone features can be generic and carry a trailing `where` clause.
///
/// A contribution may also install conditional bindings, such as desktop
/// temporal rules, with
/// `conditionals: Configuration { field: Binding, .. },` after `members`.
/// Each binding joins the contribution's members (it registers its own
/// operation), contributes its contract, gains a
/// [`WorthQueryConditionalFeature`](crate::facade::application_contribution::WorthQueryConditionalFeature)
/// root, and is configured from the generated `Configuration { feature, field, .. }`
/// struct, whose `feature` field holds the feature runtime.
/// The configuration defaults when the feature runtime and all conditional
/// configurations implement `Default`.
///
/// Declares one complete static feature definition.
///
/// The header names the definition's generics. The first parameter is the
/// schema: `Definition<S: Bound>` is generic over every schema satisfying
/// `Bound`; `Definition<MySchema>` targets one concrete schema. Further type
/// parameters (`O: Operation`) and a trailing `where` clause are carried onto
/// the definition, its runtime and every generated impl, so one declaration
/// can describe a family such as
/// `pub feature OperationFamily<S: FamilySchema, O: Operation> for OperationFeature<O> => OperationRuntime where O: Send { .. }`.
///
/// Runtime constructor arguments are explicit values for caller-supplied
/// handlers. An `action` member without an `operation:` clause declares its
/// operation as pure (no external effect, no aftermath). A `body_action(Binding, Delivery)` declares its operation and
/// binding, derives its delivery root and installs the schema-owned
/// operation body through the contribution's existing body owner; it takes
/// no handler value. Its `operation:` expression can return the definition or
/// `Result<Definition, ApplicationOperationBodyAuthoringDenial>`. A refusal
/// stops schema construction and retains the operation and cause.
/// Use `body_action_ref` if an earlier member of the same contribution owns
/// the body and its mutation binding, for example a typed correction member.
/// Any action member may append `as ActionAlias` (or `as ActionAlias<S, T>`
/// listing only the type parameters referenced by that action on a generic
/// feature) to declare its typed `ApplicationActionReference` alias at the
/// same visibility.
/// A `query(Binding) { definition: expr; };` member registers both the query
/// definition and its binding in one entry. The generated definition also
/// implements `Registration<Schema>`, so it can be placed directly in a
/// contribution's `Members` tuple without a separate wrapper struct.
/// A `reading(Reading) { value: expr; };` member declares the reading's
/// pure operation and installs the reading. Use `reading_ref` in the same
/// form when another member already declares that operation.
/// An `invariant(Marker) { definition: expr; rule: factory; };` member declares
/// an application invariant and installs its rule in one entry: `definition`
/// is the marker's `ApplicationInvariantDefinition`, and `rule` the factory
/// resolving the rule from the schema resolver, so no hand-written feature
/// definition is needed to attach a commit-time invariant.
///
/// A `managed_index field(Index, Provider) { install: |registration| expr; };`
/// member takes the index's provider as a runtime value: the runtime gains a
/// `field(provider)` setter, the Home configuration carries it, and `install`
/// selects mechanics on the registration, for example
/// `registration.with_predicate_routing().with_fold()`. A provider built from
/// constants alone uses `managed_indexes: [..]` or `managed_index(Index) {..}`.
///
/// The generated runtime is built by member name, which suits features with
/// many actions: `Runtime::builder().ship(ShipHandler).receive(ReceiveHandler).build()?`.
/// Each handler-taking action gets a setter named after its field; `build()`
/// refuses an action still lacking a handler with the installation denial.
/// Required pairs are arguments of `builder(..)`. The positional
/// `Runtime::new(..)` remains, and `Default` exists when every handler is
/// `Default`. Action fields must therefore not be named `new`, `builder`,
/// `build` or `default`.
/// A complete contribution can also declare the feature's derived outputs:
/// ```
/// use worth_query_execution::facade::declaration::{application_program::*, application_schema::*};
/// trait Bound: ApplicationSchema {}
/// struct Feature;
/// impl<S: Bound> ApplicationFeature<S> for Feature {
///     type Inputs = ApplicationFeatureInputLeaf;
///     const IDENTITY: &'static str = "complete.feature";
/// }
/// worth_query_execution::facade::worth_query_application_program! {
///     pub feature Definition<S: Bound, Port, Artifact, Collection, Computation> for Feature => Runtime
///     where
///         Port: ApplicationOutputPort<S, Feature>,
///         Artifact: ApplicationDerivedArtifact<S, Feature>,
///         Collection: ApplicationDerivedCollection<S, Feature>,
///         Computation: ApplicationManagedComputation<S, Feature>,
///     {
///         provides(Port);
///         derived_artifact(Artifact);
///         derived_collection(Collection);
///         managed_computation(Computation);
///     }
/// }
/// ```
/// A complete definition cannot substitute an operation-only roster for typed members.
/// ```compile_fail
/// use worth_query_execution::facade::declaration::{application_program::*, application_schema::*};
/// trait Bound: ApplicationSchema {}
/// struct Feature;
/// impl<S: Bound> ApplicationFeature<S> for Feature {
///     type Inputs = ApplicationFeatureInputLeaf;
///     const IDENTITY: &'static str = "complete.feature";
/// }
/// struct RealOp;
/// impl<S: Bound> ApplicationOperationMarkerIdentity<S> for RealOp {
///     type InputBinding = UnitApplicationValueBinding;
///     const IDENTIFIER: &'static str = "RealOp";
/// }
/// worth_query_execution::facade::worth_query_application_program! {
///     pub feature Wrong<S: Bound> for Feature => Runtime {
///         conditional_operation(RealOp);
///     }
/// }
/// ```
/// A required pair must supply handler fields and operation definitions.
/// ```compile_fail
/// use worth_query_execution::facade::declaration::{application_program::*, application_schema::*};
/// trait Bound: ApplicationSchema {}
/// struct Feature;
/// impl<S: Bound> ApplicationFeature<S> for Feature {
///     type Inputs = ApplicationFeatureInputLeaf;
///     const IDENTITY: &'static str = "complete.feature";
/// }
/// worth_query_execution::facade::worth_query_application_program! {
///     pub feature Wrong<S: Bound, Roles> for Feature => Runtime
///     where Roles: ApplicationRequiredFeatureRoles<S, Feature = Feature> + 'static
///     {
///         required_pair(Roles);
///     }
/// }
/// ```
#[macro_export]
macro_rules! worth_query_application_program {
    ($vis:vis feature $Definition:ident<
        $Schema:ident: $Bound:path $(, $Param:ident $(: $ParamBound:path)?)* $(,)?
    > for $Feature:ty => $Runtime:ident { $($block:tt)* }) => {
        $crate::__worth_query_complete_feature!(@block
            [$vis $Definition [$Schema, $($Param,)*] [$Schema: $Bound, $($Param $(: $ParamBound)?,)*] []
                $Schema, $Feature, $Runtime] $($block)*
        );
    };
    ($vis:vis feature $Definition:ident<
        $Schema:ident: $Bound:path $(, $Param:ident $(: $ParamBound:path)?)* $(,)?
    > for $Feature:ty => $Runtime:ident where $($rest:tt)+) => {
        $crate::__worth_query_complete_feature!(@where
            [$vis $Definition [$Schema, $($Param,)*] [$Schema: $Bound, $($Param $(: $ParamBound)?,)*]]
            [$Schema, $Feature, $Runtime] [] $($rest)+
        );
    };
    ($vis:vis feature $Definition:ident<
        $Schema:ty $(, $Param:ident $(: $ParamBound:path)?)* $(,)?
    > for $Feature:ty => $Runtime:ident { $($block:tt)* }) => {
        $crate::__worth_query_complete_feature!(@block
            [$vis $Definition [$($Param,)*] [$($Param $(: $ParamBound)?,)*] []
                $Schema, $Feature, $Runtime] $($block)*
        );
    };
    ($vis:vis feature $Definition:ident<
        $Schema:ty $(, $Param:ident $(: $ParamBound:path)?)* $(,)?
    > for $Feature:ty => $Runtime:ident where $($rest:tt)+) => {
        $crate::__worth_query_complete_feature!(@where
            [$vis $Definition [$($Param,)*] [$($Param $(: $ParamBound)?,)*]]
            [$Schema, $Feature, $Runtime] [] $($rest)+
        );
    };
    (
        $vis:vis program $Program:ident for $Schema:ty {
            identity: $program_identity:expr,
            $(rules: $Rules:ty,)?
            contribution: $Contribution:ident {
                identity: $contribution_identity:expr,
                members: [$($Member:ty),* $(,)?],
                $(conditionals: $Config:ident { $($field:ident: $Conditional:ty),* $(,)? },)?
            },
            $(managed_indexes: [$($ManagedIndex:ty),* $(,)?],)?
            feature: $Feature:ident => $Definition:ident / $Runtime:ident {
                identity: $feature_identity:expr,
                $($feature_block:tt)*
            }
        }
    ) => {
        $vis struct $Feature;
        impl $crate::facade::declaration::application_program::ApplicationFeature<$Schema>
            for $Feature
        {
            type Inputs =
                $crate::facade::declaration::application_program::ApplicationFeatureInputLeaf;
            const IDENTITY: &'static str = $feature_identity;
        }
        $crate::worth_query_application_program! {
            $vis feature $Definition<$Schema> for $Feature => $Runtime {
                $($feature_block)*
                $(managed_indexes: [$($ManagedIndex,)*];)?
            }
        }
        $crate::worth_query_application_program! {
            $vis program $Program for $Schema {
                identity: $program_identity,
                $(rules: $Rules,)?
                contribution: $Contribution {
                    identity: $contribution_identity,
                    members: [$($Member,)*],
                    $(conditionals: $Config { $($field: $Conditional,)* },)?
                },
                feature_definition: $Definition,
            }
        }
    };
    (
        $vis:vis program $Program:ident for $Schema:ty {
            identity: $program_identity:expr,
            $(rules: $Rules:ty,)?
            contribution: $Contribution:ident {
                identity: $contribution_identity:expr,
                members: [$($Member:ty),* $(,)?],
                $(conditionals: $Config:ident { $($field:ident: $Conditional:ty),* $(,)? },)?
            },
            feature_definition: $Definition:ty $(,)?
        }
    ) => {
        $crate::worth_query_application_program!(@contribution
            [$vis $Contribution, $Schema, $Definition, $contribution_identity]
            [$($Member,)*] [$($Config [$($field: $Conditional,)*])?]
        );
        $vis struct $Program;
        impl $crate::facade::declaration::application_program::ApplicationProgramDefinition<$Schema>
            for $Program
        {
            type Contributions = ($Contribution,);
            type Outputs =
                $crate::facade::declaration::application_program::ApplicationProgramOutputs<
                    <$Definition as $crate::facade::declaration::application_program::ApplicationFeatureDefinition<$Schema>>::Outputs,
                >;
            type Rules = $crate::worth_query_application_program!(@rules $($Rules)?);
            const IDENTITY: $crate::facade::declaration::application_program::ApplicationProgramIdentity =
                $crate::facade::declaration::application_program::ApplicationProgramIdentity::new(
                    $program_identity,
                );

            fn feature_specs() -> ::std::vec::Vec<
                $crate::facade::declaration::application_program::ApplicationFeatureSpec,
            > {
                #[allow(unused_mut)]
                let mut specs = <$Definition as $crate::facade::declaration::application_program::ApplicationFeatureDefinition<$Schema>>::feature_specs();
                $($(specs.push(
                    $crate::facade::application_contribution::WorthQueryConditionalFeature::<$Conditional>::feature_spec::<$Schema>(),
                );)*)?
                specs
            }
        }
    };
    (@contribution [$vis:vis $Contribution:ident, $Schema:ty, $Definition:ty, $contribution_identity:expr]
        [$($Member:ty,)*] []
    ) => {
        $vis struct $Contribution;
        impl $crate::facade::declaration::application_schema::ApplicationSchemaContribution<$Schema>
            for $Contribution
        {
            const IDENTITY: $crate::facade::declaration::application_schema::ApplicationSchemaContributionIdentity =
                $crate::facade::declaration::application_schema::ApplicationSchemaContributionIdentity::new(
                    $contribution_identity,
                );
            type Members = ($($Member,)* $Definition,);
        }
        impl $crate::facade::application_contribution::WorthQueryApplicationContribution<$Schema>
            for $Contribution
        {
            type Configuration =
                <$Definition as $crate::facade::application_contribution::WorthQueryFeatureDefinition<$Schema>>::Configuration;

            fn contracts(
                contracts: &mut $crate::facade::application_contribution::WorthQueryApplicationContributionContracts<$Schema>,
            ) -> ::core::result::Result<
                (),
                $crate::facade::primary_graph::WorthQueryPrimaryGraphInstallationDenial,
            > {
                <$Definition as $crate::facade::application_contribution::WorthQueryFeatureDefinition<$Schema>>::contracts(contracts)
            }

            fn configure(
                configuration: Self::Configuration,
                setup: &mut $crate::facade::application_contribution::WorthQueryApplicationContributionSetup<'_, $Schema>,
            ) -> ::core::result::Result<
                (),
                $crate::facade::primary_graph::WorthQueryPrimaryGraphInstallationDenial,
            > {
                <$Definition as $crate::facade::application_contribution::WorthQueryFeatureDefinition<$Schema>>::configure(configuration, setup)
            }
        }
    };
    (@contribution [$vis:vis $Contribution:ident, $Schema:ty, $Definition:ty, $contribution_identity:expr]
        [$($Member:ty,)*] [$Config:ident [$($field:ident: $Conditional:ty,)*]]
    ) => {
        /// Contribution configuration: the feature runtime and each conditional
        /// binding's configuration.
        $vis struct $Config {
            pub feature:
                <$Definition as $crate::facade::application_contribution::WorthQueryFeatureDefinition<$Schema>>::Configuration,
            $(pub $field:
                <$Conditional as $crate::facade::application_contribution::WorthQueryApplicationConditionalBinding<$Schema>>::Configuration,)*
        }
        impl ::core::default::Default for $Config
        where
            for<'__worth_configuration>
                <$Definition as $crate::facade::application_contribution::WorthQueryFeatureDefinition<$Schema>>::Configuration:
                ::core::default::Default,
            $(for<'__worth_configuration>
                <$Conditional as $crate::facade::application_contribution::WorthQueryApplicationConditionalBinding<$Schema>>::Configuration:
                ::core::default::Default,)*
        {
            fn default() -> Self {
                Self {
                    feature: ::core::default::Default::default(),
                    $($field: ::core::default::Default::default(),)*
                }
            }
        }
        $vis struct $Contribution;
        impl $crate::facade::declaration::application_schema::ApplicationSchemaContribution<$Schema>
            for $Contribution
        {
            const IDENTITY: $crate::facade::declaration::application_schema::ApplicationSchemaContributionIdentity =
                $crate::facade::declaration::application_schema::ApplicationSchemaContributionIdentity::new(
                    $contribution_identity,
                );
            type Members = ($($Member,)* $($Conditional,)* $Definition,);
        }
        impl $crate::facade::application_contribution::WorthQueryApplicationContribution<$Schema>
            for $Contribution
        {
            type Configuration = $Config;

            fn contracts(
                contracts: &mut $crate::facade::application_contribution::WorthQueryApplicationContributionContracts<$Schema>,
            ) -> ::core::result::Result<
                (),
                $crate::facade::primary_graph::WorthQueryPrimaryGraphInstallationDenial,
            > {
                <$Definition as $crate::facade::application_contribution::WorthQueryFeatureDefinition<$Schema>>::contracts(contracts)?;
                $(contracts.conditional::<$Conditional>()?;)*
                ::core::result::Result::Ok(())
            }

            fn configure(
                configuration: Self::Configuration,
                setup: &mut $crate::facade::application_contribution::WorthQueryApplicationContributionSetup<'_, $Schema>,
            ) -> ::core::result::Result<
                (),
                $crate::facade::primary_graph::WorthQueryPrimaryGraphInstallationDenial,
            > {
                let $Config { feature, $($field,)* } = configuration;
                <$Definition as $crate::facade::application_contribution::WorthQueryFeatureDefinition<$Schema>>::configure(feature, setup)?;
                $(setup.conditional::<$Conditional>($field)?;)*
                ::core::result::Result::Ok(())
            }
        }
    };
    (@rules $Rules:ty) => { $Rules };
    (@rules) => { $crate::facade::declaration::application_program::ApplicationRuleLeaf };
}
