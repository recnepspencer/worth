//! Checkpoint manifest wire encoding.

use worth_id::{usize_to_u64, HomeIncarnation, Stamp};
use worth_relational::{
    BranchRef, CommitGraph, DeclarationBinding, DerivedHeadWire, GrantWire, RelationEnds, TreeWire,
};
use worth_value::{
    ColumnReader, ColumnWriter, Error as ValueError, TypeFingerprint, WorthBinaryValue,
};

use super::reference::{get_reference, put_reference};

/// What a checkpoint's manifest page holds; the tree roots' pages are its
/// links, in field order.
pub(super) struct Manifest {
    pub(super) declarations: DeclarationBinding,
    /// Every relation the retained edges were written under.
    pub(super) relations: Vec<RelationEnds>,
    pub(super) incarnation: u64,
    /// The latest authority-clock reading handed out before the checkpoint,
    /// in unix micros: a reopened home's clock never reads earlier.
    pub(super) authority_clock: i64,
    pub(super) next_branch: u64,
    pub(super) branches: Vec<BranchRef>,
    pub(super) grants: Vec<GrantWire>,
    pub(super) home_rows: TreeWire<(u64, Option<Stamp>)>,
    pub(super) commit_ids: TreeWire<u64>,
    pub(super) commits: TreeWire<u64>,
    /// Each branch head's settled derived parts, on pages after the trees'.
    pub(super) derived: Vec<DerivedHeadWire>,
}

fn corrupt(what: &'static str) -> ValueError {
    ValueError::OutOfRange { what }
}

impl WorthBinaryValue for Manifest {
    // Bind the cold commit tree's index format at the admission boundary.
    const FINGERPRINT: TypeFingerprint =
        TypeFingerprint::__derived_new("worth.relational.manifest", 19)
            .__derived_field("commit_node", CommitGraph::PAGE_FORMAT)
            .__derived_field("grants", Vec::<GrantWire>::FINGERPRINT)
            .__derived_field("declarations", DeclarationBinding::FINGERPRINT)
            .__derived_field("relations", Vec::<RelationEnds>::FINGERPRINT)
            .__derived_field("incarnation", u64::FINGERPRINT)
            .__derived_field("authority_clock", i64::FINGERPRINT)
            .__derived_field("next_branch", u64::FINGERPRINT)
            .__derived_field("home_rows", TreeWire::<(u64, Option<Stamp>)>::FINGERPRINT)
            .__derived_field("commit_ids", TreeWire::<u64>::FINGERPRINT)
            .__derived_field("commits", TreeWire::<u64>::FINGERPRINT)
            .__derived_field("derived", Vec::<DerivedHeadWire>::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = DeclarationBinding::MIN_WIRE_BYTES + 4 + 8 + 8 + 8 + 8 + 3 + 4;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), ValueError> {
        out.write(&self.declarations)?;
        out.write(&self.relations)?;
        out.write(&(self.incarnation, self.next_branch))?;
        out.write(&self.authority_clock)?;
        out.write(&usize_to_u64(self.branches.len()))?;
        for reference in &self.branches {
            put_reference(out, reference)?;
        }
        out.write(&self.home_rows)?;
        out.write(&self.grants)?;
        out.write(&self.commit_ids)?;
        out.write(&self.commits)?;
        out.write(&self.derived)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, ValueError> {
        let declarations = input.read()?;
        let relations = input.read()?;
        let (incarnation, next_branch) = input.read()?;
        let authority_clock = input.read()?;
        let mut branches = Vec::new();
        for _ in 0..input.read::<u64>()? {
            branches.push(
                get_reference(input, HomeIncarnation::new(incarnation))
                    .map_err(|_| corrupt("branch reference"))?,
            );
        }
        Ok(Self {
            declarations,
            relations,
            incarnation,
            authority_clock,
            next_branch,
            branches,
            home_rows: input.read()?,
            grants: input.read()?,
            commit_ids: input.read()?,
            commits: input.read()?,
            derived: input.read()?,
        })
    }
}
