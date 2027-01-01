//! The first Quint scenario uses two producers in a single disclosure class.
//! Each may emit the same local key. Restoration must recover both the row
//! and the opaque selection, and refuse an ambiguous parent atomically.
use super::faces::{FaceKey, Part, Shape};
use super::*;
use worth_query_host::{Followed, SnapshotRead};
use worth_query_open::{HomeBuilder, ProducerReads, RowSet, Unproduced};

#[derive(WorthEntity)]
#[worth(name = "trace.feature", disclosed_with = Part)]
pub struct Feature {
    pub part: EntityRef<Part>,
    pub shelf: u64,
    pub mask: u64,
}

#[derive(WorthEntity)]
#[worth(name = "trace.patch", disclosed_with = Part, via = part, local_key = FaceKey)]
pub struct Patch {
    pub part: EntityRef<Part>,
    pub shelf: u64,
    pub number: u64,
}

#[derive(WorthQuery)]
#[worth(name = "trace.patches", from = Patch, public, order_by(number))]
pub struct Patches;

#[derive(WorthEntity)]
#[worth(name = "trace.dimension", disclosed_with = Part)]
pub struct Dimension {
    pub part: EntityRef<Part>,
    #[worth(follows)]
    pub face: Ref<Patch>,
}

#[worth_query_host::producer(name = "trace.build", reads(Feature::{SHELF, MASK}), emits(Patch))]
pub fn build(
    r: &mut ProducerReads<'_, Build>,
    feature: EntityRef<Feature>,
    rows: &mut RowSet<Build>,
) -> Result<u64, Unproduced> {
    let shelf = r.read_field(feature, Feature::SHELF)?;
    let mask = r.read_field(feature, Feature::MASK)?;
    for number in 0..=2 {
        if mask & (1 << number) == 0 {
            continue;
        }
        let row = rows.put(FaceKey(number), NewPatch { shelf, number })?;
        if number != 0 {
            row.split_from(FaceKey(0))?;
        }
    }
    Ok(mask)
}

#[worth_query_host::action(name = "trace.start", writes(Part, Feature))]
pub fn start(
    d: &mut Draft<'_, History, Start>,
) -> Result<(EntityRef<Part>, [EntityRef<Feature>; 2]), Error> {
    let part = d.in_scope(SUPPLIER_A).insert(Part {
        shape: Shape::Whole,
        length: 4,
    })?;
    let mut add = |shelf| {
        d.insert(Feature {
            part,
            shelf,
            mask: 0,
        })
    };
    Ok((part, [add(0)?, add(1)?]))
}

#[worth_query_host::action(name = "trace.select", writes(Dimension))]
pub fn select(
    d: &mut Draft<'_, History, Select>,
    part: EntityRef<Part>,
    face: Ref<Patch>,
) -> Result<EntityRef<Dimension>, Error> {
    d.insert(Dimension { part, face })
}

#[worth_query_host::action(name = "trace.plan", writes(Feature::MASK))]
pub fn plan(
    d: &mut Draft<'_, History, Plan>,
    feature: EntityRef<Feature>,
    mask: u64,
) -> Result<(), Error> {
    d.set(feature, Feature::MASK, mask)
}

worth_program! {
    pub struct History;
    name: "trace.program",
    declare: [Part, Feature, Patch, Patches, Dimension, Build, Start, Select, Plan],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn emitted_keys_and_followed_dimensions_replay_split_lineage() {
    const TRACE: &str =
        include_str!("../../../../../proofs/quint/relational/split_lineage.itf.json");
    let config = HomeConfig::new(
        HomeId::from_bytes([43; 16]),
        Arc::new(ManualClock::new(Timestamp::from_unix_micros(10_000))),
        CursorKey::new([44; 32]),
    );
    let (home, _) = HomeBuilder::<History>::new(RamMedia::new(&RamDisk::new()), config)
        .open()
        .unwrap();
    let (_, user) = grant_user(&home, "designer", ADMIN_RIGHTS, &ALL_SUPPLIERS);
    let ((part, features), _) = user.act(Run::fresh(Start {})).unwrap().executed().unwrap();
    let mut lives = std::collections::BTreeMap::new();
    let mut dimensions = std::collections::BTreeMap::new();
    let mut second_side = None;
    let select = |face| {
        user.act(Run::fresh(Select { part, face }))
            .unwrap()
            .executed()
            .unwrap()
            .0
    };
    let mut steps = 0;
    for line in TRACE
        .lines()
        .skip_while(|s| !s.contains(r#""op": "birth""#))
        .take_while(|s| !s.contains(r#""op": "reset""#))
    {
        let value = |label| {
            line.split(&format!(r##""{label}": {{ "#bigint": ""##))
                .nth(1)
                .unwrap()
                .split('"')
                .next()
                .unwrap()
                .parse::<usize>()
                .unwrap()
        };
        let shelf = value("shelf");
        let op = line
            .split(r#""op": ""#)
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap();
        // Bit n requests exactly the emitted key n.
        let mask = match op {
            "birth" => 0b001,
            "split" | "restore_plan" => 0b110,
            "suppress_side" => 0b100,
            "restore_one" => 0b010,
            "suppress_all" => 0,
            _ => panic!("unexpected split-lineage transition {op}"),
        };
        let before = user.branch_head().unwrap();
        let result = user.act(Run::fresh(Plan {
            feature: features[shelf],
            mask,
        }));
        if value("refusal") == 0 {
            result.unwrap().executed().unwrap();
        } else {
            assert!(result.is_err());
            assert_eq!(before, user.branch_head().unwrap());
        }
        let pin = user.pin().unwrap();
        let mut rows = [Vec::new(), Vec::new()];
        let mut observed = [[0; 3]; 2];
        for row in pin.query(Patches).unwrap().rows() {
            let id = row.id().unwrap();
            let patch = row.decode().unwrap();
            let owner = patch.shelf as usize;
            let side = patch.number as usize;
            rows[owner].push(id);
            let identity = (id, pin.follow(id).unwrap());
            if !lives.contains_key(&(owner, side)) {
                assert!(matches!(op, "birth" | "split"));
                assert!(lives
                    .values()
                    .all(|&(other, name)| other != id && name != identity.1));
                if side == 0 {
                    dimensions.insert(owner, select(identity.1));
                } else if owner == 0 && side == 2 {
                    second_side = Some(select(identity.1));
                }
            }
            assert_eq!(*lives.entry((owner, side)).or_insert(identity), identity);
            observed[owner][side] = owner + 1;
        }
        let pin = user.pin().unwrap();
        for (owner, mut current) in rows.into_iter().enumerate() {
            let labels = [["p", "a", "b"], ["q", "c", "d"]][owner];
            assert_eq!(observed[owner], labels.map(value), "{op}");
            current.sort();
            let expected = match current.as_slice() {
                [] => Followed::Retired,
                [only] => Followed::Live(*only),
                _ => Followed::Broken {
                    candidates: current,
                },
            };
            if let Some(&dimension) = dimensions.get(&owner) {
                assert_eq!(
                    pin.followed(dimension, Dimension::FACE).unwrap(),
                    expected,
                    "{op}"
                );
            }
        }
        // Check the second child's independent resolution even after its
        // row leaves the query. A stale live name would escape a row scan.
        if let Some(dimension) = second_side {
            let expected = match value("liveTwo") {
                0 => Followed::Retired,
                life => Followed::Live(lives[&(life - 1, 2)].0),
            };
            assert_eq!(
                pin.followed(dimension, Dimension::FACE).unwrap(),
                expected,
                "{op}"
            );
        }
        steps += 1;
    }
    assert_eq!(steps, 12);
}
