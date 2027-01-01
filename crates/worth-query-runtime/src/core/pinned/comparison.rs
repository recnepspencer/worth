use super::{
    again, Arc, EdgeDiff, EntityId, Error, Fence, FieldId, FieldMerge, Pinned, ReadView,
    ReleaseFence, RowDiff,
};

impl Pinned {
    /// Resolve any side-specific attribution before releasing either view.
    pub fn snapshot_diff<T>(
        &self,
        earlier: &Self,
        project: impl Fn(&ReadView, &ReadView, Vec<RowDiff>) -> Result<T, worth_relational::Error>,
    ) -> Result<T, Error> {
        self.compare(earlier, |to, from| project(from, to, to.diff_from(from)?))
    }

    pub fn snapshot_edge_diff(&self, earlier: &Self) -> Result<Vec<EdgeDiff>, Error> {
        self.compare(earlier, |to, from| to.edge_diff_from(from))
    }

    fn compare<T>(
        &self,
        earlier: &Self,
        diff: impl Fn(&ReadView, &ReadView) -> Result<T, worth_relational::Error>,
    ) -> Result<T, Error> {
        if !Arc::ptr_eq(&self.core, &earlier.core) || self.reader != earlier.reader {
            return Err(Error::foreign_view());
        }
        // Two private roots may have the same provisional commit id.
        // Neither is an ancestor of the other. World::diff releases each
        // candidate through its own settlement fence.
        if earlier.is_attempt() {
            let from = earlier.view()?;
            let to = self.view()?;
            if self.is_attempt() {
                return Ok(diff(&to, &from)?);
            }
            return self
                .core
                .release_after(ReleaseFence::Views(&[&to]), None, || Ok(diff(&to, &from)?));
        }
        if self.is_attempt() {
            let (from, to) = (earlier.view()?, self.view()?);
            // Landing fences the target's history by the new head. Share
            // that head's evidence through the end of inspection as well.
            if from.branch() == to.branch() {
                return Ok(diff(&to, &to.revision(from.commit())?)?);
            }
            self.current.write()?.earlier.push(from.clone());
            return Ok(diff(&to, &from)?);
        }
        again(|| {
            let (from, to) = (earlier.view()?, self.view()?);
            let fence = ReleaseFence::Views(&[&from, &to]);
            self.core
                .release_after(fence, None, || Ok(diff(&to, &from)?))
        })
    }

    pub fn field_merge(
        &self,
        entity: EntityId,
        field: FieldId,
    ) -> Result<Option<FieldMerge>, Error> {
        let aspect = self
            .core
            .lowered
            .layout(entity.table())?
            .aspect_of(field.index())?;
        // The source branch's grants may move independently of this pin's
        // target posture. Refresh the root before disclosing its identity.
        if matches!(self.fence, Fence::Attempt(_)) {
            return Ok(self.held().why_merged(entity, aspect)?);
        }
        again(|| {
            let view = self.refenced(&self.held())?.view;
            // The answer names the other branch it depends on; a refusal
            // is released through the pinned branch alone.
            let answer = view.why_merged(entity, aspect);
            let source = (answer.as_ref().ok().and_then(Option::as_ref))
                .and_then(|field| field.source_branch)
                .unwrap_or(view.branch());
            let fence = ReleaseFence::Across(&view, source);
            self.core.release_after(fence, None, || Ok(answer?))
        })
    }
}
