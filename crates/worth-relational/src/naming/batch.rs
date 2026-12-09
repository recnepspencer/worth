//! A naming batch: operations whose inputs may be names other operations of
//! the same batch mint. Names are minted in Kahn order over those
//! derivation edges, so the result never depends on the order the batch was
//! written in.

use worth_id::EntityId;
use worth_value::PersistentNameId;

use super::lineage::{lineage_key, mint_name, Lineage, LineageOp};
use crate::kernel::{check_order, kahn, MAX_BATCH};
use crate::rows::Draft;
use crate::Error;

/// A name an operation consumes: already on the branch, or minted earlier
/// in the batch by operation `op` (its `part`-th output).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NameInput {
    Existing(PersistentNameId),
    Minted { op: usize, part: u32 },
}

#[derive(Clone, Debug)]
enum Step {
    Create {
        holder: EntityId,
        discriminator: u64,
    },
    Preserve {
        name: NameInput,
        holder: EntityId,
    },
    Split {
        name: NameInput,
        parts: u32,
    },
    Merge {
        names: Vec<NameInput>,
        holder: EntityId,
    },
    Retire {
        name: NameInput,
    },
    Restore {
        name: NameInput,
    },
}

impl Step {
    fn inputs(&self) -> Vec<NameInput> {
        match self {
            Self::Create { .. } => Vec::new(),
            Self::Preserve { name, .. }
            | Self::Split { name, .. }
            | Self::Retire { name }
            | Self::Restore { name } => vec![*name],
            Self::Merge { names, .. } => names.clone(),
        }
    }
}

/// Naming operations applied together; each method returns the index of
/// its operation, for [`NameInput::Minted`].
#[derive(Clone, Debug, Default)]
pub struct NamingBatch {
    steps: Vec<Step>,
}

impl NamingBatch {
    pub fn new() -> Self {
        Self::default()
    }

    fn push(&mut self, step: Step) -> usize {
        self.steps.push(step);
        self.steps.len() - 1
    }

    pub fn create(&mut self, holder: EntityId, discriminator: u64) -> usize {
        self.push(Step::Create {
            holder,
            discriminator,
        })
    }

    pub fn preserve(&mut self, name: NameInput, holder: EntityId) -> usize {
        self.push(Step::Preserve { name, holder })
    }

    pub fn split(&mut self, name: NameInput, parts: u32) -> usize {
        self.push(Step::Split { name, parts })
    }

    pub fn merge(&mut self, names: &[NameInput], holder: EntityId) -> usize {
        self.push(Step::Merge {
            names: names.to_vec(),
            holder,
        })
    }

    pub fn retire(&mut self, name: NameInput) -> usize {
        self.push(Step::Retire { name })
    }

    pub fn restore(&mut self, name: NameInput) -> usize {
        self.push(Step::Restore { name })
    }

    /// The order operations run in: Kahn's order over minted inputs,
    /// accepted only after the verified order check.
    fn mint_order(&self) -> Result<Vec<usize>, Error> {
        let n = self.steps.len();
        if n > MAX_BATCH {
            return Err(Error::Naming("a naming batch holds at most 16M operations"));
        }
        let mut consumers: Vec<Vec<usize>> = vec![Vec::new(); n];
        for (op, step) in self.steps.iter().enumerate() {
            for input in step.inputs() {
                if let NameInput::Minted { op: source, .. } = input {
                    if source >= n {
                        return Err(Error::Naming(
                            "a minted input names an operation outside the batch",
                        ));
                    }
                    consumers[source].push(op);
                }
            }
        }
        let mut offsets = Vec::with_capacity(n + 1);
        let mut targets = Vec::new();
        offsets.push(0);
        for consumer in &consumers {
            targets.extend_from_slice(consumer);
            offsets.push(targets.len());
        }
        if targets.len() > MAX_BATCH {
            return Err(Error::Naming(
                "a naming batch holds at most 16M minted inputs",
            ));
        }
        let (order, _) =
            kahn(&offsets, &targets, n).ok_or(Error::Naming("minted inputs form a cycle"))?;
        if !check_order(&offsets, &targets, n, &order) {
            return Err(Error::Naming("the mint order failed its check"));
        }
        Ok(order)
    }

    /// Applies the batch to `draft`; returns each operation's output names.
    pub(crate) fn apply(&self, draft: &mut Draft) -> Result<Vec<Vec<PersistentNameId>>, Error> {
        let mut outputs: Vec<Vec<PersistentNameId>> = vec![Vec::new(); self.steps.len()];
        for op in self.mint_order()? {
            outputs[op] = self.run(&self.steps[op], &outputs, draft)?;
        }
        Ok(outputs)
    }

    fn run(
        &self,
        step: &Step,
        outputs: &[Vec<PersistentNameId>],
        draft: &mut Draft,
    ) -> Result<Vec<PersistentNameId>, Error> {
        let resolve = |input: &NameInput| -> Result<PersistentNameId, Error> {
            match *input {
                NameInput::Existing(name) => Ok(name),
                NameInput::Minted { op, part } => outputs[op]
                    .get(part as usize)
                    .copied()
                    .ok_or(Error::Naming("a minted input names a missing part")),
            }
        };
        match step {
            Step::Create {
                holder,
                discriminator,
            } => {
                let name = mint_name(LineageOp::Create, &[], *holder, *discriminator);
                if draft.contains(&lineage_key(name))? {
                    return Err(Error::Naming("the name already exists"));
                }
                write(
                    draft,
                    Lineage {
                        name,
                        op: LineageOp::Create,
                        live: true,
                        holder: *holder,
                        parents: Vec::new(),
                    },
                )?;
                Ok(vec![name])
            }
            Step::Preserve { name, holder } => {
                let mut lineage = live(draft, resolve(name)?)?;
                lineage.op = LineageOp::Preserve;
                lineage.holder = *holder;
                write(draft, lineage.clone())?;
                Ok(vec![lineage.name])
            }
            Step::Split { name, parts } => {
                let mut parent = live(draft, resolve(name)?)?;
                let minted: Vec<_> = (0..u64::from(*parts))
                    .map(|part| mint_name(LineageOp::Split, &[parent.name], parent.holder, part))
                    .collect();
                for child in &minted {
                    write(
                        draft,
                        Lineage {
                            name: *child,
                            op: LineageOp::Split,
                            live: true,
                            holder: parent.holder,
                            parents: vec![parent.name],
                        },
                    )?;
                }
                parent.op = LineageOp::Split;
                parent.live = false;
                write(draft, parent)?;
                Ok(minted)
            }
            Step::Merge { names, holder } => {
                let mut parents = names.iter().map(&resolve).collect::<Result<Vec<_>, _>>()?;
                parents.sort_unstable();
                parents.dedup();
                let merged = mint_name(LineageOp::Merge, &parents, *holder, 0);
                for parent in &parents {
                    let mut lineage = live(draft, *parent)?;
                    lineage.op = LineageOp::Merge;
                    lineage.live = false;
                    write(draft, lineage)?;
                }
                write(
                    draft,
                    Lineage {
                        name: merged,
                        op: LineageOp::Merge,
                        live: true,
                        holder: *holder,
                        parents,
                    },
                )?;
                Ok(vec![merged])
            }
            Step::Retire { name } => {
                let mut lineage = live(draft, resolve(name)?)?;
                lineage.op = LineageOp::Retire;
                lineage.live = false;
                write(draft, lineage.clone())?;
                Ok(vec![lineage.name])
            }
            Step::Restore { name } => {
                let mut lineage = read(draft, resolve(name)?)?;
                if lineage.live {
                    return Err(Error::Naming("only a retired name is restored"));
                }
                lineage.op = LineageOp::Restore;
                lineage.live = true;
                write(draft, lineage.clone())?;
                Ok(vec![lineage.name])
            }
        }
    }
}

pub(crate) fn read(draft: &mut Draft, name: PersistentNameId) -> Result<Lineage, Error> {
    let cell = draft
        .get(&lineage_key(name))?
        .ok_or(Error::Naming("the name has no lineage on this branch"))?;
    Lineage::decode(&cell)
}

fn live(draft: &mut Draft, name: PersistentNameId) -> Result<Lineage, Error> {
    let lineage = read(draft, name)?;
    if !lineage.live {
        return Err(Error::Naming("the name is retired, split or merged away"));
    }
    Ok(lineage)
}

fn write(draft: &mut Draft, lineage: Lineage) -> Result<(), Error> {
    draft.put(lineage_key(lineage.name), lineage.cell())
}
