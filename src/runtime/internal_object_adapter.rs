use crate::bytecode::module::BytecodeModule;
use crate::frontend::ast::ProcedureKind;
use crate::runtime::object::ObjectRef;
use crate::runtime::object_adapter::{
    ObjectAdapter, ObjectBuiltinDispatch, ObjectFieldDispatch, ObjectGetDispatch,
    ObjectInvokeDispatch, ObjectProcedureDispatch, ObjectSetDispatch,
};
use crate::runtime::value::Value;
use crate::semantic::scope::normalize_name;
use crate::vm::{VmError, VmResult};

pub struct InternalObjectAdapter<'a> {
    module: &'a BytecodeModule,
    object: ObjectRef,
}

impl<'a> InternalObjectAdapter<'a> {
    pub fn new(module: &'a BytecodeModule, object: ObjectRef) -> Self {
        Self { module, object }
    }

    fn field_index(&self, name: &str) -> VmResult<usize> {
        let class = self.class_metadata()?;
        class
            .fields
            .iter()
            .enumerate()
            .find(|(_, field)| normalize_name(&field.name) == normalize_name(name))
            .map(|(index, _)| index)
            .ok_or_else(|| {
                VmError::runtime(format!(
                    "member `{name}` not found on class `{}`",
                    class.name
                ))
            })
    }

    fn field_dispatch(&self, name: &str) -> VmResult<ObjectFieldDispatch> {
        let index = self.field_index(name)?;
        let class = self.class_metadata()?;
        let field = class
            .fields
            .get(index)
            .ok_or_else(|| VmError::runtime(format!("field `{name}` metadata missing")))?;
        Ok(ObjectFieldDispatch {
            name: field.name.clone(),
            ty: field.ty,
            cell: self.object.borrow().field(index)?,
        })
    }

    fn collection_builtin(&self, name: &str) -> Option<ObjectBuiltinDispatch> {
        if !self.class_name().eq_ignore_ascii_case("Collection") {
            return None;
        }

        match normalize_name(name).as_str() {
            "add" => Some(ObjectBuiltinDispatch::CollectionAdd),
            "count" => Some(ObjectBuiltinDispatch::CollectionCount),
            "item" => Some(ObjectBuiltinDispatch::CollectionItem),
            "remove" => Some(ObjectBuiltinDispatch::CollectionRemove),
            _ => None,
        }
    }

    fn debug_builtin(&self, name: &str) -> Option<ObjectBuiltinDispatch> {
        if !self.class_name().eq_ignore_ascii_case("Debug") {
            return None;
        }

        match normalize_name(name).as_str() {
            "assert" => Some(ObjectBuiltinDispatch::DebugAssert),
            "print" => Some(ObjectBuiltinDispatch::DebugPrint),
            _ => None,
        }
    }

    fn builtin_dispatch(&self, name: &str) -> Option<ObjectBuiltinDispatch> {
        self.collection_builtin(name)
            .or_else(|| self.debug_builtin(name))
    }

    fn procedure_dispatch(
        &self,
        name: &str,
        kinds: &[ProcedureKind],
    ) -> VmResult<ObjectProcedureDispatch> {
        let class_name = self.class_name();
        let class_symbol = self.class_metadata()?;
        let candidate = class_symbol
            .members
            .iter()
            .find(|member| {
                normalize_name(&member.name) == normalize_name(name) && kinds.contains(&member.kind)
            })
            .cloned()
            .ok_or_else(|| {
                VmError::runtime(format!(
                    "member `{name}` not found on class `{}`",
                    class_symbol.name
                ))
            })?;
        let procedure_index = self
            .module
            .procedures
            .iter()
            .position(|procedure| {
                procedure
                    .symbol
                    .owner_class
                    .as_deref()
                    .is_some_and(|owner| owner.eq_ignore_ascii_case(&class_name))
                    && procedure.symbol.kind == candidate.kind
                    && procedure.symbol.name.eq_ignore_ascii_case(&candidate.name)
            })
            .ok_or_else(|| {
                VmError::runtime(format!(
                    "procedure metadata for `{name}` on class `{class_name}` is missing"
                ))
            })?;
        Ok(ObjectProcedureDispatch {
            procedure_index,
            symbol: candidate,
        })
    }

    fn class_metadata(&self) -> VmResult<&crate::semantic::symbols::ClassSymbol> {
        let borrowed = self.object.borrow();
        if borrowed.is_com_backed() {
            return Err(VmError::runtime(format!(
                "COM-backed object `{}` cannot be dispatched through the internal object adapter",
                borrowed.class_name
            )));
        }
        let class_name = borrowed.class_name.clone();
        self.module
            .classes
            .iter()
            .find(|class| class.name.eq_ignore_ascii_case(&class_name))
            .ok_or_else(|| VmError::runtime(format!("unknown class `{class_name}`")))
    }
}

impl ObjectAdapter for InternalObjectAdapter<'_> {
    fn class_name(&self) -> String {
        self.object.borrow().class_name.clone()
    }

    fn has_member(&self, name: &str) -> bool {
        self.builtin_dispatch(name).is_some()
            || self.field_index(name).is_ok()
            || self
                .class_metadata()
                .map(|class| {
                    class
                        .members
                        .iter()
                        .any(|member| normalize_name(&member.name) == normalize_name(name))
                })
                .unwrap_or(false)
    }

    fn resolve_get(&self, name: &str) -> VmResult<ObjectGetDispatch> {
        if let Some(builtin) = self.builtin_dispatch(name) {
            return Ok(ObjectGetDispatch::Builtin(builtin));
        }
        if let Ok(field) = self.field_dispatch(name) {
            return Ok(ObjectGetDispatch::Field(field));
        }
        self.procedure_dispatch(name, &[ProcedureKind::PropertyGet, ProcedureKind::Function])
            .map(ObjectGetDispatch::Procedure)
    }

    fn resolve_set(&self, name: &str, value: &Value) -> VmResult<ObjectSetDispatch> {
        if let Ok(field) = self.field_dispatch(name) {
            return Ok(ObjectSetDispatch::Field(field));
        }
        let preferred_kind = if matches!(
            value,
            Value::Object(_) | Value::Variant(crate::runtime::value::VariantValue::Object(_))
        ) {
            ProcedureKind::PropertySet
        } else {
            ProcedureKind::PropertyLet
        };
        self.procedure_dispatch(name, &[preferred_kind])
            .map(ObjectSetDispatch::Procedure)
    }

    fn resolve_invoke(&self, name: &str) -> VmResult<ObjectInvokeDispatch> {
        if let Some(builtin) = self.builtin_dispatch(name) {
            return Ok(ObjectInvokeDispatch::Builtin(builtin));
        }
        self.procedure_dispatch(
            name,
            &[
                ProcedureKind::Sub,
                ProcedureKind::Function,
                ProcedureKind::PropertyGet,
            ],
        )
        .map(ObjectInvokeDispatch::Procedure)
    }

    fn default_member_name(&self) -> Option<&str> {
        self.class_name()
            .eq_ignore_ascii_case("Collection")
            .then_some("Item")
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use crate::bytecode::module::BytecodeModule;
    use crate::frontend::ast::ProcedureKind;
    use crate::runtime::com_adapter_contract::{
        AutomationValue, ComAdapterContract, ComDispatchMember, ComInvocationKind,
    };
    use crate::runtime::conversion::convert_value;
    use crate::runtime::internal_object_adapter::InternalObjectAdapter;
    use crate::runtime::object::ObjectInstance;
    use crate::runtime::object_adapter::ObjectAdapter;
    use crate::runtime::object_adapter::{
        ObjectBuiltinDispatch, ObjectGetDispatch, ObjectInvokeDispatch, ObjectSetDispatch,
    };
    use crate::runtime::value::Value;
    use crate::semantic::symbols::ClassSymbol;
    use crate::semantic::symbols::FieldSymbol;
    use crate::semantic::symbols::ProcedureSymbol;
    use crate::semantic::types::TypeSymbol;
    use crate::vm::{VmError, VmResult};

    struct MockComAdapter;

    impl ComAdapterContract for MockComAdapter {
        fn type_name(&self) -> &str {
            "Excel.Application"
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
    fn reads_and_writes_internal_fields_through_adapter() {
        let class = ClassSymbol {
            name: "Counter".to_string(),
            implements: vec![],
            events: vec![],
            fields: vec![FieldSymbol {
                name: "Value".to_string(),
                with_events: false,
                ty: TypeSymbol::Long,
                array_element_type: None,
                object_class: None,
                fixed_string_len: None,
            }],
            members: vec![
                ProcedureSymbol {
                    access: None,
                    is_static: false,
                    name: "Increment".to_string(),
                    kind: ProcedureKind::Sub,
                    params: vec![],
                    return_type: TypeSymbol::Void,
                    return_object_class: None,
                    owner_class: Some("Counter".to_string()),
                    external: None,
                },
                ProcedureSymbol {
                    access: None,
                    is_static: false,
                    name: "Value".to_string(),
                    kind: ProcedureKind::PropertyLet,
                    params: vec![],
                    return_type: TypeSymbol::Void,
                    return_object_class: None,
                    owner_class: Some("Counter".to_string()),
                    external: None,
                },
            ],
        };
        let module = BytecodeModule {
            version: 1,
            constants: vec![],
            classes: vec![class.clone()],
            user_types: vec![],
            module_slots: vec![],
            procedures: vec![
                crate::bytecode::module::BytecodeProcedure {
                    symbol: class.members[0].clone(),
                    kind: ProcedureKind::Sub,
                    return_type: TypeSymbol::Void,
                    local_slots: vec![],
                    static_slots: vec![],
                    max_stack: 0,
                    instructions: vec![],
                },
                crate::bytecode::module::BytecodeProcedure {
                    symbol: class.members[1].clone(),
                    kind: ProcedureKind::PropertyLet,
                    return_type: TypeSymbol::Void,
                    local_slots: vec![],
                    static_slots: vec![],
                    max_stack: 0,
                    instructions: vec![],
                },
            ],
        };
        let object = Rc::new(RefCell::new(ObjectInstance::new(&module, &class)));
        let adapter = InternalObjectAdapter::new(&module, object);

        assert!(adapter.has_member("Value"));
        let ObjectSetDispatch::Field(field) =
            adapter.resolve_set("Value", &Value::Integer(7)).unwrap()
        else {
            panic!("expected field setter");
        };
        field
            .cell
            .set(convert_value(Value::Integer(7), field.ty).unwrap());
        let ObjectGetDispatch::Field(field) = adapter.resolve_get("Value").unwrap() else {
            panic!("expected field getter");
        };
        assert_eq!(field.cell.get(), Value::Long(7));
        let ObjectInvokeDispatch::Procedure(procedure) =
            adapter.resolve_invoke("Increment").unwrap()
        else {
            panic!("expected procedure dispatch");
        };
        assert_eq!(procedure.procedure_index, 0);
    }

    #[test]
    fn resolves_collection_default_member_and_builtins() {
        let collection = ClassSymbol {
            name: "Collection".to_string(),
            implements: vec![],
            events: vec![],
            fields: vec![],
            members: vec![],
        };
        let module = BytecodeModule {
            version: 1,
            constants: vec![],
            classes: vec![collection],
            user_types: vec![],
            module_slots: vec![],
            procedures: vec![],
        };
        let object = Rc::new(RefCell::new(ObjectInstance::new_collection()));
        let adapter = InternalObjectAdapter::new(&module, object);

        assert_eq!(adapter.default_member_name(), Some("Item"));
        let ObjectInvokeDispatch::Builtin(ObjectBuiltinDispatch::CollectionAdd) =
            adapter.resolve_invoke("Add").unwrap()
        else {
            panic!("expected Collection.Add builtin");
        };
        let ObjectGetDispatch::Builtin(ObjectBuiltinDispatch::CollectionCount) =
            adapter.resolve_get("Count").unwrap()
        else {
            panic!("expected Collection.Count builtin");
        };
        let ObjectInvokeDispatch::Builtin(ObjectBuiltinDispatch::CollectionItem) =
            adapter.resolve_default_invoke().unwrap()
        else {
            panic!("expected Collection default Item builtin");
        };
    }

    #[test]
    fn rejects_com_backed_objects_through_internal_adapter() {
        let module = BytecodeModule {
            version: 1,
            constants: vec![],
            classes: vec![],
            user_types: vec![],
            module_slots: vec![],
            procedures: vec![],
        };
        let object = Rc::new(RefCell::new(ObjectInstance::new_com(Rc::new(
            MockComAdapter,
        ))));
        let adapter = InternalObjectAdapter::new(&module, object);

        let error = adapter.resolve_get("Visible").unwrap_err();
        assert!(
            error
                .to_string()
                .contains("cannot be dispatched through the internal object adapter")
        );
    }
}
