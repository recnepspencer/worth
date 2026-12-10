//! Canonical program identity: SHA-256 over a domain-separated canonical
//! byte encoding of admitted meaning.
//!
//! The encoding records meaning only: operation and type tags, exact
//! literals, slot bindings, the unit catalog version, referenced nominal
//! declarations, and the function closure by digest. Spans, binder names and
//! formatting never enter it, so equivalent source shares one identity.

use std::collections::BTreeMap;
use std::fmt;

use sha2::{Digest, Sha256};

use crate::error::{Detail, Error, ExpressionResult, Resource};
use crate::profile::ExpressionProfile;
use crate::program::{ExpressionProgram, Literal, Op};
use crate::syntax::{BinaryOp, ComprehensionKind, UnaryOp};
use crate::types::UNIT_CATALOG_VERSION;
use crate::types::{
    ExpressionSchema, ExpressionType, ExpressionTypeName, ROUNDING_NAME, ROUNDING_VARIANTS,
};
use crate::width::usize_to_u64;

const DOMAIN: &[u8] = b"worth.expr.program.v1\0";

/// The SHA-256 digest of an admitted program's canonical encoding.
///
/// Equal meaning has equal identity whatever its spelling; any change to
/// meaning, a referenced declaration or a called function changes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ExpressionProgramIdentity {
    digest: [u8; 32],
}

impl ExpressionProgramIdentity {
    pub const fn digest(&self) -> &[u8; 32] {
        &self.digest
    }
}

impl fmt::Display for ExpressionProgramIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.digest
            .iter()
            .try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

/// The facts identity covers beyond the program nodes.
pub(crate) struct IdentityInputs<'a> {
    pub(crate) program: &'a ExpressionProgram,
    /// Slot bindings in slot order. Operand names are semantic; function
    /// parameter names are binders and pass `None`.
    pub(crate) slots: Vec<(Option<&'a str>, &'a ExpressionType)>,
    /// Direct callees in canonical closure order.
    pub(crate) closure: Vec<CalleeIdentity<'a>>,
    pub(crate) schema: &'a ExpressionSchema,
    pub(crate) profile: &'a ExpressionProfile,
}

/// What identity covers of one called function: its versioned name and
/// body digest. Field order is canonical closure order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct CalleeIdentity<'a> {
    pub(crate) name: &'a str,
    pub(crate) version: u32,
    pub(crate) digest: &'a [u8; 32],
}

pub(crate) fn derive_identity(
    inputs: IdentityInputs<'_>,
) -> ExpressionResult<ExpressionProgramIdentity> {
    let bytes = canonical_bytes(&inputs)?;
    let limit = inputs.profile.limit(Resource::CanonicalBytes);
    if usize_to_u64(bytes.len()) > limit {
        return Err(Error::resource(Resource::CanonicalBytes, limit));
    }
    Ok(ExpressionProgramIdentity {
        digest: Sha256::digest(&bytes).into(),
    })
}

/// Length-prefixed little-endian fields, so no two encodings share a prefix
/// ambiguity.
struct Canon(Vec<u8>);

impl Canon {
    fn count(&mut self, value: usize) {
        self.word(usize_to_u64(value));
    }

    fn word(&mut self, value: u64) {
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    fn text(&mut self, value: &str) {
        self.bytes(value.as_bytes());
    }

    fn bytes(&mut self, value: &[u8]) {
        self.count(value.len());
        self.0.extend_from_slice(value);
    }

    fn ty(&mut self, ty: &ExpressionType) {
        self.text(&ty.to_string());
    }
}

fn canonical_bytes(inputs: &IdentityInputs<'_>) -> ExpressionResult<Vec<u8>> {
    let mut out = Canon(DOMAIN.to_vec());
    out.text(UNIT_CATALOG_VERSION);
    out.ty(inputs.program.result_type());
    out.count(inputs.slots.len());
    for (name, ty) in &inputs.slots {
        out.ty(ty);
        out.text(name.unwrap_or(""));
    }
    let types = inputs
        .program
        .nodes()
        .iter()
        .map(|node| &node.ty)
        .chain(inputs.slots.iter().map(|(_, ty)| *ty));
    let declarations = referenced_declarations(inputs.schema, types)?;
    out.count(declarations.len());
    for (name, declaration) in declarations {
        out.text(&name);
        out.text(&declaration);
    }
    out.count(inputs.closure.len());
    for callee in &inputs.closure {
        out.text(callee.name);
        out.word(u64::from(callee.version));
        out.bytes(callee.digest);
    }
    out.count(inputs.program.nodes().len());
    for node in inputs.program.nodes() {
        out.text(&op_tag(&node.op));
        out.ty(&node.ty);
        out.count(node.children.len());
        if let Op::Literal(literal) = &node.op {
            literal_bytes(&mut out, literal);
        }
    }
    Ok(out.0)
}

fn op_tag(op: &Op) -> String {
    match op {
        Op::Literal(_) => "literal".to_string(),
        Op::Operand(slot) => format!("operand:{slot}"),
        Op::Local(index) => format!("local:{index}"),
        Op::Field(index) => format!("field:{index}"),
        Op::Unary(UnaryOp::Not) => "unary:not".to_string(),
        Op::Unary(UnaryOp::Negate) => "unary:negate".to_string(),
        Op::Binary(op) => format!("binary:{}", binary_tag(*op)),
        Op::Conditional => "conditional".to_string(),
        Op::Let => "let".to_string(),
        Op::Comprehension(kind) => format!(
            "comprehension:{}",
            match kind {
                ComprehensionKind::Map => "map",
                ComprehensionKind::Filter => "filter",
                ComprehensionKind::All => "all",
                ComprehensionKind::Any => "any",
            }
        ),
        Op::Builtin(builtin) => format!("builtin:{}", builtin.tag()),
        Op::Call(index) => format!("call:{index}"),
        Op::List => "list".to_string(),
        Op::Map => "map".to_string(),
        Op::Record => "record".to_string(),
    }
}

fn binary_tag(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::Multiply => "multiply",
        BinaryOp::Divide => "divide",
        BinaryOp::Remainder => "remainder",
        BinaryOp::Add => "add",
        BinaryOp::Subtract => "subtract",
        BinaryOp::Less => "less",
        BinaryOp::LessEqual => "less_equal",
        BinaryOp::Greater => "greater",
        BinaryOp::GreaterEqual => "greater_equal",
        BinaryOp::Equal => "equal",
        BinaryOp::NotEqual => "not_equal",
        BinaryOp::And => "and",
        BinaryOp::Or => "or",
        BinaryOp::Coalesce => "coalesce",
    }
}

/// The exact value of a literal; its node type disambiguates encodings.
fn literal_bytes(out: &mut Canon, literal: &Literal) {
    let limbs = |out: &mut Canon, limbs: &[u64]| {
        out.count(limbs.len());
        limbs
            .iter()
            .for_each(|limb| out.0.extend_from_slice(&limb.to_le_bytes()));
    };
    match literal {
        Literal::Bool(value) => out.0.push(u8::from(*value)),
        Literal::Integer(value) => out.0.extend_from_slice(&value.to_le_bytes()),
        Literal::Float32(bits) => out.0.extend_from_slice(&bits.to_le_bytes()),
        Literal::Float64(bits) | Literal::Quantity(bits) => {
            out.0.extend_from_slice(&bits.to_le_bytes());
        }
        Literal::Decimal(decimal) => {
            out.0
                .extend_from_slice(&decimal.coefficient().to_le_bytes());
            out.0.push(decimal.scale());
        }
        Literal::String(value) => out.text(value),
        Literal::Bytes(bytes) => out.bytes(bytes),
        Literal::Enum(variant) => out.0.extend_from_slice(&variant.to_le_bytes()),
        Literal::Bits(planes) => limbs(out, planes),
        Literal::Logic4 { value, unknown } => {
            limbs(out, value);
            limbs(out, unknown);
        }
        Literal::None => {}
    }
}

/// Every nominal declaration the types reach, record fields included, keyed
/// by versioned name.
///
/// Records reference only earlier records, so the walk terminates; the map
/// also keeps each declaration to one entry. Admitted types resolve in their
/// schema, so a nominal type without a declaration is an unknown binding.
fn referenced_declarations<'a>(
    schema: &ExpressionSchema,
    types: impl Iterator<Item = &'a ExpressionType>,
) -> ExpressionResult<BTreeMap<String, String>> {
    let mut declarations = BTreeMap::new();
    let mut pending: Vec<&ExpressionType> = types.collect();
    while let Some(ty) = pending.pop() {
        match ty {
            ExpressionType::Option(inner) | ExpressionType::List(inner) => pending.push(inner),
            ExpressionType::Map(key, value) | ExpressionType::MapEntry(key, value) => {
                pending.extend([&**key, &**value]);
            }
            ExpressionType::Id(name) => {
                declarations
                    .entry(name.to_string())
                    .or_insert_with(|| format!("id {name}"));
            }
            ExpressionType::Enum(name) | ExpressionType::Record(name)
                if declarations.contains_key(&name.to_string()) => {}
            ExpressionType::Enum(name) => {
                let variants: Vec<&str> = match schema.enumeration(name.name()) {
                    Some(declaration) => declaration.variants().collect(),
                    None if name.name() == ROUNDING_NAME => ROUNDING_VARIANTS.to_vec(),
                    None => return Err(unknown_declaration(name)),
                };
                let declaration = format!("enum {name} {{{}}}", variants.join(", "));
                declarations.insert(name.to_string(), declaration);
            }
            ExpressionType::Record(name) => {
                let record = schema
                    .record(name.name())
                    .ok_or_else(|| unknown_declaration(name))?;
                let fields: Vec<String> = record
                    .fields()
                    .map(|(field, field_type)| {
                        pending.push(field_type);
                        format!("{field}: {field_type}")
                    })
                    .collect();
                let declaration = format!("record {name} {{{}}}", fields.join(", "));
                declarations.insert(name.to_string(), declaration);
            }
            ExpressionType::Bool
            | ExpressionType::Integer(_)
            | ExpressionType::Float32
            | ExpressionType::Float64
            | ExpressionType::Decimal
            | ExpressionType::String
            | ExpressionType::Bytes
            | ExpressionType::Quantity(_)
            | ExpressionType::Bits(_)
            | ExpressionType::Logic4(_)
            | ExpressionType::Date => {}
        }
    }
    Ok(declarations)
}

fn unknown_declaration(name: &ExpressionTypeName) -> Error {
    Error::new(Detail::UnknownBinding(name.to_string()))
}
