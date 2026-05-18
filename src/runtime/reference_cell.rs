use std::cell::RefCell;
use std::rc::Rc;

use crate::runtime::value::{Value, VariantValue};

#[derive(Debug, Clone)]
pub struct ReferenceCell {
    value: Rc<RefCell<Value>>,
    fixed_string_len: Option<usize>,
}

impl ReferenceCell {
    pub fn new(value: Value) -> Self {
        Self::with_fixed_string_len(value, None)
    }

    pub fn with_fixed_string_len(value: Value, fixed_string_len: Option<usize>) -> Self {
        Self {
            value: Rc::new(RefCell::new(normalize_for_storage(value, fixed_string_len))),
            fixed_string_len,
        }
    }

    pub fn new_fixed_string(len: usize) -> Self {
        Self::with_fixed_string_len(Value::String(Rc::from("")), Some(len))
    }

    pub fn get(&self) -> Value {
        self.value.borrow().clone()
    }

    pub fn set(&self, value: Value) {
        *self.value.borrow_mut() = normalize_for_storage(value, self.fixed_string_len);
    }

    pub fn fixed_string_len(&self) -> Option<usize> {
        self.fixed_string_len
    }
}

impl PartialEq for ReferenceCell {
    fn eq(&self, other: &Self) -> bool {
        self.get() == other.get()
    }
}

fn normalize_for_storage(value: Value, fixed_string_len: Option<usize>) -> Value {
    match fixed_string_len {
        Some(len) => match value {
            Value::String(text) => Value::String(normalize_fixed_string(&text, len).into()),
            Value::Variant(VariantValue::String(text)) => {
                Value::String(normalize_fixed_string(&text, len).into())
            }
            other => other,
        },
        None => value,
    }
}

fn normalize_fixed_string(text: &str, len: usize) -> String {
    let current_len = text.chars().count();
    if current_len > len {
        text.chars().take(len).collect()
    } else if current_len < len {
        let mut result = text.to_string();
        result.push_str(&" ".repeat(len - current_len));
        result
    } else {
        text.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::ReferenceCell;
    use crate::runtime::value::Value;
    use std::rc::Rc;

    #[test]
    fn fixed_length_cells_pad_and_truncate_assignments() {
        let cell = ReferenceCell::new_fixed_string(4);
        assert_eq!(cell.get(), Value::String(Rc::from("    ")));

        cell.set(Value::String(Rc::from("ab")));
        assert_eq!(cell.get(), Value::String(Rc::from("ab  ")));

        cell.set(Value::String(Rc::from("abcdef")));
        assert_eq!(cell.get(), Value::String(Rc::from("abcd")));
    }
}
