//! Content access is admitted by the reading's generated operation.
use worth_query_decl::facade::{
    application_schema::{fragment::Registration, *},
    worth_query_ability, worth_query_policy, MemoFootprint, WorthQueryReading,
};
use worth_query_host::facade::{
    application_contribution::{
        WorthQueryManagedComputationCheckpoint, WorthQueryManagedComputationDenial,
    },
    primary_graph::{
        InspectProjectionReader, WorthQueryInvariantEntityIdentity, WorthQueryReading as Reading,
        WorthQuerySessionReadingDenial,
    },
    WorthQueryReadDenial,
};

use super::program::local_principal;
use super::schema::*;
use super::{Sketches, SolveInput, Store};

worth_query_ability!(pub ReadPayload scoped_to Owner, in SketchSchema);
worth_query_policy!(pub PayloadPolicy in SketchSchema);

pub struct PayloadAccess;
impl Registration<SketchSchema> for PayloadAccess {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<SketchSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<SketchSchema>, ApplicationSchemaDeclarationDenial>
    {
        let owner = Owner::reference();
        let grant = ApplicationAuthorizationPathBuilder::from_principal(owner)
            .where_equal(
                OwnerRow::COL.id,
                ApplicationEncodedScalarValue::try_new(1_u64).unwrap(),
            )?
            .allow(owner);
        Ok(schema
            .ability(ReadPayload::reference())
            .policy(PayloadPolicy::reference())
            .ability_policy(
                ReadPayload::reference(),
                PayloadPolicy::reference(),
                [grant],
            ))
    }
}

#[derive(Debug, MemoFootprint)]
pub struct Payload {
    bytes: Vec<u8>,
}

#[derive(WorthQueryReading)]
#[worth_query(
    schema = SketchSchema, identity = "content-case.payload.v1", scope = Sketch,
    root = SketchRow::COL.id, context = Desktop, stopped = String,
    reads(
        entities(Sketch), authorize(ReadPayload),
        content_fields(content_field(ProfileRow::COL.outline, Certificate)),
    ),
    memoize(capacity = 4, bytes = 16_384, disclosure_scope_key = principal)
)]
pub struct PayloadReading;

impl Reading<SketchSchema> for PayloadReading {
    type Observation = Vec<u8>;
    type Value = Payload;

    fn observe(
        &self,
        reader: &mut InspectProjectionReader<'_, '_, SketchSchema, PayloadReadingRead>,
        root: &WorthQueryInvariantEntityIdentity<SketchSchema, Sketch>,
        _: &(),
    ) -> Result<Vec<u8>, String> {
        reader
            .content(root, content_field(ProfileRow::COL.outline, Certificate))
            .map_err(|denial| denial.to_string())?
            .map(|content| content.payload().to_vec())
            .ok_or_else(|| "missing payload".to_owned())
    }

    fn compute(
        &self,
        bytes: Vec<u8>,
        _: &mut WorthQueryManagedComputationCheckpoint<'_>,
    ) -> Result<Payload, WorthQueryManagedComputationDenial<String>> {
        Ok(Payload { bytes })
    }
}

#[test]
fn an_inline_governed_content_reading_refuses_an_ungranted_principal() {
    for store in [Store::Memory, Store::Directory] {
        let sketches = Sketches::open(store, "governed-content-reading");
        let bytes = b"retained payload";
        sketches.create(1, bytes, SolveInput::Unsolved);
        let sketches = sketches.reopen();
        let owner = sketches.session();
        let answer = owner.read::<PayloadReading>(&1, &()).unwrap();
        assert_eq!(answer.bytes, bytes);
        let reader = sketches
            .home
            .local_session(local_principal("reader"), &sketches.clock)
            .unwrap();
        assert!(matches!(
            reader.read::<PayloadReading>(&1, &()),
            Err(WorthQueryReadDenial::Reading(
                WorthQuerySessionReadingDenial::Authorization(_)
            ))
        ));
    }
}
