use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;
use std::rc::Weak;

use crate::bytecode::module::BytecodeModule;
use crate::runtime::com_adapter_contract::ComAdapterContract;
use crate::runtime::record::default_cell_for_decl;
use crate::runtime::reference_cell::ReferenceCell;
use crate::runtime::value::{Value, VariantValue};
use crate::semantic::symbols::ClassSymbol;
use crate::vm::{VmError, VmResult};

#[derive(Debug, Clone, PartialEq)]
pub struct ObjectInstance {
    pub class_name: String,
    pub storage: ObjectStorage,
}

#[derive(Clone)]
pub enum ObjectStorage {
    Fields(Vec<ReferenceCell>),
    Collection(CollectionValue),
    Builtin(BuiltinObjectInstance),
    Com(ComObjectInstance),
    Host(HostObjectInstance),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltinObjectInstance {
    pub name: String,
}

#[derive(Clone)]
pub struct ComObjectInstance {
    pub class_name: String,
    pub adapter: Rc<dyn ComAdapterContract>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostNativeHandleKind {
    Opaque,
    Window,
    Menu,
    Control,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostNativeHandle {
    pub kind: HostNativeHandleKind,
    pub value: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NativeObjectInterop {
    ComInterface {
        type_name: String,
        pointer: usize,
    },
    HostHandle {
        type_name: String,
        handle: HostNativeHandle,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostObjectKind {
    Form,
    Menu,
    ControlArray,
    CommandButton,
    TextBox,
    Label,
    Frame,
    CheckBox,
    OptionButton,
    Timer,
    ListBox,
    ComboBox,
    Image,
    PictureBox,
    App,
    Screen,
    Unknown,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HostProperty {
    pub name: String,
    pub cell: ReferenceCell,
}

#[derive(Clone)]
pub struct HostObjectInstance {
    pub kind: HostObjectKind,
    pub type_name: String,
    pub name: String,
    pub properties: Vec<HostProperty>,
    pub children: Vec<ObjectRef>,
    pub controls: Option<ObjectRef>,
    pub menus: Option<ObjectRef>,
    pub parent: Option<Weak<RefCell<ObjectInstance>>>,
    pub native_handle: Option<HostNativeHandle>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct CollectionValue {
    items: Vec<CollectionEntry>,
}

#[derive(Debug, Clone, PartialEq)]
struct CollectionEntry {
    key: Option<String>,
    value: Value,
}

pub type ObjectRef = Rc<RefCell<ObjectInstance>>;

impl ObjectInstance {
    pub fn new(module: &BytecodeModule, class: &ClassSymbol) -> Self {
        let fields = class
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

        Self {
            class_name: class.name.clone(),
            storage: ObjectStorage::Fields(fields),
        }
    }

    pub fn new_collection() -> Self {
        Self {
            class_name: "Collection".to_string(),
            storage: ObjectStorage::Collection(CollectionValue::default()),
        }
    }

    pub fn new_builtin(name: impl Into<String>) -> Self {
        let name = name.into();
        Self {
            class_name: name.clone(),
            storage: ObjectStorage::Builtin(BuiltinObjectInstance { name }),
        }
    }

    pub fn new_com(adapter: Rc<dyn ComAdapterContract>) -> Self {
        Self {
            class_name: adapter.type_name().to_string(),
            storage: ObjectStorage::Com(ComObjectInstance {
                class_name: adapter.type_name().to_string(),
                adapter,
            }),
        }
    }

    pub fn new_opaque_com(type_name: impl Into<String>, pointer: usize) -> Self {
        let type_name = type_name.into();
        let adapter = Rc::new(OpaqueComAdapter {
            type_name: type_name.clone(),
            pointer,
        });
        Self {
            class_name: type_name,
            storage: ObjectStorage::Com(ComObjectInstance {
                class_name: adapter.type_name().to_string(),
                adapter,
            }),
        }
    }

    pub fn new_host(host: HostObjectInstance) -> Self {
        Self {
            class_name: host.type_name.clone(),
            storage: ObjectStorage::Host(host),
        }
    }

    pub fn field(&self, index: usize) -> VmResult<ReferenceCell> {
        match &self.storage {
            ObjectStorage::Fields(fields) => fields
                .get(index)
                .cloned()
                .ok_or_else(|| VmError::runtime(format!("field index {index} out of range"))),
            ObjectStorage::Collection(_) => Err(VmError::runtime(
                "built-in Collection does not expose field storage",
            )),
            ObjectStorage::Builtin(builtin) => Err(VmError::runtime(format!(
                "built-in object `{}` does not expose field storage",
                builtin.name
            ))),
            ObjectStorage::Com(com) => Err(VmError::runtime(format!(
                "COM-backed object `{}` does not expose internal field storage",
                com.class_name
            ))),
            ObjectStorage::Host(host) => Err(VmError::runtime(format!(
                "host-backed object `{}` does not expose internal field storage",
                host.type_name
            ))),
        }
    }

    pub fn collection(&self) -> VmResult<&CollectionValue> {
        match &self.storage {
            ObjectStorage::Collection(collection) => Ok(collection),
            ObjectStorage::Fields(_)
            | ObjectStorage::Builtin(_)
            | ObjectStorage::Com(_)
            | ObjectStorage::Host(_) => Err(VmError::runtime(format!(
                "class `{}` is not a built-in Collection",
                self.class_name
            ))),
        }
    }

    pub fn collection_mut(&mut self) -> VmResult<&mut CollectionValue> {
        match &mut self.storage {
            ObjectStorage::Collection(collection) => Ok(collection),
            ObjectStorage::Fields(_)
            | ObjectStorage::Builtin(_)
            | ObjectStorage::Com(_)
            | ObjectStorage::Host(_) => Err(VmError::runtime(format!(
                "class `{}` is not a built-in Collection",
                self.class_name
            ))),
        }
    }

    pub fn com(&self) -> VmResult<&ComObjectInstance> {
        match &self.storage {
            ObjectStorage::Com(com) => Ok(com),
            _ => Err(VmError::runtime(format!(
                "class `{}` is not a COM-backed object",
                self.class_name
            ))),
        }
    }

    pub fn host(&self) -> VmResult<&HostObjectInstance> {
        match &self.storage {
            ObjectStorage::Host(host) => Ok(host),
            _ => Err(VmError::runtime(format!(
                "class `{}` is not a host-backed object",
                self.class_name
            ))),
        }
    }

    pub fn host_mut(&mut self) -> VmResult<&mut HostObjectInstance> {
        match &mut self.storage {
            ObjectStorage::Host(host) => Ok(host),
            _ => Err(VmError::runtime(format!(
                "class `{}` is not a host-backed object",
                self.class_name
            ))),
        }
    }

    pub fn is_com_backed(&self) -> bool {
        matches!(self.storage, ObjectStorage::Com(_))
    }

    pub fn is_host_backed(&self) -> bool {
        matches!(self.storage, ObjectStorage::Host(_))
    }

    pub fn native_interop(&self) -> VmResult<NativeObjectInterop> {
        match &self.storage {
            ObjectStorage::Com(com) => {
                let pointer = com.adapter.native_interface_pointer().ok_or_else(|| {
                    VmError::runtime(format!(
                        "COM-backed object `{}` does not expose a native interface pointer",
                        com.class_name
                    ))
                })?;
                Ok(NativeObjectInterop::ComInterface {
                    type_name: com.class_name.clone(),
                    pointer,
                })
            }
            ObjectStorage::Host(host) => host
                .native_handle
                .map(|handle| NativeObjectInterop::HostHandle {
                    type_name: host.type_name.clone(),
                    handle,
                })
                .ok_or_else(|| {
                    VmError::runtime(format!(
                        "host-backed object `{}` does not expose a native handle",
                        host.type_name
                    ))
                }),
            ObjectStorage::Fields(_) => Err(VmError::runtime(format!(
                "internal class `{}` does not expose a native interop pointer",
                self.class_name
            ))),
            ObjectStorage::Collection(_) => Err(VmError::runtime(
                "built-in Collection does not expose a native interop pointer",
            )),
            ObjectStorage::Builtin(builtin) => Err(VmError::runtime(format!(
                "built-in object `{}` does not expose a native interop pointer",
                builtin.name
            ))),
        }
    }
}

impl CollectionValue {
    pub fn count(&self) -> i64 {
        self.items.len() as i64
    }

    pub fn item(&self, selector: &Value) -> VmResult<Value> {
        match collection_selector(selector)? {
            CollectionSelector::Index(index) => self
                .items
                .get(index)
                .map(|entry| Value::Variant(entry.value.clone().into_variant()))
                .ok_or_else(|| VmError::runtime("collection index out of range")),
            CollectionSelector::Key(key) => self
                .items
                .iter()
                .find(|entry| {
                    entry
                        .key
                        .as_ref()
                        .is_some_and(|entry_key| entry_key.eq_ignore_ascii_case(&key))
                })
                .map(|entry| Value::Variant(entry.value.clone().into_variant()))
                .ok_or_else(|| VmError::runtime(format!("collection key `{key}` was not found"))),
        }
    }

    pub fn remove(&mut self, selector: &Value) -> VmResult<()> {
        let index = match collection_selector(selector)? {
            CollectionSelector::Index(index) => index,
            CollectionSelector::Key(key) => self
                .items
                .iter()
                .position(|entry| {
                    entry
                        .key
                        .as_ref()
                        .is_some_and(|entry_key| entry_key.eq_ignore_ascii_case(&key))
                })
                .ok_or_else(|| VmError::runtime(format!("collection key `{key}` was not found")))?,
        };
        if index >= self.items.len() {
            return Err(VmError::runtime("collection index out of range"));
        }
        self.items.remove(index);
        Ok(())
    }

    pub fn add(
        &mut self,
        value: Value,
        key: Option<String>,
        before: Option<Value>,
        after: Option<Value>,
    ) -> VmResult<()> {
        if let Some(key) = key.as_ref() {
            if self.items.iter().any(|entry| {
                entry
                    .key
                    .as_ref()
                    .is_some_and(|existing| existing.eq_ignore_ascii_case(key))
            }) {
                return Err(VmError::runtime(format!(
                    "collection key `{key}` already exists"
                )));
            }
        }

        if before.is_some() && after.is_some() {
            return Err(VmError::runtime(
                "Collection.Add cannot use both Before and After",
            ));
        }

        let insert_at = match (before, after) {
            (Some(before), None) => self.resolve_insert_before(&before)?,
            (None, Some(after)) => self.resolve_insert_after(&after)?,
            (None, None) => self.items.len(),
            (Some(_), Some(_)) => unreachable!(),
        };

        self.items.insert(insert_at, CollectionEntry { key, value });
        Ok(())
    }

    fn resolve_insert_before(&self, selector: &Value) -> VmResult<usize> {
        match collection_selector(selector)? {
            CollectionSelector::Index(index) => {
                if index > self.items.len() {
                    Err(VmError::runtime("collection index out of range"))
                } else {
                    Ok(index)
                }
            }
            CollectionSelector::Key(key) => self
                .items
                .iter()
                .position(|entry| {
                    entry
                        .key
                        .as_ref()
                        .is_some_and(|entry_key| entry_key.eq_ignore_ascii_case(&key))
                })
                .ok_or_else(|| VmError::runtime(format!("collection key `{key}` was not found"))),
        }
    }

    fn resolve_insert_after(&self, selector: &Value) -> VmResult<usize> {
        match collection_selector(selector)? {
            CollectionSelector::Index(index) => {
                let insert_at = index.saturating_add(1);
                if insert_at > self.items.len() {
                    Err(VmError::runtime("collection index out of range"))
                } else {
                    Ok(insert_at)
                }
            }
            CollectionSelector::Key(key) => self
                .items
                .iter()
                .position(|entry| {
                    entry
                        .key
                        .as_ref()
                        .is_some_and(|entry_key| entry_key.eq_ignore_ascii_case(&key))
                })
                .map(|index| index + 1)
                .ok_or_else(|| VmError::runtime(format!("collection key `{key}` was not found"))),
        }
    }
}

enum CollectionSelector {
    Index(usize),
    Key(String),
}

fn collection_selector(value: &Value) -> VmResult<CollectionSelector> {
    match value {
        Value::String(text) => Ok(CollectionSelector::Key(text.to_string())),
        Value::Variant(VariantValue::String(text)) => Ok(CollectionSelector::Key(text.to_string())),
        Value::Integer(index) => one_based_index(i64::from(*index)),
        Value::Long(index) => one_based_index(*index),
        Value::Single(index) => one_based_index(*index as i64),
        Value::Double(index) => one_based_index(*index as i64),
        Value::Variant(VariantValue::Integer(index)) => one_based_index(i64::from(*index)),
        Value::Variant(VariantValue::Long(index)) => one_based_index(*index),
        Value::Variant(VariantValue::Single(index)) => one_based_index(*index as i64),
        Value::Variant(VariantValue::Double(index)) => one_based_index(*index as i64),
        Value::Variant(VariantValue::Empty) => {
            Err(VmError::runtime("collection selector is missing"))
        }
        Value::Variant(VariantValue::Null) => Err(VmError::runtime("invalid use of Null")),
        _ => Err(VmError::runtime(
            "collection selector must be a numeric index or string key",
        )),
    }
}

fn one_based_index(index: i64) -> VmResult<CollectionSelector> {
    if index < 1 {
        return Err(VmError::runtime("collection index must be >= 1"));
    }
    Ok(CollectionSelector::Index((index - 1) as usize))
}

impl fmt::Debug for ObjectStorage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Fields(fields) => f.debug_tuple("Fields").field(fields).finish(),
            Self::Collection(collection) => f.debug_tuple("Collection").field(collection).finish(),
            Self::Builtin(builtin) => f.debug_tuple("Builtin").field(builtin).finish(),
            Self::Com(com) => f.debug_tuple("Com").field(com).finish(),
            Self::Host(host) => f.debug_tuple("Host").field(host).finish(),
        }
    }
}

impl PartialEq for ObjectStorage {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Fields(left), Self::Fields(right)) => left == right,
            (Self::Collection(left), Self::Collection(right)) => left == right,
            (Self::Builtin(left), Self::Builtin(right)) => left == right,
            (Self::Com(left), Self::Com(right)) => left == right,
            (Self::Host(left), Self::Host(right)) => left == right,
            _ => false,
        }
    }
}

impl fmt::Debug for ComObjectInstance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ComObjectInstance")
            .field("class_name", &self.class_name)
            .finish_non_exhaustive()
    }
}

impl PartialEq for ComObjectInstance {
    fn eq(&self, other: &Self) -> bool {
        self.class_name == other.class_name && Rc::ptr_eq(&self.adapter, &other.adapter)
    }
}

impl fmt::Debug for HostObjectInstance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HostObjectInstance")
            .field("kind", &self.kind)
            .field("type_name", &self.type_name)
            .field("name", &self.name)
            .field("properties", &self.properties)
            .field("children", &self.children.len())
            .finish_non_exhaustive()
    }
}

impl PartialEq for HostObjectInstance {
    fn eq(&self, other: &Self) -> bool {
        self.kind == other.kind
            && self.type_name == other.type_name
            && self.name == other.name
            && self.properties == other.properties
            && self.children.len() == other.children.len()
            && self.native_handle == other.native_handle
    }
}

#[derive(Debug)]
struct OpaqueComAdapter {
    type_name: String,
    pointer: usize,
}

impl ComAdapterContract for OpaqueComAdapter {
    fn type_name(&self) -> &str {
        &self.type_name
    }

    fn native_interface_pointer(&self) -> Option<usize> {
        Some(self.pointer)
    }

    fn resolve_member(
        &self,
        dispatch_name: &str,
    ) -> VmResult<crate::runtime::com_adapter_contract::ComDispatchMember> {
        Err(VmError::runtime(format!(
            "opaque COM pointer `{}` does not support member resolution for `{dispatch_name}`",
            self.type_name
        )))
    }

    fn invoke(
        &self,
        member: &crate::runtime::com_adapter_contract::ComDispatchMember,
        _kind: crate::runtime::com_adapter_contract::ComInvocationKind,
        _args: Vec<crate::runtime::com_adapter_contract::AutomationValue>,
    ) -> VmResult<Option<crate::runtime::com_adapter_contract::AutomationValue>> {
        Err(VmError::runtime(format!(
            "opaque COM pointer `{}` does not support invocation of `{}`",
            self.type_name, member.canonical_name
        )))
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use crate::runtime::com_adapter_contract::{
        AutomationValue, ComAdapterContract, ComDispatchMember, ComInvocationKind,
    };
    use crate::runtime::object::ObjectInstance;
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
    fn com_backed_objects_preserve_type_name_and_reject_internal_storage_access() {
        let object = ObjectInstance::new_com(Rc::new(MockComAdapter {
            type_name: "Excel.Application".to_string(),
        }));

        assert_eq!(object.class_name, "Excel.Application");
        assert!(object.is_com_backed());
        assert!(object.field(0).is_err());
        assert!(object.collection().is_err());
        assert_eq!(object.com().unwrap().class_name, "Excel.Application");
    }
}
