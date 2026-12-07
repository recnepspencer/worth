use super::{edit::*, schema::*};
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{application_operation::*, application_schema::*, WorthQueryAction};
use worth_query_host::facade::{application_contribution::*, primary_graph::*};

const FAMILY: &str = "derived-output-history.output";
const INITIAL: WorthQueryProducerApplicability =
    WorthQueryProducerApplicability::new(FAMILY, WorthQueryProducerLifecyclePosture::Initial);
const PRESERVE: WorthQueryProducerApplicability =
    WorthQueryProducerApplicability::new(FAMILY, WorthQueryProducerLifecyclePosture::Preserve);

pub struct OutputFamily;
impl WorthQueryProducerOutputFamily<Schema> for OutputFamily {
    type Source = ReadInputBinding;
    type Entity = OutputSet;
    const IDENTITY: &'static str = FAMILY;
    const SUPPORTED: &'static [WorthQueryProducerApplicability] = &[INITIAL, PRESERVE];

    fn profile_kind(_: &InputView) -> &'static str {
        FAMILY
    }
}

#[derive(Clone)]
pub struct Demand(pub u64);
impl WorthQueryApplicationOutputDemand<Schema> for Demand {
    type OutputFamily = OutputFamily;
    fn source_intent(&self) -> ReadInput {
        ReadInput { id: self.0 }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(schema = Schema, context = Context, namespace = HISTORY, member, principal_only,
    input = CreateSetValue, operation = CreateSetOp, binding = CreateSetBinding,
    result = UnitApplicationValueBinding, decision = Target<Input>,
    outputs = CreateOutputs, require_from_query = ReadInputQuery,
    access(
        read_entities: [Input];
        read_fields: [InputRow::COL.id];
        creates: [OutputSet, OutputItem];
        writes_records: [SetFacts, ItemFacts];
        links: [SetOf, ItemOf];
    )
)]
pub struct CreateSet {
    #[worth_query(scope = InputRow::COL.id)]
    pub id: u64,
    pub value: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(schema = Schema, context = Context, namespace = HISTORY, member, principal_only,
    input = RefreshSetValue, operation = RefreshSetOp, binding = RefreshSetBinding,
    result = UnitApplicationValueBinding, decision = RefreshTargets,
    outputs = RefreshOutputs, require_from_query = ReadInputQuery,
    access(
        read_entities: [Input, OutputSet, OutputItem];
        read_fields: [InputRow::COL.id, InputRow::COL.value, ItemRow::COL.value];
        writes: [ItemRow::COL.value];
    )
)]
pub struct RefreshSet {
    #[worth_query(scope = InputRow::COL.id)]
    pub id: u64,
    pub value: u64,
}

macro_rules! outputs {
    ($contract:ident, $set:ident, $items:ident, $action:ty) => {
        pub struct $contract;
        pub struct $set;
        pub struct $items;
        impl WorthQueryApplicationOutputRole for $set {
            type Schema = Schema;
            type Contract = $contract;
            type Entity = OutputSet;
            type Action = $action;
            type Cardinality = WorthQueryExactlyOneOutput;
            const NAME: &'static str = "set";
        }
        impl WorthQueryApplicationOutputRoleFamily for $items {
            type Schema = Schema;
            type Contract = $contract;
            type Entity = OutputItem;
            const PREFIX: &'static str = "item.";
            const POSTURES: ApplicationMutationOutputPostureSet =
                ApplicationMutationOutputPostureSet::ALL;
            const MINIMUM: usize = 0;
        }
        impl ApplicationMutationOutputContract<Schema> for $contract {
            const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] = &[$set::DESCRIPTOR];
            const ROLE_FAMILIES: &'static [ApplicationMutationOutputRoleFamilyDescriptor] =
                &[$items::DESCRIPTOR];
        }
    };
}
outputs!(
    CreateOutputs,
    CreatedSet,
    CreatedItems,
    WorthQueryCreateOutput
);
outputs!(
    RefreshOutputs,
    PreservedSet,
    PreservedItems,
    WorthQueryPreserveOutput
);

pub struct Provider;
macro_rules! producer {
    ($producer:ident, $identity:literal, $binding:ident, $intent:ident, $set:ident, $posture:ident) => {
        pub struct $producer;
        impl WorthQueryApplicationProducerBinding<Schema> for $producer {
            type Operation = $binding;
            type OutputFamily = OutputFamily;
            type Provider = Provider;
            type OutputRole = $set;
            const IDENTITY: &'static str = $identity;
            const APPLICABILITY: &'static [WorthQueryProducerApplicability] = &[$posture];
            const REQUIRED_INVARIANTS: &'static [WorthQueryProducerInvariantRequirement] = &[];
            const REUSE_POLICY: &'static str = "exact-source";
            const OWNERSHIP: ProducerPublicationOwnership =
                ProducerPublicationOwnership::SourceScopeCascade;
            const FRESH_EVALUATION: bool = true;
            const INPUT_REUSE: Option<WorthQueryProducerInputReuseContract> =
                Some(WorthQueryProducerInputReuseContract::canonical_bitwise(
                    WorthQueryDecisionContextDependencies::NONE,
                ));
        }
        impl WorthQueryApplicationProducerProvider<Schema, $producer> for Provider {
            type DenialValue = WorthQueryUndeclaredProducerDenial;
            const SEMANTIC_IDENTITY: &'static str = $identity;
            fn operation_input(&self, source: &InputView) -> $intent {
                $intent {
                    id: source.id,
                    value: source.value,
                }
            }
            fn idempotency_key(&self, _: &InputView, identity: &[u8; 32]) -> u64 {
                u64::from_le_bytes(identity[..8].try_into().unwrap())
            }
        }
    };
}
producer!(
    Initial,
    "derived-output-history.initial",
    CreateSetBinding,
    CreateSet,
    CreatedSet,
    INITIAL
);
producer!(
    Preserve,
    "derived-output-history.preserve",
    RefreshSetBinding,
    RefreshSet,
    PreservedSet,
    PRESERVE
);

const RELATIONAL: Option<&[WorthQueryOperationDurableCapability]> =
    Some(&[WorthQueryOperationDurableCapability::RelationalMutation]);

impl OperationHandler<Schema, CreateSetBinding> for Provider {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        RELATIONAL
    }

    fn decide(
        &self,
        input: &CreateSet,
        reader: &mut DecisionReader<'_, '_, '_, Schema, CreateSetBinding>,
    ) -> Result<Target<Input>, Failure> {
        let source = reader
            .resolve_entity(InputRow::COL.id, input.id)
            .map_err(execution)?;
        reader.mutation_target(&source).map_err(execution)
    }

    fn build_candidate(
        &self,
        input: &CreateSet,
        source: Target<Input>,
        writer: &mut CandidateWriter<'_, Schema, CreateSetBinding>,
    ) -> Result<(), Failure> {
        let source = writer.projected_entity(&source).map_err(execution)?;
        let name = WorthQueryApplicationEntityKey::new("set").unwrap();
        let set = writer
            .create_entity_in_context(&source, OutputSet::reference(), name)
            .map_err(execution)?;
        writer
            .initialize_field(&set, SetRow::COL.id, input.id)
            .map_err(execution)?;
        writer
            .link(SetOf::reference(), "set", &set, &source)
            .map_err(execution)?;
        writer
            .create_output::<CreatedSet>(&set)
            .map_err(execution)?;
        for key in 0..6 {
            let suffix = key.to_string();
            let name = WorthQueryApplicationEntityKey::new(format!("item-{key}")).unwrap();
            let item = writer
                .create_entity_in_context(&source, OutputItem::reference(), name)
                .map_err(execution)?;
            writer
                .initialize_field(&item, ItemRow::COL.key, key)
                .map_err(execution)?;
            writer
                .initialize_field(&item, ItemRow::COL.value, input.value)
                .map_err(execution)?;
            writer
                .link(ItemOf::reference(), suffix.clone(), &item, &set)
                .map_err(execution)?;
            writer
                .create_member::<CreatedItems>(&suffix, &item)
                .map_err(execution)?;
        }
        Ok(())
    }
}

pub struct RefreshTargets {
    set: Target<OutputSet>,
    items: Vec<(String, Target<OutputItem>)>,
    value: u64,
}

impl OperationHandler<Schema, RefreshSetBinding> for Provider {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        RELATIONAL
    }

    fn decide(
        &self,
        input: &RefreshSet,
        reader: &mut DecisionReader<'_, '_, '_, Schema, RefreshSetBinding>,
    ) -> Result<RefreshTargets, Failure> {
        if input.id == super::INPUT
            && matches!(
                input.value,
                super::factless::FIRST_VALUE | super::factless::SECOND_VALUE
            )
        {
            let upstream = reader
                .resolve_entity(InputRow::COL.id, super::factless::UPSTREAM)
                .map_err(execution)?;
            let WorthQueryCurrentOutputSelection::Unique(_) = reader
                .current_output::<OutputFamily, _>(&upstream)
                .map_err(execution)?
            else {
                panic!("the dependent publication requires a current upstream set");
            };
        }
        let set = reader.prior_output_preserved_or_created::<RefreshSetBinding, PreservedSet, CreateSetBinding, CreatedSet>().map_err(execution)?;
        let set = reader.mutation_target(&set).map_err(execution)?;
        let mut items = Vec::new();
        if let Some(prior) = reader
            .prior_output_family_if_present::<RefreshSetBinding, PreservedItems>()
            .map_err(execution)?
        {
            for member in prior {
                let suffix = member.role().strip_prefix(PreservedItems::PREFIX).unwrap();
                items.push((
                    suffix.to_owned(),
                    reader.write_target(member.identity()).map_err(execution)?,
                ));
            }
        } else {
            for member in reader
                .prior_output_family::<CreateSetBinding, CreatedItems>()
                .map_err(execution)?
            {
                let suffix = member.role().strip_prefix(CreatedItems::PREFIX).unwrap();
                items.push((
                    suffix.to_owned(),
                    reader.write_target(member.identity()).map_err(execution)?,
                ));
            }
        }
        let adjustment = reader
            .resolve_entity(InputRow::COL.id, ADJUSTMENT)
            .map_err(execution)?;
        let adjustment = reader
            .field(&adjustment, InputRow::COL.value)
            .map_err(execution)?
            .expect("the adjustment input has a seeded value");
        Ok(RefreshTargets {
            set,
            items,
            value: input.value + adjustment,
        })
    }

    fn build_candidate(
        &self,
        _: &RefreshSet,
        targets: RefreshTargets,
        writer: &mut CandidateWriter<'_, Schema, RefreshSetBinding>,
    ) -> Result<(), Failure> {
        let set = writer.projected_entity(&targets.set).map_err(execution)?;
        writer
            .preserve_output::<PreservedSet>(&set)
            .map_err(execution)?;
        for (suffix, target) in targets.items {
            let item = writer.projected_entity(&target).map_err(execution)?;
            writer
                .preserve_member::<PreservedItems>(&suffix, &item)
                .map_err(execution)?;
            writer
                .write_field(&item, ItemRow::COL.value, targets.value)
                .map_err(execution)?;
        }
        Ok(())
    }
}
