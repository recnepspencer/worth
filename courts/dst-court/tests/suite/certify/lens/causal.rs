//! Compare disclosed lineage and causal observations across the twins.

use worth_query_decl::{Declares, Entity, FieldRef, Query, WorthQuery};
use worth_query_host::{DisclosedEntity, PinnedSnapshot, SnapshotRead};
use worth_query_ops::CausalBudget;
use worth_query_ops::OpsReadExt;
use worth_query_ops::PinnedSnapshotOpsExt;

use super::{e, Lens};

impl<P, Q: WorthQuery> Lens<P, Q>
where
    P: Declares<Query, Q> + Declares<Entity, Q::From>,
{
    /// Require real named predecessors and the two-hop chain through
    /// the folded field, even if both twins would otherwise agree on empty.
    pub fn named_chain(
        mut self,
        input: FieldRef<Q::From, i64>,
        output: FieldRef<Q::From, i64>,
    ) -> Self {
        self.chain = Some([input, output]);
        self
    }

    fn check_chain(
        &self,
        pin: &PinnedSnapshot<P>,
        rows: &[DisclosedEntity<Q::From>],
        budget: CausalBudget,
    ) -> Result<(), String> {
        let Some([input, output]) = self.chain else {
            return Ok(());
        };
        let [_, second] = rows else {
            return Err("expected two disclosed chains".into());
        };
        let child = second.id().map_err(e)?;
        let lineage = pin
            .lineage_of(child)
            .map_err(e)?
            .ok_or("missing child lineage")?;
        let [parent] = lineage.parents.as_slice() else {
            return Err("expected exactly one disclosed predecessor".into());
        };
        assert_eq!(
            pin.resolve_name(*parent, worth_query_host::NameSelection::Exact)
                .map_err(e)?,
            worth_query_host::ResolvedName::Exact(child.id())
        );
        assert!(lineage.successors.is_empty());
        let (_, middle) = self.fold.as_ref().ok_or("missing chain fold")?;
        let [x, y, z] = [input, *middle, output].map(|field| (child.id(), field.id()));
        let tree = pin
            .why_derived(child, output, budget)
            .map_err(e)?
            .ok_or("missing derived chain")?;
        assert_eq!(tree.edges, [(z, y), (y, x)]);
        let report = pin.impact(child, input, budget).map_err(e)?;
        assert_eq!(report.derived, [y, z]);
        assert!(!tree.truncated && !report.truncated);
        Ok(())
    }

    /// The same observations as the page, ignoring locally minted row
    /// ids but retaining field order, multiplicity and truncation.
    pub(super) fn causal(
        &self,
        pin: &PinnedSnapshot<P>,
        rows: &[DisclosedEntity<Q::From>],
    ) -> Result<Vec<String>, String> {
        let mut causal = Vec::new();
        let budget = CausalBudget {
            max_depth: 4,
            max_nodes: 16,
        };
        self.check_chain(pin, rows, budget)?;
        for row in rows {
            let id = row.id().map_err(e)?;
            let lineage = pin
                .lineage_of(id)
                .map_err(e)?
                .map(|l| (l.name, l.parents, l.successors));
            causal.push(format!("{lineage:?}"));
            if let Some((_, field)) = &self.fold {
                let why = pin.why_derived(id, *field, budget).map_err(e)?.map(|t| {
                    (
                        t.root.1,
                        t.edges
                            .into_iter()
                            .map(|(a, b)| (a.1, b.1))
                            .collect::<Vec<_>>(),
                        t.truncated,
                    )
                });
                let impact = pin.impact(id, *field, budget).map_err(e)?;
                let derived: Vec<_> = impact.derived.iter().map(|(_, field)| field).collect();
                causal.push(format!(
                    "{why:?} {derived:?} {:?} {}",
                    impact.invariants, impact.truncated
                ));
            }
        }
        Ok(causal)
    }
}
