//! The schema catalog: what a home's checked program declares — tables
//! and their fields, aspects, relations, indexes, invariants, queries,
//! branch rules and policies — read from the program the home runs, never
//! restated by hand. It holds declarations only, never a row.

use worth_query_decl::ProgramDecl;
use worth_query_host::Home;

use crate::json::Json;

/// One declared field: its name, value kind, optionality and disclosure
/// policy (`Open`, `Sensitive` or `Secret`).
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FieldEntry {
    pub name: &'static str,
    pub kind: String,
    pub optional: bool,
    pub policy: String,
}

/// One declared entity or record: a table of rows, or an aspect of one.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TableEntry {
    pub name: &'static str,
    /// Where its rows live: the entity's scope or the record's placement.
    pub placement: String,
    pub fields: Vec<FieldEntry>,
}

/// One declared relation and its graph laws.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RelationEntry {
    pub name: &'static str,
    pub from: &'static str,
    pub to: &'static str,
    pub laws: Vec<String>,
    pub on_delete: String,
}

/// One declared item with a name, what it is over, and how: an index (its
/// kind), an invariant (the entity it guards), a query (its authority) or
/// a branch rule (its protection).
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NamedEntry {
    pub name: String,
    pub over: String,
    pub detail: String,
}

/// The program a home runs, as plain declarations.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SchemaCatalog {
    program: &'static str,
    version: u16,
    tables: Vec<TableEntry>,
    aspects: Vec<TableEntry>,
    relations: Vec<RelationEntry>,
    indexes: Vec<NamedEntry>,
    invariants: Vec<NamedEntry>,
    queries: Vec<NamedEntry>,
    branch_rules: Vec<NamedEntry>,
    policies: Vec<NamedEntry>,
}

/// A program's named rules: indexes, invariants, queries, branch rules
/// and policies.
type NamedRules = (
    Vec<NamedEntry>,
    Vec<NamedEntry>,
    Vec<NamedEntry>,
    Vec<NamedEntry>,
    Vec<NamedEntry>,
);

/// The entries of a field-declaration slice; a macro because the slice's
/// element type belongs to the declaration crate.
macro_rules! fields_of {
    ($decls:expr) => {
        $decls
            .iter()
            .map(|field| FieldEntry {
                name: field.name(),
                kind: format!("{:?}", field.shape().kind()),
                optional: field.shape().is_optional(),
                policy: format!("{:?}", field.shape().policy()),
            })
            .collect::<Vec<_>>()
    };
}

impl SchemaCatalog {
    /// The catalog of the program `home` runs.
    pub fn of<P: worth_query_decl::lowering::ProgramScope>(home: &Home<P>) -> Self {
        Self::of_program(home.program())
    }

    /// The catalog of `program`: its parts, then its named rules.
    fn of_program(program: &ProgramDecl) -> Self {
        let (tables, aspects, relations) = parts_of(program);
        let (indexes, invariants, queries, branch_rules, policies) = rules_of(program);
        Self {
            program: program.name(),
            version: program.version(),
            tables,
            aspects,
            relations,
            indexes,
            invariants,
            queries,
            branch_rules,
            policies,
        }
    }

    pub fn program(&self) -> &'static str {
        self.program
    }

    pub fn version(&self) -> u16 {
        self.version
    }

    /// The declared entities, in declaration order.
    pub fn tables(&self) -> &[TableEntry] {
        &self.tables
    }

    /// The table named `name`, if the program declares it.
    pub fn table(&self, name: &str) -> Option<&TableEntry> {
        self.tables.iter().find(|table| table.name == name)
    }

    /// The declared records: aspects of an entity and keyed home records.
    pub fn aspects(&self) -> &[TableEntry] {
        &self.aspects
    }

    pub fn relations(&self) -> &[RelationEntry] {
        &self.relations
    }

    pub fn indexes(&self) -> &[NamedEntry] {
        &self.indexes
    }

    pub fn invariants(&self) -> &[NamedEntry] {
        &self.invariants
    }

    pub fn queries(&self) -> &[NamedEntry] {
        &self.queries
    }

    pub fn branch_rules(&self) -> &[NamedEntry] {
        &self.branch_rules
    }

    /// The program's ability sets and its domain rights.
    pub fn policies(&self) -> &[NamedEntry] {
        &self.policies
    }

    /// The catalog as compact JSON.
    pub fn to_json(&self) -> String {
        self.json().to_string()
    }

    pub(crate) fn json(&self) -> Json {
        let tables = |tables: &[TableEntry]| Json::arr(tables, table_json);
        let named = |entries: &[NamedEntry]| Json::arr(entries, named_json);
        Json::Obj(vec![
            ("program", Json::str(self.program)),
            ("version", Json::UInt(u64::from(self.version))),
            ("tables", tables(&self.tables)),
            ("aspects", tables(&self.aspects)),
            ("relations", Json::arr(&self.relations, relation_json)),
            ("indexes", named(&self.indexes)),
            ("invariants", named(&self.invariants)),
            ("queries", named(&self.queries)),
            ("branch_rules", named(&self.branch_rules)),
            ("policies", named(&self.policies)),
        ])
    }
}

fn table_json(table: &TableEntry) -> Json {
    let field = |field: &FieldEntry| {
        Json::Obj(vec![
            ("name", Json::str(field.name)),
            ("kind", Json::str(field.kind.clone())),
            ("optional", Json::Bool(field.optional)),
            ("policy", Json::str(field.policy.clone())),
        ])
    };
    Json::Obj(vec![
        ("name", Json::str(table.name)),
        ("placement", Json::str(table.placement.clone())),
        ("fields", Json::arr(&table.fields, field)),
    ])
}

fn relation_json(relation: &RelationEntry) -> Json {
    Json::Obj(vec![
        ("name", Json::str(relation.name)),
        ("from", Json::str(relation.from)),
        ("to", Json::str(relation.to)),
        (
            "laws",
            Json::arr(&relation.laws, |law| Json::str(law.clone())),
        ),
        ("on_delete", Json::str(relation.on_delete.clone())),
    ])
}

fn named_json(entry: &NamedEntry) -> Json {
    Json::Obj(vec![
        ("name", Json::str(entry.name.clone())),
        ("over", Json::str(entry.over.clone())),
        ("detail", Json::str(entry.detail.clone())),
    ])
}

/// A program's tables, aspects and relations.
fn parts_of(program: &ProgramDecl) -> (Vec<TableEntry>, Vec<TableEntry>, Vec<RelationEntry>) {
    let tables = (program.parts().entities.iter())
        .map(|entity| TableEntry {
            name: entity.name(),
            placement: format!("{:?}", entity.scope()),
            fields: fields_of!(entity.field_decls()),
        })
        .collect();
    let aspects = (program.parts().records.iter())
        .map(|record| TableEntry {
            name: record.name(),
            placement: format!("{:?}", record.placement()),
            fields: fields_of!(record.field_decls()),
        })
        .collect();
    let relations = (program.parts().relations.iter())
        .map(|relation| RelationEntry {
            name: relation.name(),
            from: relation.from(),
            to: relation.to(),
            laws: (relation.graph_laws().iter())
                .map(|law| format!("{law:?}"))
                .collect(),
            on_delete: format!("{:?}", relation.on_delete()),
        })
        .collect();
    (tables, aspects, relations)
}

/// A program's indexes, invariants, queries, branch rules and policies.
fn rules_of(program: &ProgramDecl) -> NamedRules {
    let named = |name: &str, over: &str, detail: String| NamedEntry {
        name: name.to_owned(),
        over: over.to_owned(),
        detail,
    };
    let indexes = (program.indexes().iter())
        .map(|index| named(index.name(), index.on(), format!("{:?}", index.kind())))
        .collect();
    let invariants = (program.parts().rules.iter())
        .map(|rule| {
            named(
                rule.name(),
                rule.entity(),
                rule.measure().map_or_else(
                    || "invariant".to_owned(),
                    |index| format!("nonnegative({})", index.name()),
                ),
            )
        })
        .collect();
    let queries = (program.parts().queries.iter())
        .map(|query| {
            named(
                query.name(),
                query.from(),
                format!("{:?}", query.authority()),
            )
        })
        .collect();
    let branch_rules = (program.parts().branches.iter())
        .map(|rule| {
            let pattern = format!("{:?}", rule.pattern());
            named(&pattern, "branches", format!("{:?}", rule.protection()))
        })
        .collect();
    let mut policies: Vec<NamedEntry> = (program.parts().abilities.iter())
        .map(|set| {
            let abilities = set.names().iter().copied();
            named(
                set.namespace(),
                "abilities",
                abilities.collect::<Vec<_>>().join(", "),
            )
        })
        .collect();
    policies.push(named(
        "domain",
        "rights",
        format!("{:?}", program.domain_rights()),
    ));
    (indexes, invariants, queries, branch_rules, policies)
}
