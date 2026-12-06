use worth_foundational::facade::HomeIdentity;
use worth_global_substrate::{
    ExpectedSubstrateRev, SubstrateDenial, SubstrateSeq, SubstrateWritePosture,
};

fn observed(home: u8, position: u64) -> ExpectedSubstrateRev {
    ExpectedSubstrateRev::observed(
        HomeIdentity::from_observed_bytes([home; 16]).unwrap(),
        SubstrateSeq::from_position(position),
    )
}

fn main() {
    let current = observed(1, 3);
    for posture in [SubstrateWritePosture::Live, SubstrateWritePosture::Sandbox] {
        for home in [1, 2] {
            for position in [3, 4, u64::MAX] {
                let expected = observed(home, position);
                let outcome = posture
                    .check()
                    .and_then(|()| expected.check_current(current));
                let tag = match outcome {
                    Ok(()) => "admitted",
                    Err(SubstrateDenial::SandboxGlobalWrite) => "sandbox",
                    Err(SubstrateDenial::SubstrateHeadMoved {
                        expected: observed,
                        current: head,
                    }) if observed == expected && head == current => "stale",
                    Err(other) => panic!("unexpected admission result: {other:?}"),
                };
                let sandbox = posture == SubstrateWritePosture::Sandbox;
                println!("{sandbox} {home} {position} {tag}");
            }
        }
    }
}
