use std::cell::RefCell;
use std::rc::Rc;

use crate::runtime::array::{ArrayDimension, ArrayValue};
use crate::runtime::object::ObjectRef;
use crate::runtime::value::{Value, VariantValue};
use crate::semantic::types::TypeSymbol;
use crate::vm::{VmError, VmResult};

#[derive(Debug, Clone, PartialEq)]
pub enum AutomationValue {
    Empty,
    Null,
    Missing,
    Integer(i32),
    Long(i64),
    Single(f32),
    Double(f64),
    Date(f64),
    Currency(i64),
    Decimal(f64),
    Boolean(bool),
    String(String),
    Error(i32),
    Array(AutomationArray),
    Object(Option<ObjectRef>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct AutomationArray {
    pub dimensions: Vec<ArrayDimension>,
    pub values: Vec<AutomationValue>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ComEventInvocation {
    pub source_id_override: Option<usize>,
    pub event_name: String,
    pub args: Vec<AutomationValue>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComDispatchMember {
    pub dispatch_id: i32,
    pub canonical_name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComInvocationKind {
    PropertyGet,
    PropertyLet,
    PropertySet,
    MethodInvoke,
}

pub trait ComAdapterContract {
    fn type_name(&self) -> &str;
    fn native_interface_pointer(&self) -> Option<usize> {
        None
    }
    fn resolve_member(&self, dispatch_name: &str) -> VmResult<ComDispatchMember>;
    fn invoke(
        &self,
        member: &ComDispatchMember,
        kind: ComInvocationKind,
        args: Vec<AutomationValue>,
    ) -> VmResult<Option<AutomationValue>>;
    fn default_member_name(&self) -> Option<&str> {
        None
    }

    fn supported_events(&self) -> Vec<String> {
        Vec::new()
    }

    fn take_pending_events(&self) -> VmResult<Vec<ComEventInvocation>> {
        Ok(Vec::new())
    }
}

pub fn automation_from_value(value: Value) -> VmResult<AutomationValue> {
    match value {
        Value::Void => Ok(AutomationValue::Empty),
        Value::Integer(value) => Ok(AutomationValue::Integer(value)),
        Value::Long(value) => Ok(AutomationValue::Long(value)),
        Value::Single(value) => Ok(AutomationValue::Single(value)),
        Value::Double(value) => Ok(AutomationValue::Double(value)),
        Value::Date(value) => Ok(AutomationValue::Date(value)),
        Value::Currency(value) => Ok(AutomationValue::Currency(value)),
        Value::Decimal(value) => Ok(AutomationValue::Decimal(value)),
        Value::Boolean(value) => Ok(AutomationValue::Boolean(value)),
        Value::String(value) => Ok(AutomationValue::String(value.to_string())),
        Value::Object(value) => Ok(AutomationValue::Object(value)),
        Value::Variant(variant) => automation_from_variant(variant),
        Value::Array(array) => automation_array_from_value(&array.borrow()),
        Value::Record(_) => Err(VmError::runtime(
            "COM automation marshaling does not yet support user-defined records",
        )),
    }
}

pub fn value_from_automation(value: AutomationValue) -> VmResult<Value> {
    match value {
        AutomationValue::Empty | AutomationValue::Missing => {
            Ok(Value::Variant(VariantValue::Empty))
        }
        AutomationValue::Null => Ok(Value::Variant(VariantValue::Null)),
        AutomationValue::Integer(value) => Ok(Value::Integer(value)),
        AutomationValue::Long(value) => Ok(Value::Long(value)),
        AutomationValue::Single(value) => Ok(Value::Single(value)),
        AutomationValue::Double(value) => Ok(Value::Double(value)),
        AutomationValue::Date(value) => Ok(Value::Date(value)),
        AutomationValue::Currency(value) => Ok(Value::Currency(value)),
        AutomationValue::Decimal(value) => Ok(Value::Decimal(value)),
        AutomationValue::Boolean(value) => Ok(Value::Boolean(value)),
        AutomationValue::String(value) => Ok(Value::String(value.into())),
        AutomationValue::Error(value) => Ok(Value::Variant(VariantValue::Error(value))),
        AutomationValue::Array(array) => Ok(Value::Array(Rc::new(RefCell::new(
            value_array_from_automation(array)?,
        )))),
        AutomationValue::Object(value) => Ok(Value::Object(value)),
    }
}

fn automation_from_variant(variant: VariantValue) -> VmResult<AutomationValue> {
    match variant {
        VariantValue::Empty => Ok(AutomationValue::Empty),
        VariantValue::Null => Ok(AutomationValue::Null),
        VariantValue::Integer(value) => Ok(AutomationValue::Integer(value)),
        VariantValue::Long(value) => Ok(AutomationValue::Long(value)),
        VariantValue::Single(value) => Ok(AutomationValue::Single(value)),
        VariantValue::Double(value) => Ok(AutomationValue::Double(value)),
        VariantValue::Date(value) => Ok(AutomationValue::Date(value)),
        VariantValue::Currency(value) => Ok(AutomationValue::Currency(value)),
        VariantValue::Decimal(value) => Ok(AutomationValue::Decimal(value)),
        VariantValue::Boolean(value) => Ok(AutomationValue::Boolean(value)),
        VariantValue::String(value) => Ok(AutomationValue::String(value.to_string())),
        VariantValue::Error(value) => Ok(AutomationValue::Error(value)),
        VariantValue::Object(value) => Ok(AutomationValue::Object(value)),
        VariantValue::Array(array) => automation_array_from_value(&array.borrow()),
        VariantValue::Record(_) => Err(VmError::runtime(
            "COM automation marshaling does not yet support Variant records",
        )),
    }
}

fn automation_array_from_value(array: &ArrayValue) -> VmResult<AutomationValue> {
    if array.state != crate::runtime::array::ArrayState::Allocated {
        return Err(VmError::runtime(
            "COM automation marshaling requires allocated arrays",
        ));
    }
    let values = array
        .values()
        .into_iter()
        .map(automation_from_value)
        .collect::<VmResult<Vec<_>>>()?;
    Ok(AutomationValue::Array(AutomationArray {
        dimensions: array.dimensions.clone(),
        values,
    }))
}

fn value_array_from_automation(array: AutomationArray) -> VmResult<ArrayValue> {
    let values = array
        .values
        .into_iter()
        .map(value_from_automation)
        .collect::<VmResult<Vec<_>>>()?;
    ArrayValue::from_dimensions_and_values(TypeSymbol::Variant, array.dimensions, values)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use crate::runtime::array::{ArrayDimension, ArrayValue};
    use crate::runtime::com_adapter_contract::{
        AutomationArray, AutomationValue, automation_from_value, value_from_automation,
    };
    use crate::runtime::value::{Value, VariantValue};
    use crate::semantic::types::TypeSymbol;

    #[test]
    fn marshals_common_scalar_and_variant_values() {
        assert_eq!(
            automation_from_value(Value::Variant(VariantValue::Empty)).unwrap(),
            AutomationValue::Empty
        );
        assert_eq!(
            automation_from_value(Value::Variant(VariantValue::Null)).unwrap(),
            AutomationValue::Null
        );
        assert_eq!(
            automation_from_value(Value::Date(45200.25)).unwrap(),
            AutomationValue::Date(45200.25)
        );
        assert_eq!(
            automation_from_value(Value::Currency(123_400)).unwrap(),
            AutomationValue::Currency(123_400)
        );
        assert_eq!(
            value_from_automation(AutomationValue::Error(2042)).unwrap(),
            Value::Variant(VariantValue::Error(2042))
        );
        assert_eq!(
            value_from_automation(AutomationValue::Missing).unwrap(),
            Value::Variant(VariantValue::Empty)
        );
    }

    #[test]
    fn marshals_variant_arrays_with_bounds() {
        let array = Value::Array(Rc::new(RefCell::new(
            ArrayValue::from_dimensions_and_values(
                TypeSymbol::Variant,
                vec![
                    ArrayDimension { lower: 1, upper: 2 },
                    ArrayDimension { lower: 1, upper: 2 },
                ],
                vec![
                    Value::String("A".into()),
                    Value::Long(2),
                    Value::Boolean(true),
                    Value::Variant(VariantValue::Empty),
                ],
            )
            .unwrap(),
        )));

        let automation = automation_from_value(array.clone()).unwrap();
        let AutomationValue::Array(automation) = automation else {
            panic!("expected automation array");
        };
        assert_eq!(
            automation,
            AutomationArray {
                dimensions: vec![
                    ArrayDimension { lower: 1, upper: 2 },
                    ArrayDimension { lower: 1, upper: 2 },
                ],
                values: vec![
                    AutomationValue::String("A".to_string()),
                    AutomationValue::Long(2),
                    AutomationValue::Boolean(true),
                    AutomationValue::Empty,
                ],
            }
        );

        let roundtrip = value_from_automation(AutomationValue::Array(automation)).unwrap();
        let Value::Array(roundtrip) = roundtrip else {
            panic!("expected array roundtrip");
        };
        let roundtrip = roundtrip.borrow();
        assert_eq!(roundtrip.dimensions[0].lower, 1);
        assert_eq!(roundtrip.dimensions[1].upper, 2);
        assert_eq!(
            roundtrip.value_at(&[1, 1]).unwrap(),
            Value::String("A".into())
        );
        assert_eq!(roundtrip.value_at(&[1, 2]).unwrap(), Value::Long(2));
        assert_eq!(roundtrip.value_at(&[2, 1]).unwrap(), Value::Boolean(true));
        assert_eq!(
            roundtrip.value_at(&[2, 2]).unwrap(),
            Value::Variant(VariantValue::Empty)
        );
    }

    #[test]
    fn rejects_unallocated_array_marshaling() {
        let array = Value::Array(Rc::new(RefCell::new(ArrayValue::unallocated(
            TypeSymbol::Variant,
        ))));
        let error = automation_from_value(array).unwrap_err();
        assert!(error.to_string().contains("requires allocated arrays"));
    }
}
