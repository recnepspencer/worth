//! Pre-effect selection from genuine native candidate touches, with explicit full reconstruction.
use super::*;
use crate::domain_computation::primary_graph::application_attempt::retained_decision_facts::StorageControl;
use crate::domain_computation::primary_graph::application_attempt::retained_decision_facts::StoreDenial;
use crate::domain_computation::primary_graph::output_lineage::invalidation::PostconditionCarry;
use worth_relational::facade::mvcc::PreparedRelationalCommitCandidate;
pub(super) enum Preparation {
    Full(FullSourceFactRebase),
    FullPayload {
        facts: FactPayload,
        moved: Arc<[usize]>,
    },
    Pending {
        facts: FactPayload,
        moved: Arc<[usize]>,
        carry: PostconditionCarry,
    },
    Selected(selected::SelectedRebase),
}
impl PreparedSourceFactRebase {
    /// Recovery retains the immutable pre-effect facts, and rebases them on
    /// the exact performed settlement rather than trusting a provisional pin.
    pub(crate) fn settlement_checkpoint_seed(&self) -> (Option<Vec<u8>>, &[usize]) {
        use crate::domain_computation::primary_graph::application_checkpoint::facts::encode;
        match &self.preparation {
            Preparation::Full(full) => (encode(&full.facts), &full.moved_by_own_effect),
            Preparation::FullPayload { facts, moved }
            | Preparation::Pending { facts, moved, .. } => (encode(facts), moved),
            Preparation::Selected(selected) => {
                let (facts, moved) = selected.original_facts();
                (encode(facts), moved)
            }
        }
    }

    pub fn prepare_settlement_recovery(
        facts: FactPayload,
        moved: Arc<[usize]>,
        control: StorageControl<'_, '_>,
    ) -> Result<Self, PreparedRebaseDenial> {
        // Checkpoint facts have opaque storage. Reconstruct a native body
        // under the recovery request before asking for a selected patch.
        let mut native = NativeFactPayloadBuilder::allocate(facts.len(), control)?;
        for fact in facts.iter() {
            control.check_live()?;
            native.push(fact.clone())?;
        }
        Ok(Self {
            preparation: Preparation::Selected(selected::SelectedRebase::prepare_full(
                native.seal()?,
                moved,
                control,
            )?),
            performed_input_facts: None,
            retain_output_field_evidence: false,
            predecessor: None,
        })
    }

    pub fn with_predecessor(
        mut self,
        predecessor: Option<worth_relational::facade::mvcc::RelationalRequiredOutputPublication>,
    ) -> Self {
        self.predecessor = predecessor;
        self
    }

    pub fn retaining_output_field_evidence(mut self, requested: bool) -> Self {
        self.retain_output_field_evidence = requested;
        self
    }
    pub fn retains_output_field_evidence(&self) -> bool {
        self.retain_output_field_evidence
    }

    /// Immutable pre-effect field copies retain their original producer funding.
    pub fn performed_input_facts(&self) -> Option<FactPayload> {
        self.performed_input_facts.clone()
    }

    pub fn admit_correction(
        facts: FactPayload,
        control: StorageControl<'_, '_>,
    ) -> Result<Self, PreparedRebaseDenial> {
        Self::full_payload(facts, Arc::from([]), control)
    }
    pub fn admit(
        facts: Vec<WorthQueryApplicationObservedFact>,
        moved: Arc<[usize]>,
        control: StorageControl<'_, '_>,
    ) -> Result<Self, PreparedRebaseDenial> {
        Ok(Self {
            preparation: Preparation::Full(FullSourceFactRebase::admit(facts, moved, control)?),
            performed_input_facts: None,
            retain_output_field_evidence: false,
            predecessor: None,
        })
    }
    pub fn admit_output(
        facts: FactPayload,
        moved: Arc<[usize]>,
        carry: Option<PostconditionCarry>,
        performed_input_facts: Option<FactPayload>,
        control: StorageControl<'_, '_>,
    ) -> Result<Self, PreparedRebaseDenial> {
        control.check_live()?;
        let mut prepared = match carry {
            Some(carry) if carry.prefix() <= facts.len() => Ok(Self {
                preparation: Preparation::Pending {
                    facts,
                    moved,
                    carry,
                },
                performed_input_facts: None,
                retain_output_field_evidence: false,
                predecessor: None,
            }),
            _ => Self::full_payload(facts, moved, control),
        }?;
        prepared.performed_input_facts = performed_input_facts;
        Ok(prepared)
    }
    fn full_payload(
        facts: FactPayload,
        moved: Arc<[usize]>,
        control: StorageControl<'_, '_>,
    ) -> Result<Self, PreparedRebaseDenial> {
        control.check_live()?;
        Ok(Self {
            preparation: Preparation::FullPayload { facts, moved },
            performed_input_facts: None,
            retain_output_field_evidence: false,
            predecessor: None,
        })
    }
    pub fn prepare_candidate(
        self,
        candidate: &PreparedRelationalCommitCandidate,
        runtime: &worth_relational::facade::runtime::RelationalRuntime,
        before: &worth_relational::facade::snapshots::SnapshotHandle,

        control: StorageControl<'_, '_>,
    ) -> Result<Self, PreparedRebaseDenial> {
        let predecessor = self.predecessor;
        let performed_input_facts = self.performed_input_facts;
        let retain_output_field_evidence = self.retain_output_field_evidence;
        let preparation = match self.preparation {
            Preparation::FullPayload { facts, moved } => {
                return Ok(Self {
                    preparation: Preparation::Selected(selected::SelectedRebase::prepare_full(
                        facts, moved, control,
                    )?),
                    performed_input_facts,
                    retain_output_field_evidence,
                    predecessor,
                })
            }
            preparation => preparation,
        };
        let Preparation::Pending {
            facts,
            moved,
            carry,
        } = preparation
        else {
            return Ok(Self {
                preparation,
                performed_input_facts,
                retain_output_field_evidence,
                predecessor,
            });
        };
        control.check_live()?;
        if !carry
            .matches_publication_source(runtime, before)
            .map_err(PreparedRebaseDenial::Admission)?
        {
            crate::domain_computation::primary_graph::fact_verification_observation::native_completion_decline("postcondition-publication-source");
            return Ok(Self {
                preparation: Preparation::Selected(selected::SelectedRebase::prepare_full(
                    facts, moved, control,
                )?),
                performed_input_facts,
                retain_output_field_evidence,
                predecessor,
            });
        }
        control.check_live()?;
        let selection = candidate
            .with_prepared_descriptive_touches(|touches| {
                carry.select(touches, facts.len(), &moved, control)
            })
            .ok_or(StoreDenial::ConflictingBody)??;
        let Some(selection) = selection else {
            return Ok(Self {
                preparation: Preparation::Selected(selected::SelectedRebase::prepare_full(
                    facts, moved, control,
                )?),
                performed_input_facts,
                retain_output_field_evidence,
                predecessor,
            });
        };
        Ok(Self {
            preparation: Preparation::Selected(selected::SelectedRebase::prepare(
                facts,
                moved,
                carry,
                selection.ordinals,
                selection.basis,
                control,
            )?),
            performed_input_facts,
            retain_output_field_evidence,
            predecessor,
        })
    }
}
#[allow(clippy::too_many_arguments)]
pub(super) fn rebase(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    prepared: PreparedSourceFactRebase,
    retired: &BTreeSet<EntityId>,
    producer: bool,

    control: StorageControl<'_, '_>,
) -> RebasedSourceFacts {
    match prepared.preparation {
        Preparation::Full(full) => rebase_walk::rebase(
            execution,
            runtime,
            snapshot,
            full,
            retired,
            producer,
            prepared.predecessor.as_ref(),
        ),
        Preparation::Selected(selected) => selected.rebase(
            execution,
            runtime,
            snapshot,
            retired,
            producer,
            prepared.predecessor.as_ref(),
            control,
        ),
        Preparation::Pending { .. } | Preparation::FullPayload { .. } => {
            unreachable!("native candidate selection precedes publication")
        }
    }
}

pub mod court_doors_for_test;
