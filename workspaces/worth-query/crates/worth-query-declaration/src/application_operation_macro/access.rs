//! One typed operation access declaration supplies capabilities and schema projection.

#[doc(hidden)]
#[macro_export]
macro_rules! __worth_query_operation_access {
    (@recurring ($Operation:ident $($operation:tt)*) [$markers:path] { $($authorization:tt)* }
        { $($kind:ident: [$($Member:tt)*];)* }
    ) => {
        $($crate::__worth_query_operation_access!(@recurring_hook $kind);)*
        $markers!($Operation $($kind: [$($Member)*];)*);
        $crate::__worth_query_operation_access!($Operation $($operation)*
            [] { $($kind: [$($Member)*];)* $($authorization)* }
        );
    };
    (@recurring_hook principal_only) => {
        compile_error!("a recurring hook declares authorization on its rule");
    };
    (@recurring_hook requires_abilities) => {
        compile_error!("a recurring hook declares authorization on its rule");
    };
    (@recurring_hook $kind:ident) => {};
    (@generic_action $scope:tt $header:tt [$Schema:ty];
        { $($kind:ident: [$($Member:tt)*];)* }
    ) => {
        $($crate::__worth_query_operation_access!(@capabilities $kind $header [$($Member)*]);)*
        $crate::__worth_query_operation_access!(@generic_action_impl $scope $header [$Schema];
            { $($kind: [$($Member)*];)* }
        );
    };
    (@generic_action_impl $scope:tt ([$($parameters:tt)*] [$($constraints:tt)*] [$Operation:ty]) [$Schema:ty];
        { $($kind:ident: [$($Member:tt)*];)* }
    ) => {
        impl $($parameters)* $crate::facade::application_schema::ApplicationDeclaredOperation<$Schema>
            for $Operation $($constraints)*
        {
            fn declare_access(
                schema: $crate::facade::application_schema::ApplicationSchemaDeclarationBuilder<$Schema>,
            ) -> $crate::facade::application_schema::ApplicationSchemaDeclarationBuilder<$Schema> {
                schema.operation_access_set(|schema| {
                    let operation = Self::reference();
                    $(let schema = $crate::__worth_query_operation_access!(
                        @register_scoped $scope $kind schema operation [$($Member)*]
                    );)*
                    let _ = operation;
                    schema
                })
            }
        }
    };
    (@capability $Operation:ident $Capability:ident [$($Member:ty),*]) => {
        $(impl $crate::facade::application_schema::$Capability<$Operation> for $Member {})*
    };
    (@capability ([$($parameters:tt)*] [$($constraints:tt)*] [$Operation:ty])
        $Capability:ident [$($Member:ty),*]
    ) => {
        $crate::__worth_query_operation_access!(@each_capability
            ([$($parameters)*] [$($constraints)*] [$Operation] $Capability) [$($Member),*]
        );
    };
    (@each_capability $header:tt [$($Member:ty),*]) => {
        $($crate::__worth_query_operation_access!(@one_capability $header $Member);)*
    };
    (@one_capability ([$($parameters:tt)*] [$($constraints:tt)*] [$Operation:ty] $Capability:ident)
        $Member:ty
    ) => {
        impl $($parameters)* $crate::facade::application_schema::$Capability<$Operation>
            for $Member $($constraints)* {}
    };
    (@generic $Operation:ident for $Schema:ident: $Binding:path;
        { $($kind:ident: [$($Member:tt)*];)* }
        $(; inherited_access: |$schema:ident, $operation:ident| $inherited:block)?
    ) => {
        $($crate::__worth_query_operation_access!(@capabilities $kind $Operation [$($Member)*]);)*
        impl<$Schema: $Binding> $crate::facade::application_schema::ApplicationDeclaredOperation<$Schema>
            for $Operation
        {
            fn declare_access(
                schema: $crate::facade::application_schema::ApplicationSchemaDeclarationBuilder<$Schema>,
            ) -> $crate::facade::application_schema::ApplicationSchemaDeclarationBuilder<$Schema> {
                schema.operation_access_set(|schema| {
                    let operation = Self::reference::<$Schema>();
                    $(let schema = $crate::__worth_query_operation_access!(
                        @register $kind schema operation [$($Member)*]
                    );)*
                    let _ = operation;
                    $(let schema = { let $schema = schema; let $operation = operation; $inherited };)?
                    schema
                })
            }
        }
    };
    ($Operation:ident for $Schema:ty, input $InputBinding:path; $scope:tt
        { $($kind:ident: [$($Member:tt)*];)* }
    ) => {
        $( $crate::__worth_query_operation_access!(@capabilities $kind $Operation [$($Member)*]); )*
        impl $crate::facade::application_schema::ApplicationDeclaredOperation<$Schema>
            for $Operation
        {
            fn declare_access(
                schema: $crate::facade::application_schema::ApplicationSchemaDeclarationBuilder<$Schema>,
            ) -> $crate::facade::application_schema::ApplicationSchemaDeclarationBuilder<$Schema> {
                schema.operation_access_set(|schema| {
                    let operation = Self::reference();
                    $( let schema = $crate::__worth_query_operation_access!(
                        @register_scoped $scope $kind schema operation [$($Member)*]
                    ); )*
                    let _ = operation;
                    schema
                })
            }
        }
    };
    (@capabilities read_entities $Operation:tt [$($Member:ty),*]) => {
        $crate::__worth_query_operation_access!(@capability $Operation OperationReads [$($Member),*]);
    };
    (@register read_entities $schema:ident $operation:ident [$($Member:ty),*]) => {
        $schema$(.operation_read_entity($operation, $crate::facade::application_schema::ApplicationEntityRef::<_, $Member>::from_schema_identifier(
            <$Member as $crate::facade::application_schema::fragment::Entity>::NAME
        )))*
    };
    (@capabilities read_fields $Operation:tt [$($Member:expr),* $(,)?]) => {};
    (@register read_fields $schema:ident $operation:ident [$($Member:expr),* $(,)?]) => {
        $schema$(.operation_read_field($operation, $Member))*
    };
    (@capabilities read_relation_fields $Operation:tt [$($Member:expr),* $(,)?]) => {};
    (@register read_relation_fields $schema:ident $operation:ident [$($Member:expr),* $(,)?]) => {
        $schema$(.operation_read_relation_field($operation, $Member))*
    };
    (@capabilities read_relations $Operation:tt [$($Member:ty),*]) => {
        $crate::__worth_query_operation_access!(@capability $Operation OperationReads [$($Member),*]);
    };
    (@register read_relations $schema:ident $operation:ident [$($Member:ty),*]) => {
        $schema$(.operation_read_relation($operation, <$Member>::reference()))*
    };
    (@capabilities read_derived_relations $Operation:tt [$($Member:ty),* $(,)?]) => {
        $crate::__worth_query_operation_access!(@capability $Operation OperationReads [$($Member),*]);
    };
    (@register read_derived_relations $schema:ident $operation:ident [$($Member:ty),* $(,)?]) => {
        $schema$(.operation_read_derived_relation($operation, <$Member>::reference()))*
    };
    (@capabilities read_component_sets $Operation:tt [$($Set:ty => $path:expr),* $(,)?]) => {
        $crate::__worth_query_operation_access!(@capability $Operation OperationReads [$($Set),*]);
    };
    (@register read_component_sets $schema:ident $operation:ident [$($Set:ty => $path:expr),* $(,)?]) => {
        $schema$(.operation_component_read(
            $crate::facade::application_schema::ApplicationOperationComponentReadDefinition::new(
                $operation, <$Set>::reference(), $path,
            )
        ))*
    };
    (@capabilities read_projected_component_sets $Operation:tt
        [$($Set:ty : $Domain:ty => $path:expr),* $(,)?]
    ) => {
        $crate::__worth_query_operation_access!(@capability $Operation OperationReads [$($Set),*]);
    };
    (@register read_projected_component_sets $schema:ident $operation:ident
        [$($Set:ty : $Domain:ty => $path:expr),* $(,)?]
    ) => {
        $schema$(.operation_component_read(
            $crate::facade::application_schema::ApplicationOperationComponentReadDefinition::projected(
                $operation, <$Set>::reference(), <$Domain>::reference(), $path,
            )
        ))*
    };
    (@capabilities writes $Operation:tt [$($Member:expr),* $(,)?]) => {};
    (@register_scoped [$scope:expr] writes $schema:ident $operation:ident [$($Member:expr),* $(,)?]) => {
        $schema$(.operation_write_in_scope($operation, $scope, $Member))*
    };
    (@register writes $schema:ident $operation:ident [$($Member:expr),* $(,)?]) => {
        $schema$(.operation_write($operation, $Member))*
    };
    (@capabilities write_records $Operation:tt [$($Row:ty),* $(,)?]) => {
        $crate::__worth_query_operation_access!(@capability $Operation OperationWrites [$($Row),*]);
    };
    (@register_scoped [$scope:expr] write_records $schema:ident $operation:ident [$($Row:ty),* $(,)?]) => {
        $schema$(.operation_write_record_columns_in_scope::<_, _, _, $Row>($operation, $scope))*
    };
    (@register write_records $schema:ident $operation:ident [$($Row:ty),* $(,)?]) => {
        $schema$(.operation_write_record_columns::<_, _, $Row>($operation))*
    };
    (@capabilities init_records $Operation:tt [$($Row:ty),* $(,)?]) => {};
    (@register_scoped [$scope:expr] init_records $schema:ident $operation:ident [$($Row:ty),* $(,)?]) => {
        $schema$(.operation_initialize_record_columns_in_scope::<_, _, _, $Row>($operation, $scope))*
    };
    (@register init_records $schema:ident $operation:ident [$($Row:ty),* $(,)?]) => {
        $schema$(.operation_initialize_record_columns::<_, _, $Row>($operation))*
    };
    (@register_scoped $scope:tt $kind:ident $schema:ident $operation:ident [$($Member:tt)*]) => {
        $crate::__worth_query_operation_access!(@register $kind $schema $operation [$($Member)*])
    };
    (@capabilities writes_relation_fields $Operation:tt [$($Member:ty => $field:expr),* $(,)?]) => {};
    (@register writes_relation_fields $schema:ident $operation:ident [$($Member:ty => $field:expr),* $(,)?]) => {
        $schema$(.operation_write_relation_field::<_, _, $Member>($operation, $field))*
    };
    (@capabilities writes_optional_records $Operation:tt [$($Member:expr),* $(,)?]) => {};
    (@register writes_optional_records $schema:ident $operation:ident [$($Member:expr),* $(,)?]) => {
        $schema$(.operation_write_optional_record($operation, $Member))*
    };
    (@capabilities reads_records $Operation:tt [$($Member:ty),* $(,)?]) => {};
    (@register reads_records $schema:ident $operation:ident [$($Member:ty),* $(,)?]) => {
        $schema$(.operation_read_declared_record::<_, _, $Member, _, _>($operation))*
    };
    (@capabilities writes_records $Operation:tt [$($Member:ty),* $(,)?]) => {};
    (@register writes_records $schema:ident $operation:ident [$($Member:ty),* $(,)?]) => {
        $schema$(.operation_write_declared_record::<_, _, $Member, _, _>($operation))*
    };
    (@capabilities removes $Operation:tt [$($Member:ty),* $(,)?]) => {
        $crate::__worth_query_operation_access!(@capability $Operation OperationRemovesAspects [$($Member),*]);
    };
    (@register removes $schema:ident $operation:ident [$($Member:ty),* $(,)?]) => {
        $schema$(.operation_remove_declared_aspect::<_, _, $Member, _, _>($operation))*
    };
    (@capabilities reads_one_of $Operation:tt [$($Group:ty),* $(,)?]) => {};
    (@register reads_one_of $schema:ident $operation:ident [$($Group:ty),* $(,)?]) => {
        $schema$(.operation_read_one_of::<_, _, $Group, _, _>($operation))*
    };
    (@capabilities writes_one_of $Operation:tt [$($Group:ty),* $(,)?]) => {};
    (@register writes_one_of $schema:ident $operation:ident [$($Group:ty),* $(,)?]) => {
        $schema$(.operation_write_one_of::<_, _, $Group, _, _>($operation))*
    };
    (@capabilities removes_one_of $Operation:tt [$($Group:ty),* $(,)?]) => {};
    (@register removes_one_of $schema:ident $operation:ident [$($Group:ty),* $(,)?]) => {
        $schema$(.operation_remove_one_of::<_, _, $Group, _, _>($operation))*
    };
    (@capabilities expects_version $Operation:tt [$($Member:expr),* $(,)?]) => {};
    (@register expects_version $schema:ident $operation:ident [$($Member:expr),* $(,)?]) => {
        $schema$(.operation_expected_version($operation, $Member))*
    };
    (@capabilities expects_fact $Operation:tt [$($Member:expr),* $(,)?]) => {};
    (@register expects_fact $schema:ident $operation:ident [$($Member:expr),* $(,)?]) => {
        $schema$(.operation_expected_fact($operation, $Member))*
    };
    (@capabilities creates $Operation:tt [$($Member:ty),*]) => {
        $crate::__worth_query_operation_access!(@capability $Operation OperationCreates [$($Member),*]);
    };
    (@register creates $schema:ident $operation:ident [$($Member:ty),*]) => {
        $schema$(.operation_create($operation, $crate::facade::application_schema::ApplicationEntityRef::<_, $Member>::from_schema_identifier(
            <$Member as $crate::facade::application_schema::fragment::Entity>::NAME
        )))*
    };
    (@capabilities deletes $Operation:tt [$($Member:ty),*]) => {
        $crate::__worth_query_operation_access!(@capability $Operation OperationDeletes [$($Member),*]);
    };
    (@register deletes $schema:ident $operation:ident [$($Member:ty),*]) => {
        $schema$(.operation_delete($operation, $crate::facade::application_schema::ApplicationEntityRef::<_, $Member>::from_schema_identifier(
            <$Member as $crate::facade::application_schema::fragment::Entity>::NAME
        )))*
    };
    (@capabilities links $Operation:tt [$($Member:ty),*]) => {
        $crate::__worth_query_operation_access!(@capability $Operation OperationLinks [$($Member),*]);
    };
    (@register links $schema:ident $operation:ident [$($Member:ty),*]) => {
        $schema$(.operation_link($operation, <$Member>::reference()))*
    };
    (@capabilities unlinks $Operation:tt [$($Member:ty),*]) => {
        $crate::__worth_query_operation_access!(@capability $Operation OperationUnlinks [$($Member),*]);
    };
    (@register unlinks $schema:ident $operation:ident [$($Member:ty),*]) => {
        $schema$(.operation_unlink($operation, <$Member>::reference()))*
    };
    (@capabilities emits $Operation:tt [$($Member:ty),*]) => {
        $crate::__worth_query_operation_access!(@capability $Operation OperationEmits [$($Member),*]);
    };
    (@register emits $schema:ident $operation:ident [$($Member:ty),*]) => {
        $schema$(.operation_emit($operation, <$Member>::reference()))*
    };
    (@capabilities principal_only $Operation:tt []) => {};
    (@register principal_only $schema:ident $operation:ident []) => {
        $schema.operation_requires_principal($operation)
    };
    (@capabilities requires_abilities $Operation:tt [$($Ability:ty),*]) => {
        $crate::__worth_query_operation_access!(@capability $Operation OperationRequiresAbility [$($Ability),*]);
    };
    (@register requires_abilities $schema:ident $operation:ident [$($Ability:ty),*]) => {
        $schema$(.operation_requires_ability($operation, <$Ability>::reference()))*
    };
}
