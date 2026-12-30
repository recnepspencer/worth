//! What a program must declare again to read the edges a home retains. An
//! edge stores its kind and ends, never the declaration it was admitted
//! under, so a home keeps the declared ends of every relation beside them.

use worth_id::Derivation;

use super::Schema;

/// A relation kind and the tables it is declared to join, source first.
pub type RelationEnds = (u32, (u32, u32));

impl Schema {
    /// The ends of every declared relation, in kind order. Rights inherit
    /// along an edge only from the table its kind leaves: under a kind
    /// moved to another table, a retained edge would stop carrying denials.
    pub fn relation_ends(&self) -> Vec<RelationEnds> {
        self.relations()
            .map(|relation| {
                let ends = (relation.from().get(), relation.to().get());
                (relation.kind(), ends)
            })
            .collect()
    }

    /// Bind checkpoints and WALs to the exact linked field and rank laws.
    pub fn bind_links(&self, mut hash: Derivation) -> Derivation {
        for relation in self.relations() {
            if let Some((field, optional)) = relation.linked_field() {
                hash = hash
                    .fixed(b"link")
                    .fixed(&relation.kind().to_le_bytes())
                    .fixed(&relation.from().get().to_le_bytes())
                    .fixed(&relation.to().get().to_le_bytes())
                    .fixed(&field.get().to_le_bytes())
                    .fixed(&[
                        u8::from(optional),
                        u8::from(
                            self.aspect(field)
                                .is_ok_and(|a| a.policies() == [worth_authz::FieldPolicy::Open]),
                        ),
                        u8::from(relation.on_delete() == worth_value::DeleteRule::Cascade),
                    ]);
            }
        }
        for rule in self.0.topological.values() {
            hash = rule.bind(hash);
        }
        hash
    }
}

impl super::TopologicalRank {
    fn bind(&self, mut hash: Derivation) -> Derivation {
        hash = hash
            .framed(b"topological-rank")
            .fixed(&self.table.get().to_le_bytes())
            .fixed(&self.field.get().to_le_bytes())
            .fixed(&self.owner.to_le_bytes())
            .u64(worth_id::usize_to_u64(self.edges.len()));
        for edge in &self.edges {
            hash = hash.fixed(&edge.to_le_bytes());
        }
        hash
    }

    pub(crate) fn marker(&self, owner: worth_id::EntityId) -> crate::RowKey {
        crate::RowKey::system(
            crate::rows::SystemCluster::RankValidity,
            owner,
            worth_id::SchemaAspectId::new(self.table.get()),
        )
    }

    pub(crate) fn fingerprint(&self) -> Result<crate::rows::StoredCell, crate::Error> {
        let digest = self
            .bind(Derivation::new(worth_id::Domain::InvariantSet))
            .finish();
        Ok(crate::rows::cell(vec![worth_value::Value::Bytes(
            worth_value::InlineBytes::try_new(digest.to_vec())?,
        )]))
    }
}
