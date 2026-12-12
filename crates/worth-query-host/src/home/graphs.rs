//! Bind typed graph actions to this particular home, including after an
//! environment fork. The weak link prevents a registry retaining its home.
use super::{ActionRegistry, Core};
use crate::Error;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use worth_id::EntityId;
use worth_query_decl::{ActionWrite, ProgramDecl};
use worth_relational::{MergeGraph, ReadView, Tx};

type Step = dyn Fn(&Arc<Core>, &mut Tx, &ReadView, EntityId) -> Result<(), Error> + Send + Sync;
pub(super) type Registrations = BTreeMap<&'static str, Option<(&'static str, Arc<Step>)>>;

impl ActionRegistry {
    pub(crate) fn register_graph(
        &mut self,
        name: &'static str,
        subject: &'static str,
        run: Arc<Step>,
    ) {
        self.graphs
            .entry(name)
            .and_modify(|slot| *slot = None)
            .or_insert(Some((subject, run)));
    }

    pub(super) fn check_graphs(&self, program: &ProgramDecl) -> Result<(), Error> {
        let mut families = 0;
        let mut outputs = BTreeSet::new();
        let mut inputs = BTreeSet::new();
        for decl in program.parts().actions {
            let Some((subject, via)) = decl.merge_graph() else {
                continue;
            };
            families += 1;
            let name = decl.name();
            if !matches!(self.graphs.get(name), Some(Some((s, _))) if *s == subject) {
                return Err(Error::unsupported(
                    name,
                    "one recompute step for the declared subject",
                ));
            }
            if !decl.effect().admits_speculative()
                || decl.fresh_auth_policy().is_some()
                || decl.required_ability().is_some()
                || decl.approval_rule().is_some()
            {
                return Err(Error::unsupported(
                    name,
                    "a pure graph action governed by merge policy",
                ));
            }
            for field in via {
                let input = program
                    .entity(field.row())
                    .and_then(|entity| entity.field_decls().get(field.index()));
                if !input.is_some_and(|f| f.shape().policy() == worth_authz::FieldPolicy::Open) {
                    return Err(Error::unsupported(name, "disclosed graph owner references"));
                }
            }
            inputs.insert(subject);
            inputs.extend(via.iter().map(|field| field.row()));
            for target in decl.written() {
                if !matches!(target, ActionWrite::Row(_)) || !outputs.insert(target.row()) {
                    return Err(Error::unsupported(
                        name,
                        "one owner per whole graph row or relation",
                    ));
                }
            }
        }
        if families != self.graphs.len() || !inputs.is_disjoint(&outputs) {
            return Err(Error::unsupported(
                "recompute",
                "declared families over authored inputs",
            ));
        }
        Ok(())
    }

    pub(super) fn install_graphs(&self, core: &Arc<Core>) -> Result<(), Error> {
        let mut families = Vec::new();
        let table = |name| {
            let decl = core
                .program
                .entity(name)
                .ok_or(Error::Undeclared { name })?;
            core.lowered.layout(decl.table()).map(|layout| layout.table)
        };
        for decl in core.program.parts().actions {
            let Some((subject, via)) = decl.merge_graph() else {
                continue;
            };
            let Some(Some((_, run))) = self.graphs.get(decl.name()) else {
                return Err(Error::Undeclared { name: decl.name() });
            };
            let mut owners = Vec::new();
            for field in via {
                let id = table(field.row())?;
                owners.push((id, core.lowered.layout(id)?.aspect_of(field.index())?));
            }
            let (mut rows, mut relations) = (BTreeSet::new(), BTreeSet::new());
            for output in decl.written() {
                let name = output.row();
                if let Some(rel) = core
                    .program
                    .parts()
                    .relations
                    .iter()
                    .find(|r| r.name() == name)
                {
                    relations.insert(core.lowered.relation(name)?);
                    if rel.is_identifiable() {
                        rows.insert(rel.table());
                    }
                } else {
                    let id = table(name)?;
                    rows.insert(id);
                    if let Some(owner) = core.lowered.layout(id)?.owner {
                        relations.insert(owner.relation);
                    }
                }
            }
            let home = Arc::downgrade(core);
            let step = run.clone();
            families.push(MergeGraph::new(
                table(subject)?,
                owners,
                rows,
                relations,
                move |tx, view, id| {
                    let core = home.upgrade().ok_or(worth_relational::Error::HomeClosed)?;
                    step(&core, tx, view, id).map_err(|_| worth_relational::Error::RecomputeRefused)
                },
            ));
        }
        Ok(core.rel.install_merge_graphs(families)?)
    }
}
