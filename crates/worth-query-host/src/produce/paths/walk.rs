//! A route never repeats a container. The first step past the depth limit
//! is emitted as a gap, so a truncated subtree cannot look clear.
use super::*;
use crate::schema::UndecidedReason;
use worth_value::InlineBytes;

pub(super) struct Route<'a, W: WorthPathProducer> {
    root: EntityRef<W::Root>,
    pub(super) containers: Vec<EntityId>,
    pub(super) stats: crate::PathStats,
    trail: Vec<EntityRef<W::Step>>,
    pub(super) inputs: &'a Inputs,
    pub(super) decide: &'a Decide<W>,
}

pub(super) fn settle<W: WorthPathProducer>(
    reads: &mut DerivedReads<'_, '_>,
    inputs: &Inputs,
    root: EntityId,
    decide: &Decide<W>,
) -> Result<(), Unproduced> {
    let cell = reads.path_field(root, inputs.start)?;
    let Some([Value::Entity(start)]) = cell.as_deref() else {
        return Ok(());
    };
    let mut route = Route::<W> {
        root: EntityRef::new(root).map_err(refusal)?,
        containers: Vec::new(),
        stats: Default::default(),
        trail: Vec::new(),
        inputs,
        decide,
    };
    route.expand(reads, *start, None, false)?;
    route.stats.retracted = worth_id::usize_to_u64(reads.retracted_rows());
    inputs.meter.add(route.stats);
    Ok(())
}

impl<W: WorthPathProducer> Route<'_, W> {
    fn expand(
        &mut self,
        reads: &mut DerivedReads<'_, '_>,
        container: EntityId,
        parent: Option<&OpenOf<W::Row>>,
        ancestor: bool,
    ) -> Result<(), Unproduced> {
        self.containers.push(container);
        let members =
            reads.path_members(None, self.inputs.members, exact(&Value::Entity(container))?)?;
        for member in members {
            let step = EntityRef::new(member).map_err(refusal)?;
            self.trail.push(step);
            self.visit(reads, step, parent, ancestor)?;
            self.trail.pop();
        }
        self.containers.pop();
        Ok(())
    }
    fn visit(
        &mut self,
        reads: &mut DerivedReads<'_, '_>,
        step: EntityRef<W::Step>,
        parent: Option<&OpenOf<W::Row>>,
        ancestor: bool,
    ) -> Result<(), Unproduced> {
        self.stats.joined += 1;
        let witnesses: BTreeSet<_> = self
            .containers
            .iter()
            .copied()
            .chain(self.trail.iter().map(|s| s.id()))
            .chain([self.root.id()])
            .collect();
        if self.trail.len() > usize::from(self.inputs.path.max_depth) {
            return self.emit(reads, witnesses, Err(UndecidedReason::TooDeep));
        }
        let mut next = reads.path_inner(step.id(), self.inputs.path.inward.kind().get())?;
        let mut answer = if ancestor {
            Err(UndecidedReason::Ancestor)
        } else {
            let trail = self.trail.clone();
            let at = PathStep {
                root: self.root,
                step,
                parent,
                trail: &trail,
            };
            match self.evaluate(reads, at, witnesses.clone(), &mut next)? {
                Ok(None) => return Ok(()),
                Ok(Some(row)) => Ok(row),
                Err(reason) => Err(UndecidedReason::Refused(reason)),
            }
        };
        if let Some(inner) = next {
            if self.containers.contains(&inner) {
                answer = Err(UndecidedReason::Cycle);
            } else {
                self.expand(reads, inner, answer.as_ref().ok(), answer.is_err())?;
            }
        }
        self.emit(reads, witnesses, answer)
    }

    /// Runs the callback, or answers from its last run. A substituted or
    /// stopped path replaces the declared `next` container.
    fn evaluate(
        &mut self,
        reads: &mut DerivedReads<'_, '_>,
        at: PathStep<'_, W>,
        visible: BTreeSet<EntityId>,
        next: &mut Option<EntityId>,
    ) -> Result<Result<Option<OpenOf<W::Row>>, String>, Unproduced> {
        let parent = at.parent.map(replay::bytes).transpose()?;
        let given = replay::bytes(&(self.containers.clone(), parent))?;
        let (inputs, decide) = (self.inputs, self.decide);
        let run = replay::decided(reads, (self.key()?, given), fetch, |fetch| {
            let mut access = PathReads {
                inputs,
                visible,
                references: BTreeSet::new(),
                fetch,
                producer: PhantomData,
            };
            let Some(reached) = decide(&mut access, at)? else {
                return Ok(None);
            };
            // The outer `None` follows the declared relation.
            let below = match reached.below {
                Below::Declared => None,
                Below::Stop => Some(None),
                Below::Substituted(id) if access.references.contains(&id.id()) => {
                    Some(Some(id.id()))
                }
                Below::Substituted(_) => return access.denied(),
            };
            Ok(Some((reached.row, below)))
        })?;
        self.stats.executions += u64::from(run.executed);
        self.stats.early_cutoffs += u64::from(run.same);
        Ok(run.answer.map(|reached| {
            let (row, below) = reached?;
            if let Some(below) = below {
                *next = below;
            }
            Some(row)
        }))
    }

    fn key(&self) -> Result<InlineBytes, Unproduced> {
        let key = std::iter::once(self.root.id())
            .chain(self.trail.iter().map(|s| s.id()))
            .flat_map(|id| id.to_le_bytes())
            .collect::<Vec<_>>();
        InlineBytes::try_new(key).map_err(refusal)
    }
    fn emit(
        &mut self,
        reads: &mut DerivedReads<'_, '_>,
        witnesses: BTreeSet<EntityId>,
        answer: Result<OpenOf<W::Row>, UndecidedReason>,
    ) -> Result<(), Unproduced> {
        let path = self.inputs.path;
        let layout = &self.inputs.output;
        let root = Value::Entity(self.root.id());
        let key = self.key()?;
        self.stats.undecided += u64::from(answer.is_err());
        let mut fields = Vec::new();
        let slots = match answer {
            Ok(open) => W::Row::open_slots(open).map_err(refusal)?,
            Err(reason) => {
                fields.push((aspect_id(path.name(), "gap", 0), vec![root.clone()]));
                fields.push((
                    aspect_id(path.name(), "status", 0),
                    vec![Value::Bytes(key.clone()), Value::text(reason.stored())],
                ));
                vec![None; layout.slots.len()]
            }
        };
        for (i, (slot, value)) in layout.slots.iter().zip(slots).enumerate() {
            let value = if i == usize::from(self.inputs.partition) {
                Some(&root)
            } else {
                value.as_ref()
            };
            if let Some(value) = value {
                fields.push((slot.aspect, slot.cell(value).map_err(refusal)?));
            }
        }
        reads.emit_witnessed(layout.table, key, fields, witnesses)
    }
}
