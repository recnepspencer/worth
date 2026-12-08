//! Maintained box indexes over an authored input and a published output.
use super::super::schema::*;
use worth_query_decl::facade::{
    application_query::{
        ApplicationManagedIndexBinding, ApplicationManagedIndexColdSource,
        ApplicationManagedIndexMaintenance,
    },
    application_schema::CanonicalF64,
    WorthManagedIndex, WorthQuery, WorthQueryRelation, WorthQueryRow,
};
use worth_query_host::facade::{ordered_index::*, primary_graph::*};

type Box3D = WorthQueryBox3DF64;

#[derive(WorthQueryRelation)]
#[worth_query(to = Part, from = Part, reference(PartSchema, Records))]
pub struct ItemMembership;

#[derive(Clone, Debug, WorthQueryRow)]
#[worth_query(schema = PartSchema, root = Part, namespace = PARTS, member)]
pub struct Item {
    #[worth_query(field = PartRow::COL.depth)]
    pub position: u64,
    #[worth_query(field = PartRow::COL.width)]
    pub width: u64,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = PartSchema, context = Desktop, namespace = PARTS, member,
    result = Item, public = true, root = Part, scope = PartRow::COL.id,
    root_path(forward(ItemMembership)), limits = 1,
)]
pub struct ItemSource {
    #[worth_query(scope)]
    pub item: u64,
}

#[derive(WorthManagedIndex)]
#[worth_index(
    schema = PartSchema, record = Part, source = ItemSourceBinding, probe = Box3D,
    namespace = "causal-merge.dx.item-boxes", version = 1, summary = WorthQuerySpatialBox3D,
    maintenance = ApplicationManagedIndexMaintenance::Native { cold: ApplicationManagedIndexColdSource::AdmitRebuild },
)]
pub struct ItemBoxes;

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = PartSchema, context = Desktop, namespace = PARTS, member,
    scope = PartRow::COL.id, public = true, managed_index = ItemBoxes, limits = 1,
)]
pub struct FindItems {
    #[worth_query(scope)]
    pub item: u64,
    #[worth_query(probe)]
    pub region: Box3D,
}

#[derive(Clone, Debug, WorthQueryRow)]
#[worth_query(schema = PartSchema, root = Footprint, namespace = PARTS, member)]
pub struct OutputBox {
    #[worth_query(field = FootprintRow::COL.area)]
    pub position: u64,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = PartSchema, context = Desktop, namespace = PARTS, member,
    result = OutputBox, public = true, root = Footprint, scope = PartRow::COL.id,
    root_path(forward(PartFootprint)), limits = 1,
)]
pub struct OutputBoxSource {
    #[worth_query(scope)]
    pub item: u64,
}

#[derive(WorthManagedIndex)]
#[worth_index(
    schema = PartSchema, record = Footprint, source = OutputBoxSourceBinding, probe = Box3D,
    namespace = "causal-merge.dx.output-boxes", version = 1, summary = WorthQuerySpatialBox3D,
    maintenance = ApplicationManagedIndexMaintenance::Native { cold: ApplicationManagedIndexColdSource::AdmitRebuild },
)]
pub struct OutputBoxes;

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = PartSchema, context = Desktop, namespace = PARTS, member,
    scope = PartRow::COL.id, public = true, managed_index = OutputBoxes, limits = 1,
)]
pub struct FindOutputBoxes {
    #[worth_query(scope)]
    pub item: u64,
    #[worth_query(probe)]
    pub region: Box3D,
}

pub fn around(position: f64) -> Box3D {
    Box3D::from_f64([position; 3], [position; 3])
}

type Stop = WorthQueryManagedIndexProviderStop<WorthQueryStockIndexDenial>;
type Row<'a, I> = WorthQueryManagedIndexSourceRow<'a, PartSchema, I>;
type Control<'a> = WorthQueryManagedIndexControl<'a>;

struct BoxDomain<I: ApplicationManagedIndexBinding<PartSchema>, const OUTPUT: bool> {
    position: fn(Row<'_, I>, &Control<'_>) -> Result<u64, Stop>,
}

impl<I, const OUTPUT: bool> WorthQueryOrderedIndexDomain<PartSchema, I> for BoxDomain<I, OUTPUT>
where
    I: ApplicationManagedIndexBinding<PartSchema, ProbeBinding = WorthQueryBox3DF64Binding>,
{
    type Summary = WorthQuerySpatialBox3D;
    type Denial = WorthQueryStockIndexDenial;
    const IDENTITY: &'static str = if OUTPUT {
        "causal-merge.dx.output-boxes.v1"
    } else {
        "causal-merge.dx.item-boxes.v1"
    };
    const VERSION: u32 = 1;

    fn compare_rows(
        &self,
        left: Row<'_, I>,
        right: Row<'_, I>,
        control: &Control<'_>,
    ) -> Result<std::cmp::Ordering, Stop> {
        Ok((self.position)(left, control)?.cmp(&(self.position)(right, control)?))
    }

    fn source_summary(
        &self,
        _: WorthQueryManagedIndexSourceSlot,
        row: Row<'_, I>,
        control: &Control<'_>,
    ) -> Result<Self::Summary, Stop> {
        let point = [CanonicalF64::from_f64((self.position)(row, control)? as f64); 3];
        Ok(WorthQuerySpatialBox3D::enclosing((point, point)))
    }

    fn combine_summaries(
        &self,
        left: &Self::Summary,
        right: &Self::Summary,
        _: &WorthQueryOrderedIndexSources<'_, '_, PartSchema, I>,
        control: &Control<'_>,
    ) -> Result<Self::Summary, Stop> {
        control.checkpoint(1)?;
        Ok(left.combine(*right))
    }

    fn summary_may_match(
        &self,
        summary: &Self::Summary,
        _: &WorthQueryOrderedIndexSources<'_, '_, PartSchema, I>,
        probe: &Box3D,
        control: &Control<'_>,
    ) -> Result<bool, Stop> {
        control.checkpoint(1)?;
        Ok(summary.may_overlap(probe.box_3d_bounds()))
    }

    fn matches_source(
        &self,
        row: Row<'_, I>,
        probe: &Box3D,
        control: &Control<'_>,
    ) -> Result<bool, Stop> {
        let point = [CanonicalF64::from_f64((self.position)(row, control)? as f64); 3];
        Ok(WorthQuerySpatialBox3D::enclosing((point, point)).may_overlap(probe.box_3d_bounds()))
    }
}

pub(in super::super) fn install_items(
    setup: &mut worth_query_host::facade::application_contribution::WorthQueryApplicationContributionSetup<'_, PartSchema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    setup.managed_index::<ItemBoxes, _>(WorthQueryOrderedIndexAdapter::new(BoxDomain::<_, false> {
        position: |row, control| read_ordered_field(&row, Item::position(), control),
    }))
}

pub(in super::super) fn install_outputs(
    setup: &mut worth_query_host::facade::application_contribution::WorthQueryApplicationContributionSetup<'_, PartSchema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    setup.managed_index::<OutputBoxes, _>(WorthQueryOrderedIndexAdapter::new(
        BoxDomain::<_, true> {
            position: |row, control| read_ordered_field(&row, OutputBox::position(), control),
        },
    ))
}
