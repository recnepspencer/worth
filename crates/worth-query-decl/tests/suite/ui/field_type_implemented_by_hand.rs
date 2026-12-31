use worth_query_decl::{Error, lowering::TypeFingerprint};
use worth_query_decl::lowering::{FieldShape, FieldType, Value};

pub struct Celsius(pub i64);

impl FieldType for Celsius {
    const SHAPE: FieldShape = <i64 as FieldType>::SHAPE;
    const IDENTITY: TypeFingerprint = <i64 as FieldType>::IDENTITY;

    fn to_value(self) -> Result<Value, Error> {
        Ok(Value::Int(self.0))
    }

    fn from_value(value: &Value) -> Result<Self, Error> {
        <i64 as FieldType>::from_value(value).map(Celsius)
    }
}

fn main() {}
