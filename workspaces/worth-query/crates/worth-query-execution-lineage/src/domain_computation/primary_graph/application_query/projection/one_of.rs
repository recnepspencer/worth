//! A one-of slot decodes its active case as one whole record.
use super::disclosed::WorthQueryApplicationDisclosed;
use super::{
    projection_denial, WorthQueryApplicationProjectedField, WorthQueryApplicationProjectionDenial,
    WorthQueryApplicationProjectionDenialKind as Kind, WorthQueryApplicationProjectionRow,
};
use crate::domain_computation::primary_graph::fragment_view::FragmentDenial;
use std::collections::BTreeMap;
use worth_foundational::facade::AspectValue;
use worth_query_declaration::facade::application_query::{
    ApplicationQueryMarkerIdentity, ApplicationQueryOneOfRef, OptionalOneOf, RequiredOneOf,
};
use worth_query_declaration::facade::application_schema::fragment::{
    BindingSet, CaseRows, DeclaredOneOf, Fragment, OneOf,
};
use worth_query_declaration::facade::application_schema::ValueDecodeAdmission;
use worth_query_declaration::facade::portable_identity::WorthQueryPortableType;

type Bindings<G> = <<G as DeclaredOneOf>::Fragment as Fragment>::Bindings;

impl<'row, Schema, Query> WorthQueryApplicationProjectionRow<'row, Schema, Query> {
    /// The active case of a group that always has exactly one.
    pub fn one_of<Slot, G>(
        &self,
        selector: ApplicationQueryOneOfRef<Query, Slot, Schema, G, RequiredOneOf>,
    ) -> Result<G::Row, FragmentDenial>
    where
        G: DeclaredOneOf,
        G::Cases: CaseRows<Bindings<G>, <G as OneOf>::Row>,
        Bindings<G>: for<'work> BindingSet<Work<'work> = ValueDecodeAdmission<'work>>,
        Query: ApplicationQueryMarkerIdentity<Schema>,
        Slot: WorthQueryPortableType,
    {
        self.active_case(selector)?
            .ok_or_else(|| corrupt::<G>(selector.entity(), Vec::new()))
    }

    /// The active case of a group that may have none. More than one case is
    /// corrupt here too.
    pub fn optional_one_of<Slot, G>(
        &self,
        selector: ApplicationQueryOneOfRef<Query, Slot, Schema, G, OptionalOneOf>,
    ) -> Result<Option<G::Row>, FragmentDenial>
    where
        G: DeclaredOneOf,
        G::Cases: CaseRows<Bindings<G>, <G as OneOf>::Row>,
        Bindings<G>: for<'work> BindingSet<Work<'work> = ValueDecodeAdmission<'work>>,
        Query: ApplicationQueryMarkerIdentity<Schema>,
        Slot: WorthQueryPortableType,
    {
        self.active_case(selector)
    }

    fn active_case<Slot, G, Presence>(
        &self,
        selector: ApplicationQueryOneOfRef<Query, Slot, Schema, G, Presence>,
    ) -> Result<Option<G::Row>, FragmentDenial>
    where
        G: DeclaredOneOf,
        G::Cases: CaseRows<Bindings<G>, <G as OneOf>::Row>,
        Bindings<G>: for<'work> BindingSet<Work<'work> = ValueDecodeAdmission<'work>>,
        Query: ApplicationQueryMarkerIdentity<Schema>,
        Slot: WorthQueryPortableType,
    {
        // A withheld column hides whether its case is active, so any omission
        // withholds the whole value instead of reading as another case.
        if !self.governance.is_public() {
            for column in selector.columns(None)? {
                self.require_disclosed(&selector.column_key(&column), selector.output_name())?;
            }
        }
        let prefix = selector.slot_prefix();
        let present: Vec<_> = self.node.fields_under(&prefix).collect();
        let Some(aspect) = present
            .first()
            .map(|projected| projected_aspect(projected))
            .transpose()?
        else {
            return Ok(None);
        };
        let columns = selector.columns(Some(aspect))?;
        let mut raw = BTreeMap::<String, AspectValue>::new();
        let mut siblings = Vec::new();
        for projected in present {
            let stored = projected_aspect(projected)?;
            if stored != aspect {
                siblings.push(stored);
                continue;
            }
            let column = columns
                .iter()
                .find(|column| {
                    &selector.column_key(column) == projected.slot_key_identity().as_ref()
                })
                .ok_or_else(|| contract_mismatch(projected))?;
            if !column.is_case_marker() {
                raw.insert(column.field().to_owned(), projected.value().clone());
            }
        }
        let case = columns
            .first()
            .map(|column| column.case())
            .ok_or_else(|| denied(Kind::FieldContractMismatch, selector.output_name()))?;
        if !siblings.is_empty() {
            siblings.sort_unstable();
            siblings.dedup();
            let mut present = vec![case.to_owned()];
            for sibling in siblings {
                let columns = selector.columns(Some(sibling))?;
                present.extend(columns.first().map(|column| column.case().to_owned()));
            }
            return Err(corrupt::<G>(selector.entity(), present));
        }
        let stop = |cause| FragmentDenial::DecodeControl {
            path: selector.output_name().to_owned(),
            cause,
        };
        self.decode
            .with_record_admission(|work| {
                self.decode.with_record_admission(|admission| {
                    G::Cases::decode(case, &raw, "", work, admission)
                })
            })
            .map_err(stop)?
            .map_err(stop)?
            .map(Some)
            .map_err(FragmentDenial::from)
    }

    fn require_disclosed(
        &self,
        slot: &worth_query_declaration::facade::application_query::ApplicationQueryResultSlotKey,
        output: &str,
    ) -> Result<(), FragmentDenial> {
        if let Some(omission) = self.omission(slot) {
            return WorthQueryApplicationDisclosed::Omitted(omission)
                .into_required(Kind::FieldOmitted)
                .map_err(FragmentDenial::Projection);
        }
        if self.governance.is_disclosed(slot) {
            Ok(())
        } else {
            Err(denied(Kind::FieldContractMismatch, output))
        }
    }
}

/// Heap bytes of a projected one-of value: those of its active case's stored
/// values. A value its own codec refuses charges the whole window.
pub fn one_of_heap_bytes<G>(value: &G::Row) -> usize
where
    G: DeclaredOneOf,
    G::Row: worth_query_declaration::facade::application_schema::fragment::WorthQueryOneOfValue<
        G::Fragment,
        G::Entity,
    >,
{
    use worth_query_declaration::facade::application_schema::fragment as declared;
    struct HeapBytes;
    impl<F: Fragment> declared::OneOfCaseVisitor<F> for HeapBytes {
        type Output = usize;
        fn case<A: declared::Aspect>(self, row: &A::Row) -> usize
        where
            F::Bindings: declared::Record<A::Row>,
        {
            use declared::Shape;
            <F::Bindings as declared::Record<A::Row>>::record()
                .encode(row, "")
                .map_or(usize::MAX, |values| {
                    values.values().fold(0, |bytes, value| {
                        bytes.saturating_add(value.owned_allocation_capacity_bytes())
                    })
                })
        }
    }
    declared::WorthQueryOneOfValue::<G::Fragment, G::Entity>::visit_case(value, HeapBytes)
}

fn projected_aspect(
    projected: &WorthQueryApplicationProjectedField,
) -> Result<&str, FragmentDenial> {
    projected
        .slot_key_identity()
        .field_aspect()
        .ok_or_else(|| contract_mismatch(projected))
}

fn contract_mismatch(projected: &WorthQueryApplicationProjectedField) -> FragmentDenial {
    denied(Kind::FieldContractMismatch, projected.result_path())
}

fn denied(kind: Kind, subject: &str) -> FragmentDenial {
    FragmentDenial::Projection(projection_denial(kind, subject))
}

fn corrupt<G: DeclaredOneOf>(entity: &'static str, present: Vec<String>) -> FragmentDenial {
    FragmentDenial::CorruptOneOf {
        entity,
        group: G::NAME,
        present,
    }
}

impl FragmentDenial {
    /// The refusal of a projection that reads a one-of slot. It keeps the
    /// refusing owner's cause where the result vocabulary carries it; an
    /// undecodable case is a type mismatch of its slot.
    ///
    /// A method rather than `From`, so `?` on a projection denial still infers
    /// its error type.
    pub fn into_projection(self) -> WorthQueryApplicationProjectionDenial {
        match self {
            Self::Projection(denial) => denial,
            Self::CorruptOneOf { group, .. } => projection_denial(Kind::CorruptOneOf, group),
            Self::DecodeControl { path, cause } => {
                projection_denial(Kind::ValueDecode(cause), path)
            }
            Self::Record(refusal) => projection_denial(Kind::FieldTypeMismatch, refusal.path()),
            _ => projection_denial(Kind::FieldContractMismatch, "one-of"),
        }
    }
}
