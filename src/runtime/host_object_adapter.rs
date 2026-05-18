use crate::bytecode::module::BytecodeModule;
use crate::runtime::internal_object_adapter::InternalObjectAdapter;
use crate::runtime::object::ObjectRef;
use crate::runtime::object_adapter::{
    ObjectAdapter, ObjectBuiltinDispatch, ObjectFieldDispatch, ObjectGetDispatch,
    ObjectInvokeDispatch, ObjectProcedureDispatch, ObjectSetDispatch,
};
use crate::runtime::reference_cell::ReferenceCell;
use crate::runtime::value::Value;
use crate::semantic::scope::normalize_name;
use crate::semantic::types::TypeSymbol;
use crate::vm::{VmError, VmResult};

pub struct HostObjectAdapter<'a> {
    module: &'a BytecodeModule,
    object: ObjectRef,
}

impl<'a> HostObjectAdapter<'a> {
    pub fn new(module: &'a BytecodeModule, object: ObjectRef) -> Self {
        Self { module, object }
    }

    fn property_dispatch(&self, name: &str) -> VmResult<Option<ObjectFieldDispatch>> {
        let object = self.object.borrow();
        let host = object.host()?;
        if host.kind == crate::runtime::object::HostObjectKind::ControlArray
            && normalize_name(name) == normalize_name("count")
        {
            return Ok(Some(ObjectFieldDispatch {
                name: "Count".to_string(),
                ty: TypeSymbol::Long,
                cell: ReferenceCell::new(Value::Long(host.children.len() as i64)),
            }));
        }
        if normalize_name(name) == normalize_name("parent") {
            let value = Value::Object(host.parent.as_ref().and_then(|parent| parent.upgrade()));
            return Ok(Some(ObjectFieldDispatch {
                name: "Parent".to_string(),
                ty: TypeSymbol::Object,
                cell: ReferenceCell::new(value),
            }));
        }
        if normalize_name(name) == normalize_name("controls") {
            let value = Value::Object(host.controls.clone());
            return Ok(Some(ObjectFieldDispatch {
                name: "Controls".to_string(),
                ty: TypeSymbol::Object,
                cell: ReferenceCell::new(value),
            }));
        }
        if normalize_name(name) == normalize_name("menus") {
            let value = Value::Object(host.menus.clone());
            return Ok(Some(ObjectFieldDispatch {
                name: "Menus".to_string(),
                ty: TypeSymbol::Object,
                cell: ReferenceCell::new(value),
            }));
        }
        if let Some(property) = host
            .properties
            .iter()
            .find(|property| normalize_name(&property.name) == normalize_name(name))
        {
            return Ok(Some(ObjectFieldDispatch {
                name: property.name.clone(),
                ty: property.cell.get().ty(),
                cell: property.cell.clone(),
            }));
        }
        if let Some(child) = host.children.iter().find(|child| {
            child
                .borrow()
                .host()
                .map(|host| normalize_name(&host.name) == normalize_name(name))
                .unwrap_or(false)
        }) {
            return Ok(Some(ObjectFieldDispatch {
                name: name.to_string(),
                ty: TypeSymbol::Object,
                cell: ReferenceCell::new(Value::Object(Some(child.clone()))),
            }));
        }
        Ok(None)
    }

    fn backing_procedure(
        &self,
        name: &str,
        getter_only: bool,
    ) -> VmResult<Option<ObjectProcedureDispatch>> {
        let Some(backing) = self.backing_instance()? else {
            return Ok(None);
        };
        let adapter = InternalObjectAdapter::new(self.module, backing);
        let dispatch = if getter_only {
            match adapter.resolve_get(name) {
                Ok(ObjectGetDispatch::Procedure(procedure)) => Some(procedure),
                _ => None,
            }
        } else {
            match adapter.resolve_invoke(name) {
                Ok(ObjectInvokeDispatch::Procedure(procedure)) => Some(procedure),
                _ => None,
            }
        };
        Ok(dispatch)
    }

    fn backing_instance(&self) -> VmResult<Option<ObjectRef>> {
        let object = self.object.borrow();
        let host = object.host()?;
        Ok(host.properties.iter().find_map(|property| {
            (normalize_name(&property.name) == normalize_name("__backing"))
                .then(|| property.cell.get())
                .and_then(|value| match value {
                    Value::Object(Some(object)) => Some(object),
                    _ => None,
                })
        }))
    }
}

impl ObjectAdapter for HostObjectAdapter<'_> {
    fn class_name(&self) -> String {
        self.object.borrow().class_name.clone()
    }

    fn has_member(&self, name: &str) -> bool {
        self.property_dispatch(name).ok().flatten().is_some()
            || self.backing_procedure(name, true).ok().flatten().is_some()
            || self.backing_procedure(name, false).ok().flatten().is_some()
    }

    fn resolve_get(&self, name: &str) -> VmResult<ObjectGetDispatch> {
        if let Some(property) = self.property_dispatch(name)? {
            return Ok(ObjectGetDispatch::Field(property));
        }
        if let Some(procedure) = self.backing_procedure(name, true)? {
            return Ok(ObjectGetDispatch::Procedure(procedure));
        }
        Err(VmError::runtime(format!(
            "member `{name}` not found on host object `{}`",
            self.class_name()
        )))
    }

    fn resolve_set(&self, name: &str, _value: &Value) -> VmResult<ObjectSetDispatch> {
        if normalize_name(name) == normalize_name("parent")
            || normalize_name(name) == normalize_name("controls")
            || normalize_name(name) == normalize_name("menus")
        {
            return Err(VmError::runtime(format!(
                "member `{name}` on host object `{}` is read-only",
                self.class_name()
            )));
        }
        if let Some(property) = self.property_dispatch(name)? {
            return Ok(ObjectSetDispatch::Field(property));
        }
        Err(VmError::runtime(format!(
            "member `{name}` not found on host object `{}`",
            self.class_name()
        )))
    }

    fn resolve_invoke(&self, name: &str) -> VmResult<ObjectInvokeDispatch> {
        match normalize_name(name).as_str() {
            "item"
                if self
                    .object
                    .borrow()
                    .host()
                    .map(|host| host.kind == crate::runtime::object::HostObjectKind::ControlArray)
                    .unwrap_or(false) =>
            {
                return Ok(ObjectInvokeDispatch::Builtin(
                    ObjectBuiltinDispatch::HostControlArrayItem,
                ));
            }
            "show" => {
                return Ok(ObjectInvokeDispatch::Builtin(
                    ObjectBuiltinDispatch::HostShow,
                ));
            }
            "hide" => {
                return Ok(ObjectInvokeDispatch::Builtin(
                    ObjectBuiltinDispatch::HostHide,
                ));
            }
            "unload" => {
                return Ok(ObjectInvokeDispatch::Builtin(
                    ObjectBuiltinDispatch::HostUnload,
                ));
            }
            _ => {}
        }
        if let Some(procedure) = self.backing_procedure(name, false)? {
            return Ok(ObjectInvokeDispatch::Procedure(procedure));
        }
        Err(VmError::runtime(format!(
            "member `{name}` on host object `{}` is not invokable",
            self.class_name()
        )))
    }

    fn default_member_name(&self) -> Option<&str> {
        self.object.borrow().host().ok().and_then(|host| {
            (host.kind == crate::runtime::object::HostObjectKind::ControlArray).then_some("Item")
        })
    }
}
