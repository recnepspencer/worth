//! Closed operand schemas: nominal declarations plus typed operands.

mod builder;

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::error::{Detail, Error};

use super::{ExpressionType, ExpressionTypeName};

pub use builder::ExpressionSchemaBuilder;

/// Nested type structure is bounded like syntax, so checks never recurse deep.
const TYPE_DEPTH: u32 = 64;
const BIT_WIDTH: u32 = 4096;

pub(crate) const ROUNDING_NAME: &str = "Rounding";
pub(crate) const ROUNDING_VARIANTS: [&str; 4] = [
    "NearestEven",
    "TowardZero",
    "TowardPositive",
    "TowardNegative",
];

/// A versioned record declaration. Field order is schema order.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ExpressionRecordDeclaration {
    name: ExpressionTypeName,
    fields: Vec<(Box<str>, ExpressionType)>,
    /// Field positions by name, so lookups cost a logarithmic probe.
    positions: BTreeMap<Box<str>, usize>,
    /// The widest bus in any field, through nested records.
    widest_bus: u32,
    /// Whether any field carries a `Logic4` bus, through nested records.
    four_valued: bool,
}

impl ExpressionRecordDeclaration {
    pub fn name(&self) -> &ExpressionTypeName {
        &self.name
    }

    pub fn fields(&self) -> impl ExactSizeIterator<Item = (&str, &ExpressionType)> {
        self.fields.iter().map(|(name, ty)| (&**name, ty))
    }

    pub(crate) fn field(&self, name: &str) -> Option<(usize, &ExpressionType)> {
        let index = *self.positions.get(name)?;
        self.fields.get(index).map(|(_, ty)| (index, ty))
    }
}

/// A versioned enum declaration. Variant order is schema order.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ExpressionEnumDeclaration {
    name: ExpressionTypeName,
    variants: Vec<Box<str>>,
    /// Variant positions by name, so lookups cost a logarithmic probe.
    positions: BTreeMap<Box<str>, usize>,
}

impl ExpressionEnumDeclaration {
    pub fn name(&self) -> &ExpressionTypeName {
        &self.name
    }

    pub fn variants(&self) -> impl ExactSizeIterator<Item = &str> {
        self.variants.iter().map(|variant| &**variant)
    }

    pub(crate) fn variant(&self, name: &str) -> Option<usize> {
        self.positions.get(name).copied()
    }
}

/// A closed operand schema.
///
/// Expressions resolve operands, records, enums, and identifiers only against
/// this schema. Records may reference only records declared before them, so
/// record types are acyclic by construction.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExpressionSchema {
    /// Shared by everything derived from one build, so agreement is a pointer check.
    declarations: Arc<Declarations>,
    /// Operands sorted by name; a slot is a position in this order.
    operands: Arc<[(Box<str>, ExpressionType)]>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Declarations {
    records: BTreeMap<Box<str>, ExpressionRecordDeclaration>,
    enums: BTreeMap<Box<str>, ExpressionEnumDeclaration>,
    ids: BTreeMap<Box<str>, ExpressionTypeName>,
}

impl ExpressionSchema {
    pub fn record(&self, name: &str) -> Option<&ExpressionRecordDeclaration> {
        self.declarations.records.get(name)
    }

    pub fn enumeration(&self, name: &str) -> Option<&ExpressionEnumDeclaration> {
        self.declarations.enums.get(name)
    }

    pub fn identifier(&self, name: &str) -> Option<&ExpressionTypeName> {
        self.declarations.ids.get(name)
    }

    /// Declared operands in canonical name order.
    pub fn operands(&self) -> impl ExactSizeIterator<Item = (&str, &ExpressionType)> {
        self.operands.iter().map(|(name, ty)| (&**name, ty))
    }

    pub fn operand(&self, name: &str) -> Option<&ExpressionType> {
        self.operand_index(name)
            .and_then(|index| self.operands.get(index))
            .map(|(_, ty)| ty)
    }

    /// The position of `name` in canonical operand order, by binary search.
    pub(crate) fn operand_index(&self, name: &str) -> Option<usize> {
        self.operands
            .binary_search_by(|(operand, _)| (**operand).cmp(name))
            .ok()
    }

    pub(crate) fn operand_at(&self, index: usize) -> Option<(&str, &ExpressionType)> {
        self.operands.get(index).map(|(name, ty)| (&**name, ty))
    }

    /// This schema's type declarations without its operands: the vocabulary
    /// installed function signatures and bodies resolve against.
    pub(crate) fn declarations_only(&self) -> Self {
        Self {
            declarations: self.declarations.clone(),
            operands: Arc::default(),
        }
    }

    /// Whether both schemas declare exactly the same records, enums, and IDs.
    pub(crate) fn same_declarations(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.declarations, &other.declarations)
            || self.declarations == other.declarations
    }

    /// The widest `Bits` or `Logic4` width `ty` carries anywhere inside it,
    /// record fields included; zero without buses.
    pub(crate) fn widest_bus(&self, ty: &ExpressionType) -> u32 {
        match ty {
            ExpressionType::Bits(width) | ExpressionType::Logic4(width) => *width,
            ExpressionType::Option(inner) | ExpressionType::List(inner) => self.widest_bus(inner),
            ExpressionType::Map(key, value) | ExpressionType::MapEntry(key, value) => {
                self.widest_bus(key).max(self.widest_bus(value))
            }
            ExpressionType::Record(name) => self
                .declarations
                .records
                .get(name.name())
                .map_or(0, |record| record.widest_bus),
            ExpressionType::Bool
            | ExpressionType::Integer(_)
            | ExpressionType::Float32
            | ExpressionType::Float64
            | ExpressionType::Decimal
            | ExpressionType::String
            | ExpressionType::Bytes
            | ExpressionType::Id(_)
            | ExpressionType::Enum(_)
            | ExpressionType::Quantity(_)
            | ExpressionType::Date => 0,
        }
    }

    /// Whether `ty` carries a `Logic4` bus anywhere inside it, record fields
    /// included. Such values have no implied equality.
    pub(crate) fn four_valued(&self, ty: &ExpressionType) -> bool {
        match ty {
            ExpressionType::Logic4(_) => true,
            ExpressionType::Option(inner) | ExpressionType::List(inner) => self.four_valued(inner),
            ExpressionType::Map(key, value) | ExpressionType::MapEntry(key, value) => {
                self.four_valued(key) || self.four_valued(value)
            }
            ExpressionType::Record(name) => self
                .declarations
                .records
                .get(name.name())
                .is_some_and(|record| record.four_valued),
            ExpressionType::Bool
            | ExpressionType::Integer(_)
            | ExpressionType::Float32
            | ExpressionType::Float64
            | ExpressionType::Decimal
            | ExpressionType::String
            | ExpressionType::Bytes
            | ExpressionType::Id(_)
            | ExpressionType::Enum(_)
            | ExpressionType::Quantity(_)
            | ExpressionType::Bits(_)
            | ExpressionType::Date => false,
        }
    }

    /// Declared records, enums, and IDs: the size of the nominal lookup table.
    pub(crate) fn nominal_count(&self) -> usize {
        let declarations = &self.declarations;
        declarations.records.len() + declarations.enums.len() + declarations.ids.len()
    }

    /// How many variants the enum named exactly `name` has: a declared enum,
    /// or the built-in `Rounding`. `None` for any other name or version.
    pub(crate) fn variant_count(&self, name: &ExpressionTypeName) -> Option<usize> {
        if let Some(declaration) = self.declarations.enums.get(name.name()) {
            return (declaration.name() == name).then(|| declaration.variants().len());
        }
        (ExpressionType::Enum(name.clone()) == rounding_type()).then_some(ROUNDING_VARIANTS.len())
    }

    /// The nominal kind declared under `name`, or the built-in `Rounding` enum.
    pub(crate) fn nominal(&self, name: &str) -> Option<ExpressionType> {
        if let Some(record) = self.declarations.records.get(name) {
            return Some(ExpressionType::Record(record.name.clone()));
        }
        if let Some(enumeration) = self.declarations.enums.get(name) {
            return Some(ExpressionType::Enum(enumeration.name.clone()));
        }
        if let Some(id) = self.declarations.ids.get(name) {
            return Some(ExpressionType::Id(id.clone()));
        }
        (name == ROUNDING_NAME).then(rounding_type)
    }

    /// Denies a type that references undeclared nominals, uses an invalid
    /// width or map key, names `MapEntry`, or nests past the depth ceiling.
    pub(crate) fn check_type(&self, ty: &ExpressionType) -> Result<(), Error> {
        self.check_type_at(ty, 0)
    }

    fn check_type_at(&self, ty: &ExpressionType, depth: u32) -> Result<(), Error> {
        let invalid = |reason| Err(Error::new(Detail::InvalidValue(reason)));
        if depth >= TYPE_DEPTH {
            return invalid("type nesting exceeds the depth ceiling");
        }
        match ty {
            ExpressionType::Id(name)
            | ExpressionType::Enum(name)
            | ExpressionType::Record(name) => {
                if self.nominal(name.name()).as_ref() == Some(ty) {
                    Ok(())
                } else {
                    Err(Error::new(Detail::UnknownBinding(name.to_string())))
                }
            }
            ExpressionType::Option(inner) | ExpressionType::List(inner) => {
                self.check_type_at(inner, depth + 1)
            }
            ExpressionType::Map(key, value) => {
                if !key.is_map_key() {
                    return invalid("map keys are String, integer, or nominal ID types");
                }
                self.check_type_at(key, depth + 1)?;
                self.check_type_at(value, depth + 1)
            }
            ExpressionType::MapEntry(..) => invalid("MapEntry is produced only by entries()"),
            ExpressionType::Bits(width) | ExpressionType::Logic4(width) => {
                if (1..=BIT_WIDTH).contains(width) {
                    Ok(())
                } else {
                    invalid("bit widths are 1 through 4096")
                }
            }
            ExpressionType::Bool
            | ExpressionType::Integer(_)
            | ExpressionType::Float32
            | ExpressionType::Float64
            | ExpressionType::Decimal
            | ExpressionType::String
            | ExpressionType::Bytes
            | ExpressionType::Quantity(_)
            | ExpressionType::Date => Ok(()),
        }
    }
}

pub(crate) fn rounding_type() -> ExpressionType {
    ExpressionType::Enum(ExpressionTypeName::builtin(ROUNDING_NAME, 1))
}
