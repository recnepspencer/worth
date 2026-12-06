use super::{execution, schema::*, Failure, Target};
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_operation::*,
    application_schema::{fragment::*, UnitApplicationValueBinding},
    WorthQueryAction,
};
use worth_query_host::facade::{application_contribution::*, primary_graph::*};

const INPUT_REUSE: Option<WorthQueryProducerInputReuseContract> =
    Some(WorthQueryProducerInputReuseContract::canonical_bitwise(
        WorthQueryDecisionContextDependencies::NONE,
    ));
const RELATIONAL: Option<&[WorthQueryOperationDurableCapability]> =
    Some(&[WorthQueryOperationDurableCapability::RelationalMutation]);

pub struct Derive;

macro_rules! family {
    (
        $family:ident, $demand:ident, $profile:literal, $upstream:ident, $upstream_row:ident, $upstream_of:ident,
        $output:ident, $facts:ident, $row:ident, $relation:ident, $map:expr,
        $create:ident, $create_args:ident, $create_op:ident, $create_binding:ident,
        $create_roles:ident, $created:ident, $initial:ident, $initial_identity:literal,
        $update:ident, $update_args:ident, $update_op:ident, $update_binding:ident,
        $update_roles:ident, $kept:ident, $preserve:ident, $preserve_identity:literal
    ) => {
        pub struct $family;
        impl WorthQueryProducerOutputFamily<Schema> for $family {
            type Source = ReadOwnerBinding;
            type Entity = $output;
            const IDENTITY: &'static str = $profile;
            const SUPPORTED: &'static [WorthQueryProducerApplicability] = &[
                WorthQueryProducerApplicability::new($profile, WorthQueryProducerLifecyclePosture::Initial),
                WorthQueryProducerApplicability::new($profile, WorthQueryProducerLifecyclePosture::Preserve),
            ];
            fn profile_kind(_: &OwnerView) -> &'static str {
                $profile
            }
        }

        #[derive(Clone)]
        pub struct $demand(pub u64);
        impl WorthQueryApplicationOutputDemand<Schema> for $demand {
            type OutputFamily = $family;
            fn source_intent(&self) -> ReadOwner {
                ReadOwner { owner: self.0 }
            }
        }

        #[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
        #[worth_query(
            schema = Schema, context = Local, namespace = RECORDS, member, principal_only,
            input = $create_args, operation = $create_op, binding = $create_binding,
            result = UnitApplicationValueBinding, decision = (Target<Owner>, u64),
            outputs = $create_roles, require_from_query = ReadOwnerQuery,
            access(read_entities: [Owner, $upstream];
                   read_fields: [OwnerRow::COL.id, $upstream_row::COL.key, $upstream_row::COL.value];
                   read_relations: [$upstream_of];
                   creates: [$output]; writes_records: [$facts]; links: [$relation];)
        )]
        pub struct $create {
            #[worth_query(scope = OwnerRow::COL.id)]
            pub owner: u64,
            pub key: String,
            pub edit: u64,
        }

        #[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
        #[worth_query(
            schema = Schema, context = Local, namespace = RECORDS, member, principal_only,
            input = $update_args, operation = $update_op, binding = $update_binding,
            result = UnitApplicationValueBinding, decision = (Target<$output>, u64),
            outputs = $update_roles, require_from_query = ReadOwnerQuery,
            access(read_entities: [Owner, $upstream, $output];
                   read_fields: [OwnerRow::COL.id, $upstream_row::COL.key, $upstream_row::COL.value, $row::COL.value];
                   read_relations: [$upstream_of]; writes: [$row::COL.value];)
        )]
        pub struct $update {
            #[worth_query(scope = OwnerRow::COL.id)]
            pub owner: u64,
            pub key: String,
            pub edit: u64,
        }

        output_role!($output, $create_roles, $created, WorthQueryCreateOutput);
        output_role!($output, $update_roles, $kept, WorthQueryPreserveOutput);
        producer!($family, $create, $create_binding, $created, $initial, $initial_identity, Initial);
        producer!($family, $update, $update_binding, $kept, $preserve, $preserve_identity, Preserve);

        impl OperationHandler<Schema, $create_binding> for Derive {
            fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
                RELATIONAL
            }

            fn decide(
                &self, input: &$create, reader: &mut DecisionReader<'_, '_, '_, Schema, $create_binding>,
            ) -> Result<(Target<Owner>, u64), Failure> {
                let source = reader.resolve_entity(OwnerRow::COL.id, input.owner).map_err(execution)?;
                let upstream = reader.owned_child_by_key($upstream_of, &source, &input.key)
                    .map_err(execution)?.expect("the upstream stage published");
                let value = reader.field(&upstream, $upstream_row::COL.value)
                    .map_err(execution)?.expect("the upstream value");
                Ok((reader.mutation_target(&source).map_err(execution)?, ($map)(value)))
            }

            fn build_candidate(
                &self, input: &$create, (source, value): (Target<Owner>, u64),
                writer: &mut CandidateWriter<'_, Schema, $create_binding>,
            ) -> Result<(), Failure> {
                let source = writer.projected_entity(&source).map_err(execution)?;
                let key = WorthQueryApplicationEntityKey::new(format!("{}-{}", $profile, input.key))
                    .map_err(execution)?;
                let output = writer.create_entity_in_context(&source, $output::reference(), key)
                    .map_err(execution)?;
                let mut view = writer.fragment(Records).map_err(execution)?;
                view.write(&output.for_fragment(), $facts, &$row {
                    key: input.key.clone(),
                    value,
                }, &mut |_, _| Ok(())).map_err(execution)?;
                view.link(&output.for_fragment(), $relation, &source.for_fragment()).map_err(execution)?;
                writer.create_output::<$created>(&output).map_err(execution)
            }
        }

        impl OperationHandler<Schema, $update_binding> for Derive {
            fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
                RELATIONAL
            }

            fn decide(
                &self, input: &$update, reader: &mut DecisionReader<'_, '_, '_, Schema, $update_binding>,
            ) -> Result<(Target<$output>, u64), Failure> {
                let owner = reader.resolve_entity(OwnerRow::COL.id, input.owner).map_err(execution)?;
                let upstream = reader.owned_child_by_key($upstream_of, &owner, &input.key)
                    .map_err(execution)?.expect("the upstream stage published");
                let value = reader.field(&upstream, $upstream_row::COL.value)
                    .map_err(execution)?.expect("the upstream value");
                let prior = reader.prior_output_preserved_or_created::<$update_binding, $kept, $create_binding, $created>()
                    .map_err(execution)?;
                reader.field(&prior, $row::COL.value).map_err(execution)?;
                Ok((reader.write_target(&prior).map_err(execution)?, ($map)(value)))
            }

            fn build_candidate(
                &self, _: &$update, (output, value): (Target<$output>, u64),
                writer: &mut CandidateWriter<'_, Schema, $update_binding>,
            ) -> Result<(), Failure> {
                let output = writer.projected_entity(&output).map_err(execution)?;
                writer.write_field(&output, $row::COL.value, value).map_err(execution)?;
                writer.preserve_output::<$kept>(&output).map_err(execution)
            }
        }
    };
}

macro_rules! output_role {
    ($entity:ident, $contract:ident, $role:ident, $action:ident) => {
        pub struct $contract;
        pub struct $role;
        impl WorthQueryApplicationOutputRole for $role {
            type Schema = Schema;
            type Contract = $contract;
            type Entity = $entity;
            type Action = $action;
            type Cardinality = WorthQueryExactlyOneOutput;
            const NAME: &'static str = "value";
        }
        impl ApplicationMutationOutputContract<Schema> for $contract {
            const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] =
                &[<$role as WorthQueryApplicationDeclaredOutputRole>::DESCRIPTOR];
        }
    };
}

macro_rules! producer {
    ($family:ident, $intent:ident, $binding:ident, $role:ident, $producer:ident,
     $identity:literal, $posture:ident) => {
        pub struct $producer;
        impl WorthQueryApplicationProducerBinding<Schema> for $producer {
            type Operation = $binding;
            type OutputFamily = $family;
            type Provider = Derive;
            type OutputRole = $role;
            const IDENTITY: &'static str = $identity;
            const APPLICABILITY: &'static [WorthQueryProducerApplicability] =
                &[WorthQueryProducerApplicability::new(
                    $family::IDENTITY,
                    WorthQueryProducerLifecyclePosture::$posture,
                )];
            const REQUIRED_INVARIANTS: &'static [WorthQueryProducerInvariantRequirement] = &[];
            const REUSE_POLICY: &'static str = "exact-source";
            const FRESH_EVALUATION: bool = true;
            const INPUT_REUSE: Option<WorthQueryProducerInputReuseContract> = INPUT_REUSE;
        }
        impl WorthQueryApplicationProducerProvider<Schema, $producer> for Derive {
            type DenialValue = WorthQueryUndeclaredProducerDenial;
            const SEMANTIC_IDENTITY: &'static str = $identity;
            fn operation_input(&self, view: &OwnerView) -> $intent {
                $intent {
                    owner: view.owner,
                    key: view.key.clone(),
                    edit: view.edit,
                }
            }
            fn idempotency_key(&self, _: &OwnerView, identity: &[u8; 32]) -> u64 {
                u64::from_le_bytes(identity[..8].try_into().unwrap())
            }
        }
    };
}

family!(
    FirstFamily,
    FirstDemand,
    "coupled-publication.first",
    Input,
    InputRow,
    InputOf,
    First,
    FirstFacts,
    FirstRow,
    FirstOf,
    |value| value + 10,
    CreateFirst,
    CreateFirstArgs,
    CreateFirstOp,
    CreateFirstBinding,
    FirstCreation,
    CreatedFirst,
    InitialFirst,
    "coupled-publication.initial-first",
    UpdateFirst,
    UpdateFirstArgs,
    UpdateFirstOp,
    UpdateFirstBinding,
    FirstUpdate,
    KeptFirst,
    PreserveFirst,
    "coupled-publication.preserve-first"
);
family!(
    SecondFamily,
    SecondDemand,
    "coupled-publication.second",
    First,
    FirstRow,
    FirstOf,
    Second,
    SecondFacts,
    SecondRow,
    SecondOf,
    |value| value * 2,
    CreateSecond,
    CreateSecondArgs,
    CreateSecondOp,
    CreateSecondBinding,
    SecondCreation,
    CreatedSecond,
    InitialSecond,
    "coupled-publication.initial-second",
    UpdateSecond,
    UpdateSecondArgs,
    UpdateSecondOp,
    UpdateSecondBinding,
    SecondUpdate,
    KeptSecond,
    PreserveSecond,
    "coupled-publication.preserve-second"
);
