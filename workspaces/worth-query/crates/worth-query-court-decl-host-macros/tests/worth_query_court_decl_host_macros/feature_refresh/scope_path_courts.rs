//! A reading stays within the related scope authorized at the serving head.
use super::schema::*;
use super::{edit, Shop};
use crate::test_directory::TestDirectory;
use worth_query_decl::facade::{
    application_query::ApplicationQueryRootPath, worth_query_ability, worth_query_policy,
    WorthQueryFeatureDependsOn, WorthQueryReading,
};
use worth_query_host::facade::{
    application_contribution::{
        WorthQueryManagedComputationCheckpoint, WorthQueryManagedComputationDenial,
    },
    primary_graph::{
        InspectProjectionReader, WorthQueryInvariantEntityIdentity,
        WorthQueryOperationAuthorizationDenialKind::Refused,
        WorthQueryOperationAuthorizationRefusalKind::PermissionDenied,
        WorthQueryReading as Reading, WorthQuerySessionReadingDenial,
    },
    workspace::WorthQueryFeatureRefreshDenial,
    WorthQueryReadDenial,
};

worth_query_ability!(pub InspectSource scoped_to Part, in PartSchema);
worth_query_policy!(pub SourceInspection in PartSchema);

#[derive(WorthQueryFeatureDependsOn)]
#[worth_query(
    schema = PartSchema, identity = "feature-refresh.scoped-parts.v1", feature = Part,
    key = PartRow::COL.id, depends_on = DependsOn, refresh = Edit, output = ScopedShape
)]
pub struct ScopedParts;

#[derive(WorthQueryReading)]
#[worth_query(
    schema = PartSchema, identity = "feature-refresh.scoped-shape.v1", scope = Part,
    root = PartRow::COL.id, context = Desk, stopped = String,
    reads(
        entities(Part), authorize(InspectSource),
        scope_path(ApplicationQueryRootPath::from(Part::reference()).forward(DependsOn::reference())),
    )
)]
pub struct ScopedShape;

impl Reading<PartSchema> for ScopedShape {
    type Observation = u64;
    type Value = u64;

    fn observe(
        &self,
        reader: &mut InspectProjectionReader<'_, '_, PartSchema, ScopedShapeRead>,
        part: &WorthQueryInvariantEntityIdentity<PartSchema, Part>,
        (): &(),
    ) -> Result<u64, String> {
        reader
            .field(part, PartRow::COL.shape)
            .ok_or_else(|| "a part has a shape".to_owned())
    }

    fn compute(
        &self,
        shape: u64,
        _: &mut WorthQueryManagedComputationCheckpoint<'_>,
    ) -> Result<u64, WorthQueryManagedComputationDenial<String>> {
        Ok(shape)
    }
}

fn on_each_medium(label: &str, court: impl Fn(Shop)) {
    let directory = TestDirectory::new(label);
    for path in [None, Some(directory.path())] {
        court(Shop::open_with_inspection(
            path,
            4,
            &[(2, 1), (3, 1), (4, 2)],
            &[],
            &[1, 2, 3],
        ));
    }
}

const RELINK: Verb = Verb::ReplaceSource {
    previous: 2,
    next: 3,
};

#[test]
fn a_pinned_reading_cannot_cross_related_scopes() {
    on_each_medium("pinned-reading-scope", |shop| {
        let session = shop.session();
        let pinned = session.pin_snapshot().unwrap();
        assert_eq!(*pinned.read::<ScopedShape>(&4, &()).unwrap(), 3);
        session.run(edit(4, RELINK)).unwrap();
        assert_eq!(*session.read::<ScopedShape>(&4, &()).unwrap(), 3);
        let Err(WorthQueryReadDenial::Reading(WorthQuerySessionReadingDenial::Authorization(
            denial,
        ))) = pinned.read::<ScopedShape>(&4, &())
        else {
            panic!("a retained answer requires agreement on the related scope");
        };
        assert_eq!(denial.kind(), Refused(PermissionDenied));
    });
}

#[test]
fn an_applied_reading_cannot_cross_related_scopes() {
    on_each_medium("applied-reading-scope", |shop| {
        let session = shop.session();
        assert_eq!(*session.read::<ScopedShape>(&4, &()).unwrap(), 3);
        let initial = *session.pin_snapshot().unwrap().selected_commit();
        let gesture = session
            .workspace()
            .begin_gesture("replace a source")
            .unwrap();
        let Err(failure) = gesture.run_refreshing::<ScopedParts, _>(&[2, 3, 4], edit(4, RELINK))
        else {
            panic!("an applied answer requires agreement on the related scope");
        };
        let (denial, retained) = failure.into_parts();
        let WorthQueryFeatureRefreshDenial::Output {
            feature: 4,
            cause:
                WorthQueryReadDenial::Reading(WorthQuerySessionReadingDenial::Authorization(denial)),
        } = denial
        else {
            panic!("the related scope is refused at output admission: {denial:?}");
        };
        assert_eq!(denial.kind(), Refused(PermissionDenied));
        assert!(retained.is_none());
        assert_eq!(*session.pin_snapshot().unwrap().selected_commit(), initial);
    });
}
