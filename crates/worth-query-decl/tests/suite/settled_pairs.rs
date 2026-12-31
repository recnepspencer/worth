use worth_query_decl::lowering::{DetailPayload, IndexDecl, PairDecl, SettledKey};
use worth_query_decl::*;

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "floor.unpriced")]
pub enum Unpriced {
    #[worth(say = "no price")]
    NoPrice,
}

#[derive(WorthEntity)]
#[worth(name = "floor.part")]
pub struct Part {
    pub zone: i64,
    pub area: SpatialBox<2>,
    #[worth(sensitive)]
    pub cost: i64,
    #[worth(sensitive)]
    pub secret_area: SpatialBox<2>,
}

#[derive(WorthMultikeyIndex)]
#[worth(name = "floor.areas", on = Part, spatial(zone; area))]
pub struct Areas;
#[derive(WorthMultikeyIndex)]
#[worth(name = "floor.secret_areas", on = Part, spatial(secret_area))]
pub struct SecretAreas;
#[derive(WorthManagedIndex)]
#[worth(name = "floor.zones", on = Part, ordered(zone))]
pub struct Zones;

#[derive(WorthSettledRow)]
#[worth(name = "floor.near", key(left, right), witnessed_by(left, right))]
pub struct Near {
    pub left: EntityRef<Part>,
    pub right: EntityRef<Part>,
    pub gap: i64,
    #[worth(sensitive)]
    pub cost: Detailed<i64, Unpriced>,
}
#[derive(WorthManagedIndex)]
#[worth(name = "floor.near_by_left", on = Near, ordered(left))]
pub struct NearByLeft;

#[derive(WorthSettledRow)]
#[worth(name = "floor.cluster", key(a, b), witnessed_by(a, b), version = 3)]
pub struct Cluster {
    pub a: SettledRef<Near>,
    pub b: SettledRef<Near>,
    pub tight: bool,
}

#[derive(worth_query_decl::WorthReads)]
#[worth(reads(Part::COST))]
pub struct FindNearDetail;

#[derive(WorthPairProducer)]
#[worth(
    name = "floor.find_near", left = Areas, right = Areas, row = Near, pad = 0.5,
    reads(Part::AREA), detail = FindNearDetail
)]
pub struct FindNear;
#[derive(WorthPairProducer)]
#[worth(name = "floor.find_clusters", version = 7, left = NearByLeft, right = NearByLeft, row = Cluster)]
pub struct FindClusters;

worth_program! {
    pub struct Floor;
    name: "floor.program", entities: [Part], indexes: [Areas, SecretAreas, Zones, NearByLeft],
    settled: [Near, Cluster], pair_producers: [FindNear, FindClusters],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

const fn joined(left: IndexDecl, right: IndexDecl) -> PairDecl {
    let mut pairs = FindNear::PAIRS;
    pairs.left = left;
    pairs.right = right;
    pairs
}

fn refused(pairs: &'static [PairDecl], why: &str) {
    let parts = worth_query_decl::ProgramParts {
        pair_producers: pairs,
        ..Floor::PARTS
    };
    let error = ProgramDecl::assemble(Floor::NAME, 1, &parts).unwrap_err();
    assert!(error.to_string().contains(why), "{error}");
}

#[test]
fn a_pair_declares_its_ends_versions_pad_and_separate_payload() {
    fn detail<R: WorthSettledRow<Detail = D, Key = K>, D, K>() {}
    detail::<Near, Detailed<i64, Unpriced>, (EntityRef<Part>, EntityRef<Part>)>();
    detail::<Cluster, NoDetail, (SettledRef<Near>, SettledRef<Near>)>();
    let program = ProgramDecl::of::<Floor>().unwrap();
    let [near, clusters] = program.parts().pair_producers else {
        panic!("two joins are declared")
    };
    assert_eq!((near.version, near.pad), (1, Some(0.5)));
    assert_eq!((clusters.version, clusters.pad), (7, None));
    assert_eq!(near.row.key(), SettledKey::Pair { left: 0, right: 1 });
    assert_eq!((near.row.detail(), clusters.row.detail()), (Some(3), None));
    assert_eq!(clusters.row.layout().version(), 3);
    assert!(near.joins_itself());
}

#[test]
fn a_failed_detail_is_a_value_of_the_payload_field() {
    for (answer, stored) in [
        (Ok(4), Detailed::Computed(4)),
        (Err(Unpriced::NoPrice), Detailed::Failed(Unpriced::NoPrice)),
    ] {
        let value = <Detailed<i64, Unpriced> as DetailPayload>::stored(answer);
        let value = value.unwrap().unwrap();
        assert_eq!(
            Detailed::<i64, Unpriced>::from_value(&value).unwrap(),
            stored
        );
        // The refusal type is part of the stored identity.
        assert!(Detailed::<i64, NoRefusal>::from_value(&value).is_err());
    }
}

#[test]
fn a_join_meets_by_open_fields_of_two_matching_indexes() {
    const SECRET: PairDecl = joined(SecretAreas::INDEX, SecretAreas::INDEX);
    const MIXED: PairDecl = joined(Areas::INDEX, Zones::INDEX);
    refused(&[SECRET, FindClusters::PAIRS], "must be open");
    refused(&[MIXED, FindClusters::PAIRS], "two spatial indexes");
    const KEYED: PairDecl = joined(Zones::INDEX, Zones::INDEX);
    refused(&[KEYED, FindClusters::PAIRS], "only a join of boxes");
    const NEGATIVE: PairDecl = FindNear::PAIRS.padded(-0.5);
    const UNBOUNDED: PairDecl = FindNear::PAIRS.padded(f64::NAN);
    refused(&[NEGATIVE, FindClusters::PAIRS], "not negative");
    refused(&[UNBOUNDED, FindClusters::PAIRS], "not negative");
}

#[test]
fn a_restricted_input_reaches_only_a_payload_of_its_own_policy() {
    const DECIDES: PairDecl = FindNear::PAIRS.reads(&[Part::COST.id()]);
    const MIXED: PairDecl = FindNear::PAIRS.detail_reads(&[Part::ZONE.id()]);
    const UNPAID: PairDecl = FindClusters::PAIRS.detail_reads(&[Part::COST.id()]);
    refused(&[DECIDES, FindClusters::PAIRS], "only the `detail` set");
    refused(&[MIXED, FindClusters::PAIRS], "one policy");
    refused(&[FindNear::PAIRS, UNPAID], "one policy");
}

#[test]
fn settled_producers_that_read_each_other_are_refused() {
    const BACK: PairDecl = FindNear::PAIRS.reads(&[Cluster::A.id()]);
    refused(&[BACK, FindClusters::PAIRS], "form a cycle");
    const OWN: PairDecl = FindNear::PAIRS.reads(&[Near::GAP.id()]);
    refused(&[OWN, FindClusters::PAIRS], "form a cycle");
    refused(&[FindNear::PAIRS], "exactly one producer");
}
