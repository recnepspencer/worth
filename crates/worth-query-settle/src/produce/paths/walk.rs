//! Each path step is a dynamic keyed child node in `worth-signal`: parent
//! nodes publish direct child steps with their decided parent payload, so
//! unchanged subtrees cut off natively without replaying sibling reads.
use super::{codec, dispatch, exact, fetch, Below, Decide, Inputs, PathStep};
use crate::produce::dispatch::Source;
use crate::schema::UndecidedReason;
use std::collections::BTreeSet;
use worth_id::EntityId;
use worth_query_decl::lowering::{WorthPathProducer, WorthSettledRow};
use worth_query_decl::WorthBinaryValue;
use worth_query_decl::{lowering::OpenOf, EntityRef};
use worth_relational::Refusal;
use worth_relational::{DerivedReads, ProducerDefect, ProducerStop};
use worth_value::RawBytes;
use worth_value::Value;

#[derive(Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "worth.settled.path_step")]
struct StepPayload {
    containers: Vec<EntityId>,
    trail: Vec<EntityId>,
    parent: Option<RawBytes>,
    ancestor: bool,
}

pub(super) fn spawn_root(
    reads: &mut DerivedReads<'_, '_>,
    inputs: &Inputs,
    root: EntityId,
) -> Result<(), ProducerStop> {
    let cell = reads.path_field(root, inputs.start)?;
    let Some([Value::Entity(start)]) = cell.as_deref() else {
        return Ok(());
    };
    let members = reads.path_members(None, inputs.members, exact(&Value::Entity(*start))?)?;
    for member in members {
        let trail = vec![member];
        let payload = StepPayload {
            containers: vec![*start],
            trail: trail.clone(),
            parent: None,
            ancestor: false,
        };
        reads.spawn_child(step_key(root, &trail)?, fetch::bytes(&payload)?)?;
    }
    Ok(())
}

pub(super) fn settle_step<W: WorthPathProducer>(
    reads: &mut DerivedReads<'_, '_>,
    inputs: &Inputs,
    root: EntityId,
    raw_payload: &[u8],
    decide: &Decide<W>,
) -> Result<(), ProducerStop> {
    let spec: StepPayload = fetch::stored(raw_payload)?;
    let witnesses: BTreeSet<_> = spec
        .containers
        .iter()
        .copied()
        .chain(spec.trail.iter().copied())
        .chain([root])
        .collect();
    reads.disclosed_by(witnesses.clone(), false);
    let Some(&step_id) = spec.trail.last() else {
        return Err(ProducerDefect::Codec.into());
    };
    let root_ref: EntityRef<W::Root> = EntityRef::new(root).map_err(codec)?;
    let step_ref: EntityRef<W::Step> = EntityRef::new(step_id).map_err(codec)?;
    let trail_refs: Vec<EntityRef<W::Step>> = spec
        .trail
        .iter()
        .copied()
        .map(EntityRef::new)
        .collect::<Result<_, _>>()
        .map_err(codec)?;
    let parent_open: Option<OpenOf<W::Row>> = spec
        .parent
        .as_ref()
        .map(|raw| fetch::stored(raw.as_bytes()))
        .transpose()?;
    let too_deep = spec.trail.len() > usize::from(inputs.path.max_depth);
    let declared = if !too_deep || inputs.terminal.is_some() {
        reads.path_inner(step_id, inputs.path.inward.kind().get())?
    } else {
        None
    };
    let mut row = SettledStep {
        inputs,
        key: step_key(root, &spec.trail)?,
        root,
        witnesses,
        stats: crate::SettledWork {
            joined: 1,
            ..Default::default()
        },
    };
    if too_deep {
        return row.emit::<W>(reads, declared, Err(UndecidedReason::TooDeep));
    }
    let mut next = declared;
    let mut answer = if spec.ancestor {
        Err(UndecidedReason::Ancestor)
    } else {
        let at = PathStep {
            root: root_ref,
            step: step_ref,
            parent: parent_open.as_ref(),
            trail: &trail_refs,
        };
        let evaluated = {
            let mut references = BTreeSet::new();
            let answer = dispatch::evaluate(
                &inputs.manifest,
                Source::Path {
                    inputs,
                    reads,
                    visible: row.witnesses.clone(),
                    references: &mut references,
                },
                |access| decide(access, at),
            )?;
            match answer {
                Ok(None) => Ok(None),
                Ok(Some(reached)) => {
                    let below = match reached.below {
                        Below::Declared => None,
                        Below::Stop => Some(None),
                        Below::Substituted(id) if references.contains(&id.id()) => {
                            Some(Some(id.id()))
                        }
                        Below::Substituted(_) => return Err(reads.undisclosed_link()),
                    };
                    Ok(Some((reached.row, below)))
                }
                Err(refusal) => Err(Refusal::encode(&refusal)?),
            }
        };
        row.stats.executions = 1;
        match evaluated {
            Ok(None) => {
                inputs.meter.add(row.stats);
                return Ok(());
            }
            Ok(Some((row, below))) => {
                if let Some(below) = below {
                    next = below;
                }
                Ok(row)
            }
            Err(refusal) => Err(UndecidedReason::Refused(refusal)),
        }
    };
    // Stopping descent keeps this step's target. Substitution replaces it.
    let terminal = next.or(declared);
    if inputs.terminal.is_some()
        && let Some(id) = terminal
        && declared != terminal
        && !reads.path_target_exists(id)?
    {
        // A substitution needs the target as a witness. Without it there
        // is no disclosable step, just as when the target is hidden.
        inputs.meter.add(row.stats);
        return Ok(());
    }
    if let Some(inner) = next {
        if spec.containers.contains(&inner) {
            answer = Err(UndecidedReason::Cycle);
        } else {
            let members =
                reads.path_members(None, inputs.members, exact(&Value::Entity(inner))?)?;
            let mut next_containers = spec.containers;
            next_containers.push(inner);
            let next_parent = answer.as_ref().ok().map(fetch::bytes).transpose()?;
            let next_ancestor = answer.is_err();
            for member in members {
                let mut next_trail = spec.trail.clone();
                next_trail.push(member);
                let child = StepPayload {
                    containers: next_containers.clone(),
                    trail: next_trail.clone(),
                    parent: next_parent.clone(),
                    ancestor: next_ancestor,
                };
                reads.spawn_child(step_key(root, &next_trail)?, fetch::bytes(&child)?)?;
            }
        }
    }
    row.emit::<W>(reads, terminal, answer)
}

fn step_key(root: EntityId, trail: &[EntityId]) -> Result<RawBytes, ProducerStop> {
    let key = std::iter::once(root)
        .chain(trail.iter().copied())
        .flat_map(|id| id.to_le_bytes())
        .collect::<Vec<_>>();
    Ok(RawBytes::try_new(key).map_err(codec)?)
}

/// The one row a step settles, and what settling it cost.
struct SettledStep<'a> {
    inputs: &'a Inputs,
    key: RawBytes,
    root: EntityId,
    witnesses: BTreeSet<EntityId>,
    stats: crate::SettledWork,
}

impl SettledStep<'_> {
    fn emit<W: WorthPathProducer>(
        mut self,
        reads: &mut DerivedReads<'_, '_>,
        terminal: Option<EntityId>,
        mut answer: Result<OpenOf<W::Row>, UndecidedReason>,
    ) -> Result<(), ProducerStop> {
        let inputs = self.inputs;
        let owner = inputs.terminal.zip(terminal).map(|(at, id)| {
            self.witnesses.insert(id);
            (usize::from(at), Value::Entity(id))
        });
        if inputs.terminal.is_some() && owner.is_none() && answer.is_ok() {
            answer = Err(UndecidedReason::MissingTerminal);
        }
        self.stats.undecided = u64::from(answer.is_err());
        inputs.meter.add(self.stats);
        let slots = match answer {
            Ok(open) => Ok(W::Row::open_slots(open).map_err(codec)?),
            Err(reason) => Err(reason),
        };
        let root = (usize::from(inputs.partition), Value::Entity(self.root));
        super::super::settled::emit_settled(
            reads,
            (inputs.path.name(), &inputs.output),
            self.key,
            std::iter::once(root).chain(owner),
            slots,
            self.witnesses,
        )
    }
}
