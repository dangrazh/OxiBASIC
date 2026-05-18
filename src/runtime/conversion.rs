use crate::runtime::array::{ArrayState, ArrayValue};
use crate::runtime::com_adapter_contract::{ComInvocationKind, value_from_automation};
use crate::runtime::date::{format_date_serial, parse_date_serial};
use crate::runtime::value::{Value, VariantValue};
use crate::semantic::types::TypeSymbol;
use crate::vm::VmError;

const VB_INTEGER_MIN: i32 = i16::MIN as i32;
const VB_INTEGER_MAX: i32 = i16::MAX as i32;
const VB_LONG_MIN: i64 = i32::MIN as i64;
const VB_LONG_MAX: i64 = i32::MAX as i64;
const CURRENCY_SCALE: f64 = 10_000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NumericKind {
    Integer,
    Long,
    Single,
    Double,
    Currency,
    Decimal,
}

impl NumericKind {
    pub fn type_symbol(self) -> TypeSymbol {
        match self {
            Self::Integer => TypeSymbol::Integer,
            Self::Long => TypeSymbol::Long,
            Self::Single => TypeSymbol::Single,
            Self::Double => TypeSymbol::Double,
            Self::Currency => TypeSymbol::Currency,
            Self::Decimal => TypeSymbol::Decimal,
        }
    }
}

pub fn convert_value(value: Value, target: TypeSymbol) -> Result<Value, VmError> {
    if value.ty() == target {
        return Ok(value);
    }

    match target {
        TypeSymbol::Void => Ok(Value::Void),
        TypeSymbol::Any => Ok(value),
        TypeSymbol::Variant => Ok(Value::Variant(wrap_variant(value))),
        TypeSymbol::Integer => Ok(Value::Integer(to_i32(value)?)),
        TypeSymbol::Long => Ok(Value::Long(to_i64(value)?)),
        TypeSymbol::Single => Ok(Value::Single(to_f32(value)?)),
        TypeSymbol::Double => Ok(Value::Double(to_f64(value)?)),
        TypeSymbol::Date => Ok(Value::Date(to_date(value)?)),
        TypeSymbol::Currency => Ok(Value::Currency(to_currency(value)?)),
        TypeSymbol::Decimal => Ok(Value::Decimal(to_decimal(value)?)),
        TypeSymbol::Boolean => Ok(Value::Boolean(to_bool(value)?)),
        TypeSymbol::String => Ok(Value::String(to_string_value(value)?.into())),
        TypeSymbol::Object => match value {
            Value::Object(object) => Ok(Value::Object(object)),
            Value::Variant(VariantValue::Object(object)) => Ok(Value::Object(object)),
            other => Err(VmError::conversion(&format!("{:?}", other.ty()), "Object")),
        },
        TypeSymbol::UserDefined => match value {
            Value::Record(record) => Ok(Value::Record(record)),
            Value::Variant(VariantValue::Record(record)) => Ok(Value::Record(record)),
            other => Err(VmError::conversion(
                &format!("{:?}", other.ty()),
                "UserDefined",
            )),
        },
        TypeSymbol::Array => match value {
            Value::Array(array) => Ok(Value::Array(array)),
            Value::Variant(VariantValue::Array(array)) => Ok(Value::Array(array)),
            Value::String(text) => Ok(string_to_byte_array(&text)),
            Value::Variant(VariantValue::String(text)) => Ok(string_to_byte_array(&text)),
            other => Err(VmError::conversion(&format!("{:?}", other.ty()), "Array")),
        },
    }
}

pub fn truthy(value: &Value) -> Result<bool, VmError> {
    to_bool(value.clone())
}

pub fn wrap_variant(value: Value) -> VariantValue {
    value.into_variant()
}

pub fn unwrap_variant(value: Value) -> Value {
    match value {
        Value::Variant(variant) => variant.into_unwrapped_value(),
        other => other,
    }
}

pub fn numeric_kind_of(value: &Value) -> Option<NumericKind> {
    match value {
        Value::Integer(_) => Some(NumericKind::Integer),
        Value::Long(_) => Some(NumericKind::Long),
        Value::Single(_) => Some(NumericKind::Single),
        Value::Double(_) => Some(NumericKind::Double),
        Value::Date(_) => Some(NumericKind::Double),
        Value::Currency(_) => Some(NumericKind::Currency),
        Value::Decimal(_) => Some(NumericKind::Decimal),
        Value::Boolean(_) | Value::String(_) | Value::Void => Some(NumericKind::Double),
        Value::Variant(variant) => match variant {
            VariantValue::Empty => Some(NumericKind::Integer),
            VariantValue::Null | VariantValue::Error(_) => None,
            VariantValue::Integer(_) => Some(NumericKind::Integer),
            VariantValue::Long(_) => Some(NumericKind::Long),
            VariantValue::Single(_) => Some(NumericKind::Single),
            VariantValue::Double(_) => Some(NumericKind::Double),
            VariantValue::Date(_) => Some(NumericKind::Double),
            VariantValue::Currency(_) => Some(NumericKind::Currency),
            VariantValue::Decimal(_) => Some(NumericKind::Decimal),
            VariantValue::Boolean(_) | VariantValue::String(_) => Some(NumericKind::Double),
            VariantValue::Array(_) | VariantValue::Object(_) | VariantValue::Record(_) => None,
        },
        Value::Array(_) | Value::Object(_) | Value::Record(_) => None,
    }
}

pub fn common_numeric_kind(left: &Value, right: &Value) -> Option<NumericKind> {
    let left = numeric_kind_of(left)?;
    let right = numeric_kind_of(right)?;
    Some(match (left, right) {
        (NumericKind::Decimal, _) | (_, NumericKind::Decimal) => NumericKind::Decimal,
        (NumericKind::Double, _) | (_, NumericKind::Double) => NumericKind::Double,
        (NumericKind::Single, _) | (_, NumericKind::Single) => NumericKind::Single,
        (NumericKind::Currency, _) | (_, NumericKind::Currency) => NumericKind::Currency,
        (NumericKind::Long, _) | (_, NumericKind::Long) => NumericKind::Long,
        _ => NumericKind::Integer,
    })
}

pub fn normalize_integer(value: i64) -> Result<i32, VmError> {
    if !(i64::from(VB_INTEGER_MIN)..=i64::from(VB_INTEGER_MAX)).contains(&value) {
        return Err(VmError::runtime(format!(
            "numeric overflow (integer: {value})"
        )));
    }
    Ok(value as i32)
}

pub fn normalize_long(value: i64) -> Result<i64, VmError> {
    if !(VB_LONG_MIN..=VB_LONG_MAX).contains(&value) {
        return Err(VmError::runtime(format!(
            "numeric overflow (long: {value})"
        )));
    }
    Ok(value)
}

pub fn currency_to_f64(value: i64) -> f64 {
    value as f64 / CURRENCY_SCALE
}

pub fn f64_to_currency(value: f64) -> Result<i64, VmError> {
    ensure_finite_f64(value)?;
    Ok((value * CURRENCY_SCALE).round() as i64)
}

fn to_i32(value: Value) -> Result<i32, VmError> {
    match value {
        Value::Void => Ok(0),
        Value::Integer(value) => normalize_integer(i64::from(value)),
        Value::Long(value) => normalize_integer(value),
        Value::Single(value) => normalize_integer(round_to_even(f64::from(value))?),
        Value::Double(value) => normalize_integer(round_to_even(value)?),
        Value::Date(value) => normalize_integer(round_to_even(value)?),
        Value::Currency(value) => normalize_integer(round_to_even(currency_to_f64(value))?),
        Value::Decimal(value) => normalize_integer(round_to_even(value)?),
        Value::Boolean(value) => Ok(if value { -1 } else { 0 }),
        Value::String(value) => normalize_integer(round_to_even(parse_numeric_string(&value)?)?),
        Value::Variant(variant) => variant_to_i32(variant),
        other => Err(VmError::conversion(&format!("{:?}", other.ty()), "Integer")),
    }
}

fn to_i64(value: Value) -> Result<i64, VmError> {
    match value {
        Value::Void => Ok(0),
        Value::Integer(value) => Ok(i64::from(value)),
        Value::Long(value) => normalize_long(value),
        Value::Single(value) => normalize_long(round_to_even(f64::from(value))?),
        Value::Double(value) => normalize_long(round_to_even(value)?),
        Value::Date(value) => normalize_long(round_to_even(value)?),
        Value::Currency(value) => normalize_long(round_to_even(currency_to_f64(value))?),
        Value::Decimal(value) => normalize_long(round_to_even(value)?),
        Value::Boolean(value) => Ok(if value { -1 } else { 0 }),
        Value::String(value) => normalize_long(round_to_even(parse_numeric_string(&value)?)?),
        Value::Variant(variant) => variant_to_i64(variant),
        other => Err(VmError::conversion(&format!("{:?}", other.ty()), "Long")),
    }
}

fn to_f32(value: Value) -> Result<f32, VmError> {
    match value {
        Value::Void => Ok(0.0),
        Value::Integer(value) => Ok(value as f32),
        Value::Long(value) => Ok(value as f32),
        Value::Single(value) => Ok(value),
        Value::Double(value) => ensure_finite_f32(value as f32),
        Value::Date(value) => ensure_finite_f32(value as f32),
        Value::Currency(value) => ensure_finite_f32(currency_to_f64(value) as f32),
        Value::Decimal(value) => ensure_finite_f32(value as f32),
        Value::Boolean(value) => Ok(if value { -1.0 } else { 0.0 }),
        Value::String(value) => ensure_finite_f32(parse_numeric_string(&value)? as f32),
        Value::Variant(variant) => variant_to_f32(variant),
        other => Err(VmError::conversion(&format!("{:?}", other.ty()), "Single")),
    }
}

fn to_f64(value: Value) -> Result<f64, VmError> {
    match value {
        Value::Void => Ok(0.0),
        Value::Integer(value) => Ok(f64::from(value)),
        Value::Long(value) => Ok(value as f64),
        Value::Single(value) => Ok(f64::from(value)),
        Value::Double(value) => ensure_finite_f64(value),
        Value::Date(value) => ensure_finite_f64(value),
        Value::Currency(value) => Ok(currency_to_f64(value)),
        Value::Decimal(value) => ensure_finite_f64(value),
        Value::Boolean(value) => Ok(if value { -1.0 } else { 0.0 }),
        Value::String(value) => ensure_finite_f64(parse_numeric_string(&value)?),
        Value::Variant(variant) => variant_to_f64(variant),
        other => Err(VmError::conversion(&format!("{:?}", other.ty()), "Double")),
    }
}

fn to_date(value: Value) -> Result<f64, VmError> {
    match value {
        Value::Void => Ok(0.0),
        Value::Integer(value) => Ok(f64::from(value)),
        Value::Long(value) => Ok(value as f64),
        Value::Single(value) => Ok(f64::from(value)),
        Value::Double(value) => Ok(value),
        Value::Date(value) => Ok(value),
        Value::Currency(value) => Ok(currency_to_f64(value)),
        Value::Decimal(value) => Ok(value),
        Value::String(value) => parse_date_serial(&value),
        Value::Variant(variant) => variant_to_date(variant),
        other => Err(VmError::conversion(&format!("{:?}", other.ty()), "Date")),
    }
}

fn to_currency(value: Value) -> Result<i64, VmError> {
    match value {
        Value::Void => Ok(0),
        Value::Integer(value) => f64_to_currency(f64::from(value)),
        Value::Long(value) => f64_to_currency(value as f64),
        Value::Single(value) => f64_to_currency(f64::from(value)),
        Value::Double(value) => f64_to_currency(value),
        Value::Date(value) => f64_to_currency(value),
        Value::Currency(value) => Ok(value),
        Value::Decimal(value) => f64_to_currency(value),
        Value::Boolean(value) => Ok(if value { -(CURRENCY_SCALE as i64) } else { 0 }),
        Value::String(value) => f64_to_currency(parse_numeric_string(&value)?),
        Value::Variant(variant) => variant_to_currency(variant),
        other => Err(VmError::conversion(
            &format!("{:?}", other.ty()),
            "Currency",
        )),
    }
}

fn to_decimal(value: Value) -> Result<f64, VmError> {
    match value {
        Value::Void => Ok(0.0),
        Value::Integer(value) => Ok(f64::from(value)),
        Value::Long(value) => Ok(value as f64),
        Value::Single(value) => Ok(f64::from(value)),
        Value::Double(value) => ensure_finite_f64(value),
        Value::Date(value) => Ok(value),
        Value::Currency(value) => Ok(currency_to_f64(value)),
        Value::Decimal(value) => ensure_finite_f64(value),
        Value::Boolean(value) => Ok(if value { -1.0 } else { 0.0 }),
        Value::String(value) => ensure_finite_f64(parse_numeric_string(&value)?),
        Value::Variant(variant) => variant_to_decimal(variant),
        other => Err(VmError::conversion(&format!("{:?}", other.ty()), "Decimal")),
    }
}

fn to_bool(value: Value) -> Result<bool, VmError> {
    match value {
        Value::Void => Ok(false),
        Value::Integer(value) => Ok(value != 0),
        Value::Long(value) => Ok(value != 0),
        Value::Single(value) => Ok(value != 0.0),
        Value::Double(value) => Ok(value != 0.0),
        Value::Date(value) => Ok(value != 0.0),
        Value::Currency(value) => Ok(value != 0),
        Value::Decimal(value) => Ok(value != 0.0),
        Value::Boolean(value) => Ok(value),
        Value::String(value) => match value.trim().to_ascii_lowercase().as_str() {
            "true" => Ok(true),
            "false" => Ok(false),
            _ => parse_numeric_string(&value).map(|number| number != 0.0),
        },
        Value::Variant(variant) => variant_to_bool(variant),
        Value::Object(value) => Ok(value.is_some()),
        Value::Record(_) => Ok(true),
        other => Err(VmError::conversion(&format!("{:?}", other.ty()), "Boolean")),
    }
}

fn to_string_value(value: Value) -> Result<String, VmError> {
    match value {
        Value::Void => Ok(String::new()),
        Value::Integer(value) => Ok(value.to_string()),
        Value::Long(value) => Ok(value.to_string()),
        Value::Single(value) => Ok(vb_format_float(f64::from(value))),
        Value::Double(value) => Ok(vb_format_float(value)),
        Value::Date(value) => Ok(format_date_serial(value)),
        Value::Currency(value) => Ok(vb_format_float(currency_to_f64(value))),
        Value::Decimal(value) => Ok(vb_format_float(value)),
        Value::Boolean(value) => Ok(if value { "True" } else { "False" }.to_string()),
        Value::String(value) => Ok(value.to_string()),
        Value::Variant(variant) => variant_to_string(variant),
        Value::Array(array) => byte_array_to_string(&array.borrow()),
        Value::Object(Some(object)) => object_default_to_string(object),
        Value::Object(None) => Err(VmError::conversion("Object", "String")),
        Value::Record(_) => Err(VmError::conversion("UserDefined", "String")),
    }
}

fn object_default_to_string(object: crate::runtime::object::ObjectRef) -> Result<String, VmError> {
    let adapter = match object.borrow().com() {
        Ok(com) => com.adapter.clone(),
        Err(_) => return Err(VmError::conversion("Object", "String")),
    };
    let Some(default_name) = adapter.default_member_name() else {
        return Err(VmError::conversion("Object", "String"));
    };
    let member = adapter.resolve_member(default_name)?;
    let Some(value) = adapter.invoke(&member, ComInvocationKind::PropertyGet, Vec::new())? else {
        return Err(VmError::conversion("Object", "String"));
    };
    let value = value_from_automation(value)?;
    to_string_value(value)
}

fn variant_to_i32(variant: VariantValue) -> Result<i32, VmError> {
    match variant {
        VariantValue::Empty => Ok(0),
        VariantValue::Null => Err(VmError::runtime("invalid use of Null")),
        VariantValue::Error(_) => Err(VmError::runtime("invalid use of error value")),
        other => to_i32(other.into_unwrapped_value()),
    }
}

fn variant_to_i64(variant: VariantValue) -> Result<i64, VmError> {
    match variant {
        VariantValue::Empty => Ok(0),
        VariantValue::Null => Err(VmError::runtime("invalid use of Null")),
        VariantValue::Error(_) => Err(VmError::runtime("invalid use of error value")),
        other => to_i64(other.into_unwrapped_value()),
    }
}

fn variant_to_f32(variant: VariantValue) -> Result<f32, VmError> {
    match variant {
        VariantValue::Empty => Ok(0.0),
        VariantValue::Null => Err(VmError::runtime("invalid use of Null")),
        VariantValue::Error(_) => Err(VmError::runtime("invalid use of error value")),
        other => to_f32(other.into_unwrapped_value()),
    }
}

fn variant_to_f64(variant: VariantValue) -> Result<f64, VmError> {
    match variant {
        VariantValue::Empty => Ok(0.0),
        VariantValue::Null => Err(VmError::runtime("invalid use of Null")),
        VariantValue::Error(_) => Err(VmError::runtime("invalid use of error value")),
        other => to_f64(other.into_unwrapped_value()),
    }
}

fn variant_to_date(variant: VariantValue) -> Result<f64, VmError> {
    match variant {
        VariantValue::Empty => Ok(0.0),
        VariantValue::Null => Err(VmError::runtime("invalid use of Null")),
        VariantValue::Error(_) => Err(VmError::runtime("invalid use of error value")),
        other => to_date(other.into_unwrapped_value()),
    }
}

fn variant_to_currency(variant: VariantValue) -> Result<i64, VmError> {
    match variant {
        VariantValue::Empty => Ok(0),
        VariantValue::Null => Err(VmError::runtime("invalid use of Null")),
        VariantValue::Error(_) => Err(VmError::runtime("invalid use of error value")),
        other => to_currency(other.into_unwrapped_value()),
    }
}

fn variant_to_decimal(variant: VariantValue) -> Result<f64, VmError> {
    match variant {
        VariantValue::Empty => Ok(0.0),
        VariantValue::Null => Err(VmError::runtime("invalid use of Null")),
        VariantValue::Error(_) => Err(VmError::runtime("invalid use of error value")),
        other => to_decimal(other.into_unwrapped_value()),
    }
}

fn variant_to_bool(variant: VariantValue) -> Result<bool, VmError> {
    match variant {
        VariantValue::Empty => Ok(false),
        VariantValue::Null => Err(VmError::runtime("invalid use of Null")),
        VariantValue::Error(_) => Err(VmError::runtime("invalid use of error value")),
        VariantValue::Object(value) => Ok(value.is_some()),
        other => to_bool(other.into_unwrapped_value()),
    }
}

fn variant_to_string(variant: VariantValue) -> Result<String, VmError> {
    match variant {
        VariantValue::Empty => Ok(String::new()),
        VariantValue::Null => Err(VmError::runtime("invalid use of Null")),
        VariantValue::Error(_) => Err(VmError::runtime("invalid use of error value")),
        other => to_string_value(other.into_unwrapped_value()),
    }
}

fn parse_numeric_string(value: &str) -> Result<f64, VmError> {
    let trimmed = value.trim();
    trimmed
        .parse::<f64>()
        .map_err(|_| VmError::conversion("String", "Numeric"))
        .and_then(ensure_finite_f64)
}

fn round_to_even(value: f64) -> Result<i64, VmError> {
    let rounded = value.round_ties_even();
    if !rounded.is_finite() {
        return Err(VmError::runtime("numeric overflow"));
    }
    Ok(rounded as i64)
}

fn ensure_finite_f64(value: f64) -> Result<f64, VmError> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(VmError::runtime("numeric overflow"))
    }
}

fn ensure_finite_f32(value: f32) -> Result<f32, VmError> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(VmError::runtime("numeric overflow"))
    }
}

fn vb_format_float(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{value:.1}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_string()
    } else {
        value.to_string()
    }
}

fn byte_array_to_string(array: &ArrayValue) -> Result<String, VmError> {
    if array.state != ArrayState::Allocated {
        return Ok(String::new());
    }
    let bytes: Vec<u8> = if let Some(compact) = array.compact_bytes() {
        compact.to_vec()
    } else {
        array
            .elements
            .iter()
            .map(|cell| match cell.get() {
                Value::Integer(v) => v as u8,
                Value::Long(v) => v as u8,
                _ => 0,
            })
            .collect()
    };
    if bytes.len() % 2 != 0 {
        return Err(VmError::conversion("Array", "String"));
    }
    let utf16: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    Ok(String::from_utf16_lossy(&utf16))
}

fn string_to_byte_array(text: &str) -> Value {
    let bytes: Vec<u8> = text
        .encode_utf16()
        .flat_map(|cp| cp.to_le_bytes())
        .collect();
    Value::Array(std::rc::Rc::new(std::cell::RefCell::new(
        ArrayValue::from_compact_bytes(bytes),
    )))
}

#[cfg(test)]
mod tests {
    use crate::runtime::conversion::{convert_value, normalize_integer, normalize_long};
    use crate::runtime::value::{Value, VariantValue};
    use crate::semantic::types::TypeSymbol;

    #[test]
    fn integer_and_long_ranges_match_vb_widths() {
        assert_eq!(normalize_integer(32767).unwrap(), 32767);
        assert!(normalize_integer(32768).is_err());
        assert_eq!(normalize_long(2_147_483_647).unwrap(), 2_147_483_647);
        assert!(normalize_long(2_147_483_648).is_err());
    }

    #[test]
    fn float_to_integer_uses_bankers_rounding() {
        assert_eq!(
            convert_value(Value::Double(1.5), TypeSymbol::Integer).unwrap(),
            Value::Integer(2)
        );
        assert_eq!(
            convert_value(Value::Double(2.5), TypeSymbol::Integer).unwrap(),
            Value::Integer(2)
        );
    }

    #[test]
    fn variant_empty_converts_like_vb_empty() {
        assert_eq!(
            convert_value(Value::Variant(VariantValue::Empty), TypeSymbol::Long).unwrap(),
            Value::Long(0)
        );
        assert_eq!(
            convert_value(Value::Variant(VariantValue::Empty), TypeSymbol::String).unwrap(),
            Value::String(std::rc::Rc::from(""))
        );
        assert_eq!(
            convert_value(Value::Variant(VariantValue::Empty), TypeSymbol::Boolean).unwrap(),
            Value::Boolean(false)
        );
    }

    #[test]
    fn date_and_currency_conversions_work() {
        let date = convert_value(Value::String("2024-01-10".into()), TypeSymbol::Date).unwrap();
        assert!(matches!(date, Value::Date(_)));
        let currency = convert_value(Value::String("12.34".into()), TypeSymbol::Currency).unwrap();
        assert_eq!(currency, Value::Currency(123_400));
    }
}
