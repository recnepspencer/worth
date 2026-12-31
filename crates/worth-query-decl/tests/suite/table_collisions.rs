//! Every stored row of a program lives in a table of its own: an entity's
//! rows, an identified relation's edge rows and a keyed record's rows each
//! in the table its persisted name derives. Assembly refuses a program in
//! which two of them derive one id, before any host lowers it, so their
//! rows are never read as each other's.

use worth_query_decl::{
    lowering::ProgramParts, lowering::RecordDecl, lowering::RelationDecl, lowering::RowScope,
    BoundedString, Error, ProgramDecl, WorthEntity, WorthRow,
};

/// Its table collides with the identified relation `graph.edge_149635`'s:
/// both names derive table word `0xd12e66c3`.
#[derive(WorthEntity)]
#[worth(name = "graph.edge_5502")]
pub struct Vertex {
    pub label: BoundedString<16>,
}

/// Its table collides with the keyed record `review.note_24808`'s: the
/// entity table and the record table both derive `0xdd157410`.
#[derive(WorthEntity)]
#[worth(name = "review.part_80431")]
pub struct Part {
    pub label: BoundedString<16>,
}

const EDGES: RelationDecl =
    RelationDecl::new("graph.edge_149635", 1, "graph.edge_5502", "graph.edge_5502").identifiable();
/// The same relation without edge identities: it keeps no rows of its own.
const PLAIN: RelationDecl =
    RelationDecl::new("graph.edge_149635", 1, "graph.edge_5502", "graph.edge_5502");
const NOTES: RecordDecl =
    RecordDecl::keyed("review.note_24808", 1, RowScope::Home, &[0]).fields(Part::FIELDS);
/// The same record as an aspect: it lives on its entity's table.
const NOTE_ASPECT: RecordDecl =
    RecordDecl::aspect("review.note_24808", 1, "review.part_80431").fields(Part::FIELDS);

fn assemble(parts: &ProgramParts) -> Result<ProgramDecl, Error> {
    ProgramDecl::assemble("tables", 1, parts)
}

#[test]
fn an_identified_relation_sharing_an_entity_table_is_refused_at_assembly() {
    assert_eq!(EDGES.table(), Vertex::ENTITY.table());
    let vertices = ProgramParts {
        entities: &[Vertex::ENTITY],
        ..ProgramParts::EMPTY
    };
    assert!(assemble(&vertices).is_ok());
    assert!(assemble(&ProgramParts {
        relations: &[PLAIN],
        ..vertices
    })
    .is_ok());
    assert_eq!(
        assemble(&ProgramParts {
            relations: &[EDGES],
            ..vertices
        })
        .unwrap_err(),
        Error::TableCollision {
            first: "graph.edge_5502".into(),
            second: "graph.edge_149635".into(),
        }
    );
}

#[test]
fn a_keyed_record_sharing_an_entity_table_is_refused_at_assembly() {
    assert_eq!(NOTES.table(), Part::ENTITY.table());
    let parts = ProgramParts {
        entities: &[Part::ENTITY],
        ..ProgramParts::EMPTY
    };
    assert!(assemble(&parts).is_ok());
    assert!(assemble(&ProgramParts {
        records: &[NOTES],
        ..ProgramParts::EMPTY
    })
    .is_ok());
    assert!(assemble(&ProgramParts {
        records: &[NOTE_ASPECT],
        ..parts
    })
    .is_ok());
    assert_eq!(
        assemble(&ProgramParts {
            records: &[NOTES],
            ..parts
        })
        .unwrap_err(),
        Error::TableCollision {
            first: "review.part_80431".into(),
            second: "review.note_24808".into(),
        }
    );
}
