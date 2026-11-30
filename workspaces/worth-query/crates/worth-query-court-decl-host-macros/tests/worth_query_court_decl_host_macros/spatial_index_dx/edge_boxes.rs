//! The row-pure domain behind `EdgeBoxes`, holding per-Home provider state.
use super::exact::{read_shape, region, touches};
use super::schema::{EdgeBoxes, EdgeView, SpatialSchema, EDGE_BOXES};
use std::cmp::Ordering;
use std::sync::{
    atomic::{AtomicU64, Ordering::Relaxed},
    Arc, Mutex,
};
use worth_query_decl::facade::application_schema::CanonicalF64;
use worth_query_host::facade::{
    ordered_index::{
        read_ordered_field, WorthQueryBox3DF64, WorthQueryBox3DProbe,
        WorthQueryOrderedIndexAdapter, WorthQueryOrderedIndexDomain, WorthQueryOrderedIndexSources,
        WorthQuerySpatialBox3D, WorthQueryStockIndexDenial,
    },
    primary_graph::{
        WorthQueryManagedIndexControl as Control, WorthQueryManagedIndexProviderStop,
        WorthQueryManagedIndexSourceRow, WorthQueryManagedIndexSourceSlot as Slot,
    },
};

type Stop = WorthQueryManagedIndexProviderStop<WorthQueryStockIndexDenial>;
type Row<'a> = WorthQueryManagedIndexSourceRow<'a, SpatialSchema, EdgeBoxes>;
type Sources<'a, 'b> = WorthQueryOrderedIndexSources<'a, 'b, SpatialSchema, EdgeBoxes>;

pub type EdgeBoxProvider = WorthQueryOrderedIndexAdapter<EdgeBoxDomain>;

/// What one Home's provider did. A test holds the same handle the Home does.
#[derive(Default)]
pub struct ProviderState {
    /// Comparisons, row summaries and merges: the tree's maintenance work.
    maintained: AtomicU64,
    /// Edges whose summaries let the probe reach them.
    reached: Mutex<Vec<u64>>,
    /// Every subtree summary a probe visited.
    regions: Mutex<Vec<WorthQuerySpatialBox3D>>,
}

impl ProviderState {
    pub fn take_maintained(&self) -> u64 {
        self.maintained.swap(0, Relaxed)
    }

    pub fn take_reached(&self) -> Vec<u64> {
        let mut reached = std::mem::take(&mut *self.reached.lock().unwrap());
        reached.sort_unstable();
        reached
    }

    pub fn take_regions(&self) -> Vec<String> {
        let regions = std::mem::take(&mut *self.regions.lock().unwrap());
        let mut regions: Vec<_> = regions.iter().map(|r| format!("{r:?}")).collect();
        regions.sort_unstable();
        regions
    }
}

pub struct EdgeBoxDomain {
    state: Arc<ProviderState>,
}

pub fn provider(state: &Arc<ProviderState>) -> EdgeBoxProvider {
    WorthQueryOrderedIndexAdapter::new(EdgeBoxDomain {
        state: Arc::clone(state),
    })
}

impl WorthQueryOrderedIndexDomain<SpatialSchema, EdgeBoxes> for EdgeBoxDomain {
    type Summary = WorthQuerySpatialBox3D;
    type Denial = WorthQueryStockIndexDenial;
    const IDENTITY: &'static str = EDGE_BOXES;
    const VERSION: u32 = 1;

    fn compare_rows(
        &self,
        left: Row<'_>,
        right: Row<'_>,
        control: &Control<'_>,
    ) -> Result<Ordering, Stop> {
        self.state.maintained.fetch_add(1, Relaxed);
        let left = read_ordered_field(&left, EdgeView::id(), control)?;
        Ok(left.cmp(&read_ordered_field(&right, EdgeView::id(), control)?))
    }

    fn source_summary(
        &self,
        _: Slot,
        row: Row<'_>,
        control: &Control<'_>,
    ) -> Result<WorthQuerySpatialBox3D, Stop> {
        self.state.maintained.fetch_add(1, Relaxed);
        let shape = read_shape(&row, control)?;
        Ok(match shape.radius {
            Some(_) => WorthQuerySpatialBox3D::universal(),
            None => {
                let (min, max) = shape.corners;
                WorthQuerySpatialBox3D::enclosing((
                    min.map(CanonicalF64::from_f64),
                    max.map(CanonicalF64::from_f64),
                ))
            }
        })
    }

    fn fold_identity(&self) -> Option<WorthQuerySpatialBox3D> {
        Some(WorthQuerySpatialBox3D::empty())
    }

    fn combine_summaries(
        &self,
        left: &WorthQuerySpatialBox3D,
        right: &WorthQuerySpatialBox3D,
        _: &Sources<'_, '_>,
        control: &Control<'_>,
    ) -> Result<WorthQuerySpatialBox3D, Stop> {
        self.state.maintained.fetch_add(1, Relaxed);
        control.checkpoint(1)?;
        Ok(left.combine(*right))
    }

    fn summary_may_match(
        &self,
        summary: &WorthQuerySpatialBox3D,
        _: &Sources<'_, '_>,
        probe: &WorthQueryBox3DF64,
        control: &Control<'_>,
    ) -> Result<bool, Stop> {
        control.checkpoint(1)?;
        self.state.regions.lock().unwrap().push(*summary);
        Ok(summary.may_overlap(probe.box_3d_bounds()))
    }

    fn matches_source(
        &self,
        row: Row<'_>,
        probe: &WorthQueryBox3DF64,
        control: &Control<'_>,
    ) -> Result<bool, Stop> {
        let id = read_ordered_field(&row, EdgeView::id(), control)?;
        self.state.reached.lock().unwrap().push(id);
        let shape = read_shape(&row, control)?;
        control.checkpoint(3)?;
        Ok(touches(&shape, region(probe)))
    }
}
