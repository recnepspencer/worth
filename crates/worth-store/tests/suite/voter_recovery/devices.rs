//! Each simulated site has two independent devices. Only the voter device
//! is lost, cloned or rolled back. Deterministic enrollment seeds belong to
//! the external issuer, never to the voter device.
use super::{genesis, ClusterConfig, MemberKey, RamMedia, VoterSite, VoterWitness};
use worth_store::RamDisk as Device;

#[derive(Clone)]
pub(super) struct RamDisk {
    pub(super) data: Device,
    pub(super) custody: Device,
}
impl std::ops::Deref for RamDisk {
    type Target = Device;
    fn deref(&self) -> &Device {
        &self.data
    }
}
impl RamDisk {
    pub(super) fn new() -> Self {
        Self {
            data: Device::new(),
            custody: Device::new(),
        }
    }
    pub(super) fn witness(&self, key: MemberKey) -> VoterWitness {
        let media = RamMedia::new(&self.custody);
        if self.custody.contents("continuity").is_some() {
            VoterWitness::open(media).unwrap()
        } else {
            VoterWitness::enroll(
                media,
                super::SEEDS[genesis().members.iter().position(|k| *k == key).unwrap()],
            )
            .unwrap()
        }
    }
    pub(super) fn site(&self, key: MemberKey) -> VoterSite {
        self.witness(key)
            .bind(ClusterConfig::new(genesis(), key).unwrap())
            .unwrap()
    }
}
pub(super) fn member(key: MemberKey) -> VoterSite {
    RamDisk::new().site(key)
}
