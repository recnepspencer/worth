//! Complete feature members lower through the existing declaration and Host owners.
mod lowering;
mod members;
mod runtime;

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
/// no handler value.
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
/// An `invariant(Marker) { definition: expr; rule: factory; };` member declares
/// an application invariant and installs its rule in one entry: `definition`
/// is the marker's `ApplicationInvariantDefinition`, and `rule` the factory
/// resolving the rule from the schema resolver, so no hand-written feature
/// definition is needed to attach a commit-time invariant.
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
/// worth_query_execution::facade::worth_query_application_contribution! {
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
/// worth_query_execution::facade::worth_query_application_contribution! {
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
/// worth_query_execution::facade::worth_query_application_contribution! {
///     pub feature Wrong<S: Bound, Roles> for Feature => Runtime
///     where Roles: ApplicationRequiredFeatureRoles<S, Feature = Feature> + 'static
///     {
///         required_pair(Roles);
///     }
/// }
/// ```
#[macro_export]
macro_rules! worth_query_application_contribution {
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
}
