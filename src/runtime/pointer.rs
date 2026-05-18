use crate::runtime::object::ObjectRef;
use crate::runtime::reference_cell::ReferenceCell;
use crate::runtime::value::{Value, VariantValue};
use crate::vm::{VmError, VmResult};

#[derive(Default)]
pub struct PointerState {
    bindings: Vec<PointerBinding>,
}

impl PointerState {
    pub fn var_ptr(&mut self, cell: ReferenceCell) -> VmResult<i64> {
        match cell.get() {
            Value::Integer(value) => {
                let mut storage = Box::new(value);
                let address = storage.as_mut() as *mut i32 as usize as i64;
                self.bindings
                    .push(PointerBinding::Integer { cell, storage });
                Ok(address)
            }
            Value::Long(value) => {
                let mut storage = Box::new(value as i32);
                let address = storage.as_mut() as *mut i32 as usize as i64;
                self.bindings.push(PointerBinding::Long { cell, storage });
                Ok(address)
            }
            Value::Boolean(value) => {
                let mut storage = Box::new(if value { -1 } else { 0 });
                let address = storage.as_mut() as *mut i32 as usize as i64;
                self.bindings
                    .push(PointerBinding::Boolean { cell, storage });
                Ok(address)
            }
            Value::Single(value) => {
                let mut storage = Box::new(value);
                let address = storage.as_mut() as *mut f32 as usize as i64;
                self.bindings.push(PointerBinding::Single { cell, storage });
                Ok(address)
            }
            Value::Double(value) => {
                let mut storage = Box::new(value);
                let address = storage.as_mut() as *mut f64 as usize as i64;
                self.bindings.push(PointerBinding::Double { cell, storage });
                Ok(address)
            }
            Value::Date(value) => {
                let mut storage = Box::new(value);
                let address = storage.as_mut() as *mut f64 as usize as i64;
                self.bindings.push(PointerBinding::Date { cell, storage });
                Ok(address)
            }
            Value::Currency(value) => {
                let mut storage = Box::new(value);
                let address = storage.as_mut() as *mut i64 as usize as i64;
                self.bindings
                    .push(PointerBinding::Currency { cell, storage });
                Ok(address)
            }
            Value::String(text) => self.bind_wide_string(cell, text),
            Value::Variant(variant) => match variant {
                VariantValue::Integer(value) => {
                    self.var_ptr(ReferenceCell::new(Value::Integer(value)))
                }
                VariantValue::Long(value) => self.var_ptr(ReferenceCell::new(Value::Long(value))),
                VariantValue::Boolean(value) => {
                    self.var_ptr(ReferenceCell::new(Value::Boolean(value)))
                }
                VariantValue::Single(value) => {
                    self.var_ptr(ReferenceCell::new(Value::Single(value)))
                }
                VariantValue::Double(value) => {
                    self.var_ptr(ReferenceCell::new(Value::Double(value)))
                }
                VariantValue::Date(value) => self.var_ptr(ReferenceCell::new(Value::Date(value))),
                VariantValue::Currency(value) => {
                    self.var_ptr(ReferenceCell::new(Value::Currency(value)))
                }
                VariantValue::String(text) => self.bind_wide_string(cell, text),
                other => Err(VmError::runtime(format!(
                    "VarPtr does not support value type `{}`",
                    other.ty()
                ))),
            },
            other => Err(VmError::runtime(format!(
                "VarPtr does not support value type `{}`",
                other.ty()
            ))),
        }
    }

    pub fn str_ptr(&mut self, cell: ReferenceCell) -> VmResult<i64> {
        match cell.get() {
            Value::String(text) => self.bind_wide_string(cell, text),
            Value::Variant(VariantValue::String(text)) => self.bind_wide_string(cell, text),
            other => Err(VmError::runtime(format!(
                "StrPtr expects a String-compatible value, got `{}`",
                other.ty()
            ))),
        }
    }

    pub fn obj_ptr(&mut self, object: Option<ObjectRef>) -> i64 {
        object
            .as_ref()
            .map(|value| std::rc::Rc::as_ptr(value) as usize as i64)
            .unwrap_or(0)
    }

    pub fn write_back_all(&self) {
        for binding in &self.bindings {
            binding.write_back();
        }
    }

    pub fn resolve_wide_string(&self, pointer: i64) -> Option<String> {
        self.bindings.iter().find_map(|binding| match binding {
            PointerBinding::WideString { storage, .. }
                if storage.as_ptr() as usize as i64 == pointer =>
            {
                let nul = storage.iter().position(|ch| *ch == 0).unwrap_or(storage.len());
                Some(String::from_utf16_lossy(&storage[..nul]))
            }
            _ => None,
        })
    }

    fn bind_wide_string(&mut self, cell: ReferenceCell, text: impl AsRef<str>) -> VmResult<i64> {
        let mut storage = text.as_ref().encode_utf16().collect::<Vec<_>>();
        storage.push(0);
        let address = storage.as_mut_ptr() as usize as i64;
        self.bindings
            .push(PointerBinding::WideString { cell, storage });
        Ok(address)
    }
}

enum PointerBinding {
    Integer {
        cell: ReferenceCell,
        storage: Box<i32>,
    },
    Long {
        cell: ReferenceCell,
        storage: Box<i32>,
    },
    Boolean {
        cell: ReferenceCell,
        storage: Box<i32>,
    },
    Single {
        cell: ReferenceCell,
        storage: Box<f32>,
    },
    Double {
        cell: ReferenceCell,
        storage: Box<f64>,
    },
    Date {
        cell: ReferenceCell,
        storage: Box<f64>,
    },
    Currency {
        cell: ReferenceCell,
        storage: Box<i64>,
    },
    WideString {
        cell: ReferenceCell,
        storage: Vec<u16>,
    },
}

impl PointerBinding {
    fn write_back(&self) {
        match self {
            Self::Integer { cell, storage } => cell.set(Value::Integer(**storage)),
            Self::Long { cell, storage } => cell.set(Value::Long(i64::from(**storage))),
            Self::Boolean { cell, storage } => cell.set(Value::Boolean(**storage != 0)),
            Self::Single { cell, storage } => cell.set(Value::Single(**storage)),
            Self::Double { cell, storage } => cell.set(Value::Double(**storage)),
            Self::Date { cell, storage } => cell.set(Value::Date(**storage)),
            Self::Currency { cell, storage } => cell.set(Value::Currency(**storage)),
            Self::WideString { cell, storage } => {
                let nul = storage
                    .iter()
                    .position(|ch| *ch == 0)
                    .unwrap_or(storage.len());
                let text = String::from_utf16_lossy(&storage[..nul]);
                cell.set(Value::String(text.into()));
            }
        }
    }
}
