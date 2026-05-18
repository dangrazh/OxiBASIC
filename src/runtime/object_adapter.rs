use crate::runtime::com_adapter_contract::{ComDispatchMember, ComInvocationKind};
use crate::runtime::reference_cell::ReferenceCell;
use crate::runtime::value::Value;
use crate::semantic::symbols::ProcedureSymbol;
use crate::semantic::types::TypeSymbol;
use crate::vm::VmResult;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ObjectBuiltinDispatch {
    DebugAssert,
    DebugPrint,
    CollectionAdd,
    CollectionCount,
    CollectionItem,
    CollectionRemove,
    HostControlArrayItem,
    HostShow,
    HostHide,
    HostUnload,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ObjectFieldDispatch {
    pub name: String,
    pub ty: TypeSymbol,
    pub cell: ReferenceCell,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectProcedureDispatch {
    pub procedure_index: usize,
    pub symbol: ProcedureSymbol,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectComDispatch {
    pub member: ComDispatchMember,
    pub kind: ComInvocationKind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ObjectGetDispatch {
    Field(ObjectFieldDispatch),
    Procedure(ObjectProcedureDispatch),
    Builtin(ObjectBuiltinDispatch),
    Com(ObjectComDispatch),
}

#[derive(Debug, Clone, PartialEq)]
pub enum ObjectSetDispatch {
    Field(ObjectFieldDispatch),
    Procedure(ObjectProcedureDispatch),
    Com(ObjectComDispatch),
}

#[derive(Debug, Clone, PartialEq)]
pub enum ObjectInvokeDispatch {
    Procedure(ObjectProcedureDispatch),
    Builtin(ObjectBuiltinDispatch),
    Com(ObjectComDispatch),
}

pub trait ObjectAdapter {
    fn class_name(&self) -> String;
    fn has_member(&self, name: &str) -> bool;
    fn resolve_get(&self, name: &str) -> VmResult<ObjectGetDispatch>;
    fn resolve_set(&self, name: &str, value: &Value) -> VmResult<ObjectSetDispatch>;
    fn resolve_invoke(&self, name: &str) -> VmResult<ObjectInvokeDispatch>;
    fn default_member_name(&self) -> Option<&str> {
        None
    }
    fn resolve_default_get(&self) -> VmResult<ObjectGetDispatch> {
        let Some(name) = self.default_member_name() else {
            return Err(crate::vm::VmError::runtime(format!(
                "class `{}` does not expose a default member",
                self.class_name()
            )));
        };
        self.resolve_get(name)
    }
    fn resolve_default_invoke(&self) -> VmResult<ObjectInvokeDispatch> {
        let Some(name) = self.default_member_name() else {
            return Err(crate::vm::VmError::runtime(format!(
                "class `{}` does not expose a default member",
                self.class_name()
            )));
        };
        self.resolve_invoke(name)
    }
}
