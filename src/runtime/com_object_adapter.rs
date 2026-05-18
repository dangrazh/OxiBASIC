use crate::runtime::com_adapter_contract::{ComAdapterContract, ComInvocationKind};
use crate::runtime::object::ObjectRef;
use crate::runtime::object_adapter::{
    ObjectAdapter, ObjectComDispatch, ObjectGetDispatch, ObjectInvokeDispatch, ObjectSetDispatch,
};
use crate::runtime::value::{Value, VariantValue};
use crate::vm::{VmError, VmResult};

pub struct ComObjectAdapter {
    object: ObjectRef,
}

impl ComObjectAdapter {
    pub fn new(object: ObjectRef) -> Self {
        Self { object }
    }

    fn adapter(&self) -> VmResult<std::rc::Rc<dyn ComAdapterContract>> {
        Ok(self.object.borrow().com()?.adapter.clone())
    }
}

impl ObjectAdapter for ComObjectAdapter {
    fn class_name(&self) -> String {
        self.object.borrow().class_name.clone()
    }

    fn has_member(&self, name: &str) -> bool {
        self.adapter()
            .and_then(|adapter| adapter.resolve_member(name))
            .is_ok()
    }

    fn resolve_get(&self, name: &str) -> VmResult<ObjectGetDispatch> {
        let adapter = self.adapter()?;
        let member = adapter.resolve_member(name)?;
        Ok(ObjectGetDispatch::Com(ObjectComDispatch {
            member,
            kind: ComInvocationKind::PropertyGet,
        }))
    }

    fn resolve_set(&self, name: &str, value: &Value) -> VmResult<ObjectSetDispatch> {
        let adapter = self.adapter()?;
        let member = adapter.resolve_member(name)?;
        let kind = if matches!(
            value,
            Value::Object(_) | Value::Variant(VariantValue::Object(_))
        ) {
            ComInvocationKind::PropertySet
        } else {
            ComInvocationKind::PropertyLet
        };
        Ok(ObjectSetDispatch::Com(ObjectComDispatch { member, kind }))
    }

    fn resolve_invoke(&self, name: &str) -> VmResult<ObjectInvokeDispatch> {
        let adapter = self.adapter()?;
        let member = adapter.resolve_member(name)?;
        Ok(ObjectInvokeDispatch::Com(ObjectComDispatch {
            member,
            kind: ComInvocationKind::MethodInvoke,
        }))
    }

    fn default_member_name(&self) -> Option<&str> {
        None
    }

    fn resolve_default_get(&self) -> VmResult<ObjectGetDispatch> {
        let adapter = self.adapter()?;
        let Some(name) = adapter.default_member_name() else {
            return Err(VmError::runtime(format!(
                "class `{}` does not expose a default member",
                self.class_name()
            )));
        };
        let member = adapter.resolve_member(name)?;
        Ok(ObjectGetDispatch::Com(ObjectComDispatch {
            member,
            kind: ComInvocationKind::PropertyGet,
        }))
    }

    fn resolve_default_invoke(&self) -> VmResult<ObjectInvokeDispatch> {
        let adapter = self.adapter()?;
        let Some(name) = adapter.default_member_name() else {
            return Err(VmError::runtime(format!(
                "class `{}` does not expose a default member",
                self.class_name()
            )));
        };
        let member = adapter.resolve_member(name)?;
        Ok(ObjectInvokeDispatch::Com(ObjectComDispatch {
            member,
            kind: ComInvocationKind::MethodInvoke,
        }))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use crate::runtime::com_adapter_contract::{
        AutomationValue, ComAdapterContract, ComDispatchMember, ComInvocationKind,
    };
    use crate::runtime::com_object_adapter::ComObjectAdapter;
    use crate::runtime::object::ObjectInstance;
    use crate::runtime::object_adapter::{
        ObjectAdapter, ObjectGetDispatch, ObjectInvokeDispatch, ObjectSetDispatch,
    };
    use crate::runtime::value::{Value, VariantValue};
    use crate::vm::{VmError, VmResult};

    struct MockComAdapter;

    impl ComAdapterContract for MockComAdapter {
        fn type_name(&self) -> &str {
            "Excel.Range"
        }

        fn resolve_member(&self, dispatch_name: &str) -> VmResult<ComDispatchMember> {
            Ok(ComDispatchMember {
                dispatch_id: match dispatch_name {
                    "Value" => 1,
                    "Cells" => 2,
                    other => return Err(VmError::runtime(format!("missing COM member `{other}`"))),
                },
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

        fn default_member_name(&self) -> Option<&str> {
            Some("Value")
        }
    }

    #[test]
    fn resolves_com_dispatch_kinds() {
        let object = Rc::new(RefCell::new(ObjectInstance::new_com(Rc::new(
            MockComAdapter,
        ))));
        let adapter = ComObjectAdapter::new(object);

        let ObjectGetDispatch::Com(get) = adapter.resolve_get("Value").unwrap() else {
            panic!("expected COM get dispatch");
        };
        assert_eq!(get.member.dispatch_id, 1);
        assert_eq!(get.kind, ComInvocationKind::PropertyGet);

        let ObjectSetDispatch::Com(set) = adapter.resolve_set("Value", &Value::Long(1)).unwrap()
        else {
            panic!("expected COM set dispatch");
        };
        assert_eq!(set.kind, ComInvocationKind::PropertyLet);

        let ObjectSetDispatch::Com(set_object) = adapter
            .resolve_set("Value", &Value::Variant(VariantValue::Object(None)))
            .unwrap()
        else {
            panic!("expected COM object set dispatch");
        };
        assert_eq!(set_object.kind, ComInvocationKind::PropertySet);

        let ObjectInvokeDispatch::Com(invoke) = adapter.resolve_invoke("Cells").unwrap() else {
            panic!("expected COM invoke dispatch");
        };
        assert_eq!(invoke.member.dispatch_id, 2);
        assert_eq!(invoke.kind, ComInvocationKind::MethodInvoke);

        let ObjectGetDispatch::Com(default_get) = adapter.resolve_default_get().unwrap() else {
            panic!("expected COM default get dispatch");
        };
        assert_eq!(default_get.member.dispatch_id, 1);
    }
}
