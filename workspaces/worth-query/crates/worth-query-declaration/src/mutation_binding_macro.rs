/// Associates a domain input with one installed mutation binding.
///
/// Every clause may be written out, or `context Context,` after the schema
/// supplies the principal group, idempotency and denial from one
/// `ApplicationBindingContext`; see `__worth_query_contextual_mutation_binding`.
/// With a context, `intent Intent => input_of,` binds a distinct intent type
/// to an input several intents share (for example one action enum serving
/// several operations).
/// Identity positions accept any `&'static str` constant expression,
/// including `worth_query_identity!`.
#[macro_export]
macro_rules! worth_query_mutation_binding {
    ($vis:vis $Binding:ident for $Input:ty, schema $Schema:ty, context $($rest:tt)*) => {
        $crate::__worth_query_contextual_mutation_binding!(
            $vis $Binding for $Input, schema $Schema, context $($rest)*
        );
    };
    (
        $vis:vis $Binding:ident for $Input:ty, schema generic $Schema:ident: $SchemaBound:path,
        identity $identity:expr,
        input $InputBinding:path,
        operation $Operation:path,
        result $ResultBinding:path,
        idempotency $IdempotencyKey:ty, identity $idempotency_identity:expr,
        decision $Decision:ty, denial $DenialBinding:ty,
        handler identity $handler_identity:expr,
        $(admission $Admission:ty,)?
        $(program $program_requirement:ident,)?
        $(workflow_authority $workflow_authority:ident,)?
        $(workflow_requirements $workflow_requirements:expr_2021,)?
        $(inspection_disclosure $InspectionDisclosure:ty,)?
        $(coupled_outputs |$coupled_visitor:ident| $coupled_outputs:block,)?
        outputs $Output:ty,
        source $SourceExpectation:ty,
        principal binding $principal_binding:expr_2021,
            binding_type $PrincipalBinding:ty, mapping $Mapping:ty,
            principal_entity $Principal:ty, principal_identity $PrincipalIdentity:ty,
            identity_binding $PrincipalIdentityBinding:ty,
        scope $Selected:ty,
        field $scope_field:expr_2021,
        value_field $scope_value:ident,

    ) => {
        $vis struct $Binding<$Schema>(::std::marker::PhantomData<fn() -> $Schema>);
        impl<$Schema: $SchemaBound> $crate::facade::application_operation::ApplicationMutationAdmissionBinding<$Schema> for $Binding<$Schema> {
            type Admission = $crate::worth_query_mutation_binding!(@admission $($Admission)?);
        }


        impl<$Schema: $SchemaBound>
            $crate::facade::application_operation::ApplicationMutationBinding<$Schema>
            for $Binding<$Schema>
        {
            type Input = $Input;
            type InputBinding = $InputBinding;
            type Result = <$ResultBinding as $crate::facade::application_schema::ApplicationStructuredValueBinding>::Value;
            type ResultBinding = $ResultBinding;
            type IdempotencyKey = $IdempotencyKey;
            type Operation = $Operation;
            type Decision = $Decision;
            type Denial = <$DenialBinding as $crate::facade::application_schema::ApplicationStructuredValueBinding>::Value;
            type DenialBinding = $DenialBinding;
            type Output = $Output;
            type ScopeBinding = $crate::facade::application_operation::ApplicationMutationFieldScope<
                $Selected
            >;
            type PrincipalBinding = $PrincipalBinding;
            type Mapping = $Mapping;
            type Principal = $Principal;
            type PrincipalIdentity = $PrincipalIdentity;
            type PrincipalIdentityBinding = $PrincipalIdentityBinding;
            type SourceExpectation = $SourceExpectation;

            const IDENTITY: &'static str = $identity;
            const HANDLER_IDENTITY: &'static str = $handler_identity;
            const IDEMPOTENCY_IDENTITY: &'static str = $idempotency_identity;
            const WORKFLOW_POSTURE: $crate::facade::application_operation::WorkflowPosture<$Schema> =
                $crate::worth_query_mutation_binding!(@posture [$($program_requirement)?] [$($workflow_authority)?] [$($workflow_requirements)?]);

            $crate::worth_query_mutation_binding!(@coupled_outputs $Schema; $(|$coupled_visitor| $coupled_outputs)?);

            fn visit_source_disclosure<Visitor: $crate::facade::application_operation::ApplicationSourceDisclosureVisitor<$Schema, Self>>(visitor: Visitor) -> Visitor::Output {
                $crate::worth_query_mutation_binding!(@inspection_disclosure visitor; $($InspectionDisclosure)?)
            }

            fn scope_field() -> $Selected {
                $scope_field
            }

            fn principal_binding() -> $crate::facade::application_schema::ApplicationPrincipalBindingRef<
                $Schema, Self::PrincipalBinding, Self::Mapping, Self::Principal,
                Self::PrincipalIdentity, Self::PrincipalIdentityBinding,
            > {
                $principal_binding
            }
        }

        impl<$Schema: $SchemaBound>
            $crate::facade::application_operation::ApplicationMutationIntent<$Schema> for $Input
        {
            type Binding = $Binding<$Schema>;

            fn input(&self) -> &Self {
                self
            }

            fn scope_binding(&self) -> <$Binding<$Schema> as $crate::facade::application_operation::ApplicationMutationBinding<$Schema>>::ScopeBinding {
                $crate::facade::application_operation::ApplicationMutationFieldScope::new(
                    $scope_field,
                    self.$scope_value.clone(),
                )
            }
        }
    };
    (
        $vis:vis $Binding:ident for $Input:ty, schema $Schema:ty,
        identity $identity:expr,
        input $InputBinding:path,
        operation $Operation:path,
        result $ResultBinding:path,
        idempotency $IdempotencyKey:ty, identity $idempotency_identity:expr,
        decision $Decision:ty, denial $DenialBinding:ty,
        handler identity $handler_identity:expr,
        $(admission $Admission:ty,)?
        $(program $program_requirement:ident,)?
        $(workflow_authority $workflow_authority:ident,)?
        $(workflow_requirements $workflow_requirements:expr_2021,)?
        $(inspection_disclosure $InspectionDisclosure:ty,)?
        $(coupled_outputs |$coupled_visitor:ident| $coupled_outputs:block,)?
        outputs $Output:ty,
        principal $PrincipalBinding:ty, mapping $Mapping:ty, principal_entity $Principal:ty,
            principal_identity $PrincipalIdentity:ty, identity_binding $PrincipalIdentityBinding:ty,
        scope $Selected:ty,
        field $scope_field:expr_2021,
        value $scope_value:path,

    ) => {
        $crate::worth_query_mutation_binding!(@binding
            $vis $Binding for $Input, schema $Schema,
            identity $identity, input $InputBinding, operation $Operation, result $ResultBinding,
            idempotency $IdempotencyKey, identity $idempotency_identity,
            decision $Decision, denial $DenialBinding, handler identity $handler_identity,
            $(admission $Admission,)?
            program $($program_requirement)?,
            workflow_authority $($workflow_authority)?,
            workflow_requirements $($workflow_requirements)?,
            inspection_disclosure $($InspectionDisclosure)?,
            coupled_outputs $(|$coupled_visitor| $coupled_outputs)?,
            outputs $Output,
            principal $PrincipalBinding, mapping $Mapping, principal_entity $Principal,
            principal_identity $PrincipalIdentity, identity_binding $PrincipalIdentityBinding,
            scope_binding $crate::facade::application_operation::ApplicationMutationFieldScope<
                $Selected
            >,
            scope_field_type $Selected,
            scope_field $scope_field,

        );

        impl $crate::facade::application_operation::ApplicationMutationIntent<$Schema> for $Input {
            type Binding = $Binding;

            fn input(&self) -> &Self {
                self
            }

            fn scope_binding(
                &self,
            ) -> <$Binding as $crate::facade::application_operation::ApplicationMutationBinding<$Schema>>::ScopeBinding {
                $crate::facade::application_operation::ApplicationMutationFieldScope::new(
                    $scope_field,
                    ($scope_value)(self),
                )
            }
        }
    };
    (
        $vis:vis $Binding:ident for $Input:ty, schema $Schema:ty,
        identity $identity:expr,
        input $InputBinding:path,
        operation $Operation:path,
        result $ResultBinding:path,
        idempotency $IdempotencyKey:ty, identity $idempotency_identity:expr,
        decision $Decision:ty, denial $DenialBinding:ty,
        handler identity $handler_identity:expr,
        $(admission $Admission:ty,)?
        $(program $program_requirement:ident,)?
        $(workflow_authority $workflow_authority:ident,)?
        $(workflow_requirements $workflow_requirements:expr_2021,)?
        $(inspection_disclosure $InspectionDisclosure:ty,)?
        $(coupled_outputs |$coupled_visitor:ident| $coupled_outputs:block,)?
        outputs $Output:ty,
        principal $PrincipalBinding:ty, mapping $Mapping:ty, principal_entity $Principal:ty,
            principal_identity $PrincipalIdentity:ty, identity_binding $PrincipalIdentityBinding:ty,
        scope $Selected:ty,
        principal_field $scope_field:expr_2021,

    ) => {
        $crate::worth_query_mutation_binding!(@binding
            $vis $Binding for $Input, schema $Schema,
            identity $identity, input $InputBinding, operation $Operation, result $ResultBinding,
            idempotency $IdempotencyKey, identity $idempotency_identity,
            decision $Decision, denial $DenialBinding, handler identity $handler_identity,
            $(admission $Admission,)?
            program $($program_requirement)?,
            workflow_authority $($workflow_authority)?,
            workflow_requirements $($workflow_requirements)?,
            inspection_disclosure $($InspectionDisclosure)?,
            coupled_outputs $(|$coupled_visitor| $coupled_outputs)?,
            outputs $Output,
            principal $PrincipalBinding, mapping $Mapping, principal_entity $Principal,
            principal_identity $PrincipalIdentity, identity_binding $PrincipalIdentityBinding,
            scope_binding $crate::facade::application_operation::ApplicationMutationPrincipalScope<
                $Selected
            >,
            scope_field_type $Selected,
            scope_field $scope_field,

        );

        impl $crate::facade::application_operation::ApplicationMutationIntent<$Schema> for $Input {
            type Binding = $Binding;

            fn input(&self) -> &Self {
                self
            }

            fn scope_binding(
                &self,
            ) -> <$Binding as $crate::facade::application_operation::ApplicationMutationBinding<$Schema>>::ScopeBinding {
                $crate::facade::application_operation::ApplicationMutationPrincipalScope::new(
                    $scope_field,
                )
            }
        }
    };
    (@binding
        $vis:vis $Binding:ident $(generics [$($parameters:tt)*] [$($arguments:tt)*] [$($constraints:tt)*])? for $Input:ty, schema $Schema:ty,
        identity $identity:expr, input $InputBinding:path, operation $Operation:path,
        result $ResultBinding:path,
        idempotency $IdempotencyKey:ty, identity $idempotency_identity:expr,
        decision $Decision:ty, denial $DenialBinding:ty, handler identity $handler_identity:expr,
        $(admission $Admission:ty,)?
        program $($program_requirement:ident)?,
        workflow_authority $($workflow_authority:ident)?,
        workflow_requirements $($workflow_requirements:expr_2021)?,
        inspection_disclosure $($InspectionDisclosure:ty)?,
        $(coupled_outputs $(|$coupled_visitor:ident| $coupled_outputs:block)?,)?
        outputs $Output:ty,
        $(source $SourceExpectation:ty,)?
        principal $PrincipalBinding:ty, mapping $Mapping:ty, principal_entity $Principal:ty,
        principal_identity $PrincipalIdentity:ty, identity_binding $PrincipalIdentityBinding:ty,
        scope_binding $ScopeBinding:ty,
        scope_field_type $Selected:ty,
        scope_field $scope_field:expr_2021,
        $(principal_reference $principal_reference:expr_2021,)?

    ) => {
        $crate::worth_query_mutation_binding!(@binding_marker $vis $Binding, $Input
            $(, [$($parameters)*] [$($constraints)*])?);

        impl $($($parameters)*)? $crate::facade::application_operation::ApplicationMutationAdmissionBinding<$Schema> for $Binding $($($arguments)* $($constraints)*)? {
            type Admission = $crate::worth_query_mutation_binding!(@admission $($Admission)?);
        }
        impl $($($parameters)*)? $crate::facade::application_operation::ApplicationMutationBinding<$Schema>
            for $Binding $($($arguments)* $($constraints)*)?
        {
            type Input = $Input;
            type InputBinding = $InputBinding;
            type Result = <$ResultBinding as $crate::facade::application_schema::ApplicationStructuredValueBinding>::Value;
            type ResultBinding = $ResultBinding;
            type IdempotencyKey = $IdempotencyKey;
            type Operation = $Operation;
            type Decision = $Decision;
            type Denial = <$DenialBinding as $crate::facade::application_schema::ApplicationStructuredValueBinding>::Value;
            type DenialBinding = $DenialBinding;
            type Output = $Output;
            type ScopeBinding = $ScopeBinding;
            type PrincipalBinding = $PrincipalBinding;
            type Mapping = $Mapping;
            type Principal = $Principal;
            type PrincipalIdentity = $PrincipalIdentity;
            type PrincipalIdentityBinding = $PrincipalIdentityBinding;
            type SourceExpectation = $crate::worth_query_mutation_binding!(@source $($SourceExpectation)?);

            const IDENTITY: &'static str = $identity;
            const HANDLER_IDENTITY: &'static str = $handler_identity;
            const IDEMPOTENCY_IDENTITY: &'static str = $idempotency_identity;
            const WORKFLOW_POSTURE: $crate::facade::application_operation::WorkflowPosture<$Schema> =
                $crate::worth_query_mutation_binding!(@posture [$($program_requirement)?] [$($workflow_authority)?] [$($workflow_requirements)?]);

            $crate::worth_query_mutation_binding!(@coupled_outputs $Schema; $($(|$coupled_visitor| $coupled_outputs)?)?);

            fn visit_source_disclosure<Visitor: $crate::facade::application_operation::ApplicationSourceDisclosureVisitor<$Schema, Self>>(visitor: Visitor) -> Visitor::Output {
                $crate::worth_query_mutation_binding!(@inspection_disclosure visitor; $($InspectionDisclosure)?)
            }

            fn scope_field() -> $Selected {
                $scope_field
            }

            fn principal_binding() -> $crate::facade::application_schema::ApplicationPrincipalBindingRef<
                $Schema, Self::PrincipalBinding, Self::Mapping, Self::Principal,
                Self::PrincipalIdentity, Self::PrincipalIdentityBinding,
            > {
                $crate::worth_query_mutation_binding!(
                    @principal_reference [$($principal_reference)?] $PrincipalBinding
                )
            }
        }
    };
    (@source $Source:ty) => { $Source };
    (@source) => { $crate::facade::application_operation::NoApplicationMutationSource };
    (@binding_marker $vis:vis $Binding:ident, $Input:ty) => {
        $vis struct $Binding;
    };
    (@binding_marker $vis:vis $Binding:ident, $Input:ty, [$($parameters:tt)*] [$($constraints:tt)*]) => {
        $vis struct $Binding $($parameters)* (::core::marker::PhantomData<fn() -> $Input>) $($constraints)*;
    };
    (@principal_reference [$reference:expr_2021] $PrincipalBinding:ty) => { $reference };
    (@principal_reference [] $PrincipalBinding:ty) => { <$PrincipalBinding>::reference() };
    (@coupled_outputs $Schema:ty; |$visitor:ident| $body:block) => {
        fn visit_coupled_outputs<Visitor: $crate::facade::application_program::ApplicationCoupledOutputVisitor<$Schema, Self>>($visitor: &mut Visitor) $body
    };
    (@coupled_outputs $Schema:ty;) => {};
    (@inspection_disclosure $visitor:ident; $Disclosure:ty) => { $visitor.declared::<$Disclosure>() };
    (@inspection_disclosure $visitor:ident;) => { $visitor.unavailable() };
    (@admission $Admission:ty) => { $Admission };
    (@admission) => { $crate::facade::application_operation::ApplicationConventionalAdmission };
    (@posture [$($program:ident)?] [required] []) => {
        compile_error!("guarded mutations must declare workflow_requirements explicitly")
    };
    (@posture [$($program:ident)?] [required] [$requirements:expr_2021]) => {
        $crate::facade::application_operation::WorkflowPosture::guarded(|| $requirements)
    };
    (@posture [required] [] [$($requirements:expr_2021)?]) => {
        $crate::facade::application_operation::WorkflowPosture::Program
    };
    (@posture [] [] [$($requirements:expr_2021)?]) => {
        $crate::facade::application_operation::WorkflowPosture::Direct
    };
}
