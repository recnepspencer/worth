#[derive(Clone, Copy)]
pub enum RootPathOrientation {
    ForwardCensus,
    ReverseWitness { required_root: EntityId },
}

use worth_relational::facade::identity::EntityId;
