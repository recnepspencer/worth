//! Field composition pairs getters and checked constructor arguments.

use super::super::ApplicationValue;
use super::record::{Accessor, BindingSet, Column, Construct, DecodeContext, Fields};
use super::{ColumnPosture, RecordRefusal, RecordRefusalKind, ValueColumns};
use std::collections::BTreeMap;
use std::marker::PhantomData;

#[doc(hidden)]
pub trait Columns<Row, Set: BindingSet, Kinds> {
    type Values;
    fn bindings(&self, output: &mut Vec<super::RecordBinding>);
    fn columns(&self, prefix: &str, output: &mut Vec<Column>) -> Result<(), RecordRefusal>;
    fn encode(
        &self,
        row: &Row,
        prefix: &str,
        output: &mut BTreeMap<String, ApplicationValue>,
    ) -> Result<(), RecordRefusal>;
    fn decode(
        &self,
        values: &BTreeMap<String, ApplicationValue>,
        prefix: &str,
        work: &mut Set::Work<'_>,
        admission: &mut DecodeContext<'_, '_>,
    ) -> Result<Self::Values, RecordRefusal>;
}

impl<Row, Set: BindingSet> Columns<Row, Set, ()> for () {
    type Values = ();

    fn bindings(&self, _: &mut Vec<super::RecordBinding>) {}

    fn columns(&self, _: &str, _: &mut Vec<Column>) -> Result<(), RecordRefusal> {
        Ok(())
    }

    fn encode(
        &self,
        _: &Row,
        _: &str,
        _: &mut BTreeMap<String, ApplicationValue>,
    ) -> Result<(), RecordRefusal> {
        Ok(())
    }

    fn decode(
        &self,
        _: &BTreeMap<String, ApplicationValue>,
        _: &str,
        _: &mut Set::Work<'_>,
        _: &mut DecodeContext<'_, '_>,
    ) -> Result<(), RecordRefusal> {
        Ok(())
    }
}

impl<Row, Set, Constructor, Error> Construct<Row, (), Set> for Constructor
where
    Set: BindingSet,
    Constructor: for<'work> Fn(&mut Set::Work<'work>) -> Result<Row, Error>,
    Error: std::error::Error + Send + Sync + 'static,
{
    fn construct(
        &self,
        (): (),
        work: &mut Set::Work<'_>,
    ) -> Result<Row, Box<dyn std::error::Error + Send + Sync>> {
        self(work).map_err(|cause| Box::new(cause) as _)
    }
}

fn path(prefix: &str, name: &str) -> Result<String, RecordRefusal> {
    let path = if prefix.is_empty() {
        name.to_owned()
    } else {
        format!("{prefix}.{name}")
    };
    if name == super::record_presence::COLUMN
        || !worth_foundational_identities::facade::is_valid_simple_identifier(name)
        || name.contains(['[', ']'])
    {
        return Err(RecordRefusal::new(
            &path,
            RecordRefusalKind::InvalidFieldName,
        ));
    }
    Ok(path)
}

macro_rules! columns {
    ($($v:ident $get:ident $kind:ident $index:tt),+) => {
        impl<Row, Set, $($v, $get, $kind),+> Columns<Row, Set, ($($kind,)+)> for ($(Accessor<$v, $get>,)+)
        where $(Set: ValueColumns<$v, $kind>, $get: Fn(&Row) -> $v,)+ {
            type Values = ($($v,)+);
            fn bindings(&self, output: &mut Vec<super::RecordBinding>) {
                $(<Set as ValueColumns<$v, $kind>>::bindings(output);)+
            }
            fn columns(&self, prefix: &str, output: &mut Vec<Column>) -> Result<(), RecordRefusal> {
                $(declare_accessor::<Set, $v, $kind>(&self.$index, prefix, output)?;)+
                Ok(())
            }
            fn encode(&self, row: &Row, prefix: &str, output: &mut BTreeMap<String, ApplicationValue>) -> Result<(), RecordRefusal> {
                $(<Set as ValueColumns<$v, $kind>>::encode(&(self.$index.get)(row), &path(prefix, self.$index.name)?, output)?;)+
                Ok(())
            }
            fn decode(&self, values: &BTreeMap<String, ApplicationValue>, prefix: &str, work: &mut Set::Work<'_>, admission: &mut DecodeContext<'_, '_>) -> Result<Self::Values, RecordRefusal> {
                Ok(($(<Set as ValueColumns<$v, $kind>>::decode(values, &path(prefix, self.$index.name)?, work, admission)?,)+))
            }
        }
        impl<Row, Constructor, Error, Set: BindingSet, $($v),+> Construct<Row, ($($v,)+), Set> for Constructor
        where Constructor: for<'work> Fn($($v,)+ &mut Set::Work<'work>) -> Result<Row, Error>, Error: std::error::Error + Send + Sync + 'static {
            fn construct(&self, values: ($($v,)+), work: &mut Set::Work<'_>) -> Result<Row, Box<dyn std::error::Error + Send + Sync>> {
                self($(values.$index,)+ work).map_err(|cause| Box::new(cause) as _)
            }
        }
    };
}

macro_rules! append {
    ($($v:ident $get:ident $kind:ident $index:tt),+) => {
        impl<Row, Set, $($v, $get, $kind),+> Fields<Row, Set, ($(Accessor<$v, $get>,)+), ($($kind,)+)> {
            pub fn and<Next, NextKind>(self, name: &'static str, get: impl Fn(&Row) -> Next) -> Fields<Row, Set, ($(Accessor<$v, $get>,)+ Accessor<Next, impl Fn(&Row) -> Next>), ($($kind,)+ NextKind)>
            where Set: ValueColumns<Next, NextKind> {
                Fields { fields: ($(self.fields.$index,)+ Accessor { name, get, secret: None, posture: None, equality_queryable: false, unique: false, marker: PhantomData }), marker: PhantomData }
            }
        }
    };
}

macro_rules! field_posture {
    ($last:tt, $last_value:ident; $($v:ident $get:ident $kind:ident),+) => {
        impl<Row, Set, $($v, $get, $kind),+> Fields<Row, Set, ($(Accessor<$v, $get>,)+), ($($kind,)+)> {
            pub fn read_only(self) -> Self { self.posture(ColumnPosture::ReadOnly) }
            pub fn posture(mut self, posture: ColumnPosture) -> Self { self.fields.$last.posture = Some(posture); self }
            pub fn unique(mut self) -> Self { self.fields.$last.unique = true; self }
            /// Declares equality-index posture for the most recently added scalar or scalar array.
            #[inline(always)]
            pub fn equality_queryable(mut self, queryable: bool) -> Self { self.fields.$last.equality_queryable = queryable; self }
            #[doc(hidden)]
            pub fn secret(mut self, declaration: super::SecretFieldDeclaration) -> Self
            where
                $last_value: super::SecretFieldProjection,
            {
                self.fields.$last.secret = Some(declaration);
                self
            }
        }
    };
}
// Flat constructors accept up to sixteen arguments. Then composes groups recursively.
macro_rules! arities {
    (@prefix [$($v:ident $get:ident $kind:ident $index:tt,)*] $next:ident $next_get:ident $next_kind:ident $next_index:tt, $($tail:tt)+) => {
        columns!($($v $get $kind $index,)* $next $next_get $next_kind $next_index);
        append!($($v $get $kind $index,)* $next $next_get $next_kind $next_index);
        field_posture!($next_index, $next; $($v $get $kind,)* $next $next_get $next_kind);
        arities!(@prefix [$($v $get $kind $index,)* $next $next_get $next_kind $next_index,] $($tail)+);
    };
    (@prefix [$($v:ident $get:ident $kind:ident $index:tt,)*] $last:ident $last_get:ident $last_kind:ident $last_index:tt) => {
        columns!($($v $get $kind $index,)* $last $last_get $last_kind $last_index);
        field_posture!($last_index, $last; $($v $get $kind,)* $last $last_get $last_kind);
    };
}
arities!(@prefix [] A GA KA 0, B GB KB 1, C GC KC 2, D GD KD 3, E GE KE 4, F GF KF 5, G GG KG 6, H GH KH 7, I GI KI 8, J GJ KJ 9, K GK KK 10, L GL KL 11, M GM KM 12, N GN KN 13, O GO KO 14, P GP KP 15);

fn declare_accessor<Set, Value, Kind>(
    accessor: &Accessor<Value, impl Sized>,
    prefix: &str,
    output: &mut Vec<Column>,
) -> Result<(), RecordRefusal>
where
    Set: ValueColumns<Value, Kind>,
{
    let path = path(prefix, accessor.name)?;
    let first = output.len();
    Set::columns(&path, accessor.equality_queryable, output)?;
    if let Some(secret) = accessor.secret {
        let [column] = &mut output[first..] else {
            return Err(RecordRefusal::new(
                &path,
                RecordRefusalKind::InvalidSecretColumn,
            ));
        };
        column.secret = Some(secret);
    }
    if accessor.unique && (output.len() - first != 1 || output[first].within_optional_record) {
        return Err(RecordRefusal::new(
            &path,
            RecordRefusalKind::UniqueNeedsScalar,
        ));
    }
    for column in &mut output[first..] {
        if let Some(posture) = accessor.posture {
            column.posture = posture;
        }
        column.unique |= accessor.unique;
    }
    Ok(())
}

/// Composes two field lists. The constructor receives the same nested shape
/// of decoded values, with each original field group represented by its tuple.
pub struct Then<Head, Tail>(pub Head, pub Tail);

impl<Row, Set, Head, HeadKinds> Fields<Row, Set, Head, HeadKinds> {
    pub fn then<Tail, TailKinds>(
        self,
        tail: Fields<Row, Set, Tail, TailKinds>,
    ) -> Fields<Row, Set, Then<Head, Tail>, Then<HeadKinds, TailKinds>> {
        Fields {
            fields: Then(self.fields, tail.fields),
            marker: PhantomData,
        }
    }
}

impl<Row, Set, Head, Tail, HeadKinds, TailKinds> Columns<Row, Set, Then<HeadKinds, TailKinds>>
    for Then<Head, Tail>
where
    Set: BindingSet,
    Head: Columns<Row, Set, HeadKinds>,
    Tail: Columns<Row, Set, TailKinds>,
{
    type Values = Then<Head::Values, Tail::Values>;

    fn bindings(&self, output: &mut Vec<super::RecordBinding>) {
        self.0.bindings(output);
        self.1.bindings(output);
    }

    fn columns(&self, prefix: &str, output: &mut Vec<Column>) -> Result<(), RecordRefusal> {
        self.0.columns(prefix, output)?;
        self.1.columns(prefix, output)
    }

    fn encode(
        &self,
        row: &Row,
        prefix: &str,
        output: &mut BTreeMap<String, ApplicationValue>,
    ) -> Result<(), RecordRefusal> {
        self.0.encode(row, prefix, output)?;
        self.1.encode(row, prefix, output)
    }

    fn decode(
        &self,
        values: &BTreeMap<String, ApplicationValue>,
        prefix: &str,
        work: &mut Set::Work<'_>,
        admission: &mut DecodeContext<'_, '_>,
    ) -> Result<Self::Values, RecordRefusal> {
        Ok(Then(
            self.0.decode(values, prefix, work, admission)?,
            self.1.decode(values, prefix, work, admission)?,
        ))
    }
}

impl<Row, Set, Head, Tail, Constructor, Error> Construct<Row, Then<Head, Tail>, Set> for Constructor
where
    Set: BindingSet,
    Constructor: for<'work> Fn(Then<Head, Tail>, &mut Set::Work<'work>) -> Result<Row, Error>,
    Error: std::error::Error + Send + Sync + 'static,
{
    fn construct(
        &self,
        values: Then<Head, Tail>,
        work: &mut Set::Work<'_>,
    ) -> Result<Row, Box<dyn std::error::Error + Send + Sync>> {
        self(values, work).map_err(|cause| Box::new(cause) as _)
    }
}
