use crate::frontend::ast::BinaryOp;
use crate::runtime::conversion::{
    NumericKind, common_numeric_kind, convert_value, currency_to_f64, f64_to_currency,
    normalize_integer, normalize_long,
};
use crate::runtime::value::{Value, VariantValue};
use crate::semantic::types::TypeSymbol;
use crate::vm::VmError;

pub fn unary_negate(value: Value) -> Result<Value, VmError> {
    if let Some(special) = propagate_special_variant(&value, None)? {
        return Ok(special);
    }
    let wrap_variant = value.is_variant();
    let result = match common_numeric_kind(&value, &Value::Integer(0))
        .ok_or_else(|| VmError::operator("Neg", "expected numeric operand"))?
    {
        NumericKind::Integer => {
            let value = as_i32(value)?;
            Value::Integer(normalize_integer(-i64::from(value))?)
        }
        NumericKind::Long => {
            let value = as_i64(value)?;
            Value::Long(normalize_long(-value)?)
        }
        NumericKind::Single => Value::Single(-as_f32(value)?),
        NumericKind::Double => Value::Double(-as_f64(value)?),
        NumericKind::Currency => Value::Currency(-as_currency(value)?),
        NumericKind::Decimal => Value::Decimal(-as_decimal(value)?),
    };

    Ok(wrap_if_variant_operand(wrap_variant, result))
}

pub fn unary_not(value: Value) -> Result<Value, VmError> {
    if let Some(special) = propagate_special_variant(&value, None)? {
        return Ok(special);
    }
    let wrap_variant = value.is_variant();
    let result = if is_boolean_value(&value) {
        Value::Boolean(!as_bool(value)?)
    } else {
        match common_numeric_kind(&value, &Value::Integer(0))
            .ok_or_else(|| VmError::operator("Not", "expected boolean or numeric operand"))?
        {
            NumericKind::Integer => Value::Integer(!as_i32(value)?),
            NumericKind::Long => Value::Long(!as_i64(value)?),
            NumericKind::Single => Value::Long(!i64::from(as_i32(value)?)),
            NumericKind::Double => Value::Long(!as_i64(value)?),
            NumericKind::Currency => Value::Long(!as_i64(value)?),
            NumericKind::Decimal => Value::Long(!as_i64(value)?),
        }
    };
    Ok(wrap_if_variant_operand(wrap_variant, result))
}

pub fn binary_op(op: BinaryOp, left: Value, right: Value) -> Result<Value, VmError> {
    match op {
        BinaryOp::Is => compare(left, right, |ordering| {
            ordering == std::cmp::Ordering::Equal
        }),
        BinaryOp::Concat => concat(left, right),
        BinaryOp::Add => add(left, right),
        BinaryOp::Subtract => subtract(left, right),
        BinaryOp::Multiply => multiply(left, right),
        BinaryOp::Power => power(left, right),
        BinaryOp::Divide => divide(left, right),
        BinaryOp::IntegerDivide => integer_divide(left, right),
        BinaryOp::Modulo => modulo(left, right),
        BinaryOp::And => bitwise_or_boolean(left, right, "And", |l, r| l & r, |l, r| l && r),
        BinaryOp::Or => bitwise_or_boolean(left, right, "Or", |l, r| l | r, |l, r| l || r),
        BinaryOp::Xor => bitwise_or_boolean(left, right, "Xor", |l, r| l ^ r, |l, r| l ^ r),
        BinaryOp::Equal => compare(left, right, |ordering| {
            ordering == std::cmp::Ordering::Equal
        }),
        BinaryOp::NotEqual => compare(left, right, |ordering| {
            ordering != std::cmp::Ordering::Equal
        }),
        BinaryOp::Like => like(left, right),
        BinaryOp::Less => compare(left, right, |ordering| ordering == std::cmp::Ordering::Less),
        BinaryOp::LessEqual => compare(left, right, |ordering| {
            matches!(
                ordering,
                std::cmp::Ordering::Less | std::cmp::Ordering::Equal
            )
        }),
        BinaryOp::Greater => compare(left, right, |ordering| {
            ordering == std::cmp::Ordering::Greater
        }),
        BinaryOp::GreaterEqual => compare(left, right, |ordering| {
            matches!(
                ordering,
                std::cmp::Ordering::Greater | std::cmp::Ordering::Equal
            )
        }),
    }
}

fn bitwise_or_boolean<NI, BI>(
    left: Value,
    right: Value,
    op_name: &str,
    integer_op: NI,
    boolean_op: BI,
) -> Result<Value, VmError>
where
    NI: Fn(i64, i64) -> i64,
    BI: Fn(bool, bool) -> bool,
{
    if let Some(special) = propagate_special_variant(&left, Some(&right))? {
        return Ok(special);
    }
    let wrap_variant = left.is_variant() || right.is_variant();
    let result = if is_boolean_value(&left) && is_boolean_value(&right) {
        Value::Boolean(boolean_op(as_bool(left)?, as_bool(right)?))
    } else {
        match common_numeric_kind(&left, &right)
            .ok_or_else(|| VmError::operator(op_name, "expected boolean or numeric operands"))?
        {
            NumericKind::Integer => Value::Integer(integer_op(
                i64::from(as_i32(left)?),
                i64::from(as_i32(right)?),
            ) as i32),
            NumericKind::Long
            | NumericKind::Single
            | NumericKind::Double
            | NumericKind::Currency
            | NumericKind::Decimal => Value::Long(integer_op(as_i64(left)?, as_i64(right)?)),
        }
    };
    Ok(wrap_if_variant_operand(wrap_variant, result))
}

fn concat(left: Value, right: Value) -> Result<Value, VmError> {
    if let Some(special) = propagate_special_variant(&left, Some(&right))? {
        return Ok(special);
    }
    let wrap_variant = left.is_variant() || right.is_variant();
    let result = Value::String(format!("{}{}", as_string(left)?, as_string(right)?).into());
    Ok(wrap_if_variant_operand(wrap_variant, result))
}

fn add(left: Value, right: Value) -> Result<Value, VmError> {
    if let Some(special) = propagate_special_variant(&left, Some(&right))? {
        return Ok(special);
    }
    if is_date_like(&left) && !is_date_like(&right) {
        return Ok(wrap_if_variant_operand(
            left.is_variant() || right.is_variant(),
            Value::Date(as_date(left)? + as_f64(right)?),
        ));
    }
    if !is_date_like(&left) && is_date_like(&right) {
        return Ok(wrap_if_variant_operand(
            left.is_variant() || right.is_variant(),
            Value::Date(as_f64(left)? + as_date(right)?),
        ));
    }

    binary_numeric(left, right, "Add", |kind, left, right| match kind {
        NumericKind::Integer => {
            let result = i64::from(left.as_i32()?) + i64::from(right.as_i32()?);
            match normalize_integer(result) {
                Ok(v) => Ok(Value::Integer(v)),
                Err(_) => Ok(Value::Long(normalize_long(result)?)),
            }
        }
        NumericKind::Long => Ok(Value::Long(normalize_long(
            left.as_i64()? + right.as_i64()?,
        )?)),
        NumericKind::Single => Ok(Value::Single(left.as_f32()? + right.as_f32()?)),
        NumericKind::Double => Ok(Value::Double(left.as_f64()? + right.as_f64()?)),
        NumericKind::Currency => Ok(Value::Currency(f64_to_currency(
            currency_to_f64(left.as_currency()?) + currency_to_f64(right.as_currency()?),
        )?)),
        NumericKind::Decimal => Ok(Value::Decimal(left.as_decimal()? + right.as_decimal()?)),
    })
}

fn subtract(left: Value, right: Value) -> Result<Value, VmError> {
    if let Some(special) = propagate_special_variant(&left, Some(&right))? {
        return Ok(special);
    }
    if is_date_like(&left) && is_date_like(&right) {
        return Ok(wrap_if_variant_operand(
            left.is_variant() || right.is_variant(),
            Value::Double(as_date(left)? - as_date(right)?),
        ));
    }
    if is_date_like(&left) && !is_date_like(&right) {
        return Ok(wrap_if_variant_operand(
            left.is_variant() || right.is_variant(),
            Value::Date(as_date(left)? - as_f64(right)?),
        ));
    }

    binary_numeric(left, right, "Sub", |kind, left, right| match kind {
        NumericKind::Integer => {
            let result = i64::from(left.as_i32()?) - i64::from(right.as_i32()?);
            match normalize_integer(result) {
                Ok(v) => Ok(Value::Integer(v)),
                Err(_) => Ok(Value::Long(normalize_long(result)?)),
            }
        }
        NumericKind::Long => Ok(Value::Long(normalize_long(
            left.as_i64()? - right.as_i64()?,
        )?)),
        NumericKind::Single => Ok(Value::Single(left.as_f32()? - right.as_f32()?)),
        NumericKind::Double => Ok(Value::Double(left.as_f64()? - right.as_f64()?)),
        NumericKind::Currency => Ok(Value::Currency(f64_to_currency(
            currency_to_f64(left.as_currency()?) - currency_to_f64(right.as_currency()?),
        )?)),
        NumericKind::Decimal => Ok(Value::Decimal(left.as_decimal()? - right.as_decimal()?)),
    })
}

fn power(left: Value, right: Value) -> Result<Value, VmError> {
    if let Some(special) = propagate_special_variant(&left, Some(&right))? {
        return Ok(special);
    }
    let wrap_variant = left.is_variant() || right.is_variant();
    let result = Value::Double(as_f64(left)?.powf(as_f64(right)?));
    Ok(wrap_if_variant_operand(wrap_variant, result))
}

fn like(left: Value, right: Value) -> Result<Value, VmError> {
    if let Some(special) = propagate_special_variant(&left, Some(&right))? {
        return Ok(special);
    }
    let wrap_variant = left.is_variant() || right.is_variant();
    let result = Value::Boolean(like_match(&as_string(left)?, &as_string(right)?));
    Ok(wrap_if_variant_operand(wrap_variant, result))
}

fn like_match(value: &str, pattern: &str) -> bool {
    let value: Vec<char> = value.chars().collect();
    let pattern: Vec<char> = pattern.chars().collect();
    like_match_at(&value, &pattern, 0, 0)
}

fn like_match_at(value: &[char], pattern: &[char], vi: usize, pi: usize) -> bool {
    if pi == pattern.len() {
        return vi == value.len();
    }

    match pattern[pi] {
        '*' => (vi..=value.len()).any(|next| like_match_at(value, pattern, next, pi + 1)),
        '?' => vi < value.len() && like_match_at(value, pattern, vi + 1, pi + 1),
        '#' => value
            .get(vi)
            .is_some_and(|ch| ch.is_ascii_digit() && like_match_at(value, pattern, vi + 1, pi + 1)),
        '[' => match_like_char_class(value, pattern, vi, pi),
        literal => value
            .get(vi)
            .is_some_and(|ch| ch.eq_ignore_ascii_case(&literal))
            && like_match_at(value, pattern, vi + 1, pi + 1),
    }
}

fn match_like_char_class(value: &[char], pattern: &[char], vi: usize, pi: usize) -> bool {
    let Some(candidate) = value.get(vi) else {
        return false;
    };
    let mut index = pi + 1;
    let negated = pattern.get(index).is_some_and(|ch| *ch == '!');
    if negated {
        index += 1;
    }
    let mut matched = false;
    while index < pattern.len() && pattern[index] != ']' {
        if index + 2 < pattern.len() && pattern[index + 1] == '-' && pattern[index + 2] != ']' {
            let start = pattern[index].to_ascii_lowercase();
            let end = pattern[index + 2].to_ascii_lowercase();
            let current = candidate.to_ascii_lowercase();
            if start <= current && current <= end {
                matched = true;
            }
            index += 3;
        } else {
            if candidate.eq_ignore_ascii_case(&pattern[index]) {
                matched = true;
            }
            index += 1;
        }
    }
    if index >= pattern.len() || pattern[index] != ']' {
        return false;
    }
    let matched = if negated { !matched } else { matched };
    matched && like_match_at(value, pattern, vi + 1, index + 1)
}

fn multiply(left: Value, right: Value) -> Result<Value, VmError> {
    binary_numeric(left, right, "Mul", |kind, left, right| match kind {
        NumericKind::Integer => {
            let result = i64::from(left.as_i32()?) * i64::from(right.as_i32()?);
            match normalize_integer(result) {
                Ok(v) => Ok(Value::Integer(v)),
                Err(_) => Ok(Value::Long(normalize_long(result)?)),
            }
        }
        NumericKind::Long => Ok(Value::Long(normalize_long(
            left.as_i64()? * right.as_i64()?,
        )?)),
        NumericKind::Single => Ok(Value::Single(left.as_f32()? * right.as_f32()?)),
        NumericKind::Double => Ok(Value::Double(left.as_f64()? * right.as_f64()?)),
        NumericKind::Currency => Ok(Value::Currency(f64_to_currency(
            currency_to_f64(left.as_currency()?) * currency_to_f64(right.as_currency()?),
        )?)),
        NumericKind::Decimal => Ok(Value::Decimal(left.as_decimal()? * right.as_decimal()?)),
    })
}

fn divide(left: Value, right: Value) -> Result<Value, VmError> {
    if let Some(special) = propagate_special_variant(&left, Some(&right))? {
        return Ok(special);
    }
    let wrap_variant = left.is_variant() || right.is_variant();
    let divisor = as_f64(right.clone())?;
    if divisor == 0.0 {
        return Err(VmError::runtime("division by zero"));
    }
    let result = if matches!(
        common_numeric_kind(&left, &right),
        Some(NumericKind::Decimal)
    ) {
        Value::Decimal(as_decimal(left)? / as_decimal(right)?)
    } else if matches!(
        common_numeric_kind(&left, &right),
        Some(NumericKind::Currency)
    ) {
        Value::Currency(f64_to_currency(
            currency_to_f64(as_currency(left)?) / divisor,
        )?)
    } else {
        Value::Double(as_f64(left)? / divisor)
    };
    Ok(wrap_if_variant_operand(wrap_variant, result))
}

fn integer_divide(left: Value, right: Value) -> Result<Value, VmError> {
    if let Some(special) = propagate_special_variant(&left, Some(&right))? {
        return Ok(special);
    }
    let wrap_variant = left.is_variant() || right.is_variant();
    let divisor = as_i64(right)?;
    if divisor == 0 {
        return Err(VmError::runtime("division by zero"));
    }
    let result = Value::Long(normalize_long(as_i64(left)? / divisor)?);
    Ok(wrap_if_variant_operand(wrap_variant, result))
}

fn modulo(left: Value, right: Value) -> Result<Value, VmError> {
    if let Some(special) = propagate_special_variant(&left, Some(&right))? {
        return Ok(special);
    }
    let wrap_variant = left.is_variant() || right.is_variant();
    let divisor = as_i64(right)?;
    if divisor == 0 {
        return Err(VmError::runtime("division by zero"));
    }
    let result = Value::Long(normalize_long(as_i64(left)? % divisor)?);
    Ok(wrap_if_variant_operand(wrap_variant, result))
}

fn compare<F>(left: Value, right: Value, op: F) -> Result<Value, VmError>
where
    F: Fn(std::cmp::Ordering) -> bool,
{
    let wrap_variant = left.is_variant() || right.is_variant();
    if let Some(special) = propagate_special_variant(&left, Some(&right))? {
        return Ok(special);
    }

    if let Some(result) = compare_objects(&left, &right, &op) {
        return Ok(wrap_if_variant_operand(
            wrap_variant,
            Value::Boolean(result),
        ));
    }

    if should_compare_as_string(&left, &right) {
        let ordering = as_string(left)?.cmp(&as_string(right)?);
        return Ok(wrap_if_variant_operand(
            wrap_variant,
            Value::Boolean(op(ordering)),
        ));
    }

    if should_fallback_to_string_compare(&left, &right) {
        let ordering = as_string(left)?.cmp(&as_string(right)?);
        return Ok(wrap_if_variant_operand(
            wrap_variant,
            Value::Boolean(op(ordering)),
        ));
    }

    let ordering = if is_date_like(&left) || is_date_like(&right) {
        as_date(left)?
            .partial_cmp(&as_date(right)?)
            .ok_or_else(|| VmError::operator("Compare", "comparison failed"))?
    } else if matches!(
        common_numeric_kind(&left, &right),
        Some(NumericKind::Currency)
    ) {
        currency_to_f64(as_currency(left)?)
            .partial_cmp(&currency_to_f64(as_currency(right)?))
            .ok_or_else(|| VmError::operator("Compare", "comparison failed"))?
    } else if matches!(
        common_numeric_kind(&left, &right),
        Some(NumericKind::Decimal)
    ) {
        as_decimal(left)?
            .partial_cmp(&as_decimal(right)?)
            .ok_or_else(|| VmError::operator("Compare", "comparison failed"))?
    } else {
        as_f64(left)?
            .partial_cmp(&as_f64(right)?)
            .ok_or_else(|| VmError::operator("Compare", "comparison failed"))?
    };
    Ok(wrap_if_variant_operand(
        wrap_variant,
        Value::Boolean(op(ordering)),
    ))
}

fn compare_objects<F>(left: &Value, right: &Value, op: &F) -> Option<bool>
where
    F: Fn(std::cmp::Ordering) -> bool,
{
    let left = object_identity(left)?;
    let right = object_identity(right)?;
    let ordering = left.cmp(&right);
    Some(op(ordering))
}

fn object_identity(value: &Value) -> Option<usize> {
    match value {
        Value::Object(Some(object)) => Some(std::rc::Rc::as_ptr(object) as *const () as usize),
        Value::Object(None) => Some(0),
        Value::Variant(VariantValue::Object(Some(object))) => {
            Some(std::rc::Rc::as_ptr(object) as *const () as usize)
        }
        Value::Variant(VariantValue::Object(None)) => Some(0),
        _ => None,
    }
}

fn propagate_special_variant(
    left: &Value,
    right: Option<&Value>,
) -> Result<Option<Value>, VmError> {
    for value in [Some(left), right].into_iter().flatten() {
        if contains_variant_error(value) {
            return Err(VmError::runtime("invalid use of error value"));
        }
    }

    if contains_variant_null(left) || right.is_some_and(contains_variant_null) {
        return Ok(Some(Value::Variant(VariantValue::Null)));
    }

    Ok(None)
}

fn contains_variant_null(value: &Value) -> bool {
    matches!(value, Value::Variant(VariantValue::Null))
}

fn contains_variant_error(value: &Value) -> bool {
    matches!(value, Value::Variant(VariantValue::Error(_)))
}

fn should_compare_as_string(left: &Value, right: &Value) -> bool {
    matches!(
        left,
        Value::String(_) | Value::Variant(VariantValue::String(_))
    ) && matches!(
        right,
        Value::String(_) | Value::Variant(VariantValue::String(_))
    )
}

fn should_fallback_to_string_compare(left: &Value, right: &Value) -> bool {
    if !(is_string_like(left) ^ is_string_like(right)) {
        return false;
    }
    let (string_value, other_value) = if is_string_like(left) {
        (left, right)
    } else {
        (right, left)
    };
    let text = match as_string(string_value.clone()) {
        Ok(text) => text,
        Err(_) => return false,
    };
    match other_value {
        Value::Boolean(_) | Value::Variant(VariantValue::Boolean(_)) => {
            !matches!(text.trim().to_ascii_lowercase().as_str(), "true" | "false")
        }
        Value::Date(_) | Value::Variant(VariantValue::Date(_)) => {
            crate::runtime::date::parse_date_serial(&text).is_err()
        }
        Value::Integer(_)
        | Value::Long(_)
        | Value::Single(_)
        | Value::Double(_)
        | Value::Currency(_)
        | Value::Decimal(_)
        | Value::Variant(VariantValue::Integer(_))
        | Value::Variant(VariantValue::Long(_))
        | Value::Variant(VariantValue::Single(_))
        | Value::Variant(VariantValue::Double(_))
        | Value::Variant(VariantValue::Currency(_))
        | Value::Variant(VariantValue::Decimal(_))
        | Value::Void
        | Value::Variant(VariantValue::Empty) => text.trim().parse::<f64>().is_err(),
        _ => false,
    }
}

fn is_string_like(value: &Value) -> bool {
    matches!(value, Value::String(_) | Value::Variant(VariantValue::String(_)))
}

fn is_date_like(value: &Value) -> bool {
    matches!(
        value,
        Value::Date(_) | Value::Variant(VariantValue::Date(_))
    )
}

fn wrap_if_variant_operand(wrap_variant: bool, value: Value) -> Value {
    if wrap_variant {
        Value::Variant(value.into_variant())
    } else {
        value
    }
}

fn binary_numeric(
    left: Value,
    right: Value,
    op_name: &str,
    f: impl Fn(NumericKind, NumericOperand, NumericOperand) -> Result<Value, VmError>,
) -> Result<Value, VmError> {
    if let Some(special) = propagate_special_variant(&left, Some(&right))? {
        return Ok(special);
    }
    let wrap_variant = left.is_variant() || right.is_variant();
    let kind = common_numeric_kind(&left, &right)
        .ok_or_else(|| VmError::operator(op_name, "expected numeric operands"))?;
    let result = f(kind, NumericOperand(left), NumericOperand(right))?;
    Ok(wrap_if_variant_operand(wrap_variant, result))
}

struct NumericOperand(Value);

impl NumericOperand {
    fn as_i32(&self) -> Result<i32, VmError> {
        as_i32(self.0.clone())
    }

    fn as_i64(&self) -> Result<i64, VmError> {
        as_i64(self.0.clone())
    }

    fn as_f32(&self) -> Result<f32, VmError> {
        as_f32(self.0.clone())
    }

    fn as_f64(&self) -> Result<f64, VmError> {
        as_f64(self.0.clone())
    }

    fn as_currency(&self) -> Result<i64, VmError> {
        as_currency(self.0.clone())
    }

    fn as_decimal(&self) -> Result<f64, VmError> {
        as_decimal(self.0.clone())
    }
}

fn as_i32(value: Value) -> Result<i32, VmError> {
    match convert_value(value, TypeSymbol::Integer)? {
        Value::Integer(value) => Ok(value),
        _ => unreachable!(),
    }
}

fn as_i64(value: Value) -> Result<i64, VmError> {
    match convert_value(value, TypeSymbol::Long)? {
        Value::Long(value) => Ok(value),
        _ => unreachable!(),
    }
}

fn as_f32(value: Value) -> Result<f32, VmError> {
    match convert_value(value, TypeSymbol::Single)? {
        Value::Single(value) => Ok(value),
        _ => unreachable!(),
    }
}

fn as_f64(value: Value) -> Result<f64, VmError> {
    match convert_value(value, TypeSymbol::Double)? {
        Value::Double(value) => Ok(value),
        _ => unreachable!(),
    }
}

fn as_date(value: Value) -> Result<f64, VmError> {
    match convert_value(value, TypeSymbol::Date)? {
        Value::Date(value) => Ok(value),
        _ => unreachable!(),
    }
}

fn as_currency(value: Value) -> Result<i64, VmError> {
    match convert_value(value, TypeSymbol::Currency)? {
        Value::Currency(value) => Ok(value),
        _ => unreachable!(),
    }
}

fn as_decimal(value: Value) -> Result<f64, VmError> {
    match convert_value(value, TypeSymbol::Decimal)? {
        Value::Decimal(value) => Ok(value),
        _ => unreachable!(),
    }
}

fn as_string(value: Value) -> Result<String, VmError> {
    match convert_value(value, TypeSymbol::String)? {
        Value::String(value) => Ok(value.to_string()),
        _ => unreachable!(),
    }
}

fn as_bool(value: Value) -> Result<bool, VmError> {
    match convert_value(value, TypeSymbol::Boolean)? {
        Value::Boolean(value) => Ok(value),
        _ => unreachable!(),
    }
}

fn is_boolean_value(value: &Value) -> bool {
    matches!(
        value,
        Value::Boolean(_) | Value::Variant(VariantValue::Boolean(_))
    )
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use crate::frontend::ast::BinaryOp;
    use crate::runtime::com_adapter_contract::{
        AutomationValue, ComAdapterContract, ComDispatchMember, ComInvocationKind,
    };
    use crate::runtime::object::ObjectInstance;
    use crate::runtime::operators::{binary_op, unary_negate};
    use crate::runtime::value::{Value, VariantValue};
    use crate::vm::{VmError, VmResult};

    struct MockComAdapter {
        type_name: String,
    }

    impl ComAdapterContract for MockComAdapter {
        fn type_name(&self) -> &str {
            &self.type_name
        }

        fn resolve_member(&self, dispatch_name: &str) -> VmResult<ComDispatchMember> {
            Ok(ComDispatchMember {
                dispatch_id: 1,
                canonical_name: dispatch_name.to_string(),
            })
        }

        fn invoke(
            &self,
            member: &ComDispatchMember,
            _kind: ComInvocationKind,
            _args: Vec<AutomationValue>,
        ) -> VmResult<Option<AutomationValue>> {
            Err(VmError::runtime(format!(
                "missing member `{}`",
                member.canonical_name
            )))
        }
    }

    #[test]
    fn variant_arithmetic_preserves_variant_boxing() {
        let value = binary_op(
            BinaryOp::Add,
            Value::Variant(VariantValue::Integer(1)),
            Value::Variant(VariantValue::Integer(2)),
        )
        .unwrap();
        assert_eq!(value, Value::Variant(VariantValue::Integer(3)));
    }

    #[test]
    fn integer_overflow_is_checked() {
        let value = binary_op(BinaryOp::Add, Value::Integer(32_767), Value::Integer(1)).unwrap();
        assert_eq!(value, Value::Long(32_768));

        let error =
            binary_op(BinaryOp::Add, Value::Long(i32::MAX as i64), Value::Long(1)).unwrap_err();
        assert!(error.to_string().contains("overflow"));
    }

    #[test]
    fn unary_negate_keeps_variant_numeric_shape() {
        let value = unary_negate(Value::Variant(VariantValue::Long(5))).unwrap();
        assert_eq!(value, Value::Variant(VariantValue::Long(-5)));
    }

    #[test]
    fn null_propagates_through_binary_operators() {
        let value = binary_op(
            BinaryOp::Add,
            Value::Variant(VariantValue::Null),
            Value::Integer(1),
        )
        .unwrap();
        assert_eq!(value, Value::Variant(VariantValue::Null));
    }

    #[test]
    fn object_nothing_can_be_compared() {
        let value = binary_op(BinaryOp::Equal, Value::Object(None), Value::Object(None)).unwrap();
        assert_eq!(value, Value::Boolean(true));
    }

    #[test]
    fn com_object_identity_can_be_compared() {
        let left = Rc::new(RefCell::new(ObjectInstance::new_com(Rc::new(
            MockComAdapter {
                type_name: "Excel.Application".to_string(),
            },
        ))));
        let same = left.clone();
        let right = Rc::new(RefCell::new(ObjectInstance::new_com(Rc::new(
            MockComAdapter {
                type_name: "Excel.Application".to_string(),
            },
        ))));

        let same_value = binary_op(
            BinaryOp::Equal,
            Value::Object(Some(left)),
            Value::Object(Some(same)),
        )
        .unwrap();
        assert_eq!(same_value, Value::Boolean(true));

        let different_value = binary_op(
            BinaryOp::Equal,
            Value::Object(Some(right)),
            Value::Object(None),
        )
        .unwrap();
        assert_eq!(different_value, Value::Boolean(false));
    }

    #[test]
    fn date_and_currency_arithmetic_execute() {
        let date = binary_op(BinaryOp::Add, Value::Date(10.0), Value::Long(2)).unwrap();
        assert_eq!(date, Value::Date(12.0));
        let currency = binary_op(
            BinaryOp::Add,
            Value::Currency(10_000),
            Value::Currency(25_000),
        )
        .unwrap();
        assert_eq!(currency, Value::Currency(35_000));
    }
}
