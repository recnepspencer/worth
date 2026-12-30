use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, NoRefusal, RebacPolicy, WorthAction, WorthProducer,
    WorthSchema,
};
use worth_query_host::{Confined, Demanded, Reading, Work};

#[derive(WorthSchema)]
#[worth(entity = "fence.part")]
pub struct Part {
    pub height: i64,
}

#[derive(WorthProducer)]
#[worth(producer = "fence.count", evaluation = fresh, output = u64, reads(Part::HEIGHT))]
pub struct Count;

#[derive(WorthAction)]
#[worth(action = "fence.edit", writes(Part))]
pub struct Edit {}

worth_program! {
    pub struct Store;
    name: "fence.store",
    entities: [Part],
    actions: [Edit],
    producers: [Count],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// The lawful twin: each child reads through the `Confined` it is handed.
fn lawful(
    parent: &Confined<'_, Store>,
    work: &Work,
    parts: &[(EntityRef<Part>, [u8; 1])],
) -> Result<Vec<u64>, Demanded<NoRefusal>> {
    parent.produce_ordered::<Count, _>(
        work,
        parts,
        |(_, key)| Reading::for_rows(key, &[]).with_dynamic_reads(),
        |child, _, (part, _)| Ok(u64::from(child.row_dynamic(*part)?.is_some())),
    )
}

/// The parent's reads are recorded on its own thread.
fn parent_reads(
    parent: &Confined<'_, Store>,
    work: &Work,
    parts: &[(EntityRef<Part>, [u8; 1])],
) -> Result<Vec<u64>, Demanded<NoRefusal>> {
    parent.produce_ordered::<Count, _>(
        work,
        parts,
        |(_, key)| Reading::for_rows(key, &[]).with_dynamic_reads(),
        |_, _, (part, _)| Ok(u64::from(parent.row_dynamic(*part)?.is_some())),
    )
}

fn main() {}
