//! A row declared under the same name with other fields is not the row a
//! pair may read, and catching that refusal settles nothing.
use super::cube;
use crate::suite::fixture::{config, principal, EDITOR};
use worth_query_decl::*;
use worth_query_host::{Error, Home, RamDisk, RamMedia, Run};

#[derive(WorthSchema)]
#[worth(entity = "stack.block")]
pub struct Block {
    pub area: SpatialBox<3>,
    pub load: u64,
}

#[derive(WorthSchema)]
#[worth(entity = "stack.block")]
pub struct OtherBlock {
    pub area: SpatialBox<3>,
    pub load: u64,
    pub height: u64,
}

#[derive(WorthMultikeyIndex)]
#[worth(index = "stack.areas", on = Block, spatial(area))]
pub struct Areas;

#[derive(WorthSettledRow)]
#[worth(settled = "stack.touch", key(left, right), witnessed_by(left, right))]
pub struct Touch {
    pub left: EntityRef<Block>,
    pub right: EntityRef<Block>,
    pub load: u64,
}

#[derive(WorthPairProducer)]
#[worth(pairs = "stack.find", left = Areas, right = Areas, row = Touch, pad = 0.0,
    reads(Block::LOAD, OtherBlock::LOAD))]
pub struct Find;

#[derive(WorthAction)]
#[worth(action = "stack.edit", writes(Block))]
pub struct Edit {}

worth_program! {
    pub struct Stack;
    name: "stack.program", entities: [Block], indexes: [Areas],
    settled: [Touch], pair_producers: [Find], actions: [Edit],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn a_caught_read_through_another_declaration_settles_no_pair() {
    for other in [false, true] {
        let home = Home::<Stack>::builder(RamMedia::new(&RamDisk::new()), config())
            .produce_pairs::<Find>(move |reads, left, _| {
                let load = if other {
                    let left = EntityRef::<OtherBlock>::new(left.id())
                        .map_err(|e| worth_query_host::Unproduced::refused(e.to_string()))?;
                    let read = reads.field(left, OtherBlock::LOAD);
                    assert!(read.is_err());
                    read.unwrap_or(0)
                } else {
                    reads.field(left, Block::LOAD)?
                };
                Ok(Some(TouchOpen { load }))
            })
            .open()
            .unwrap()
            .0;
        let who = principal(&home, "stacker", EDITOR);
        let session = home.session(who).unwrap();
        let before = session.pin().unwrap().commit();
        let result = session.act::<Edit, _>(Run::Fresh, who, None, |d| {
            for x in [0.0, 0.5] {
                d.insert(Block {
                    area: cube([x, 0.0, 0.0], 1.0),
                    load: 3,
                })?;
            }
            Ok(())
        });
        if other {
            assert!(
                matches!(result, Err(Error::ReleaseUnavailable)),
                "{result:?}"
            );
            assert_eq!(session.pin().unwrap().commit(), before);
        } else {
            result.unwrap().executed().unwrap();
            assert_ne!(session.pin().unwrap().commit(), before);
        }
    }
}
