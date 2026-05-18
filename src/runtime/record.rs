use std::cell::RefCell;
use std::rc::Rc;

use crate::bytecode::module::BytecodeModule;
use crate::runtime::array::ArrayValue;
use crate::runtime::reference_cell::ReferenceCell;
use crate::runtime::value::Value;
use crate::semantic::types::TypeSymbol;
use crate::vm::{VmError, VmResult};

#[derive(Debug, Clone, PartialEq)]
pub struct RecordValue {
    pub type_name: String,
    pub fields: Vec<ReferenceCell>,
}

pub type RecordRef = Rc<RefCell<RecordValue>>;

impl RecordValue {
    pub fn field(&self, index: usize) -> VmResult<ReferenceCell> {
        self.fields
            .get(index)
            .cloned()
            .ok_or_else(|| VmError::runtime(format!("record field index {index} out of range")))
    }
}

pub fn default_cell_for_decl(
    module: &BytecodeModule,
    ty: TypeSymbol,
    element_type: Option<TypeSymbol>,
    object_class: Option<&str>,
    fixed_string_len: Option<usize>,
) -> ReferenceCell {
    if let Some(element_type) = element_type {
        let array = if element_type == TypeSymbol::UserDefined
            && let Some(class_name) = object_class
        {
            ArrayValue::unallocated_udt(element_type, class_name.to_string())
        } else {
            ArrayValue::unallocated(element_type)
        };
        return ReferenceCell::new(Value::Array(Rc::new(RefCell::new(array))));
    }
    if ty == TypeSymbol::String
        && let Some(len) = fixed_string_len
    {
        return ReferenceCell::new_fixed_string(len);
    }
    if ty == TypeSymbol::UserDefined
        && let Some(type_name) = object_class
        && let Ok(record) = instantiate_record(module, type_name)
    {
        return ReferenceCell::new(Value::Record(record));
    }
    ReferenceCell::new(Value::default_for_type(ty))
}

pub fn instantiate_record(module: &BytecodeModule, type_name: &str) -> VmResult<RecordRef> {
    let user_type = module
        .user_types
        .iter()
        .find(|user_type| user_type.name.eq_ignore_ascii_case(type_name))
        .ok_or_else(|| VmError::runtime(format!("unknown type `{type_name}`")))?;
    let fields = user_type
        .fields
        .iter()
        .map(|field| {
            default_cell_for_decl(
                module,
                field.ty,
                field.array_element_type,
                field.object_class.as_deref(),
                field.fixed_string_len,
            )
        })
        .collect();
    Ok(Rc::new(RefCell::new(RecordValue {
        type_name: user_type.name.clone(),
        fields,
    })))
}
