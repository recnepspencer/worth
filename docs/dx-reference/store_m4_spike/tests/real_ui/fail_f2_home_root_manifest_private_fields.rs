// Family 2: External crates cannot hand-construct opaque HomeRootManifest structs.
use worth_runtime_world::facade::HomeRootManifest;

pub fn forge_home_root_manifest() {
    let _manifest = HomeRootManifest {
        frontier_sequence: 1,
    };
}

fn main() {}
