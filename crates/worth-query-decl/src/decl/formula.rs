//! Formulas over one row: a derived field's declared expression
//! (`#[worth(derived = "balance + credit_limit")]`) and a formula field's
//! stored source. Each reads the row's other required scalar fields by
//! name and, for a row disclosed with an owner, the owner's through the
//! field naming it (`principal * parent.rate`): the co-disclosure class
//! is all a formula may read, so its value, disclosed with the row, never
//! carries what another scope withholds. A formula is admitted against
//! exactly that scope, typed as its field, and disclosed no more widely
//! than the strictest field it reads; it is compiled to read exactly the
//! fields it names, owner fields included, so an edit of any other field
//! never re-evaluates it.

use worth_authz::FieldPolicy;
use worth_expr::{
    AdmittedExpression, CompiledExpression, ExpressionDraft, ExpressionFunctionCatalog,
    ExpressionInputs, ExpressionProfile, ExpressionSchema, ExpressionType, ExpressionTypeName,
    ExpressionValue,
};
use worth_value::{Value, ValueKind};

use super::{operand_type, EntityDecl};
use crate::filter::operand_value;
use crate::FieldDecl;

/// The record type the owner a row is disclosed with is read through.
const OWNER: &str = "Owner";

/// One field a formula reads.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum FormulaRead {
    /// Field `index` of the row itself; of a formula field, its value.
    Own(usize),
    /// Field `index` of the owner the row is disclosed with, reached
    /// through the row's field naming it.
    Owner(usize),
}

/// Why a formula does not admit, and the byte span of its source at fault
/// when one part of it is.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FormulaRefusal {
    span: Option<(u32, u32)>,
    reason: String,
}

impl FormulaRefusal {
    pub(super) fn whole(reason: impl Into<String>) -> Self {
        Self {
            span: None,
            reason: reason.into(),
        }
    }

    /// The `[start, end)` byte span of the source at fault.
    pub fn span(&self) -> Option<(u32, u32)> {
        self.span
    }

    pub fn reason(&self) -> &str {
        &self.reason
    }
}

/// How one operand is bound from the values read: one value, or the
/// owner record's fields in order (indexes into the reads).
#[derive(Clone, Debug)]
enum Binding {
    Value(usize),
    Record(Vec<usize>),
}

/// An admitted formula: compiled, with exactly the fields it reads.
#[derive(Clone, Debug)]
pub struct Formula {
    program: CompiledExpression,
    schema: ExpressionSchema,
    profile: ExpressionProfile,
    slots: Vec<(Box<str>, Binding)>,
    reads: Vec<FormulaRead>,
    kind: ValueKind,
}

/// The owner side of a formula's scope: the row's field naming the owner,
/// the owner's fields, and those of them the record declares.
type OwnerScope<'a> = (&'static str, &'a [FieldDecl], &'a [usize]);

impl Formula {
    /// Admits `source` (a leading `=` aside) as the formula of field
    /// `field` of `entity`, among `entities`: typed as the field's kind,
    /// over the row's scope, not reading the field itself, and disclosed
    /// no more widely than what it reads.
    pub fn admit(
        entities: &[EntityDecl],
        entity: &EntityDecl,
        field: usize,
        source: &str,
    ) -> Result<Self, FormulaRefusal> {
        let fields = entity.field_decls();
        let target = (fields.get(field)).ok_or_else(|| FormulaRefusal::whole("no such field"))?;
        let kind = target.formula().unwrap_or(target.shape().kind());
        let expected = result_type(kind).ok_or_else(|| {
            FormulaRefusal::whole(format!(
                "a formula computes an integer, a decimal or a boolean, not a {kind:?}"
            ))
        })?;
        let body = source
            .trim_start()
            .strip_prefix('=')
            .unwrap_or(source.trim_start());
        let offset = u32::try_from(source.len() - body.len()).unwrap_or(0);
        let owner = match entity.disclosure_owner() {
            Some(class) => {
                let via = fields.get(class.via()).map(FieldDecl::name);
                let decl = entities.iter().find(|e| e.name() == class.owner());
                via.zip(decl.map(EntityDecl::field_decls))
            }
            None => None,
        };
        let all: Vec<usize> = (owner.iter())
            .flat_map(|(_, owned)| owned.iter().enumerate())
            .filter(|(_, owned)| readable(owned).is_some())
            .map(|(index, _)| index)
            .collect();
        let scope = owner.map(|(via, owned)| (via, owned, all.as_slice()));
        let (admitted, _) =
            admit_in(fields, scope, body, &expected).map_err(|e| e.shifted(offset))?;
        let mut used = Vec::new();
        if let Some((via, _)) = owner.filter(|(via, _)| uses(&admitted, via)) {
            let read = admitted.operand_fields(via).ok_or_else(|| {
                FormulaRefusal::whole(format!("a formula reads the owner's fields one by one (`{via}.field`), never the owner whole"))
            })?;
            let read = read.into_iter().filter_map(|i| usize::try_from(i).ok());
            used = read.filter_map(|i| all.get(i).copied()).collect();
        }
        if uses(&admitted, target.name()) {
            return Err(FormulaRefusal::whole(format!(
                "a cycle: the formula of `{}` reads its own value",
                target.name()
            )));
        }
        let policies = (admitted.slots())
            .filter_map(|(name, _)| fields.iter().find(|f| f.name() == name))
            .chain(
                owner
                    .iter()
                    .flat_map(|(_, owned)| used.iter().filter_map(|i| owned.get(*i))),
            )
            .map(|field| field.shape().policy());
        let declared = target.shape().policy();
        match FieldPolicy::fed(policies) {
            Some(fed) if FieldPolicy::fed([fed, declared]) == Some(declared) => {}
            Some(_) => return Err(FormulaRefusal::whole(format!("field policy: `{}` is disclosed more widely than a field its formula reads; declare it as strictly", target.name()))),
            None => return Err(FormulaRefusal::whole("field policy: a secret field, or fields gated differently, never feed a formula")),
        }
        // Compiled over the owner fields it reads alone, so binding the
        // owner reads nothing else.
        let narrowed = owner.filter(|_| !used.is_empty());
        let scope = narrowed.map(|(via, owned)| (via, owned, used.as_slice()));
        let (admitted, schema) =
            admit_in(fields, scope, body, &expected).map_err(|e| e.shifted(offset))?;
        let (mut slots, mut reads) = (Vec::new(), Vec::new());
        for (name, _) in admitted.slots() {
            // The owner operand is named by the row's field naming the owner.
            let own = match narrowed.is_some_and(|(via, _)| via == name) {
                true => None,
                false => fields.iter().position(|f| f.name() == name),
            };
            let binding = match own {
                Some(index) => {
                    reads.push(FormulaRead::Own(index));
                    Binding::Value(reads.len() - 1)
                }
                None => Binding::Record(
                    (used.iter())
                        .map(|index| {
                            reads.push(FormulaRead::Owner(*index));
                            reads.len() - 1
                        })
                        .collect(),
                ),
            };
            slots.push((name.into(), binding));
        }
        Ok(Self {
            program: admitted.compile(),
            schema,
            profile: ExpressionProfile::interactive(),
            slots,
            reads,
            kind,
        })
    }

    /// The fields the formula reads, in the order [`Formula::evaluate`]
    /// takes their values.
    pub fn reads(&self) -> &[FormulaRead] {
        &self.reads
    }

    /// The fields of the row itself the formula reads.
    pub fn own_reads(&self) -> impl Iterator<Item = usize> + '_ {
        self.reads.iter().filter_map(|read| match read {
            FormulaRead::Own(index) => Some(*index),
            FormulaRead::Owner(_) => None,
        })
    }

    /// The formula's value over `values`, one per [`Formula::reads`]; an
    /// absent operand or a failed evaluation is the reason it has none.
    pub fn evaluate(&self, values: &[Option<Value>]) -> Result<Value, String> {
        let operand = |name: &str, at: &usize| {
            let value = values.get(*at).and_then(Option::as_ref);
            let value = value.ok_or_else(|| format!("operand `{name}` is absent"))?;
            operand_value(name, value).map_err(|error| error.to_string())
        };
        let mut inputs = ExpressionInputs::builder(&self.schema);
        for (name, binding) in &self.slots {
            let value = match binding {
                Binding::Value(at) => operand(name, at)?,
                Binding::Record(ats) => ExpressionValue::record(
                    (ats.iter())
                        .map(|at| operand(name, at))
                        .collect::<Result<_, _>>()?,
                ),
            };
            inputs = inputs
                .bind(name, value)
                .map_err(|error| error.to_string())?;
        }
        let result = self.program.evaluate(&inputs.build(), &self.profile);
        let result = result.into_result().map_err(|error| error.to_string())?;
        output(self.kind, &result)
            .ok_or_else(|| format!("the formula's value is not a {:?}", self.kind))
    }
}

impl FormulaRefusal {
    fn shifted(self, offset: u32) -> Self {
        let span = self.span.map(|(start, end)| (start + offset, end + offset));
        Self { span, ..self }
    }
}

impl From<worth_expr::Error> for FormulaRefusal {
    fn from(error: worth_expr::Error) -> Self {
        Self {
            span: error.span().map(|span| (span.start(), span.end())),
            reason: error.to_string(),
        }
    }
}

fn uses(admitted: &AdmittedExpression, name: &str) -> bool {
    admitted.slots().any(|(slot, _)| slot == name)
}

/// The operand type of `field` when a formula may read it: a required
/// scalar the expression language reads, not holding an evolving type; a
/// formula field reads as its value.
fn readable(field: &FieldDecl) -> Option<ExpressionType> {
    let shape = field.shape();
    if shape.is_optional() || field.members().is_some() || field.identity().evolves() {
        return None;
    }
    operand_type(field.formula().unwrap_or(shape.kind()))
}

fn admit_in(
    fields: &[FieldDecl],
    owner: Option<OwnerScope<'_>>,
    source: &str,
    expected: &ExpressionType,
) -> Result<(AdmittedExpression, ExpressionSchema), FormulaRefusal> {
    let schema = admitted_schema(fields, owner).map_err(FormulaRefusal::whole)?;
    let profile = ExpressionProfile::interactive();
    let catalog = ExpressionFunctionCatalog::builder(&schema, profile).build();
    let admitted =
        ExpressionDraft::parse(source)?.admit_as(&schema, &catalog, profile, expected)?;
    Ok((admitted, schema))
}

/// Every readable field of the row as an operand, and the owner as one
/// record operand of the owner fields `owner` declares.
fn admitted_schema(
    fields: &[FieldDecl],
    owner: Option<OwnerScope<'_>>,
) -> Result<ExpressionSchema, String> {
    let mut schema = ExpressionSchema::builder();
    if let Some((via, owned, declared)) = owner {
        let record = (declared.iter())
            .filter_map(|index| owned.get(*index))
            .filter_map(|field| readable(field).map(|ty| (field.name(), ty)));
        let name = ExpressionTypeName::new(OWNER, 1).map_err(|e| e.to_string())?;
        schema = (schema.record(OWNER, 1, record))
            .and_then(|schema| schema.operand(via, ExpressionType::Record(name)))
            .map_err(|e| e.to_string())?;
    }
    for field in fields {
        if let Some(ty) = readable(field) {
            schema = schema
                .operand(field.name(), ty)
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(schema.build())
}

/// The expression type a formula of `kind` computes: an integer, a
/// decimal or a boolean.
fn result_type(kind: ValueKind) -> Option<ExpressionType> {
    let computed = matches!(
        kind,
        ValueKind::Int | ValueKind::UInt | ValueKind::Decimal | ValueKind::Bool
    );
    computed.then(|| operand_type(kind)).flatten()
}

/// `result` as a stored value of `kind`; `None` for a kind no formula
/// computes, or a result not of it.
fn output(kind: ValueKind, result: &ExpressionValue) -> Option<Value> {
    match kind {
        ValueKind::Int => result
            .as_integer()
            .and_then(|v| i64::try_from(v).ok())
            .map(Value::Int),
        ValueKind::UInt => result
            .as_integer()
            .and_then(|v| u64::try_from(v).ok())
            .map(Value::UInt),
        ValueKind::Decimal => result.as_decimal().map(Value::decimal),
        ValueKind::Bool => result.as_bool().map(Value::Bool),
        ValueKind::Float
        | ValueKind::BigInt
        | ValueKind::Text
        | ValueKind::Bytes
        | ValueKind::Date
        | ValueKind::Timestamp
        | ValueKind::Entity
        | ValueKind::Name
        | ValueKind::Blob
        | ValueKind::Secret
        | ValueKind::Stamp => None,
    }
}
