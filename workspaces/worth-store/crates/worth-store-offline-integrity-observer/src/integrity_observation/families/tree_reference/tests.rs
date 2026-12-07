use super::*;

#[test]
fn branch_presence_flag_belongs_only_to_routing_references() {
    use PhysicalArtifactFamily::{
        FreeSpaceMembershipBlock, RootRoutingBlock, SegmentMembershipBlock,
    };
    for (family, key) in [
        (
            RootRoutingBlock,
            [[7; 16].as_slice(), &1_u64.to_le_bytes()].concat(),
        ),
        (SegmentMembershipBlock, [1_u64.to_le_bytes(); 2].concat()),
        (FreeSpaceMembershipBlock, [1_u64.to_le_bytes(); 3].concat()),
    ] {
        let mut wire = vec![0; 24 + 2 * key.len()];
        wire[..8].copy_from_slice(&1_u64.to_le_bytes());
        wire[8..16].copy_from_slice(&1_u64.to_le_bytes());
        wire[24..24 + key.len()].copy_from_slice(&key);
        wire[24 + key.len()..].copy_from_slice(&key);

        let mut parent_wire = wire.clone();
        parent_wire[8..16].copy_from_slice(&2_u64.to_le_bytes());
        parent_wire[16] = 1;
        let parent = reference(&parent_wire, family, 9, 2, [0; 10]);
        for (flags, valid) in [
            ([0, 0], true),
            ([1, 0], family == RootRoutingBlock),
            ([2, 0], false),
            ([255, 0], false),
            ([0, 1], false),
            ([1, 1], false),
        ] {
            wire[18..20].copy_from_slice(&flags);
            assert_eq!(
                branches(&wire, wire.len(), &parent).is_ok(),
                valid,
                "{family:?}: {flags:?}"
            );
        }
    }
}
