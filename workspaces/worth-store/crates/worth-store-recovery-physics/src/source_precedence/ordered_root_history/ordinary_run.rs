//! A collapsed WAL-first run joins the history like a sequence of ordinary
//! steps whose intermediate roots never reached media: each member extends
//! the generation the previous one left, in WAL order, once.

use super::*;

impl OrderedRootHistoryBuilder {
    pub fn advance_ordinary_run(
        &mut self,
        members: &[AdmittedRootStepMemberView<'_>],
        run: VerifiedOrdinaryRootRun,
        result_root: &DurablePhysicalRootManifest,
        result_free: &DurableFreeSpaceManifestHeader,
        format: PhysicalRecordFormatDeclaration,
    ) -> Result<(), OrderedRootHistoryDenial> {
        let result = run.result_topology();
        let bound = members.len() == run.members().len()
            && members.iter().zip(run.members()).all(|(member, bound)| {
                bound.operation() == member.operation()
                    && bound.group() == member.group()
                    && bound.fate() == member.fate()
                    && bound.redo_sha256() == member.canonical_redo_sha256()
                    && bound.lsn_range() == member.lsn_range()
            });
        if !bound
            || run.source_topology() != self.current_topology
            || run.result_generation() != result_root.generation()
            || !result.matches_headers(result_root, result_free, format)
        {
            return Err(OrderedRootHistoryDenial::Effect);
        }
        let Some((last, earlier)) = members.split_last() else {
            return Err(OrderedRootHistoryDenial::Effect);
        };
        let mut previous_end = self.previous_lsn_end;
        for (index, member) in members.iter().enumerate() {
            let source = self.current_generation.checked_add(index as u64);
            if Some(member.materialization().source_root_generation()) != source
                || run.source_generation() != self.current_generation
            {
                return Err(OrderedRootHistoryDenial::Source);
            }
            if member.lsn_range().start().get() < previous_end
                || self.operations.contains(&member.operation())
            {
                return Err(OrderedRootHistoryDenial::WalOrder);
            }
            previous_end = member.lsn_range().end_exclusive().get();
        }
        let roster = run
            .owned_heap_bytes()
            .ok_or(OrderedRootHistoryDenial::SizeOverflow)?;
        self.reserve_edge(run.scratch_bytes(), roster)?;
        self.edges.push(VerifiedOrderedRootEdge::OrdinaryRun(run));
        for member in earlier {
            self.operations.insert(member.operation());
        }
        self.advance_state(*last, result_root, result_free, result, format);
        Ok(())
    }
}
