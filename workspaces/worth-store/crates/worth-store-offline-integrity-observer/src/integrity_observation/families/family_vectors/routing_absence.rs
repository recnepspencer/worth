use super::*;
use crate::integrity_observation::{crc32c::crc32c, families::tree_reference::reference};

#[test]
fn root_routing_leaf_rejects_absence_for_unknown_and_drop_set_routes() {
    for (schema, class, kind, absent) in [
        (2, 0, 0, false),
        (3, 1, 0, true),
        (3, 2, 1, true),
        (3, 2, 7, false),
        (3, 2, 9, false),
        (3, 2, 13, false),
    ] {
        let mut leaf = hex(durable_frames::ROOT_ROUTING);
        leaf[9] = schema;
        leaf[113..115].copy_from_slice(&[class, kind]);
        reseal(&mut leaf);
        let wire = routing_reference(&leaf, 3, 0);
        let conservative = reference(&wire, Family::RootRoutingBlock, 71, 2, FORMAT);
        assert!(inspect(&leaf, &conservative).is_ok());
        let mut wire = wire;
        wire[18] = 1;
        let claimed_absent = reference(&wire, Family::RootRoutingBlock, 71, 2, FORMAT);
        let observed = inspect(&leaf, &claimed_absent);
        if absent {
            assert!(observed.is_ok());
        } else {
            assert_scope_mismatch(observed, 113);
        }
    }
}

#[test]
fn root_routing_branch_rejects_possible_children_and_propagates_absence() {
    let leaf = hex(durable_frames::ROOT_ROUTING);
    let mut child_wire = routing_reference(&leaf, 3, 0);
    for child_presence in [0, 1] {
        child_wire[18] = child_presence;
        let mut branch = leaf[..88].to_vec();
        branch[24..28].copy_from_slice(&112_u32.to_le_bytes());
        branch[28..36].copy_from_slice(&4_u64.to_le_bytes());
        branch[56..64].copy_from_slice(&4_u64.to_le_bytes());
        branch[64..66].copy_from_slice(&1_u16.to_le_bytes());
        branch[68] = 2;
        branch.extend_from_slice(&child_wire);
        reseal(&mut branch);
        let mut parent_wire = routing_reference(&branch, 4, 1);
        parent_wire[18] = 1;
        let claimed_absent = reference(&parent_wire, Family::RootRoutingBlock, 71, 2, FORMAT);
        let observed = inspect(&branch, &claimed_absent);
        if child_presence == 0 {
            assert_scope_mismatch(observed, 106);
        } else {
            let children = observed.unwrap();
            assert_scope_mismatch(inspect(&leaf, &children[0]), 113);
        }
    }
}

fn routing_reference(frame: &[u8], block: u64, level: u16) -> [u8; 72] {
    let key = record(0xa1, 5);
    let mut wire = [0; 72];
    wire[..8].copy_from_slice(&11_u64.to_le_bytes());
    wire[8..16].copy_from_slice(&block.to_le_bytes());
    wire[16..18].copy_from_slice(&level.to_le_bytes());
    wire[20..24].copy_from_slice(&frame[44..48]);
    wire[24..48].copy_from_slice(&key);
    wire[48..72].copy_from_slice(&key);
    wire
}

fn reseal(bytes: &mut [u8]) {
    let checksum = crc32c(&[&bytes[..44], &bytes[48..]]);
    bytes[44..48].copy_from_slice(&checksum.to_le_bytes());
}

fn assert_scope_mismatch(outcome: Result<Vec<ChildExpectation>, Outcome>, offset: u64) {
    let Err(Outcome::Damaged(damage)) = outcome else {
        panic!("observer must reject the contradicted scope");
    };
    assert_eq!(damage.cause(), Cause::ScopeMismatch);
    assert_eq!(damage.damaged_range().unwrap().offset(), offset);
}
