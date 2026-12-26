//! Each path step is a dynamic keyed child node in `worth-signal`: parent
//! nodes publish direct child steps with their decided parent payload, so
//! unchanged subtrees cut off natively without replaying sibling reads.
use super::*;
use crate::schema::UndecidedReason;
use worth_query_decl::WorthBinaryValue;
use worth_value::InlineBytes;

#[derive(Eq, PartialEq, WorthBinaryValue)]
#[worth(namespace = "worth.settled.path_step")]
struct StepPayload {
    containers: Vec<EntityId>,
    trail: Vec<EntityId>,
    parent: Option<InlineBytes>,
    ancestor: bool,
}

pub(super) fn spawn_root(
    reads: &mut DerivedReads<'_, '_>,
    inputs: &Inputs,
    root: EntityId,
) -> Result<(), Unproduced> {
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
) -> Result<(), Unproduced> {
    let spec: StepPayload = fetch::stored(raw_payload)?;
    let Some(&step_id) = spec.trail.last() else {
        return Err(Unproduced::refused("empty path step trail"));
    };
    let root_ref: EntityRef<W::Root> = EntityRef::new(root).map_err(refusal)?;
    let step_ref: EntityRef<W::Step> = EntityRef::new(step_id).map_err(refusal)?;
    let trail_refs: Vec<EntityRef<W::Step>> = spec
        .trail
        .iter()
        .copied()
        .map(|id| EntityRef::new(id).map_err(refusal))
        .collect::<Result<_, _>>()?;
    let parent_open: Option<OpenOf<W::Row>> = spec
        .parent
        .as_ref()
        .map(|raw| fetch::stored(raw.as_bytes()))
        .transpose()?;
    let witnesses: BTreeSet<_> = spec
        .containers
        .iter()
        .copied()
        .chain(spec.trail.iter().copied())
        .chain([root])
        .collect();
    let mut stats = crate::PathStats {
        joined: 1,
        ..Default::default()
    };
    if spec.trail.len() > usize::from(inputs.path.max_depth) {
        stats.undecided = 1;
        inputs.meter.add(stats);
        return emit::<W>(
            reads,
            inputs,
            root,
            &spec.trail,
            witnesses,
            Err(UndecidedReason::TooDeep),
        );
    }
    let mut next = reads.path_inner(step_id, inputs.path.inward.kind().get())?;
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
            let mut forward = |op| direct_path(reads, op);
            let mut access = PathReads {
                inputs,
                visible: witnesses.clone(),
                references: BTreeSet::new(),
                read: &mut forward,
                producer: PhantomData,
            };
            match decide(&mut access, at) {
                Ok(None) => Ok(None),
                Ok(Some(reached)) => {
                    let below = match reached.below {
                        Below::Declared => Ok(None),
                        Below::Stop => Ok(Some(None)),
                        Below::Substituted(id) if access.references.contains(&id.id()) => {
                            Ok(Some(Some(id.id())))
                        }
                        Below::Substituted(_) => access.denied(),
                    };
                    below.map(|b| Some((reached.row, b)))
                }
                Err(error) => Err(error),
            }
        };
        let resolved = match evaluated {
            Ok(reached) => Ok(reached),
            Err(error) => Err(error.into_refusal()?),
        };
        stats.executions = 1;
        match resolved {
            Ok(None) => {
                inputs.meter.add(stats);
                return Ok(());
            }
            Ok(Some((row, below))) => {
                if let Some(below) = below {
                    next = below;
                }
                Ok(row)
            }
            Err(reason) => Err(UndecidedReason::Refused(reason)),
        }
    };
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
    stats.undecided = u64::from(answer.is_err());
    inputs.meter.add(stats);
    emit::<W>(reads, inputs, root, &spec.trail, witnesses, answer)
}

fn step_key(root: EntityId, trail: &[EntityId]) -> Result<InlineBytes, Unproduced> {
    let key = std::iter::once(root)
        .chain(trail.iter().copied())
        .flat_map(|id| id.to_le_bytes())
        .collect::<Vec<_>>();
    InlineBytes::try_new(key).map_err(refusal)
}

fn emit<W: WorthPathProducer>(
    reads: &mut DerivedReads<'_, '_>,
    inputs: &Inputs,
    root: EntityId,
    trail: &[EntityId],
    witnesses: BTreeSet<EntityId>,
    answer: Result<OpenOf<W::Row>, UndecidedReason>,
) -> Result<(), Unproduced> {
    let path = inputs.path;
    let layout = &inputs.output;
    let root_val = Value::Entity(root);
    let key = step_key(root, trail)?;
    let mut fields = Vec::new();
    let slots = match answer {
        Ok(open) => W::Row::open_slots(open).map_err(refusal)?,
        Err(reason) => {
            fields.push((aspect_id(path.name(), "gap", 0), vec![root_val.clone()]));
            fields.push((
                aspect_id(path.name(), "status", 0),
                vec![Value::Bytes(key.clone()), Value::text(reason.stored())],
            ));
            vec![None; layout.slots.len()]
        }
    };
    for (i, (slot, value)) in layout.slots.iter().zip(slots).enumerate() {
        let value = if i == usize::from(inputs.partition) {
            Some(&root_val)
        } else {
            value.as_ref()
        };
        if let Some(value) = value {
            fields.push((slot.aspect, slot.cell(value).map_err(refusal)?));
        }
    }
    reads.emit_witnessed(layout.table, key, fields, witnesses)
}
