use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::frontend::ast::{ParamMode, ProcedureKind};
use crate::runtime::array::ArrayDimension;
use crate::runtime::automation::{AutomationHost, AutomationRegistry};
use crate::runtime::builtin_regexp::register_builtin_regexp;
use crate::runtime::com_adapter_contract::{
    AutomationArray, AutomationValue, ComAdapterContract, ComDispatchMember, ComInvocationKind,
};
use crate::runtime::object::ObjectInstance;
use crate::semantic::symbols::{ComMemberInfo, ComTypeInfo, ParameterSymbol};
use crate::semantic::types::TypeSymbol;
use crate::vm::{VmError, VmResult};

pub fn builtin_automation_host() -> Rc<dyn AutomationHost> {
    let mut registry = AutomationRegistry::new();
    registry.register_creatable_adapter("Scripting.Dictionary", || {
        Ok(ScriptingDictionaryAdapter::rc())
    });
    registry.register_type_info(scripting_dictionary_type_info());
    register_builtin_regexp(&mut registry);
    Rc::new(registry)
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum DictionaryKey {
    Empty,
    Null,
    Integer(i32),
    Long(i64),
    Double(u64),
    Boolean(bool),
    String(String),
    Object(Option<*const RefCell<ObjectInstance>>),
}

#[derive(Debug, Clone)]
struct DictionaryEntry {
    original_key: AutomationValue,
    value: AutomationValue,
}

#[derive(Debug, Clone, Default)]
struct ScriptingDictionaryState {
    compare_mode: i64,
    entries: Vec<DictionaryEntry>,
    index_by_key: HashMap<DictionaryKey, usize>,
}

#[derive(Debug, Clone, Default)]
pub struct ScriptingDictionaryAdapter {
    state: Rc<RefCell<ScriptingDictionaryState>>,
}

impl ScriptingDictionaryAdapter {
    pub fn rc() -> Rc<dyn ComAdapterContract> {
        Rc::new(Self::default())
    }

    fn dictionary_key_with_mode(
        value: &AutomationValue,
        compare_mode: i64,
    ) -> VmResult<DictionaryKey> {
        match value {
            AutomationValue::Empty | AutomationValue::Missing => Ok(DictionaryKey::Empty),
            AutomationValue::Null => Ok(DictionaryKey::Null),
            AutomationValue::Integer(value) => Ok(DictionaryKey::Integer(*value)),
            AutomationValue::Long(value) => Ok(DictionaryKey::Long(*value)),
            AutomationValue::Single(value) => Ok(DictionaryKey::Double((*value as f64).to_bits())),
            AutomationValue::Double(value) => Ok(DictionaryKey::Double(value.to_bits())),
            AutomationValue::Date(value) => Ok(DictionaryKey::Double(value.to_bits())),
            AutomationValue::Currency(value) => Ok(DictionaryKey::Long(*value)),
            AutomationValue::Decimal(value) => Ok(DictionaryKey::Double(value.to_bits())),
            AutomationValue::Boolean(value) => Ok(DictionaryKey::Boolean(*value)),
            AutomationValue::String(value) => Ok(DictionaryKey::String(if compare_mode == 1 {
                value.to_ascii_lowercase()
            } else {
                value.clone()
            })),
            AutomationValue::Object(object) => Ok(DictionaryKey::Object(
                object.as_ref().map(Rc::as_ptr),
            )),
            AutomationValue::Error(value) => Ok(DictionaryKey::Long(i64::from(*value))),
            AutomationValue::Array(_) => Err(VmError::runtime(
                "Scripting.Dictionary does not support array keys",
            )),
        }
    }

    fn dictionary_key(&self, value: &AutomationValue) -> VmResult<DictionaryKey> {
        Self::dictionary_key_with_mode(value, self.state.borrow().compare_mode)
    }

    fn rebuild_index_locked(state: &mut ScriptingDictionaryState) -> VmResult<()> {
        state.index_by_key.clear();
        for (index, entry) in state.entries.iter().enumerate() {
            let key = Self::dictionary_key_with_mode(&entry.original_key, state.compare_mode)?;
            if state.index_by_key.insert(key, index).is_some() {
                return Err(VmError::runtime(
                    "Scripting.Dictionary contains duplicate keys for the current CompareMode",
                ));
            }
        }
        Ok(())
    }

    fn item_get(&self, key: &AutomationValue) -> VmResult<AutomationValue> {
        let dict_key = self.dictionary_key(key)?;
        let state = self.state.borrow();
        let index = state
            .index_by_key
            .get(&dict_key)
            .copied()
            .ok_or_else(|| VmError::runtime("Scripting.Dictionary key was not found"))?;
        Ok(state.entries[index].value.clone())
    }

    fn item_set(&self, key: AutomationValue, value: AutomationValue) -> VmResult<()> {
        let dict_key = self.dictionary_key(&key)?;
        let mut state = self.state.borrow_mut();
        if let Some(index) = state.index_by_key.get(&dict_key).copied() {
            state.entries[index].value = value;
        } else {
            let index = state.entries.len();
            state.entries.push(DictionaryEntry {
                original_key: key,
                value,
            });
            state.index_by_key.insert(dict_key, index);
        }
        Ok(())
    }

    fn add(&self, key: AutomationValue, value: AutomationValue) -> VmResult<()> {
        let dict_key = self.dictionary_key(&key)?;
        let mut state = self.state.borrow_mut();
        if state.index_by_key.contains_key(&dict_key) {
            return Err(VmError::runtime(
                "Scripting.Dictionary.Add cannot insert a duplicate key",
            ));
        }
        let index = state.entries.len();
        state.entries.push(DictionaryEntry {
            original_key: key,
            value,
        });
        state.index_by_key.insert(dict_key, index);
        Ok(())
    }

    fn exists(&self, key: &AutomationValue) -> VmResult<bool> {
        let dict_key = self.dictionary_key(key)?;
        Ok(self.state.borrow().index_by_key.contains_key(&dict_key))
    }

    fn set_compare_mode(&self, compare_mode: i64) -> VmResult<()> {
        if compare_mode != 0 && compare_mode != 1 {
            return Err(VmError::runtime(
                "Scripting.Dictionary.CompareMode only supports vbBinaryCompare (0) and vbTextCompare (1)",
            ));
        }
        let mut state = self.state.borrow_mut();
        if state.compare_mode == compare_mode {
            return Ok(());
        }
        state.compare_mode = compare_mode;
        Self::rebuild_index_locked(&mut state)
    }

    fn remove(&self, key: &AutomationValue) -> VmResult<()> {
        let dict_key = self.dictionary_key(key)?;
        let mut state = self.state.borrow_mut();
        let Some(index) = state.index_by_key.remove(&dict_key) else {
            return Err(VmError::runtime("Scripting.Dictionary key was not found"));
        };
        state.entries.remove(index);
        Self::rebuild_index_locked(&mut state)
    }

    fn remove_all(&self) {
        let mut state = self.state.borrow_mut();
        state.entries.clear();
        state.index_by_key.clear();
    }

    fn array_from_entries(values: Vec<AutomationValue>) -> AutomationValue {
        let upper = values.len() as i32 - 1;
        AutomationValue::Array(AutomationArray {
            dimensions: vec![ArrayDimension { lower: 0, upper }],
            values,
        })
    }
}

impl ComAdapterContract for ScriptingDictionaryAdapter {
    fn type_name(&self) -> &str {
        "Dictionary"
    }

    fn resolve_member(&self, dispatch_name: &str) -> VmResult<ComDispatchMember> {
        let dispatch_id = match dispatch_name.to_ascii_lowercase().as_str() {
            "add" => 1,
            "comparemode" => 2,
            "count" => 3,
            "exists" => 4,
            "item" => 5,
            "items" => 6,
            "keys" => 7,
            "remove" => 8,
            "removeall" => 9,
            _ => {
                return Err(VmError::runtime(format!(
                    "member `{dispatch_name}` not found on Scripting.Dictionary"
                )));
            }
        };
        Ok(ComDispatchMember {
            dispatch_id,
            canonical_name: dispatch_name.to_string(),
        })
    }

    fn invoke(
        &self,
        member: &ComDispatchMember,
        kind: ComInvocationKind,
        args: Vec<AutomationValue>,
    ) -> VmResult<Option<AutomationValue>> {
        match (member.dispatch_id, kind) {
            (1, ComInvocationKind::MethodInvoke) => {
                if args.len() < 2 || args.len() > 4 {
                    return Err(VmError::runtime(
                        "Scripting.Dictionary.Add expects Key, Item, [Before], [After]",
                    ));
                }
                self.add(args[0].clone(), args[1].clone())?;
                Ok(None)
            }
            (2, ComInvocationKind::PropertyGet) | (2, ComInvocationKind::MethodInvoke) => {
                Ok(Some(AutomationValue::Long(self.state.borrow().compare_mode)))
            }
            (2, ComInvocationKind::PropertyLet) => {
                let [value] = args.as_slice() else {
                    return Err(VmError::runtime(
                        "Scripting.Dictionary.CompareMode expects one value",
                    ));
                };
                let compare_mode = match value {
                    AutomationValue::Integer(value) => i64::from(*value),
                    AutomationValue::Long(value) => *value,
                    _ => {
                        return Err(VmError::runtime(
                            "Scripting.Dictionary.CompareMode expects an integer value",
                        ))
                    }
                };
                self.set_compare_mode(compare_mode)?;
                Ok(None)
            }
            (3, ComInvocationKind::PropertyGet) | (3, ComInvocationKind::MethodInvoke) => Ok(
                Some(AutomationValue::Long(self.state.borrow().entries.len() as i64)),
            ),
            (4, ComInvocationKind::MethodInvoke) => {
                let [key] = args.as_slice() else {
                    return Err(VmError::runtime(
                        "Scripting.Dictionary.Exists expects one key argument",
                    ));
                };
                Ok(Some(AutomationValue::Boolean(self.exists(key)?)))
            }
            (5, ComInvocationKind::PropertyGet) => {
                let [key] = args.as_slice() else {
                    return Err(VmError::runtime(
                        "Scripting.Dictionary.Item expects one key argument",
                    ));
                };
                Ok(Some(self.item_get(key)?))
            }
            (5, ComInvocationKind::MethodInvoke) => match args.as_slice() {
                [key] => Ok(Some(self.item_get(key)?)),
                [key, value] => {
                    self.item_set(key.clone(), value.clone())?;
                    Ok(None)
                }
                _ => Err(VmError::runtime(
                    "Scripting.Dictionary.Item expects key or key/value arguments",
                )),
            },
            (5, ComInvocationKind::PropertyLet) | (5, ComInvocationKind::PropertySet) => {
                let [key, value] = args.as_slice() else {
                    return Err(VmError::runtime(
                        "Scripting.Dictionary.Item expects key and value arguments",
                    ));
                };
                self.item_set(key.clone(), value.clone())?;
                Ok(None)
            }
            (6, ComInvocationKind::MethodInvoke) => {
                let state = self.state.borrow();
                Ok(Some(Self::array_from_entries(
                    state.entries.iter().map(|entry| entry.value.clone()).collect(),
                )))
            }
            (7, ComInvocationKind::MethodInvoke) => {
                let state = self.state.borrow();
                Ok(Some(Self::array_from_entries(
                    state
                        .entries
                        .iter()
                        .map(|entry| entry.original_key.clone())
                        .collect(),
                )))
            }
            (8, ComInvocationKind::MethodInvoke) => {
                let [key] = args.as_slice() else {
                    return Err(VmError::runtime(
                        "Scripting.Dictionary.Remove expects one key argument",
                    ));
                };
                self.remove(key)?;
                Ok(None)
            }
            (9, ComInvocationKind::MethodInvoke) => {
                self.remove_all();
                Ok(None)
            }
            _ => Err(VmError::runtime(format!(
                "unsupported invocation on Scripting.Dictionary member `{}`",
                member.canonical_name
            ))),
        }
    }

    fn default_member_name(&self) -> Option<&str> {
        Some("Item")
    }
}

pub fn scripting_dictionary_type_info() -> ComTypeInfo {
    ComTypeInfo {
        name: "Scripting.Dictionary".to_string(),
        members: vec![
            sub(
                "Add",
                vec![
                    param("Key", TypeSymbol::Variant),
                    param("Item", TypeSymbol::Variant),
                ],
            ),
            property_get("CompareMode", TypeSymbol::Long, None, false),
            property_let("CompareMode", vec![param("rhs", TypeSymbol::Long)], false),
            property_get("Count", TypeSymbol::Long, None, false),
            function(
                "Exists",
                vec![param("Key", TypeSymbol::Variant)],
                TypeSymbol::Boolean,
                None,
                false,
            ),
            property_get("Item", TypeSymbol::Variant, None, true)
                .with_params(vec![param("Key", TypeSymbol::Variant)]),
            property_let(
                "Item",
                vec![param("Key", TypeSymbol::Variant), param("rhs", TypeSymbol::Variant)],
                true,
            ),
            property_set(
                "Item",
                vec![param("Key", TypeSymbol::Variant), param("rhs", TypeSymbol::Object)],
                true,
            ),
            function("Items", Vec::new(), TypeSymbol::Variant, None, false),
            function("Keys", Vec::new(), TypeSymbol::Variant, None, false),
            sub("Remove", vec![param("Key", TypeSymbol::Variant)]),
            sub("RemoveAll", Vec::new()),
        ],
    }
}

trait MemberBuilder {
    fn with_params(self, params: Vec<ParameterSymbol>) -> Self;
}

impl MemberBuilder for ComMemberInfo {
    fn with_params(mut self, params: Vec<ParameterSymbol>) -> Self {
        self.params = params;
        self
    }
}

fn property_get(
    name: &str,
    return_type: TypeSymbol,
    return_object_class: Option<&str>,
    is_default: bool,
) -> ComMemberInfo {
    ComMemberInfo {
        name: name.to_string(),
        dispatch_name: name.to_string(),
        kind: ProcedureKind::PropertyGet,
        params: Vec::new(),
        return_type,
        return_object_class: return_object_class.map(str::to_string),
        is_default,
    }
}

fn property_let(name: &str, params: Vec<ParameterSymbol>, is_default: bool) -> ComMemberInfo {
    ComMemberInfo {
        name: name.to_string(),
        dispatch_name: name.to_string(),
        kind: ProcedureKind::PropertyLet,
        params,
        return_type: TypeSymbol::Void,
        return_object_class: None,
        is_default,
    }
}

fn property_set(name: &str, params: Vec<ParameterSymbol>, is_default: bool) -> ComMemberInfo {
    ComMemberInfo {
        name: name.to_string(),
        dispatch_name: name.to_string(),
        kind: ProcedureKind::PropertySet,
        params,
        return_type: TypeSymbol::Void,
        return_object_class: None,
        is_default,
    }
}

fn function(
    name: &str,
    params: Vec<ParameterSymbol>,
    return_type: TypeSymbol,
    return_object_class: Option<&str>,
    is_default: bool,
) -> ComMemberInfo {
    ComMemberInfo {
        name: name.to_string(),
        dispatch_name: name.to_string(),
        kind: ProcedureKind::Function,
        params,
        return_type,
        return_object_class: return_object_class.map(str::to_string),
        is_default,
    }
}

fn sub(name: &str, params: Vec<ParameterSymbol>) -> ComMemberInfo {
    ComMemberInfo {
        name: name.to_string(),
        dispatch_name: name.to_string(),
        kind: ProcedureKind::Sub,
        params,
        return_type: TypeSymbol::Void,
        return_object_class: None,
        is_default: false,
    }
}

fn param(name: &str, ty: TypeSymbol) -> ParameterSymbol {
    ParameterSymbol {
        name: name.to_string(),
        ty,
        mode: ParamMode::ByVal,
        is_optional: false,
        is_param_array: false,
        default_value: None,
        array_element_type: None,
        object_class: None,
        fixed_string_len: None,
    }
}

#[cfg(test)]
mod tests {
    use crate::runtime::builtin_automation::ScriptingDictionaryAdapter;
    use crate::runtime::com_adapter_contract::{
        AutomationValue, ComAdapterContract, ComInvocationKind,
    };

    #[test]
    fn dictionary_supports_item_exists_and_compare_mode() {
        let adapter = ScriptingDictionaryAdapter::default();
        let add = adapter.resolve_member("Add").unwrap();
        adapter
            .invoke(
                &add,
                ComInvocationKind::MethodInvoke,
                vec![
                    AutomationValue::String("Key".to_string()),
                    AutomationValue::Long(7),
                ],
            )
            .unwrap();

        let exists = adapter.resolve_member("Exists").unwrap();
        assert_eq!(
            adapter
                .invoke(
                    &exists,
                    ComInvocationKind::MethodInvoke,
                    vec![AutomationValue::String("Key".to_string())],
                )
                .unwrap(),
            Some(AutomationValue::Boolean(true))
        );

        let compare_mode = adapter.resolve_member("CompareMode").unwrap();
        adapter
            .invoke(
                &compare_mode,
                ComInvocationKind::PropertyLet,
                vec![AutomationValue::Long(1)],
            )
            .unwrap();
        assert_eq!(
            adapter
                .invoke(
                    &exists,
                    ComInvocationKind::MethodInvoke,
                    vec![AutomationValue::String("key".to_string())],
                )
                .unwrap(),
            Some(AutomationValue::Boolean(true))
        );
    }

    #[test]
    fn dictionary_supports_default_member_set_via_method_invoke_shape() {
        let adapter = ScriptingDictionaryAdapter::default();
        let item = adapter.resolve_member("Item").unwrap();

        adapter
            .invoke(
                &item,
                ComInvocationKind::MethodInvoke,
                vec![
                    AutomationValue::String("key".to_string()),
                    AutomationValue::Long(42),
                ],
            )
            .unwrap();

        assert_eq!(
            adapter
                .invoke(
                    &item,
                    ComInvocationKind::MethodInvoke,
                    vec![AutomationValue::String("key".to_string())],
                )
                .unwrap(),
            Some(AutomationValue::Long(42))
        );
    }

    #[test]
    fn dictionary_runtime_type_name_matches_vbscript_behavior() {
        let adapter = ScriptingDictionaryAdapter::default();
        assert_eq!(adapter.type_name(), "Dictionary");
    }
}
