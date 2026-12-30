//! One naming scheme admits either a finite alphabet or typed entity roles.
//! The latter declare types, never the set of runtime values.

use std::collections::BTreeSet;

use worth_id::{name_id, usize_to_u64, TableId};
use worth_value::{encode_column, ContinuityRule, InlineBytes, TypeFingerprint, WorthBinaryValue};

use crate::Error;

#[derive(Clone, Debug, Eq, PartialEq)]
enum Splits {
    None,
    Finite(Vec<u64>),
    Entity {
        table: TableId,
        program: &'static str,
        name: &'static str,
        version: u16,
        roles: &'static str,
        rules: Vec<(u16, TypeFingerprint)>,
    },
}

/// One naming scheme.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NamingScheme {
    id: u32,
    splits: Splits,
    continuity: ContinuityRule,
}

/// The complete declared identity of a split role and one canonical column.
/// Typed resolution compares all three parts against the stored identity.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SplitKey {
    pub scheme: u32,
    pub context: InlineBytes,
    pub column: InlineBytes,
}

/// A side selection checked against the declared role and discriminator type.
/// Decoding stored keys cannot create a selection.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SplitLabel(SplitKey);

impl SplitLabel {
    pub fn key(&self) -> &SplitKey {
        &self.0
    }

    pub fn into_key(self) -> SplitKey {
        self.0
    }

    pub const MAX_COLUMN: usize = 4096;
}

impl NamingScheme {
    /// Scheme `id`: births only, no split rule, [`ContinuityRule::Anchor`].
    pub fn new(id: u32) -> Self {
        Self {
            id,
            splits: Splits::None,
            continuity: ContinuityRule::Anchor,
        }
    }

    /// A declared entity scheme with one binary value type per split role.
    pub fn entity(
        program: &'static str,
        name: &'static str,
        version: u16,
        roles: &'static str,
        table: TableId,
        rules: Vec<(u16, TypeFingerprint)>,
    ) -> Self {
        Self {
            id: name_id("scheme", name),
            splits: Splits::Entity {
                table,
                program,
                name,
                version,
                roles,
                rules,
            },
            continuity: ContinuityRule::Anchor,
        }
    }

    /// Lets names of this scheme split, each part taking one of
    /// `discriminators`. Installing the schema refuses a repeated
    /// discriminator, or a rule with fewer than two.
    #[must_use]
    pub fn split_into(mut self, discriminators: &[u64]) -> Self {
        self.splits = Splits::Finite(discriminators.to_vec());
        self
    }

    #[must_use]
    pub fn continuity(mut self, rule: ContinuityRule) -> Self {
        self.continuity = rule;
        self
    }

    pub fn continuity_rule(&self) -> ContinuityRule {
        self.continuity
    }

    pub fn id(&self) -> u32 {
        self.id
    }

    pub fn entity_table(&self) -> Option<TableId> {
        match self.splits {
            Splits::Entity { table, .. } => Some(table),
            Splits::None | Splits::Finite(_) => None,
        }
    }

    /// A scheme may bind a table for strict picks without declaring any split roles.
    pub fn has_typed_splits(&self) -> bool {
        matches!(&self.splits, Splits::Entity { rules, .. } if !rules.is_empty())
    }

    /// Only finite rules admit numeric batch inputs.
    pub fn admits_split(&self, discriminator: u64) -> Result<(), Error> {
        match &self.splits {
            Splits::None => Err(Error::Naming("the naming scheme declares no split rule")),
            Splits::Finite(declared) if declared.contains(&discriminator) => Ok(()),
            Splits::Finite(_) | Splits::Entity { .. } => Err(Error::Naming(
                "a split part names a discriminator its scheme does not declare",
            )),
        }
    }

    pub fn label<D: WorthBinaryValue + Eq>(
        &self,
        role: u16,
        value: &D,
    ) -> Result<SplitLabel, Error> {
        let ty = D::FINGERPRINT;
        let Splits::Entity {
            program,
            name,
            version,
            roles,
            rules,
            ..
        } = &self.splits
        else {
            return Err(Error::Naming("the scheme has no typed split roles"));
        };
        if !rules.contains(&(role, ty)) {
            return Err(Error::Naming(
                "the scheme does not declare this role and discriminator",
            ));
        }
        let column = discriminator(value)?;
        Ok(SplitLabel(SplitKey {
            scheme: self.id,
            context: Self::split_context(program, name, *version, roles, role, ty)?,
            column: InlineBytes::try_new(column)?,
        }))
    }

    fn split_context(
        program: &str,
        name: &str,
        version: u16,
        roles: &str,
        role: u16,
        ty: TypeFingerprint,
    ) -> Result<InlineBytes, Error> {
        // Preserve the complete fingerprint, including its namespace, even
        // when two column wire tags happen to coincide.
        let mut context = Vec::new();
        for text in [program, name, roles, ty.namespace()] {
            context.extend(usize_to_u64(text.len()).to_le_bytes());
            context.extend(text.as_bytes());
        }
        context.extend(version.to_le_bytes());
        context.extend(role.to_le_bytes());
        context.extend(ty.version().to_le_bytes());
        context.extend(ty.schema_digest().to_le_bytes());
        Ok(InlineBytes::try_new(context)?)
    }
}

pub fn validate_schemes(schemes: &[NamingScheme], tables: &BTreeSet<TableId>) -> Result<(), Error> {
    let mut ids = BTreeSet::new();
    for scheme in schemes {
        if !ids.insert(scheme.id) {
            return Err(Error::Schema("a naming scheme is declared twice"));
        }
        match &scheme.splits {
            Splits::None => {}
            Splits::Entity { table, rules, .. } => {
                if !tables.contains(table) {
                    return Err(Error::UnknownTable(*table));
                }
                let mut roles = BTreeSet::new();
                if rules.iter().any(|(tag, _)| !roles.insert(tag)) {
                    return Err(Error::Schema("a naming scheme repeats a split role"));
                }
            }
            Splits::Finite(splits) => {
                let distinct: BTreeSet<_> = splits.iter().collect();
                if distinct.len() != splits.len() {
                    return Err(Error::Schema(
                        "a naming scheme's split rule repeats a discriminator",
                    ));
                }
                if splits.len() < 2 {
                    return Err(Error::Schema(
                        "a naming scheme's split rule is missing discriminators",
                    ));
                }
            }
        }
    }
    Ok(())
}

fn discriminator<D: WorthBinaryValue + Eq>(value: &D) -> Result<Vec<u8>, Error> {
    let column = encode_column(value)?;
    if column.as_bytes().len() > SplitLabel::MAX_COLUMN {
        return Err(Error::Naming(
            "a split discriminator column exceeds 4096 bytes",
        ));
    }
    if column.as_bytes().len() < 9 || column.decode()? != *value {
        return Err(Error::Naming(
            "a split discriminator must round-trip through its column codec",
        ));
    }
    Ok(column.into_vec())
}
