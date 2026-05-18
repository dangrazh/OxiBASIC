use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

use crate::runtime::builtin_automation::builtin_automation_host;
use crate::runtime::com_adapter_contract::ComAdapterContract;
use crate::runtime::object::{ObjectInstance, ObjectRef};
use crate::semantic::scope::normalize_name;
use crate::semantic::symbols::{AutomationGlobalInfo, ComTypeInfo};
use crate::vm::{VmError, VmResult};

type AutomationFactory = Rc<dyn Fn() -> VmResult<ObjectRef>>;

pub trait AutomationHost: fmt::Debug {
    fn create_object(
        &self,
        prog_id: &str,
        remote_server: Option<&str>,
    ) -> VmResult<Option<ObjectRef>>;

    fn get_object(
        &self,
        path_name: Option<&str>,
        class_name: Option<&str>,
    ) -> VmResult<Option<ObjectRef>>;

    fn global_object(&self, _name: &str) -> VmResult<Option<ObjectRef>> {
        Ok(None)
    }

    fn known_type_infos(&self) -> Vec<ComTypeInfo> {
        Vec::new()
    }

    fn known_globals(&self) -> Vec<AutomationGlobalInfo> {
        Vec::new()
    }
}

#[derive(Debug, Default)]
pub struct NullAutomationHost;

impl AutomationHost for NullAutomationHost {
    fn create_object(
        &self,
        _prog_id: &str,
        _remote_server: Option<&str>,
    ) -> VmResult<Option<ObjectRef>> {
        Ok(None)
    }

    fn get_object(
        &self,
        _path_name: Option<&str>,
        _class_name: Option<&str>,
    ) -> VmResult<Option<ObjectRef>> {
        Ok(None)
    }
}

#[derive(Default)]
pub struct AutomationRegistry {
    creatable: HashMap<String, AutomationFactory>,
    running_by_class: HashMap<String, AutomationFactory>,
    running_by_path: HashMap<String, AutomationFactory>,
    globals: HashMap<String, AutomationFactory>,
    global_types: HashMap<String, String>,
    type_infos: HashMap<String, ComTypeInfo>,
}

impl fmt::Debug for AutomationRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AutomationRegistry")
            .field("creatable", &self.creatable.keys().collect::<Vec<_>>())
            .field(
                "running_by_class",
                &self.running_by_class.keys().collect::<Vec<_>>(),
            )
            .field(
                "running_by_path",
                &self.running_by_path.keys().collect::<Vec<_>>(),
            )
            .field("globals", &self.globals.keys().collect::<Vec<_>>())
            .field("global_types", &self.global_types)
            .field("type_infos", &self.type_infos.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl AutomationRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_creatable<F>(&mut self, prog_id: impl Into<String>, factory: F)
    where
        F: Fn() -> VmResult<ObjectRef> + 'static,
    {
        self.creatable
            .insert(normalize_name(&prog_id.into()), Rc::new(factory));
    }

    pub fn register_running_class<F>(&mut self, class_name: impl Into<String>, factory: F)
    where
        F: Fn() -> VmResult<ObjectRef> + 'static,
    {
        self.running_by_class
            .insert(normalize_name(&class_name.into()), Rc::new(factory));
    }

    pub fn register_running_path<F>(&mut self, path_name: impl Into<String>, factory: F)
    where
        F: Fn() -> VmResult<ObjectRef> + 'static,
    {
        self.running_by_path
            .insert(normalize_name(&path_name.into()), Rc::new(factory));
    }

    pub fn register_global<F>(&mut self, name: impl Into<String>, factory: F)
    where
        F: Fn() -> VmResult<ObjectRef> + 'static,
    {
        let name = name.into();
        let normalized = normalize_name(&name);
        self.globals.insert(normalized.clone(), Rc::new(factory));
        self.global_types
            .entry(normalized)
            .or_insert_with(|| name.clone());
    }

    pub fn register_global_typed<F>(
        &mut self,
        name: impl Into<String>,
        object_class: impl Into<String>,
        factory: F,
    ) where
        F: Fn() -> VmResult<ObjectRef> + 'static,
    {
        let name = name.into();
        let normalized = normalize_name(&name);
        self.globals.insert(normalized.clone(), Rc::new(factory));
        self.global_types.insert(normalized, object_class.into());
    }

    pub fn register_type_info(&mut self, info: ComTypeInfo) {
        self.type_infos.insert(normalize_name(&info.name), info);
    }

    pub fn register_creatable_adapter<F>(&mut self, prog_id: impl Into<String>, factory: F)
    where
        F: Fn() -> VmResult<Rc<dyn ComAdapterContract>> + 'static,
    {
        self.register_creatable(prog_id, move || Ok(com_object(factory()?)));
    }

    pub fn register_running_class_adapter<F>(&mut self, class_name: impl Into<String>, factory: F)
    where
        F: Fn() -> VmResult<Rc<dyn ComAdapterContract>> + 'static,
    {
        self.register_running_class(class_name, move || Ok(com_object(factory()?)));
    }

    pub fn register_running_path_adapter<F>(&mut self, path_name: impl Into<String>, factory: F)
    where
        F: Fn() -> VmResult<Rc<dyn ComAdapterContract>> + 'static,
    {
        self.register_running_path(path_name, move || Ok(com_object(factory()?)));
    }

    pub fn register_global_adapter<F>(&mut self, name: impl Into<String>, factory: F)
    where
        F: Fn() -> VmResult<Rc<dyn ComAdapterContract>> + 'static,
    {
        self.register_global(name, move || Ok(com_object(factory()?)));
    }

    pub fn register_global_typed_adapter<F>(
        &mut self,
        name: impl Into<String>,
        object_class: impl Into<String>,
        factory: F,
    ) where
        F: Fn() -> VmResult<Rc<dyn ComAdapterContract>> + 'static,
    {
        self.register_global_typed(name, object_class, move || Ok(com_object(factory()?)));
    }
}

impl AutomationHost for AutomationRegistry {
    fn create_object(
        &self,
        prog_id: &str,
        remote_server: Option<&str>,
    ) -> VmResult<Option<ObjectRef>> {
        if remote_server.is_some() {
            return Err(VmError::runtime(
                "remote automation servers are not supported in the current runtime",
            ));
        }
        self.creatable
            .get(&normalize_name(prog_id))
            .map(|factory| factory())
            .transpose()
    }

    fn get_object(
        &self,
        path_name: Option<&str>,
        class_name: Option<&str>,
    ) -> VmResult<Option<ObjectRef>> {
        if let Some(path_name) = path_name {
            if let Some(factory) = self.running_by_path.get(&normalize_name(path_name)) {
                return factory().map(Some);
            }
        }
        if let Some(class_name) = class_name {
            if let Some(factory) = self.running_by_class.get(&normalize_name(class_name)) {
                return factory().map(Some);
            }
        }
        Ok(None)
    }

    fn global_object(&self, name: &str) -> VmResult<Option<ObjectRef>> {
        self.globals
            .get(&normalize_name(name))
            .map(|factory| factory())
            .transpose()
    }

    fn known_type_infos(&self) -> Vec<ComTypeInfo> {
        self.type_infos.values().cloned().collect()
    }

    fn known_globals(&self) -> Vec<AutomationGlobalInfo> {
        self.global_types
            .iter()
            .map(|(name, object_class)| AutomationGlobalInfo {
                name: name.clone(),
                object_class: object_class.clone(),
            })
            .collect()
    }
}

pub fn default_automation_host() -> Rc<dyn AutomationHost> {
    builtin_automation_host()
}

fn com_object(adapter: Rc<dyn ComAdapterContract>) -> ObjectRef {
    Rc::new(RefCell::new(ObjectInstance::new_com(adapter)))
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use crate::frontend::ast::{ParamMode, ProcedureKind};
    use crate::runtime::automation::{AutomationHost, AutomationRegistry};
    use crate::runtime::com_adapter_contract::{
        AutomationValue, ComAdapterContract, ComDispatchMember, ComInvocationKind,
    };
    use crate::semantic::symbols::{
        ComMemberInfo, ComTypeInfo, ConstantValueSymbol, ParameterSymbol,
    };
    use crate::semantic::types::TypeSymbol;
    use crate::vm::VmResult;

    #[derive(Debug)]
    struct MockComAdapter;

    impl ComAdapterContract for MockComAdapter {
        fn type_name(&self) -> &str {
            "Demo.Counter"
        }

        fn resolve_member(&self, dispatch_name: &str) -> VmResult<ComDispatchMember> {
            Ok(ComDispatchMember {
                dispatch_id: i32::from(!dispatch_name.is_empty()),
                canonical_name: dispatch_name.to_string(),
            })
        }

        fn invoke(
            &self,
            _member: &ComDispatchMember,
            _kind: ComInvocationKind,
            _args: Vec<AutomationValue>,
        ) -> VmResult<Option<AutomationValue>> {
            Ok(None)
        }
    }

    #[test]
    fn registry_creates_and_gets_registered_objects() {
        let mut registry = AutomationRegistry::new();
        registry.register_creatable_adapter("Demo.Counter", || Ok(Rc::new(MockComAdapter)));
        registry.register_running_class_adapter("Demo.Counter", || Ok(Rc::new(MockComAdapter)));
        registry.register_running_path_adapter("book1.xlsm", || Ok(Rc::new(MockComAdapter)));
        registry.register_global_adapter("Application", || Ok(Rc::new(MockComAdapter)));
        registry.register_type_info(ComTypeInfo {
            name: "Demo.Counter".to_string(),
            members: vec![ComMemberInfo {
                name: "Value".to_string(),
                dispatch_name: "Value".to_string(),
                kind: ProcedureKind::PropertyGet,
                params: vec![ParameterSymbol {
                    name: "index".to_string(),
                    ty: TypeSymbol::Long,
                    mode: ParamMode::ByVal,
                    is_optional: true,
                    is_param_array: false,
                    default_value: Some(ConstantValueSymbol::Integer(0)),
                    array_element_type: None,
                    object_class: None,
                    fixed_string_len: None,
                }],
                return_type: TypeSymbol::Long,
                return_object_class: None,
                is_default: false,
            }],
        });

        let created = registry.create_object("Demo.Counter", None).unwrap();
        assert!(created.is_some());

        let running = registry.get_object(None, Some("Demo.Counter")).unwrap();
        assert!(running.is_some());

        let path = registry.get_object(Some("book1.xlsm"), None).unwrap();
        assert!(path.is_some());

        let global = registry.global_object("Application").unwrap();
        assert!(global.is_some());
        assert_eq!(registry.known_type_infos().len(), 1);
    }
}
