use super::*;

impl ImmutablePhysicalRedoPlan {
    pub fn admit_inline_allocation_truth(
        self,
        selected: &[CurrentPhysicalRecordPlacement],
        new_segment_truth: Option<(u64, u32)>,
    ) -> Result<Self, PhysicalRedoPlanningDenial> {
        validate_inline_allocation_truth(&self, selected, new_segment_truth)?;
        Ok(self)
    }
}

fn validate_inline_allocation_truth(
    plan: &ImmutablePhysicalRedoPlan,
    selected: &[CurrentPhysicalRecordPlacement],
    new_segment_truth: Option<(u64, u32)>,
) -> Result<(), PhysicalRedoPlanningDenial> {
    let mut segments = selected_segments(selected)?;
    // Groups are visited in WAL order: a WAL-first chain's later group
    // allocates on top of the pages its predecessors already used.
    let mut groups: BTreeMap<_, Vec<&PhysicalRedoProjection>> = BTreeMap::new();
    let mut wal_order = Vec::new();
    for projection in &plan.projections {
        let group = projection.group.group_identity();
        let members = groups.entry(group).or_default();
        if members.is_empty() {
            wal_order.push(group);
        }
        members.push(projection);
    }
    for group in wal_order {
        let members = &groups[&group];
        let mut decisions = members
            .iter()
            .flat_map(|projection| &plan.decisions[projection.decision_range.clone()]);
        if !decisions
            .clone()
            .any(|decision| decision.kind == PhysicalRedoDecisionKind::Apply)
        {
            continue;
        }
        let touched = extend_target_pages(&plan.records, &mut decisions, &mut segments)?;
        validate_group_allocations(members, &segments, &touched, new_segment_truth)?;
    }
    Ok(())
}

fn selected_segments(
    selected: &[CurrentPhysicalRecordPlacement],
) -> Result<BTreeMap<u64, (u32, BTreeSet<u64>)>, PhysicalRedoPlanningDenial> {
    let mut segments = BTreeMap::new();
    for placement in selected {
        let CurrentPhysicalRecordPlacement::Inline(value) = placement else {
            continue;
        };
        let entry = segments
            .entry(value.segment().get())
            .or_insert_with(|| (value.segment_page_capacity(), BTreeSet::new()));
        if entry.0 != value.segment_page_capacity() {
            return Err(PhysicalRedoPlanningDenial::InvalidRecoveryProjection);
        }
        entry.1.insert(value.page().get());
    }
    Ok(segments)
}

fn extend_target_pages<'a>(
    records: &[PhysicalRedoRecord],
    decisions: impl Iterator<Item = &'a PhysicalRedoDecision>,
    segments: &mut BTreeMap<u64, (u32, BTreeSet<u64>)>,
) -> Result<BTreeSet<u64>, PhysicalRedoPlanningDenial> {
    let mut touched = BTreeSet::new();
    for decision in decisions {
        let target = records
            .get(decision.record_index as usize)
            .and_then(|record| record.targets().get(decision.target_index as usize))
            .ok_or(PhysicalRedoPlanningDenial::InvalidRecoveryProjection)?;
        let PhysicalRedoTargetIdentity::InlinePage { segment, page, .. } = target.identity() else {
            continue;
        };
        touched.insert(segment);
        segments
            .entry(segment)
            .or_insert_with(|| (0, BTreeSet::new()))
            .1
            .insert(page);
    }
    Ok(touched)
}

fn validate_group_allocations(
    members: &[&PhysicalRedoProjection],
    segments: &BTreeMap<u64, (u32, BTreeSet<u64>)>,
    touched: &BTreeSet<u64>,
    new_segment_truth: Option<(u64, u32)>,
) -> Result<(), PhysicalRedoPlanningDenial> {
    let allocations = members
        .iter()
        .flat_map(|projection| projection.materialization.root_state().inline_allocations());
    let mut admitted = BTreeSet::new();
    for allocation in allocations {
        let segment = allocation.segment().segment_id().get();
        if !touched.contains(&segment) || !admitted.insert(segment) {
            return Err(PhysicalRedoPlanningDenial::InvalidRecoveryProjection);
        }
        let (selected_capacity, pages) = segments
            .get(&segment)
            .ok_or(PhysicalRedoPlanningDenial::InvalidRecoveryProjection)?;
        let capacity = if *selected_capacity != 0 {
            *selected_capacity
        } else {
            let (next_segment, capacity) =
                new_segment_truth.ok_or(PhysicalRedoPlanningDenial::InvalidRecoveryProjection)?;
            if segment < next_segment {
                return Err(PhysicalRedoPlanningDenial::InvalidRecoveryProjection);
            }
            capacity
        };
        // Every witnessed page (a selected route or a target) is allocated,
        // but an allocated page may be witnessed by none: an anchored release
        // empties pages and a repack vacates them, so witnesses bound the
        // member's used pages from below.
        if allocation.page_capacity() != capacity
            || (allocation.used_pages() as usize) < pages.len()
            || allocation.used_pages() > allocation.page_capacity()
        {
            return Err(PhysicalRedoPlanningDenial::InvalidRecoveryProjection);
        }
    }
    if admitted != *touched {
        return Err(PhysicalRedoPlanningDenial::InvalidRecoveryProjection);
    }
    Ok(())
}
