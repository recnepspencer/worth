use worth_foundational_identities::facade::{BoundaryArtifactId, BoundaryHandle};

fn needs_handle(_handle: BoundaryHandle) {}

fn main() {
    let artifact_id = BoundaryArtifactId::new(1);
    needs_handle(artifact_id);
}
