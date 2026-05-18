use std::cell::RefCell;
use std::rc::Rc;

use crate::runtime::array::ArrayValue;
use crate::runtime::object::ObjectRef;
use crate::runtime::record::RecordRef;
use crate::semantic::types::TypeSymbol;

pub fn vb_string(s: impl Into<Rc<str>>) -> Value {
    Value::String(s.into())
}

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Void,
    Integer(i32),
    Long(i64),
    Single(f32),
    Double(f64),
    Date(f64),
    Currency(i64),
    Decimal(f64),
    Boolean(bool),
    String(Rc<str>),
    Array(Rc<RefCell<ArrayValue>>),
    Object(Option<ObjectRef>),
    Record(RecordRef),
    Variant(VariantValue),
}

#[derive(Debug, Clone, PartialEq)]
pub enum VariantValue {
    Empty,
    Null,
    Integer(i32),
    Long(i64),
    Single(f32),
    Double(f64),
    Date(f64),
    Currency(i64),
    Decimal(f64),
    Boolean(bool),
    String(Rc<str>),
    Error(i32),
    Array(Rc<RefCell<ArrayValue>>),
    Object(Option<ObjectRef>),
    Record(RecordRef),
}

impl Value {
    pub fn default_for_type(ty: TypeSymbol) -> Self {
        match ty {
            TypeSymbol::Void => Self::Void,
            TypeSymbol::Any => Self::Void,
            TypeSymbol::Variant => Self::Variant(VariantValue::Empty),
            TypeSymbol::Integer => Self::Integer(0),
            TypeSymbol::Long => Self::Long(0),
            TypeSymbol::Single => Self::Single(0.0),
            TypeSymbol::Double => Self::Double(0.0),
            TypeSymbol::Date => Self::Date(0.0),
            TypeSymbol::Currency => Self::Currency(0),
            TypeSymbol::Decimal => Self::Decimal(0.0),
            TypeSymbol::String => Self::String(Rc::from("")),
            TypeSymbol::Boolean => Self::Boolean(false),
            TypeSymbol::Array => Self::Array(Rc::new(RefCell::new(ArrayValue::unallocated(
                TypeSymbol::Variant,
            )))),
            TypeSymbol::Object => Self::Object(None),
            TypeSymbol::UserDefined => Self::Void,
        }
    }

    pub fn ty(&self) -> TypeSymbol {
        match self {
            Self::Void => TypeSymbol::Void,
            Self::Integer(_) => TypeSymbol::Integer,
            Self::Long(_) => TypeSymbol::Long,
            Self::Single(_) => TypeSymbol::Single,
            Self::Double(_) => TypeSymbol::Double,
            Self::Date(_) => TypeSymbol::Date,
            Self::Currency(_) => TypeSymbol::Currency,
            Self::Decimal(_) => TypeSymbol::Decimal,
            Self::Boolean(_) => TypeSymbol::Boolean,
            Self::String(_) => TypeSymbol::String,
            Self::Array(_) => TypeSymbol::Array,
            Self::Object(_) => TypeSymbol::Object,
            Self::Record(_) => TypeSymbol::UserDefined,
            Self::Variant(_) => TypeSymbol::Variant,
        }
    }

    pub fn is_variant(&self) -> bool {
        matches!(self, Self::Variant(_))
    }

    pub fn into_variant(self) -> VariantValue {
        match self {
            Self::Variant(value) => value,
            Self::Void => VariantValue::Empty,
            Self::Integer(value) => VariantValue::Integer(value),
            Self::Long(value) => VariantValue::Long(value),
            Self::Single(value) => VariantValue::Single(value),
            Self::Double(value) => VariantValue::Double(value),
            Self::Date(value) => VariantValue::Date(value),
            Self::Currency(value) => VariantValue::Currency(value),
            Self::Decimal(value) => VariantValue::Decimal(value),
            Self::Boolean(value) => VariantValue::Boolean(value),
            Self::String(value) => VariantValue::String(value),
            Self::Array(value) => VariantValue::Array(value),
            Self::Object(value) => VariantValue::Object(value),
            Self::Record(value) => VariantValue::Record(value),
        }
    }
}

impl VariantValue {
    pub fn ty(&self) -> TypeSymbol {
        match self {
            Self::Empty => TypeSymbol::Void,
            Self::Null => TypeSymbol::Variant,
            Self::Integer(_) => TypeSymbol::Integer,
            Self::Long(_) => TypeSymbol::Long,
            Self::Single(_) => TypeSymbol::Single,
            Self::Double(_) => TypeSymbol::Double,
            Self::Date(_) => TypeSymbol::Date,
            Self::Currency(_) => TypeSymbol::Currency,
            Self::Decimal(_) => TypeSymbol::Decimal,
            Self::Boolean(_) => TypeSymbol::Boolean,
            Self::String(_) => TypeSymbol::String,
            Self::Error(_) => TypeSymbol::Variant,
            Self::Array(_) => TypeSymbol::Array,
            Self::Object(_) => TypeSymbol::Object,
            Self::Record(_) => TypeSymbol::UserDefined,
        }
    }

    pub fn into_value(self) -> Value {
        match self {
            Self::Empty => Value::Variant(Self::Empty),
            Self::Null => Value::Variant(Self::Null),
            Self::Integer(value) => Value::Integer(value),
            Self::Long(value) => Value::Long(value),
            Self::Single(value) => Value::Single(value),
            Self::Double(value) => Value::Double(value),
            Self::Date(value) => Value::Date(value),
            Self::Currency(value) => Value::Currency(value),
            Self::Decimal(value) => Value::Decimal(value),
            Self::Boolean(value) => Value::Boolean(value),
            Self::String(value) => Value::String(value),
            Self::Error(value) => Value::Variant(Self::Error(value)),
            Self::Array(value) => Value::Array(value),
            Self::Object(value) => Value::Object(value),
            Self::Record(value) => Value::Record(value),
        }
    }

    pub fn into_unwrapped_value(self) -> Value {
        match self {
            Self::Empty => Value::Void,
            Self::Null => Value::Variant(Self::Null),
            Self::Integer(value) => Value::Integer(value),
            Self::Long(value) => Value::Long(value),
            Self::Single(value) => Value::Single(value),
            Self::Double(value) => Value::Double(value),
            Self::Date(value) => Value::Date(value),
            Self::Currency(value) => Value::Currency(value),
            Self::Decimal(value) => Value::Decimal(value),
            Self::Boolean(value) => Value::Boolean(value),
            Self::String(value) => Value::String(value),
            Self::Error(value) => Value::Variant(Self::Error(value)),
            Self::Array(value) => Value::Array(value),
            Self::Object(value) => Value::Object(value),
            Self::Record(value) => Value::Record(value),
        }
    }
}
