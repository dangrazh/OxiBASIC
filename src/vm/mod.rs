mod frame;
mod thread_context;

use std::fmt;
use std::rc::Rc;

use crate::bytecode::instruction::Instruction;
use crate::bytecode::module::{BytecodeModule, ConstantValue};
use crate::frontend::ast::BinaryOp;
use crate::frontend::ast::ParamMode;
use crate::runtime::array::ArrayValue;
use crate::runtime::automation::{AutomationHost, default_automation_host};
use crate::runtime::com_adapter_contract::{
    ComEventInvocation, ComInvocationKind, automation_from_value, value_from_automation,
};
use crate::runtime::com_object_adapter::ComObjectAdapter;
use crate::runtime::conversion::{convert_value, truthy};
use crate::runtime::external::invoke_external;
use crate::runtime::host_object_adapter::HostObjectAdapter;
use crate::runtime::internal_object_adapter::InternalObjectAdapter;
use crate::runtime::intrinsics::invoke_intrinsic;
use crate::runtime::object::{ObjectInstance, ObjectRef};
use crate::runtime::object_adapter::{
    ObjectAdapter, ObjectBuiltinDispatch, ObjectComDispatch, ObjectGetDispatch,
    ObjectInvokeDispatch, ObjectProcedureDispatch, ObjectSetDispatch,
};
use crate::runtime::operators::{binary_op, unary_negate, unary_not};
use crate::runtime::record::RecordRef;
use crate::runtime::reference_cell::ReferenceCell;
use crate::runtime::value::{Value, VariantValue};
use crate::semantic::library::intrinsic_return_type;
use crate::semantic::symbols::{Intrinsic, ParameterSymbol, ProcedureSymbol};
use crate::semantic::types::TypeSymbol;
use crate::vm::frame::{CallFrame, ErrorHandler, StackItem};
use crate::vm::thread_context::EventListenerTarget;

pub(crate) use thread_context::ThreadContext;

pub type VmResult<T> = Result<T, VmError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VmError {
    message: String,
    fatal: bool,
}

impl VmError {
    pub fn runtime(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            fatal: false,
        }
    }

    pub fn fatal(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            fatal: true,
        }
    }

    pub fn conversion(source: &str, target: &str) -> Self {
        Self::runtime(format!("cannot convert {source} to {target}"))
    }

    pub fn operator(op: &str, detail: &str) -> Self {
        Self::runtime(format!("{op}: {detail}"))
    }
}

impl fmt::Display for VmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for VmError {}

#[derive(Debug, Clone, PartialEq)]
pub struct ExecutionResult {
    pub return_value: Option<Value>,
    pub output: Vec<String>,
}

#[derive(Debug, Default)]
pub struct Vm;

#[derive(Debug, Clone, PartialEq)]
enum Step {
    Continue,
    Return(Option<Value>),
}

impl Vm {
    pub fn execute_module(&self, module: &BytecodeModule, entry: &str) -> VmResult<Option<Value>> {
        Ok(self.execute_module_with_output(module, entry)?.return_value)
    }

    pub fn execute_module_with_output(
        &self,
        module: &BytecodeModule,
        entry: &str,
    ) -> VmResult<ExecutionResult> {
        self.execute_module_with_output_in_host(module, entry, default_automation_host())
    }

    pub fn execute_module_in_host(
        &self,
        module: &BytecodeModule,
        entry: &str,
        automation_host: Rc<dyn AutomationHost>,
    ) -> VmResult<Option<Value>> {
        Ok(self
            .execute_module_with_output_in_host(module, entry, automation_host)?
            .return_value)
    }

    pub fn execute_module_with_output_in_host(
        &self,
        module: &BytecodeModule,
        entry: &str,
        automation_host: Rc<dyn AutomationHost>,
    ) -> VmResult<ExecutionResult> {
        let entry_index = module
            .procedures
            .iter()
            .position(|procedure| procedure.symbol.name.eq_ignore_ascii_case(entry))
            .ok_or_else(|| VmError::runtime(format!("entry procedure `{entry}` not found")))?;
        self.execute_procedure_with_output_in_host(module, entry_index, Vec::new(), automation_host)
    }

    pub fn execute_procedure(
        &self,
        module: &BytecodeModule,
        procedure_index: usize,
        args: Vec<Value>,
    ) -> VmResult<Option<Value>> {
        Ok(self
            .execute_procedure_with_output(module, procedure_index, args)?
            .return_value)
    }

    pub fn execute_procedure_with_output(
        &self,
        module: &BytecodeModule,
        procedure_index: usize,
        args: Vec<Value>,
    ) -> VmResult<ExecutionResult> {
        self.execute_procedure_with_output_in_host(
            module,
            procedure_index,
            args,
            default_automation_host(),
        )
    }

    pub fn execute_procedure_with_output_in_host(
        &self,
        module: &BytecodeModule,
        procedure_index: usize,
        args: Vec<Value>,
        automation_host: Rc<dyn AutomationHost>,
    ) -> VmResult<ExecutionResult> {
        let mut context = ThreadContext::new_with_host(module, automation_host);
        let args = args.into_iter().map(ReferenceCell::new).collect();
        let result = self.invoke(&mut context, procedure_index, args)?;
        Ok(ExecutionResult {
            return_value: result,
            output: context.output,
        })
    }

    pub fn get_object_member(
        &self,
        module: &BytecodeModule,
        object: &ObjectRef,
        name: &str,
    ) -> VmResult<Value> {
        let adapter = object_adapter(module, object);
        match adapter.resolve_get(name)? {
            ObjectGetDispatch::Field(field) => Ok(field.cell.get()),
            ObjectGetDispatch::Procedure(procedure) => {
                let return_type = procedure.symbol.return_type;
                let value = self
                    .invoke_object_procedure(module, object.clone(), procedure, Vec::new())?
                    .ok_or_else(|| {
                        VmError::runtime(format!(
                            "member `{name}` on class `{}` does not return a value",
                            adapter.class_name()
                        ))
                    })?;
                convert_value(value, return_type)
            }
            ObjectGetDispatch::Builtin(builtin) => self
                .invoke_builtin_object_member(object, builtin, Vec::new())?
                .ok_or_else(|| {
                    VmError::runtime(format!(
                        "member `{name}` on class `{}` requires arguments",
                        adapter.class_name()
                    ))
                }),
            ObjectGetDispatch::Com(dispatch) => self
                .invoke_com_object_member(module, object, dispatch, Vec::new())?
                .ok_or_else(|| {
                    VmError::runtime(format!(
                        "member `{name}` on class `{}` does not return a value",
                        adapter.class_name()
                    ))
                }),
        }
    }

    pub fn get_default_object_member(
        &self,
        module: &BytecodeModule,
        object: &ObjectRef,
    ) -> VmResult<Value> {
        let adapter = object_adapter(module, object);
        match adapter.resolve_default_get()? {
            ObjectGetDispatch::Field(field) => Ok(field.cell.get()),
            ObjectGetDispatch::Procedure(procedure) => {
                let return_type = procedure.symbol.return_type;
                let value = self
                    .invoke_object_procedure(module, object.clone(), procedure, Vec::new())?
                    .ok_or_else(|| {
                        VmError::runtime(format!(
                            "default member on class `{}` does not return a value",
                            adapter.class_name()
                        ))
                    })?;
                convert_value(value, return_type)
            }
            ObjectGetDispatch::Builtin(builtin) => self
                .invoke_builtin_object_member(object, builtin, Vec::new())?
                .ok_or_else(|| {
                    VmError::runtime(format!(
                        "default member on class `{}` requires arguments",
                        adapter.class_name()
                    ))
                }),
            ObjectGetDispatch::Com(dispatch) => self
                .invoke_com_object_member(module, object, dispatch, Vec::new())?
                .ok_or_else(|| {
                    VmError::runtime(format!(
                        "default member on class `{}` does not return a value",
                        adapter.class_name()
                    ))
                }),
        }
    }

    pub fn set_object_member(
        &self,
        module: &BytecodeModule,
        object: &ObjectRef,
        name: &str,
        value: Value,
    ) -> VmResult<()> {
        let adapter = object_adapter(module, object);
        match adapter.resolve_set(name, &value)? {
            ObjectSetDispatch::Field(field) => {
                field.cell.set(convert_value(value, field.ty)?);
                Ok(())
            }
            ObjectSetDispatch::Procedure(procedure) => {
                self.invoke_object_procedure(module, object.clone(), procedure, vec![value])?;
                Ok(())
            }
            ObjectSetDispatch::Com(dispatch) => {
                self.invoke_com_object_member(module, object, dispatch, vec![value])?;
                Ok(())
            }
        }
    }

    pub fn invoke_object_member(
        &self,
        module: &BytecodeModule,
        object: &ObjectRef,
        name: &str,
        args: Vec<Value>,
    ) -> VmResult<Option<Value>> {
        Ok(self
            .invoke_object_member_with_output_in_host(
                module,
                object,
                name,
                args,
                default_automation_host(),
            )?
            .return_value)
    }

    pub fn invoke_object_member_in_host(
        &self,
        module: &BytecodeModule,
        object: &ObjectRef,
        name: &str,
        args: Vec<Value>,
        automation_host: Rc<dyn AutomationHost>,
    ) -> VmResult<Option<Value>> {
        Ok(self
            .invoke_object_member_with_output_in_host(module, object, name, args, automation_host)?
            .return_value)
    }

    pub fn invoke_object_member_with_output_in_host(
        &self,
        module: &BytecodeModule,
        object: &ObjectRef,
        name: &str,
        args: Vec<Value>,
        automation_host: Rc<dyn AutomationHost>,
    ) -> VmResult<ExecutionResult> {
        let adapter = object_adapter(module, object);
        let dispatch = match adapter.resolve_invoke(name) {
            Ok(dispatch) => dispatch,
            Err(invoke_error) => {
                if let Ok(ObjectGetDispatch::Field(field)) = adapter.resolve_get(name) {
                    let target = match field.cell.get() {
                        Value::Object(Some(target)) => Some(target),
                        Value::Variant(VariantValue::Object(Some(target))) => Some(target),
                        _ => None,
                    };
                    if let Some(target) = target {
                        return Ok(ExecutionResult {
                            return_value: self
                                .invoke_default_object_member(module, &target, args)?,
                            output: Vec::new(),
                        });
                    }
                }
                return Err(invoke_error);
            }
        };
        match dispatch {
            ObjectInvokeDispatch::Procedure(procedure) => {
                let return_type = procedure.symbol.return_type;
                let result = self.invoke_object_procedure_with_output_in_host(
                    module,
                    object.clone(),
                    procedure,
                    args,
                    automation_host,
                )?;
                Ok(ExecutionResult {
                    return_value: coerce_object_invoke_result(result.return_value, return_type)?,
                    output: result.output,
                })
            }
            ObjectInvokeDispatch::Builtin(builtin) => Ok(ExecutionResult {
                return_value: self.invoke_builtin_object_member(object, builtin, args)?,
                output: Vec::new(),
            }),
            ObjectInvokeDispatch::Com(dispatch) => Ok(ExecutionResult {
                return_value: self.invoke_com_object_member(module, object, dispatch, args)?,
                output: Vec::new(),
            }),
        }
    }

    pub fn invoke_default_object_member(
        &self,
        module: &BytecodeModule,
        object: &ObjectRef,
        args: Vec<Value>,
    ) -> VmResult<Option<Value>> {
        let adapter = object_adapter(module, object);
        match adapter.resolve_default_invoke()? {
            ObjectInvokeDispatch::Procedure(procedure) => {
                let return_type = procedure.symbol.return_type;
                let result =
                    self.invoke_object_procedure(module, object.clone(), procedure, args)?;
                coerce_object_invoke_result(result, return_type)
            }
            ObjectInvokeDispatch::Builtin(builtin) => {
                self.invoke_builtin_object_member(object, builtin, args)
            }
            ObjectInvokeDispatch::Com(dispatch) => {
                self.invoke_com_object_member(module, object, dispatch, args)
            }
        }
    }

    fn invoke(
        &self,
        context: &mut ThreadContext<'_>,
        procedure_index: usize,
        args: Vec<ReferenceCell>,
    ) -> VmResult<Option<Value>> {
        Self::invoke_in_context(context, procedure_index, args)
    }

    fn invoke_in_context(
        context: &mut ThreadContext<'_>,
        procedure_index: usize,
        args: Vec<ReferenceCell>,
    ) -> VmResult<Option<Value>> {
        let target_depth = context.frames.len();
        let procedure = context
            .module
            .procedures
            .get(procedure_index)
            .ok_or_else(|| {
                VmError::runtime(format!("procedure index {procedure_index} out of range"))
            })?;
        if procedure.symbol.external.is_some() {
            return invoke_external(context, &procedure.symbol, &args);
        }

        let frame = CallFrame::new(context.module, procedure_index, procedure, None, args)?;
        context.frames.push(frame);
        Vm.run_until_depth(context, target_depth)
    }

    fn invoke_object_procedure(
        &self,
        module: &BytecodeModule,
        object: ObjectRef,
        procedure: ObjectProcedureDispatch,
        args: Vec<Value>,
    ) -> VmResult<Option<Value>> {
        Ok(self
            .invoke_object_procedure_with_output_in_host(
                module,
                object,
                procedure,
                args,
                default_automation_host(),
            )?
            .return_value)
    }

    fn invoke_object_procedure_with_output_in_host(
        &self,
        module: &BytecodeModule,
        object: ObjectRef,
        procedure: ObjectProcedureDispatch,
        args: Vec<Value>,
        automation_host: Rc<dyn AutomationHost>,
    ) -> VmResult<ExecutionResult> {
        let procedure_body = module
            .procedures
            .get(procedure.procedure_index)
            .ok_or_else(|| {
                VmError::runtime(format!(
                    "procedure index {} out of range",
                    procedure.procedure_index
                ))
            })?;
        let mut context = ThreadContext::new_with_host(module, automation_host);
        let arg_cells = args.into_iter().map(ReferenceCell::new).collect();
        let frame = CallFrame::new(
            module,
            procedure.procedure_index,
            procedure_body,
            Some(object),
            arg_cells,
        )?;
        context.frames.push(frame);
        let result = self.run(&mut context)?;
        Ok(ExecutionResult {
            return_value: result,
            output: context.output,
        })
    }

    pub fn object_has_member(
        &self,
        module: &BytecodeModule,
        object: &ObjectRef,
        name: &str,
    ) -> bool {
        object_adapter(module, object).has_member(name)
    }

    fn invoke_builtin_object_member(
        &self,
        object: &ObjectRef,
        builtin: ObjectBuiltinDispatch,
        args: Vec<Value>,
    ) -> VmResult<Option<Value>> {
        match builtin {
            ObjectBuiltinDispatch::DebugAssert => {
                if args.len() != 1 {
                    return Err(VmError::runtime(
                        "Debug.Assert expects exactly one condition argument",
                    ));
                }
                if truthy(&args[0])? {
                    Ok(None)
                } else {
                    println!("Debug.Assert failed");
                    Err(VmError::fatal("Debug.Assert failed"))
                }
            }
            ObjectBuiltinDispatch::DebugPrint => {
                let line = args
                    .into_iter()
                    .map(|value| match convert_value(value, TypeSymbol::String)? {
                        Value::String(text) => Ok(text.to_string()),
                        _ => unreachable!(),
                    })
                    .collect::<VmResult<Vec<_>>>()?
                    .join(" ");
                println!("{line}");
                Ok(None)
            }
            ObjectBuiltinDispatch::CollectionCount => {
                if !args.is_empty() {
                    return Err(VmError::runtime(
                        "Collection.Count does not accept arguments",
                    ));
                }
                Ok(Some(Value::Long(object.borrow().collection()?.count())))
            }
            ObjectBuiltinDispatch::CollectionItem => {
                if args.len() != 1 {
                    return Err(VmError::runtime(
                        "Collection.Item expects exactly one selector argument",
                    ));
                }
                Ok(Some(object.borrow().collection()?.item(&args[0])?))
            }
            ObjectBuiltinDispatch::CollectionRemove => {
                if args.len() != 1 {
                    return Err(VmError::runtime(
                        "Collection.Remove expects exactly one selector argument",
                    ));
                }
                object.borrow_mut().collection_mut()?.remove(&args[0])?;
                Ok(None)
            }
            ObjectBuiltinDispatch::CollectionAdd => {
                if !(1..=4).contains(&args.len()) {
                    return Err(VmError::runtime(
                        "Collection.Add expects value plus optional key/before/after arguments",
                    ));
                }
                let value = args[0].clone();
                let key = args.get(1).map(collection_key_text).transpose()?;
                let before = args.get(2).cloned();
                let after = args.get(3).cloned();
                object
                    .borrow_mut()
                    .collection_mut()?
                    .add(value, key, before, after)?;
                Ok(None)
            }
            ObjectBuiltinDispatch::HostControlArrayItem => {
                if args.len() != 1 {
                    return Err(VmError::runtime(
                        "control array Item expects exactly one index argument",
                    ));
                }
                let borrowed = object.borrow();
                let host = borrowed.host()?;
                let target = match &args[0] {
                    Value::Integer(index) => {
                        find_host_child_by_index(&host.children, i64::from(*index))
                            .or_else(|| host.children.get(*index as usize).cloned())
                    }
                    Value::Long(index) => {
                        find_host_child_by_index(&host.children, *index).or_else(|| {
                            usize::try_from(*index)
                                .ok()
                                .and_then(|ordinal| host.children.get(ordinal).cloned())
                        })
                    }
                    Value::Variant(VariantValue::Integer(index)) => {
                        find_host_child_by_index(&host.children, i64::from(*index))
                            .or_else(|| host.children.get(*index as usize).cloned())
                    }
                    Value::Variant(VariantValue::Long(index)) => {
                        find_host_child_by_index(&host.children, *index).or_else(|| {
                            usize::try_from(*index)
                                .ok()
                                .and_then(|ordinal| host.children.get(ordinal).cloned())
                        })
                    }
                    _ => None,
                }
                .ok_or_else(|| VmError::runtime("control array index was not found"))?;
                Ok(Some(Value::Object(Some(target))))
            }
            ObjectBuiltinDispatch::HostShow => {
                if !args.is_empty() {
                    return Err(VmError::runtime("host Show does not accept arguments"));
                }
                let mut borrowed = object.borrow_mut();
                let host = borrowed.host_mut()?;
                if let Some(visible) = host
                    .properties
                    .iter_mut()
                    .find(|property| property.name.eq_ignore_ascii_case("Visible"))
                {
                    visible.cell.set(Value::Boolean(true));
                }
                Ok(None)
            }
            ObjectBuiltinDispatch::HostHide | ObjectBuiltinDispatch::HostUnload => {
                if !args.is_empty() {
                    return Err(VmError::runtime(
                        "host Hide/Unload does not accept arguments",
                    ));
                }
                let mut borrowed = object.borrow_mut();
                let host = borrowed.host_mut()?;
                if let Some(visible) = host
                    .properties
                    .iter_mut()
                    .find(|property| property.name.eq_ignore_ascii_case("Visible"))
                {
                    visible.cell.set(Value::Boolean(false));
                }
                Ok(None)
            }
        }
    }

    fn invoke_com_object_member(
        &self,
        module: &BytecodeModule,
        object: &ObjectRef,
        dispatch: ObjectComDispatch,
        args: Vec<Value>,
    ) -> VmResult<Option<Value>> {
        let adapter = object.borrow().com()?.adapter.clone();
        let original_args = args.clone();
        let automation_args = args
            .into_iter()
            .map(automation_from_value)
            .collect::<VmResult<Vec<_>>>()?;
        match adapter.invoke(&dispatch.member, dispatch.kind, automation_args.clone()) {
            Ok(value) => value.map(value_from_automation).transpose(),
            Err(error)
                if dispatch.kind == ComInvocationKind::MethodInvoke && !automation_args.is_empty() =>
            {
                let property_value = adapter
                    .invoke(&dispatch.member, ComInvocationKind::PropertyGet, Vec::new())?
                    .map(value_from_automation)
                    .transpose()?;
                let Some(Value::Object(Some(result_object))) = property_value else {
                    return Err(error);
                };
                self.invoke_default_object_member(module, &result_object, original_args)
            }
            Err(error) => Err(error),
        }
    }

    fn drain_pending_com_events(
        &self,
        context: &mut ThreadContext<'_>,
        source: &ObjectRef,
    ) -> VmResult<()> {
        let adapter = {
            let borrowed = source.borrow();
            if !borrowed.is_com_backed() {
                return Ok(());
            }
            borrowed.com()?.adapter.clone()
        };
        let events = adapter.take_pending_events()?;
        for event in events {
            self.raise_com_event(context, source, event)?;
        }
        Ok(())
    }

    fn raise_com_event(
        &self,
        context: &mut ThreadContext<'_>,
        source: &ObjectRef,
        event: ComEventInvocation,
    ) -> VmResult<()> {
        let source_id = event
            .source_id_override
            .unwrap_or_else(|| thread_context::object_id(source));
        let args: Vec<ReferenceCell> = event
            .args
            .into_iter()
            .map(value_from_automation)
            .collect::<VmResult<Vec<_>>>()?
            .into_iter()
            .map(ReferenceCell::new)
            .collect();
        let subscriptions = context
            .subscriptions
            .iter()
            .filter(|subscription| {
                subscription.source_id == source_id
                    && subscription
                        .event_name
                        .eq_ignore_ascii_case(&event.event_name)
            })
            .cloned()
            .collect::<Vec<_>>();
        for subscription in subscriptions.into_iter().rev() {
            let procedure = context
                .module
                .procedures
                .get(subscription.handler_index)
                .ok_or_else(|| {
                    VmError::runtime(format!(
                        "event handler procedure {} out of range",
                        subscription.handler_index
                    ))
                })?;
            let listener_object = match &subscription.listener {
                EventListenerTarget::Module => None,
                EventListenerTarget::Object(object) => Some(object.clone()),
            };
            let frame = CallFrame::new(
                context.module,
                subscription.handler_index,
                procedure,
                listener_object,
                args.clone(),
            )?;
            context.frames.push(frame);
        }
        Ok(())
    }

    fn invoke_late_bound_member(
        &self,
        module: &BytecodeModule,
        object: &ObjectRef,
        member: Option<&str>,
        args: Vec<Value>,
    ) -> VmResult<Value> {
        let result = match member {
            Some(member) => self.invoke_object_member(module, object, member, args)?,
            None => self.invoke_default_object_member(module, object, args)?,
        };
        Ok(result.unwrap_or(Value::Variant(VariantValue::Empty)))
    }

    fn invoke_late_bound_member_in_context(
        &self,
        context: &mut ThreadContext<'_>,
        object: &ObjectRef,
        member: Option<&str>,
        args: Vec<Value>,
    ) -> VmResult<Value> {
        if object.borrow().class_name.eq_ignore_ascii_case("Debug") {
            match member {
                Some(name) if name.eq_ignore_ascii_case("print") => {
                    let line = args
                        .into_iter()
                        .map(|value| match convert_value(value, TypeSymbol::String)? {
                            Value::String(text) => Ok(text.to_string()),
                            _ => unreachable!(),
                        })
                        .collect::<VmResult<Vec<_>>>()?
                        .join(" ");
                    println!("{line}");
                    context.output.push(line);
                    return Ok(Value::Variant(VariantValue::Empty));
                }
                Some(name) if name.eq_ignore_ascii_case("assert") => {
                    if args.len() != 1 {
                        return Err(VmError::runtime(
                            "Debug.Assert expects exactly one condition argument",
                        ));
                    }
                    if truthy(&args[0])? {
                        return Ok(Value::Variant(VariantValue::Empty));
                    }
                    let line = "Debug.Assert failed".to_string();
                    println!("{line}");
                    context.output.push(line);
                    return Err(VmError::fatal("Debug.Assert failed"));
                }
                _ => {}
            }
        }
        let value = self.invoke_late_bound_member(context.module, object, member, args)?;
        self.drain_pending_com_events(context, object)?;
        Ok(value)
    }

    fn set_late_bound_member(
        &self,
        module: &BytecodeModule,
        object: &ObjectRef,
        member: Option<&str>,
        mut args: Vec<Value>,
        value: Value,
    ) -> VmResult<()> {
        if args.is_empty() {
            let member = member.ok_or_else(|| {
                VmError::runtime("default-member assignment requires index arguments")
            })?;
            return self.set_object_member(module, object, member, value);
        }

        args.push(value);
        match member {
            Some(member) => {
                let _ = self.invoke_object_member(module, object, member, args)?;
            }
            None => {
                let _ = self.invoke_default_object_member(module, object, args)?;
            }
        }
        Ok(())
    }

    fn set_late_bound_member_in_context(
        &self,
        context: &mut ThreadContext<'_>,
        object: &ObjectRef,
        member: Option<&str>,
        args: Vec<Value>,
        value: Value,
    ) -> VmResult<()> {
        self.set_late_bound_member(context.module, object, member, args, value)?;
        self.drain_pending_com_events(context, object)
    }

    fn run(&self, context: &mut ThreadContext<'_>) -> VmResult<Option<Value>> {
        self.run_until_depth(context, 0)
    }

    fn run_until_depth(
        &self,
        context: &mut ThreadContext<'_>,
        target_depth: usize,
    ) -> VmResult<Option<Value>> {
        loop {
            let frame = context
                .frames
                .last_mut()
                .ok_or_else(|| VmError::runtime("VM entered invalid empty-frame state"))?;
            let procedure = context
                .module
                .procedures
                .get(frame.procedure_index)
                .ok_or_else(|| VmError::runtime("active procedure missing"))?;

            if frame.ip >= procedure.instructions.len() {
                let return_value = if procedure.return_type == TypeSymbol::Void {
                    None
                } else {
                    Some(Value::default_for_type(procedure.return_type))
                };
                context.frames.pop();
                if context.frames.len() > target_depth {
                    if let Some(value) = return_value {
                        context
                            .frames
                            .last_mut()
                            .ok_or_else(|| {
                                VmError::runtime("VM lost caller frame during nested return")
                            })?
                            .stack
                            .push(StackItem::Value(value));
                    }
                    continue;
                } else {
                    return Ok(return_value);
                }
            }

            let instruction = procedure.instructions[frame.ip].clone();
            let instruction_ip = frame.ip;
            let procedure_name = procedure.symbol.name.clone();
            let instruction_debug = format!("{instruction:?}");
            frame.ip += 1;

            let outcome: VmResult<Step> = (|| match instruction {
                Instruction::Nop => Ok(Step::Continue),
                Instruction::LdConst(index) => {
                    let value = load_constant(context.module, index)?;
                    context
                        .current_frame_mut()?
                        .stack
                        .push(StackItem::Value(value));
                    Ok(Step::Continue)
                }
                Instruction::NewObject(class_name) => {
                    let object = new_object(
                        context.module,
                        context.automation_host.as_ref(),
                        &class_name,
                    )?;
                    context
                        .current_frame_mut()?
                        .stack
                        .push(StackItem::Value(Value::Object(Some(object))));
                    Ok(Step::Continue)
                }
                Instruction::LdClassObject(class_name) => {
                    let automation_host = context.automation_host.clone();
                    let object = load_class_object(context, &class_name, automation_host.as_ref())?;
                    context
                        .current_frame_mut()?
                        .stack
                        .push(StackItem::Value(Value::Object(Some(object))));
                    Ok(Step::Continue)
                }
                Instruction::LdBuiltinObject(name) => {
                    let object =
                        Rc::new(std::cell::RefCell::new(ObjectInstance::new_builtin(name)));
                    context
                        .current_frame_mut()?
                        .stack
                        .push(StackItem::Value(Value::Object(Some(object))));
                    Ok(Step::Continue)
                }
                Instruction::LdCallback(procedure_index) => {
                    let handle = context.callback_state.register_callback(procedure_index)?;
                    context
                        .current_frame_mut()?
                        .stack
                        .push(StackItem::Value(Value::Long(handle)));
                    Ok(Step::Continue)
                }
                Instruction::LdSelf => {
                    let object = context
                        .current_frame()?
                        .self_object
                        .clone()
                        .ok_or_else(|| {
                            VmError::runtime("`Me` is not available outside a class instance")
                        })?;
                    context
                        .current_frame_mut()?
                        .stack
                        .push(StackItem::Value(Value::Object(Some(object))));
                    Ok(Step::Continue)
                }
                Instruction::LdHostGlobal(name) => {
                    let object =
                        context
                            .automation_host
                            .global_object(&name)?
                            .ok_or_else(|| {
                                VmError::runtime(format!("host global `{name}` not found"))
                            })?;
                    context
                        .current_frame_mut()?
                        .stack
                        .push(StackItem::Value(Value::Object(Some(object))));
                    Ok(Step::Continue)
                }
                Instruction::LdArg(index) => {
                    let value = context.current_frame()?.load_arg(index)?.get();
                    context
                        .current_frame_mut()?
                        .stack
                        .push(StackItem::Value(value));
                    Ok(Step::Continue)
                }
                Instruction::StArg(index) => {
                    let value = pop_value(context.current_frame_mut()?)?;
                    context.current_frame()?.load_arg(index)?.set(value);
                    Ok(Step::Continue)
                }
                Instruction::LdArgRef(index) => {
                    let cell = context.current_frame()?.load_arg(index)?.clone();
                    context
                        .current_frame_mut()?
                        .stack
                        .push(StackItem::Ref(cell));
                    Ok(Step::Continue)
                }
                Instruction::LdLocal(index) => {
                    let value = context.current_frame()?.load_local(index)?.get();
                    context
                        .current_frame_mut()?
                        .stack
                        .push(StackItem::Value(value));
                    Ok(Step::Continue)
                }
                Instruction::StLocal(index) => {
                    let value = pop_value(context.current_frame_mut()?)?;
                    context.current_frame()?.load_local(index)?.set(value);
                    Ok(Step::Continue)
                }
                Instruction::LdLocalRef(index) => {
                    let cell = context.current_frame()?.load_local(index)?.clone();
                    context
                        .current_frame_mut()?
                        .stack
                        .push(StackItem::Ref(cell));
                    Ok(Step::Continue)
                }
                Instruction::LdStatic(index) => {
                    let procedure_index = context.current_frame()?.procedure_index;
                    let value = context.load_static(procedure_index, index)?.get();
                    context
                        .current_frame_mut()?
                        .stack
                        .push(StackItem::Value(value));
                    Ok(Step::Continue)
                }
                Instruction::StStatic(index) => {
                    let procedure_index = context.current_frame()?.procedure_index;
                    let value = pop_value(context.current_frame_mut()?)?;
                    context.load_static(procedure_index, index)?.set(value);
                    Ok(Step::Continue)
                }
                Instruction::LdStaticRef(index) => {
                    let procedure_index = context.current_frame()?.procedure_index;
                    let cell = context.load_static(procedure_index, index)?;
                    context
                        .current_frame_mut()?
                        .stack
                        .push(StackItem::Ref(cell));
                    Ok(Step::Continue)
                }
                Instruction::LdGlobal(index) => {
                    let value = context.load_global(index)?.get();
                    context
                        .current_frame_mut()?
                        .stack
                        .push(StackItem::Value(value));
                    Ok(Step::Continue)
                }
                Instruction::StGlobal(index) => {
                    let value = pop_value(context.current_frame_mut()?)?;
                    context.load_global(index)?.set(value);
                    if context
                        .module
                        .module_slots
                        .get(index)
                        .is_some_and(|slot| slot.symbol.with_events)
                    {
                        let current = context.load_global(index)?.get();
                        context.update_module_with_events(index, &current)?;
                    }
                    Ok(Step::Continue)
                }
                Instruction::LdGlobalRef(index) => {
                    let cell = context.load_global(index)?;
                    context
                        .current_frame_mut()?
                        .stack
                        .push(StackItem::Ref(cell));
                    Ok(Step::Continue)
                }
                Instruction::LdField(index) => {
                    let value = context.current_frame()?.load_field(index)?.get();
                    context
                        .current_frame_mut()?
                        .stack
                        .push(StackItem::Value(value));
                    Ok(Step::Continue)
                }
                Instruction::StField(index) => {
                    let value = pop_value(context.current_frame_mut()?)?;
                    let owner = context
                        .current_frame()?
                        .self_object
                        .clone()
                        .ok_or_else(|| {
                            VmError::runtime("field access outside of class instance")
                        })?;
                    context.current_frame()?.load_field(index)?.set(value);
                    let current = context.current_frame()?.load_field(index)?.get();
                    let class_name = owner.borrow().class_name.clone();
                    let with_events = context
                        .module
                        .classes
                        .iter()
                        .find(|class| class.name.eq_ignore_ascii_case(&class_name))
                        .and_then(|class| class.fields.get(index))
                        .is_some_and(|field| field.with_events);
                    if with_events {
                        context.update_field_with_events(&owner, index, &current)?;
                    }
                    Ok(Step::Continue)
                }
                Instruction::LdFieldRef(index) => {
                    let cell = context.current_frame()?.load_field(index)?;
                    context
                        .current_frame_mut()?
                        .stack
                        .push(StackItem::Ref(cell));
                    Ok(Step::Continue)
                }
                Instruction::LdRecordField(index) => {
                    let record = pop_record_value(context.current_frame_mut()?)?;
                    let cell = record.borrow().field(index)?;
                    context
                        .current_frame_mut()?
                        .stack
                        .push(StackItem::Value(cell.get()));
                    Ok(Step::Continue)
                }
                Instruction::StRecordField(index) => {
                    let value = pop_value(context.current_frame_mut()?)?;
                    let record = pop_record_value(context.current_frame_mut()?)?;
                    record.borrow().field(index)?.set(value);
                    Ok(Step::Continue)
                }
                Instruction::LdRecordFieldRef(index) => {
                    let record = pop_record_value(context.current_frame_mut()?)?;
                    let cell = record.borrow().field(index)?;
                    context
                        .current_frame_mut()?
                        .stack
                        .push(StackItem::Ref(cell));
                    Ok(Step::Continue)
                }
                Instruction::LdLateMember(name) => {
                    let receiver = pop_value(context.current_frame_mut()?)?;
                    let object = as_object_ref_in(
                        &receiver,
                        &format!("late member load `{name}`"),
                    )?;
                    let value = self.get_object_member(context.module, &object, &name)?;
                    self.drain_pending_com_events(context, &object)?;
                    context
                        .current_frame_mut()?
                        .stack
                        .push(StackItem::Value(value));
                    Ok(Step::Continue)
                }
                Instruction::LdLateDefaultMember => {
                    let receiver = pop_value(context.current_frame_mut()?)?;
                    let object = as_object_ref_in(&receiver, "late default member load")?;
                    let value = self.get_default_object_member(context.module, &object)?;
                    self.drain_pending_com_events(context, &object)?;
                    context
                        .current_frame_mut()?
                        .stack
                        .push(StackItem::Value(value));
                    Ok(Step::Continue)
                }
                Instruction::StLateMember(name, argc) => {
                    let value = pop_value(context.current_frame_mut()?)?;
                    let args = collect_late_bound_args(context.current_frame_mut()?, argc)?;
                    let receiver = pop_value(context.current_frame_mut()?)?;
                    let object = as_object_ref_in(
                        &receiver,
                        &format!("late member store `{name}`"),
                    )?;
                    self.set_late_bound_member_in_context(
                        context,
                        &object,
                        Some(&name),
                        args,
                        value,
                    )?;
                    Ok(Step::Continue)
                }
                Instruction::StLateDefault(argc) => {
                    let value = pop_value(context.current_frame_mut()?)?;
                    let args = collect_late_bound_args(context.current_frame_mut()?, argc)?;
                    let receiver = pop_value(context.current_frame_mut()?)?;
                    if let Ok(array) = as_array_ref(&receiver) {
                        let indices = values_to_indices(args)?;
                        array.borrow().cell(&indices)?.set(value);
                    } else {
                        let object = as_object_ref_in(&receiver, "late default member store")?;
                        self.set_late_bound_member_in_context(
                            context, &object, None, args, value,
                        )?;
                    }
                    Ok(Step::Continue)
                }
                Instruction::LdElem(rank) => {
                    let indices = pop_indices(context.current_frame_mut()?, rank)?;
                    let array = pop_array_value(context.current_frame_mut()?)?;
                    let value = array.borrow().value_at(&indices)?;
                    context
                        .current_frame_mut()?
                        .stack
                        .push(StackItem::Value(value));
                    Ok(Step::Continue)
                }
                Instruction::StElem(rank) => {
                    let value = pop_value(context.current_frame_mut()?)?;
                    let indices = pop_indices(context.current_frame_mut()?, rank)?;
                    let array_ref = pop_ref(context.current_frame_mut()?)?;
                    let array = as_array_ref(&array_ref.get())?;
                    array.borrow().cell(&indices)?.set(value);
                    Ok(Step::Continue)
                }
                Instruction::LdElemRef(rank) => {
                    let indices = pop_indices(context.current_frame_mut()?, rank)?;
                    let array_ref = pop_ref(context.current_frame_mut()?)?;
                    let array = as_array_ref(&array_ref.get())?;
                    let cell = array.borrow().cell(&indices)?;
                    context
                        .current_frame_mut()?
                        .stack
                        .push(StackItem::Ref(cell));
                    Ok(Step::Continue)
                }
                Instruction::LdArrayLen => {
                    let array = pop_array_value(context.current_frame_mut()?)?;
                    let len = array.borrow().len() as i64;
                    context
                        .current_frame_mut()?
                        .stack
                        .push(StackItem::Value(Value::Long(len)));
                    Ok(Step::Continue)
                }
                Instruction::LdElemLinear => {
                    let index =
                        convert_value(pop_value(context.current_frame_mut()?)?, TypeSymbol::Long)?;
                    let Value::Long(index) = index else {
                        unreachable!("long conversion should return Value::Long");
                    };
                    let array = pop_array_value(context.current_frame_mut()?)?;
                    let value = array.borrow().linear_value_at(index as usize)?;
                    context
                        .current_frame_mut()?
                        .stack
                        .push(StackItem::Value(value));
                    Ok(Step::Continue)
                }
                Instruction::Concat => self
                    .exec_binary(context, BinaryOp::Concat)
                    .map(|_| Step::Continue),
                Instruction::Like => self
                    .exec_binary(context, BinaryOp::Like)
                    .map(|_| Step::Continue),
                Instruction::Add => self
                    .exec_binary(context, BinaryOp::Add)
                    .map(|_| Step::Continue),
                Instruction::Sub => self
                    .exec_binary(context, BinaryOp::Subtract)
                    .map(|_| Step::Continue),
                Instruction::Mul => self
                    .exec_binary(context, BinaryOp::Multiply)
                    .map(|_| Step::Continue),
                Instruction::Pow => self
                    .exec_binary(context, BinaryOp::Power)
                    .map(|_| Step::Continue),
                Instruction::Div => self
                    .exec_binary(context, BinaryOp::Divide)
                    .map(|_| Step::Continue),
                Instruction::IntDiv => self
                    .exec_binary(context, BinaryOp::IntegerDivide)
                    .map(|_| Step::Continue),
                Instruction::Mod => self
                    .exec_binary(context, BinaryOp::Modulo)
                    .map(|_| Step::Continue),
                Instruction::Neg => {
                    let value = pop_value(context.current_frame_mut()?)?;
                    context
                        .current_frame_mut()?
                        .stack
                        .push(StackItem::Value(unary_negate(value)?));
                    Ok(Step::Continue)
                }
                Instruction::Not => {
                    let value = pop_value(context.current_frame_mut()?)?;
                    context
                        .current_frame_mut()?
                        .stack
                        .push(StackItem::Value(unary_not(value)?));
                    Ok(Step::Continue)
                }
                Instruction::And => self
                    .exec_binary(context, BinaryOp::And)
                    .map(|_| Step::Continue),
                Instruction::Or => self
                    .exec_binary(context, BinaryOp::Or)
                    .map(|_| Step::Continue),
                Instruction::Xor => self
                    .exec_binary(context, BinaryOp::Xor)
                    .map(|_| Step::Continue),
                Instruction::Is => self
                    .exec_binary(context, BinaryOp::Is)
                    .map(|_| Step::Continue),
                Instruction::Eq => self
                    .exec_binary(context, BinaryOp::Equal)
                    .map(|_| Step::Continue),
                Instruction::Ne => self
                    .exec_binary(context, BinaryOp::NotEqual)
                    .map(|_| Step::Continue),
                Instruction::Lt => self
                    .exec_binary(context, BinaryOp::Less)
                    .map(|_| Step::Continue),
                Instruction::Le => self
                    .exec_binary(context, BinaryOp::LessEqual)
                    .map(|_| Step::Continue),
                Instruction::Gt => self
                    .exec_binary(context, BinaryOp::Greater)
                    .map(|_| Step::Continue),
                Instruction::Ge => self
                    .exec_binary(context, BinaryOp::GreaterEqual)
                    .map(|_| Step::Continue),
                Instruction::Conv(target) => {
                    let value = pop_value(context.current_frame_mut()?)?;
                    context
                        .current_frame_mut()?
                        .stack
                        .push(StackItem::Value(convert_value(value, target)?));
                    Ok(Step::Continue)
                }
                Instruction::TypeOfIs(type_name) => {
                    let value = pop_value(context.current_frame_mut()?)?;
                    let result = self.exec_typeof_is(context, value, &type_name)?;
                    context
                        .current_frame_mut()?
                        .stack
                        .push(StackItem::Value(Value::Boolean(result)));
                    Ok(Step::Continue)
                }
                Instruction::Br(target) => {
                    context.current_frame_mut()?.ip = target;
                    Ok(Step::Continue)
                }
                Instruction::BrTrue(target) => {
                    let value = pop_value(context.current_frame_mut()?)?;
                    if truthy(&value)? {
                        context.current_frame_mut()?.ip = target;
                    }
                    Ok(Step::Continue)
                }
                Instruction::BrFalse(target) => {
                    let value = pop_value(context.current_frame_mut()?)?;
                    if !truthy(&value)? {
                        context.current_frame_mut()?.ip = target;
                    }
                    Ok(Step::Continue)
                }
                Instruction::GoSub(target) => {
                    let return_ip = context.current_frame()?.ip;
                    context.current_frame_mut()?.gosub_stack.push(return_ip);
                    context.current_frame_mut()?.ip = target;
                    Ok(Step::Continue)
                }
                Instruction::ReturnLabel => {
                    let return_ip = context
                        .current_frame_mut()?
                        .gosub_stack
                        .pop()
                        .ok_or_else(|| VmError::runtime("Return used without an active GoSub"))?;
                    context.current_frame_mut()?.ip = return_ip;
                    Ok(Step::Continue)
                }
                Instruction::Call(target) => {
                    let callee = context.module.procedures.get(target).ok_or_else(|| {
                        VmError::runtime(format!("callee index {target} out of range"))
                    })?;
                    let args = collect_call_args(
                        context.current_frame_mut()?,
                        &callee.symbol.params,
                        callee.symbol.external.is_some(),
                    )?;

                    if callee.symbol.external.is_some() {
                        if let Some(value) = invoke_external(context, &callee.symbol, &args)? {
                            context
                                .current_frame_mut()?
                                .stack
                                .push(StackItem::Value(value));
                        }
                    } else {
                        let frame = CallFrame::new(context.module, target, callee, None, args)?;
                        context.frames.push(frame);
                    }
                    Ok(Step::Continue)
                }
                Instruction::CallMethod(target) => {
                    let callee = context.module.procedures.get(target).ok_or_else(|| {
                        VmError::runtime(format!("callee index {target} out of range"))
                    })?;
                    let args = collect_call_args(
                        context.current_frame_mut()?,
                        &callee.symbol.params,
                        callee.symbol.external.is_some(),
                    )?;
                    let receiver = pop_value(context.current_frame_mut()?)?;
                    let object = as_object_ref_in(&receiver, "method dispatch")?;
                    let (resolved_index, resolved_callee) =
                        resolve_method_dispatch(context.module, &object, target, &callee.symbol)?;
                    let frame = CallFrame::new(
                        context.module,
                        resolved_index,
                        resolved_callee,
                        Some(object),
                        args,
                    )?;
                    context.frames.push(frame);
                    Ok(Step::Continue)
                }
                Instruction::CallLateMember(name, argc) => {
                    let args = collect_late_bound_args(context.current_frame_mut()?, argc)?;
                    let receiver = pop_value(context.current_frame_mut()?)?;
                    let object = as_object_ref_in(
                        &receiver,
                        &format!("late member call `{name}`"),
                    )?;
                    let value = self.invoke_late_bound_member_in_context(
                        context,
                        &object,
                        Some(&name),
                        args,
                    )?;
                    context
                        .current_frame_mut()?
                        .stack
                        .push(StackItem::Value(value));
                    Ok(Step::Continue)
                }
                Instruction::CallLateDefault(argc) => {
                    let args = collect_late_bound_args(context.current_frame_mut()?, argc)?;
                    let receiver = pop_value(context.current_frame_mut()?)?;
                    let value = if let Ok(array) = as_array_ref(&receiver) {
                        let indices = values_to_indices(args)?;
                        array.borrow().value_at(&indices)?
                    } else {
                        let object = as_object_ref_in(&receiver, "late default member call")?;
                        self.invoke_late_bound_member_in_context(context, &object, None, args)?
                    };
                    context
                        .current_frame_mut()?
                        .stack
                        .push(StackItem::Value(value));
                    Ok(Step::Continue)
                }
                Instruction::CallIntrinsic(intrinsic, argc) => {
                    if matches!(intrinsic, Intrinsic::Get | Intrinsic::Put) {
                        let mut args = Vec::with_capacity(argc);
                        for _ in 0..argc {
                            args.push(pop_item(context.current_frame_mut()?)?);
                        }
                        args.reverse();
                        exec_file_transfer(context, intrinsic, args)?;
                    } else if matches!(
                        intrinsic,
                        Intrinsic::VarPtr | Intrinsic::StrPtr | Intrinsic::ObjPtr
                    ) {
                        let mut args = Vec::with_capacity(argc);
                        for _ in 0..argc {
                            args.push(pop_item(context.current_frame_mut()?)?);
                        }
                        args.reverse();
                        let value = exec_pointer_intrinsic(context, intrinsic, args)?;
                        context
                            .current_frame_mut()?
                            .stack
                            .push(StackItem::Value(value));
                    } else {
                        let mut args = Vec::with_capacity(argc);
                        for _ in 0..argc {
                            args.push(pop_value(context.current_frame_mut()?)?);
                        }
                        args.reverse();
                        let value = invoke_intrinsic(
                            intrinsic,
                            args,
                            &mut context.output,
                            &mut context.err_state,
                            &mut context.files,
                            context.automation_host.as_ref(),
                        )?;
                        if intrinsic_return_type(intrinsic, None) != TypeSymbol::Void {
                            context
                                .current_frame_mut()?
                                .stack
                                .push(StackItem::Value(value));
                        }
                    }
                    Ok(Step::Continue)
                }
                Instruction::DebugAssert { expected, actuals } => {
                    let mut capture_values = Vec::with_capacity(actuals.len());
                    for _ in 0..actuals.len() {
                        capture_values.push(pop_value(context.current_frame_mut()?)?);
                    }
                    capture_values.reverse();
                    let condition = pop_value(context.current_frame_mut()?)?;
                    if truthy(&condition)? {
                        Ok(Step::Continue)
                    } else {
                        let line =
                            format_debug_assert_failure(&expected, &actuals, &capture_values)?;
                        println!("{line}");
                        context.output.push(line);
                        Err(VmError::fatal("Debug.Assert failed"))
                    }
                }
                Instruction::ReDim(rank) => self
                    .exec_redim(context, rank, false)
                    .map(|_| Step::Continue),
                Instruction::ReDimPreserve(rank) => {
                    self.exec_redim(context, rank, true).map(|_| Step::Continue)
                }
                Instruction::Erase => self.exec_erase(context).map(|_| Step::Continue),
                Instruction::SetErrResumeNext => {
                    context.current_frame_mut()?.error_handler = ErrorHandler::ResumeNext;
                    Ok(Step::Continue)
                }
                Instruction::SetErrHandler(target) => {
                    context.current_frame_mut()?.error_handler = ErrorHandler::GoTo(target);
                    Ok(Step::Continue)
                }
                Instruction::ClearErrHandler => {
                    context.current_frame_mut()?.error_handler = ErrorHandler::None;
                    Ok(Step::Continue)
                }
                Instruction::Resume => {
                    let resume_ip = context
                        .current_frame()?
                        .last_error_statement_ip
                        .ok_or_else(|| VmError::runtime("Resume used without an active error"))?;
                    context.err_state.clear();
                    context.current_frame_mut()?.ip = resume_ip;
                    Ok(Step::Continue)
                }
                Instruction::ResumeNext => {
                    let resume_ip =
                        context
                            .current_frame()?
                            .last_error_resume_ip
                            .ok_or_else(|| {
                                VmError::runtime("Resume Next used without an active error")
                            })?;
                    context.err_state.clear();
                    context.current_frame_mut()?.ip = resume_ip;
                    Ok(Step::Continue)
                }
                Instruction::ResumeLabel(target) => {
                    context
                        .current_frame()?
                        .last_error_resume_ip
                        .ok_or_else(|| VmError::runtime("Resume used without an active error"))?;
                    context.err_state.clear();
                    context.current_frame_mut()?.ip = target;
                    Ok(Step::Continue)
                }
                Instruction::RaiseEvent(name, argc) => {
                    let args = collect_event_args(context.current_frame_mut()?, argc)?;
                    let source = context
                        .current_frame()?
                        .self_object
                        .clone()
                        .ok_or_else(|| {
                            VmError::runtime("RaiseEvent used outside of class instance")
                        })?;
                    self.raise_event(context, &source, &name, args)?;
                    Ok(Step::Continue)
                }
                Instruction::Pop => {
                    let _ = pop_item(context.current_frame_mut()?)?;
                    Ok(Step::Continue)
                }
                Instruction::Ret => Ok(Step::Return(None)),
                Instruction::RetVal => {
                    let value = pop_value(context.current_frame_mut()?)?;
                    Ok(Step::Return(Some(value)))
                }
            })();

            match outcome {
                Ok(Step::Continue) => {}
                Ok(Step::Return(value)) => {
                    context.frames.pop();
                    if context.frames.len() > target_depth {
                        if let Some(v) = value {
                            context
                                .frames
                                .last_mut()
                                .ok_or_else(|| {
                                    VmError::runtime("VM lost caller frame during nested return")
                                })?
                                .stack
                                .push(StackItem::Value(v));
                        }
                        continue;
                    } else {
                        return Ok(value);
                    }
                }
                Err(error) => {
                    let error = VmError {
                        message: format!(
                            "{} [procedure={} ip={} instruction={}]",
                            error.message,
                            procedure_name,
                            instruction_ip,
                            instruction_debug
                        ),
                        fatal: error.fatal,
                    };
                    if self.handle_runtime_error(context, error.clone())? {
                        continue;
                    }
                    return Err(error);
                }
            }
        }
    }

    fn exec_redim(
        &self,
        context: &mut ThreadContext<'_>,
        rank: usize,
        preserve: bool,
    ) -> VmResult<()> {
        let mut pairs = Vec::with_capacity(rank);
        for _ in 0..rank {
            let upper = as_i32(pop_value(context.current_frame_mut()?)?)?;
            let lower = as_i32(pop_value(context.current_frame_mut()?)?)?;
            pairs.push((lower, upper));
        }
        pairs.reverse();
        let array_ref = pop_ref(context.current_frame_mut()?)?;
        let array = as_array_ref(&array_ref.get())?;
        array
            .borrow_mut()
            .redim(&pairs, preserve, Some(context.module))?;
        Ok(())
    }

    fn exec_typeof_is(
        &self,
        context: &mut ThreadContext<'_>,
        value: Value,
        type_name: &str,
    ) -> VmResult<bool> {
        let object = match value {
            Value::Object(object) => object,
            Value::Variant(VariantValue::Object(object)) => object,
            _ => return Ok(false),
        };
        let Some(object) = object else {
            return Ok(false);
        };
        let object = object.borrow();
        if object.class_name.eq_ignore_ascii_case(type_name) {
            return Ok(true);
        }
        let Some(class_symbol) = context
            .module
            .classes
            .iter()
            .find(|class| class.name.eq_ignore_ascii_case(&object.class_name))
        else {
            return Ok(false);
        };
        Ok(class_symbol
            .implements
            .iter()
            .any(|implemented| implemented.eq_ignore_ascii_case(type_name)))
    }

    fn exec_erase(&self, context: &mut ThreadContext<'_>) -> VmResult<()> {
        let array_ref = pop_ref(context.current_frame_mut()?)?;
        let array = as_array_ref(&array_ref.get())?;
        array.borrow_mut().erase();
        Ok(())
    }

    fn raise_event(
        &self,
        context: &mut ThreadContext<'_>,
        source: &ObjectRef,
        event_name: &str,
        args: Vec<ReferenceCell>,
    ) -> VmResult<()> {
        let subscriptions = context.subscriptions_for_event(source, event_name);
        for subscription in subscriptions.into_iter().rev() {
            let procedure = context
                .module
                .procedures
                .get(subscription.handler_index)
                .ok_or_else(|| {
                    VmError::runtime(format!(
                        "event handler procedure {} out of range",
                        subscription.handler_index
                    ))
                })?;
            let listener_object = match &subscription.listener {
                EventListenerTarget::Module => None,
                EventListenerTarget::Object(object) => Some(object.clone()),
            };
            let frame = CallFrame::new(
                context.module,
                subscription.handler_index,
                procedure,
                listener_object,
                args.clone(),
            )?;
            context.frames.push(frame);
        }
        Ok(())
    }

    fn exec_binary(&self, context: &mut ThreadContext<'_>, op: BinaryOp) -> VmResult<()> {
        let right = pop_value(context.current_frame_mut()?)?;
        let left = pop_value(context.current_frame_mut()?)?;
        let value = binary_op(op, left, right)?;
        context
            .current_frame_mut()?
            .stack
            .push(StackItem::Value(value));
        Ok(())
    }

    fn handle_runtime_error(
        &self,
        context: &mut ThreadContext<'_>,
        error: VmError,
    ) -> VmResult<bool> {
        if error.fatal {
            return Ok(false);
        }
        let handler_index = context
            .frames
            .iter()
            .rposition(|frame| frame.error_handler != ErrorHandler::None);
        let Some(handler_index) = handler_index else {
            return Ok(false);
        };

        while context.frames.len().saturating_sub(1) > handler_index {
            context.frames.pop();
        }

        context.err_state.set(1, error.to_string());
        let procedure_index = context
            .frames
            .get(handler_index)
            .ok_or_else(|| VmError::runtime("missing handler frame"))?
            .procedure_index;
        let procedure = context
            .module
            .procedures
            .get(procedure_index)
            .ok_or_else(|| VmError::runtime("active procedure missing"))?;
        let frame = context
            .frames
            .get_mut(handler_index)
            .ok_or_else(|| VmError::runtime("missing handler frame"))?;
        frame.stack.clear();
        let faulting_ip = frame.ip.saturating_sub(1);
        let statement_ip = current_statement_ip(procedure, faulting_ip);
        let resume_ip = next_statement_ip(procedure, frame.ip);
        frame.last_error_statement_ip = Some(statement_ip);
        frame.last_error_resume_ip = Some(resume_ip);

        match frame.error_handler {
            ErrorHandler::None => Ok(false),
            ErrorHandler::ResumeNext => {
                frame.ip = resume_ip;
                Ok(true)
            }
            ErrorHandler::GoTo(target) => {
                frame.ip = target;
                Ok(true)
            }
        }
    }
}

fn find_host_child_by_index(children: &[ObjectRef], expected: i64) -> Option<ObjectRef> {
    children.iter().find_map(|child| {
        let value = child
            .borrow()
            .host()
            .ok()?
            .properties
            .iter()
            .find(|property| property.name.eq_ignore_ascii_case("Index"))?
            .cell
            .get();
        match value {
            Value::Integer(index) if i64::from(index) == expected => Some(child.clone()),
            Value::Long(index) if index == expected => Some(child.clone()),
            Value::Variant(VariantValue::Integer(index)) if i64::from(index) == expected => {
                Some(child.clone())
            }
            Value::Variant(VariantValue::Long(index)) if index == expected => Some(child.clone()),
            _ => None,
        }
    })
}

fn collect_call_args(
    frame: &mut CallFrame,
    params: &[crate::semantic::symbols::ParameterSymbol],
    is_external: bool,
) -> VmResult<Vec<ReferenceCell>> {
    let mut args = Vec::with_capacity(params.len());
    for param in params.iter().rev() {
        let item = pop_item(frame)?;
        let cell = match param.mode {
            ParamMode::ByRef => match item {
                StackItem::Ref(cell) => cell,
                StackItem::Value(value) => {
                    let value = if param.ty == TypeSymbol::Any || param.ty == TypeSymbol::Variant {
                        value
                    } else {
                        convert_value(value, param.ty)?
                    };
                    parameter_cell(value, param.fixed_string_len)
                }
            },
            ParamMode::ByVal => {
                if is_external && (param.ty == TypeSymbol::String || param.ty == TypeSymbol::Any) {
                    match item {
                        StackItem::Ref(cell) => cell,
                        other => {
                            let value = item_to_value(other)?;
                            let value = if param.ty == TypeSymbol::Any {
                                value
                            } else {
                                convert_value(value, param.ty)?
                            };
                            parameter_cell(value, param.fixed_string_len)
                        }
                    }
                } else {
                    let value = item_to_value(item)?;
                    let value = if param.ty == TypeSymbol::Any {
                        value
                    } else {
                        convert_value(value, param.ty)?
                    };
                    parameter_cell(value, param.fixed_string_len)
                }
            }
        };
        args.push(cell);
    }
    args.reverse();
    Ok(args)
}

pub(crate) unsafe fn invoke_native_callback(
    context_ptr: *mut (),
    procedure_index: usize,
    raw_args: [usize; 4],
) -> usize {
    if context_ptr.is_null() {
        return 0;
    }

    let context = unsafe { &mut *(context_ptr as *mut ThreadContext<'static>) };
    invoke_native_callback_in_context(context, procedure_index, raw_args)
}

fn invoke_native_callback_in_context(
    context: &mut ThreadContext<'_>,
    procedure_index: usize,
    raw_args: [usize; 4],
) -> usize {
    let Some(procedure) = context.module.procedures.get(procedure_index) else {
        context.err_state.set(
            5,
            format!("native callback procedure index {procedure_index} is out of range"),
        );
        return 0;
    };

    let mut args = Vec::with_capacity(procedure.symbol.params.len());
    for (param, raw) in procedure.symbol.params.iter().zip(raw_args) {
        let value = match decode_callback_arg(param, raw) {
            Ok(value) => value,
            Err(error) => {
                context.err_state.set(
                    5,
                    format!(
                        "native callback `{}` argument decode failed: {}",
                        procedure.symbol.name, error
                    ),
                );
                return 0;
            }
        };
        args.push(ReferenceCell::new(value));
    }

    match Vm::invoke_in_context(context, procedure_index, args) {
        Ok(value) => match encode_callback_return(value, procedure.symbol.return_type) {
            Ok(result) => result,
            Err(error) => {
                context.err_state.set(
                    5,
                    format!(
                        "native callback `{}` return conversion failed: {}",
                        procedure.symbol.name, error
                    ),
                );
                0
            }
        },
        Err(error) => {
            context.err_state.set(
                5,
                format!(
                    "native callback `{}` failed: {}",
                    procedure.symbol.name, error
                ),
            );
            0
        }
    }
}

fn decode_callback_arg(param: &ParameterSymbol, raw: usize) -> VmResult<Value> {
    match param.ty {
        TypeSymbol::Integer => Ok(Value::Integer(i32::from(raw as u16 as i16))),
        TypeSymbol::Long => Ok(Value::Long(raw as isize as i64)),
        TypeSymbol::Boolean => Ok(Value::Boolean((raw as i32) != 0)),
        other => Err(VmError::runtime(format!(
            "callback parameter `{}` has unsupported type `{other}`",
            param.name
        ))),
    }
}

fn encode_callback_return(value: Option<Value>, ty: TypeSymbol) -> VmResult<usize> {
    match ty {
        TypeSymbol::Void => Ok(0),
        TypeSymbol::Integer => match value.unwrap_or(Value::Integer(0)) {
            Value::Integer(value) => Ok(value as i16 as isize as usize),
            Value::Long(value) => Ok(value as i16 as isize as usize),
            other => Err(VmError::runtime(format!(
                "callback return expected Integer-compatible value, got `{}`",
                other.ty()
            ))),
        },
        TypeSymbol::Long => match value.unwrap_or(Value::Long(0)) {
            Value::Integer(value) => Ok((value as isize) as usize),
            Value::Long(value) => Ok((value as isize) as usize),
            other => Err(VmError::runtime(format!(
                "callback return expected Long-compatible value, got `{}`",
                other.ty()
            ))),
        },
        TypeSymbol::Boolean => match value.unwrap_or(Value::Boolean(false)) {
            Value::Boolean(value) => Ok(if value { 1 } else { 0 }),
            Value::Integer(value) => Ok((value != 0) as usize),
            Value::Long(value) => Ok((value != 0) as usize),
            other => Err(VmError::runtime(format!(
                "callback return expected Boolean-compatible value, got `{}`",
                other.ty()
            ))),
        },
        other => Err(VmError::runtime(format!(
            "callback return type `{other}` is not supported"
        ))),
    }
}

fn collect_event_args(frame: &mut CallFrame, argc: usize) -> VmResult<Vec<ReferenceCell>> {
    let mut args = Vec::with_capacity(argc);
    for _ in 0..argc {
        args.push(match pop_item(frame)? {
            StackItem::Ref(cell) => cell,
            StackItem::Value(value) => ReferenceCell::new(value),
        });
    }
    args.reverse();
    Ok(args)
}

fn collect_late_bound_args(frame: &mut CallFrame, argc: usize) -> VmResult<Vec<Value>> {
    let mut args = Vec::with_capacity(argc);
    for _ in 0..argc {
        args.push(pop_value(frame)?);
    }
    args.reverse();
    Ok(args)
}

fn format_debug_assert_failure(
    expected: &str,
    actuals: &[String],
    values: &[Value],
) -> VmResult<String> {
    let parts = actuals
        .iter()
        .zip(values.iter())
        .map(|(name, value)| {
            Ok(format!(
                "{name} = {}",
                format_debug_output_value(value.clone())?
            ))
        })
        .collect::<VmResult<Vec<_>>>()?;
    if parts.is_empty() {
        Ok(format!("Debug.Assert failed: expected {expected}"))
    } else {
        Ok(format!(
            "Debug.Assert failed: expected {expected} got {}",
            parts.join(", ")
        ))
    }
}

fn format_debug_output_value(value: Value) -> VmResult<String> {
    match value {
        Value::String(text) => Ok(format!("{text:?}")),
        Value::Object(Some(object)) => Ok(format!("<Object {}>", object.borrow().class_name)),
        Value::Object(None) => Ok("Nothing".to_string()),
        Value::Array(array) => Ok(format!("<Array {:?}()>", array.borrow().element_type)),
        Value::Record(record) => Ok(format!("<Record {}>", record.borrow().type_name)),
        Value::Variant(VariantValue::String(text)) => Ok(format!("{text:?}")),
        Value::Variant(VariantValue::Object(Some(object))) => {
            Ok(format!("<Object {}>", object.borrow().class_name))
        }
        Value::Variant(VariantValue::Object(None)) => Ok("Nothing".to_string()),
        Value::Variant(VariantValue::Array(array)) => {
            Ok(format!("<Array {:?}()>", array.borrow().element_type))
        }
        Value::Variant(VariantValue::Record(record)) => {
            Ok(format!("<Record {}>", record.borrow().type_name))
        }
        Value::Variant(VariantValue::Empty) | Value::Void => Ok("Empty".to_string()),
        Value::Variant(VariantValue::Null) => Ok("Null".to_string()),
        Value::Variant(VariantValue::Error(number)) => Ok(format!("CVErr({number})")),
        other => match convert_value(other, TypeSymbol::String)? {
            Value::String(text) => Ok(text.to_string()),
            _ => unreachable!(),
        },
    }
}

fn exec_file_transfer(
    context: &mut ThreadContext<'_>,
    intrinsic: Intrinsic,
    args: Vec<StackItem>,
) -> VmResult<()> {
    if !(2..=3).contains(&args.len()) {
        return Err(VmError::runtime(format!(
            "{intrinsic:?} expects file number, optional position, and a value"
        )));
    }
    let number = as_long(item_to_value(args[0].clone())?)? as i32;
    let (position_item, payload_item) = if args.len() == 2 {
        (None, &args[1])
    } else {
        (Some(&args[1]), &args[2])
    };
    let position = match position_item {
        Some(item) => optional_file_position(item_to_value(item.clone())?)?,
        None => None,
    };

    match intrinsic {
        Intrinsic::Get => {
            let StackItem::Ref(cell) = payload_item else {
                return Err(VmError::runtime("Get requires a ByRef target"));
            };
            context.files.get(number, position, cell)
        }
        Intrinsic::Put => {
            let cell = match payload_item {
                StackItem::Ref(cell) => cell.clone(),
                StackItem::Value(value) => ReferenceCell::new(value.clone()),
            };
            context.files.put(number, position, &cell)
        }
        _ => unreachable!("only file transfer intrinsics call this helper"),
    }
}

fn exec_pointer_intrinsic(
    context: &mut ThreadContext<'_>,
    intrinsic: Intrinsic,
    args: Vec<StackItem>,
) -> VmResult<Value> {
    if args.len() != 1 {
        return Err(VmError::runtime(format!(
            "{intrinsic:?} expects exactly one argument"
        )));
    }

    match intrinsic {
        Intrinsic::VarPtr => match args.into_iter().next().unwrap() {
            StackItem::Ref(cell) => Ok(Value::Long(context.pointer_state.var_ptr(cell)?)),
            StackItem::Value(value) => {
                let cell = ReferenceCell::new(value);
                Ok(Value::Long(context.pointer_state.var_ptr(cell)?))
            }
        },
        Intrinsic::StrPtr => match args.into_iter().next().unwrap() {
            StackItem::Ref(cell) => Ok(Value::Long(context.pointer_state.str_ptr(cell)?)),
            StackItem::Value(value) => {
                let cell = ReferenceCell::new(value);
                Ok(Value::Long(context.pointer_state.str_ptr(cell)?))
            }
        },
        Intrinsic::ObjPtr => {
            let value = item_to_value(args.into_iter().next().unwrap())?;
            match value {
                Value::Object(object) => Ok(Value::Long(context.pointer_state.obj_ptr(object))),
                Value::Variant(VariantValue::Object(object)) => {
                    Ok(Value::Long(context.pointer_state.obj_ptr(object)))
                }
                other => Err(VmError::runtime(format!(
                    "ObjPtr expects an object-compatible value, got `{}`",
                    other.ty()
                ))),
            }
        }
        _ => unreachable!("only pointer intrinsics call this helper"),
    }
}

fn parameter_cell(value: Value, fixed_string_len: Option<usize>) -> ReferenceCell {
    ReferenceCell::with_fixed_string_len(value, fixed_string_len)
}

fn load_constant(module: &BytecodeModule, index: usize) -> VmResult<Value> {
    match module
        .constants
        .get(index)
        .ok_or_else(|| VmError::runtime(format!("constant index {index} out of range")))?
    {
        ConstantValue::Integer(value) => Ok(Value::Integer(*value as i32)),
        ConstantValue::Double(bits) => Ok(Value::Double(f64::from_bits(*bits))),
        ConstantValue::Str(value) => Ok(Value::String(value.as_str().into())),
        ConstantValue::Boolean(value) => Ok(Value::Boolean(*value)),
        ConstantValue::Empty => Ok(Value::Variant(VariantValue::Empty)),
        ConstantValue::Null => Ok(Value::Variant(VariantValue::Null)),
        ConstantValue::Nothing => Ok(Value::Object(None)),
    }
}

fn pop_item(frame: &mut CallFrame) -> VmResult<StackItem> {
    frame
        .stack
        .pop()
        .ok_or_else(|| VmError::runtime("stack underflow"))
}

fn pop_value(frame: &mut CallFrame) -> VmResult<Value> {
    item_to_value(pop_item(frame)?)
}

fn pop_ref(frame: &mut CallFrame) -> VmResult<ReferenceCell> {
    match pop_item(frame)? {
        StackItem::Ref(cell) => Ok(cell),
        StackItem::Value(_) => Err(VmError::runtime("expected reference on stack")),
    }
}

fn item_to_value(item: StackItem) -> VmResult<Value> {
    match item {
        StackItem::Value(value) => Ok(value),
        StackItem::Ref(cell) => Ok(cell.get()),
    }
}

fn optional_file_position(value: Value) -> VmResult<Option<i64>> {
    match value {
        Value::Void | Value::Variant(VariantValue::Empty) => Ok(None),
        other => Ok(Some(as_long(other)?)),
    }
}

fn pop_indices(frame: &mut CallFrame, rank: usize) -> VmResult<Vec<i32>> {
    let mut indices = Vec::with_capacity(rank);
    for _ in 0..rank {
        indices.push(as_i32(pop_value(frame)?)?);
    }
    indices.reverse();
    Ok(indices)
}

fn values_to_indices(values: Vec<Value>) -> VmResult<Vec<i32>> {
    values.into_iter().map(as_i32).collect()
}

fn as_i32(value: Value) -> VmResult<i32> {
    match convert_value(value, TypeSymbol::Long)? {
        Value::Long(value) => i32::try_from(value)
            .map_err(|_| VmError::runtime(format!("numeric overflow (i32: {value})"))),
        Value::Integer(value) => Ok(value),
        _ => unreachable!(),
    }
}

fn as_long(value: Value) -> VmResult<i64> {
    match convert_value(value, TypeSymbol::Long)? {
        Value::Long(value) => Ok(value),
        _ => unreachable!(),
    }
}

fn pop_array_value(frame: &mut CallFrame) -> VmResult<std::rc::Rc<std::cell::RefCell<ArrayValue>>> {
    let value = pop_value(frame)?;
    as_array_ref(&value)
}

fn pop_record_value(frame: &mut CallFrame) -> VmResult<RecordRef> {
    let value = pop_value(frame)?;
    as_record_ref(&value)
}

fn as_array_ref(value: &Value) -> VmResult<std::rc::Rc<std::cell::RefCell<ArrayValue>>> {
    match value {
        Value::Array(array) => Ok(array.clone()),
        Value::Variant(crate::runtime::value::VariantValue::Array(array)) => Ok(array.clone()),
        _ => Err(VmError::runtime("expected array value")),
    }
}

fn as_object_ref_in(value: &Value, context: &str) -> VmResult<ObjectRef> {
    match value {
        Value::Object(Some(object)) => Ok(object.clone()),
        Value::Variant(crate::runtime::value::VariantValue::Object(Some(object))) => {
            Ok(object.clone())
        }
        Value::Object(None) | Value::Variant(crate::runtime::value::VariantValue::Object(None)) => {
            Err(VmError::runtime("object variable is Nothing"))
        }
        _ => Err(VmError::runtime(format!(
            "{context}: expected object value, got {}",
            value_runtime_type_name(value),
        ))),
    }
}

fn value_runtime_type_name(value: &Value) -> String {
    match value {
        Value::Void => "Empty".to_string(),
        Value::Integer(_) => "Integer".to_string(),
        Value::Long(_) => "Long".to_string(),
        Value::Single(_) => "Single".to_string(),
        Value::Double(_) => "Double".to_string(),
        Value::Date(_) => "Date".to_string(),
        Value::Currency(_) => "Currency".to_string(),
        Value::Decimal(_) => "Decimal".to_string(),
        Value::Boolean(_) => "Boolean".to_string(),
        Value::String(_) => "String".to_string(),
        Value::Array(array) => format!("{:?}()", array.borrow().element_type),
        Value::Object(Some(object)) => object.borrow().class_name.clone(),
        Value::Object(None) => "Nothing".to_string(),
        Value::Record(record) => record.borrow().type_name.clone(),
        Value::Variant(variant) => match variant {
            VariantValue::Empty => "Empty".to_string(),
            VariantValue::Null => "Null".to_string(),
            VariantValue::Error(_) => "Error".to_string(),
            other => value_runtime_type_name(&other.clone().into_value()),
        },
    }
}

fn object_adapter<'a>(
    module: &'a BytecodeModule,
    object: &ObjectRef,
) -> Box<dyn ObjectAdapter + 'a> {
    if object.borrow().is_com_backed() {
        Box::new(ComObjectAdapter::new(object.clone()))
    } else if object.borrow().is_host_backed() {
        Box::new(HostObjectAdapter::new(module, object.clone()))
    } else {
        Box::new(InternalObjectAdapter::new(module, object.clone()))
    }
}

fn as_record_ref(value: &Value) -> VmResult<RecordRef> {
    match value {
        Value::Record(record) => Ok(record.clone()),
        Value::Variant(crate::runtime::value::VariantValue::Record(record)) => Ok(record.clone()),
        _ => Err(VmError::runtime("expected record value")),
    }
}

fn collection_key_text(value: &Value) -> VmResult<String> {
    match value {
        Value::String(text) => Ok(text.to_string()),
        Value::Variant(VariantValue::String(text)) => Ok(text.to_string()),
        other => Err(VmError::runtime(format!(
            "collection key must be a string, got {other:?}"
        ))),
    }
}

fn coerce_object_invoke_result(
    result: Option<Value>,
    return_type: TypeSymbol,
) -> VmResult<Option<Value>> {
    match result {
        Some(value) if return_type != TypeSymbol::Void => {
            Ok(Some(convert_value(value, return_type)?))
        }
        other => Ok(other),
    }
}

fn new_object(
    module: &BytecodeModule,
    automation_host: &dyn crate::runtime::automation::AutomationHost,
    class_name: &str,
) -> VmResult<ObjectRef> {
    if class_name.eq_ignore_ascii_case("Collection") {
        return Ok(std::rc::Rc::new(std::cell::RefCell::new(
            ObjectInstance::new_collection(),
        )));
    }
    if let Some(class) = module
        .classes
        .iter()
        .find(|class| class.name.eq_ignore_ascii_case(class_name))
    {
        return Ok(std::rc::Rc::new(std::cell::RefCell::new(
            ObjectInstance::new(module, class),
        )));
    }
    if let Some(object) = automation_host.create_object(class_name, None)? {
        return Ok(object);
    }
    Err(VmError::runtime(format!("unknown class `{class_name}`")))
}

fn load_class_object(
    context: &mut ThreadContext<'_>,
    class_name: &str,
    automation_host: &dyn crate::runtime::automation::AutomationHost,
) -> VmResult<ObjectRef> {
    if let Some(object) = context.load_class_object(class_name) {
        return Ok(object);
    }
    let object = new_object(context.module, automation_host, class_name)?;
    context.store_class_object(class_name, object.clone());
    Ok(object)
}

fn resolve_method_dispatch<'a>(
    module: &'a BytecodeModule,
    receiver: &ObjectRef,
    target_index: usize,
    callee: &ProcedureSymbol,
) -> VmResult<(usize, &'a crate::bytecode::module::BytecodeProcedure)> {
    let receiver_class = receiver.borrow().class_name.clone();
    if callee
        .owner_class
        .as_deref()
        .is_some_and(|owner| owner.eq_ignore_ascii_case(&receiver_class))
    {
        let procedure = module
            .procedures
            .get(target_index)
            .ok_or_else(|| VmError::runtime(format!("callee index {target_index} out of range")))?;
        return Ok((target_index, procedure));
    }

    let Some(interface_name) = callee.owner_class.as_deref() else {
        return Err(VmError::runtime(
            "method dispatch is missing owner class metadata",
        ));
    };
    let receiver_class_symbol = module
        .classes
        .iter()
        .find(|class| class.name.eq_ignore_ascii_case(&receiver_class))
        .ok_or_else(|| VmError::runtime(format!("unknown class `{receiver_class}`")))?;
    if !receiver_class_symbol
        .implements
        .iter()
        .any(|implemented| implemented.eq_ignore_ascii_case(interface_name))
    {
        return Err(VmError::runtime(format!(
            "class `{receiver_class}` does not implement `{interface_name}`"
        )));
    }

    let implementation_name = format!("{interface_name}_{}", callee.name);
    let resolved_index = module
        .procedures
        .iter()
        .position(|procedure| {
            procedure
                .symbol
                .owner_class
                .as_deref()
                .is_some_and(|owner| owner.eq_ignore_ascii_case(&receiver_class))
                && procedure.symbol.kind == callee.kind
                && procedure
                    .symbol
                    .name
                    .eq_ignore_ascii_case(&implementation_name)
        })
        .ok_or_else(|| {
            VmError::runtime(format!(
                "class `{receiver_class}` is missing implementation `{implementation_name}`"
            ))
        })?;
    let procedure = module
        .procedures
        .get(resolved_index)
        .ok_or_else(|| VmError::runtime(format!("callee index {resolved_index} out of range")))?;
    Ok((resolved_index, procedure))
}

fn next_statement_ip(
    procedure: &crate::bytecode::module::BytecodeProcedure,
    current_ip: usize,
) -> usize {
    if current_ip >= procedure.instructions.len() {
        return current_ip;
    }

    for (offset, instruction) in procedure.instructions.iter().enumerate().skip(current_ip) {
        if matches!(
            instruction,
            Instruction::Nop | Instruction::Ret | Instruction::RetVal
        ) {
            return offset;
        }
    }

    procedure.instructions.len()
}

fn current_statement_ip(
    procedure: &crate::bytecode::module::BytecodeProcedure,
    current_ip: usize,
) -> usize {
    if current_ip >= procedure.instructions.len() {
        return procedure.instructions.len();
    }

    for offset in (0..=current_ip).rev() {
        if matches!(procedure.instructions[offset], Instruction::Nop) {
            return offset;
        }
    }

    0
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::fs;
    use std::rc::Rc;
    use std::time::{SystemTime, UNIX_EPOCH};

    use crate::bytecode::module::BytecodeModule;
    use crate::lowering::lower_module;
    use crate::runtime::automation::AutomationRegistry;
    use crate::runtime::com_adapter_contract::{
        AutomationValue, ComAdapterContract, ComDispatchMember, ComInvocationKind,
    };
    use crate::runtime::object::ObjectInstance;
    use crate::runtime::value::{Value, VariantValue};
    use crate::vm::{ThreadContext, invoke_native_callback};
    use crate::{Vm, VmResult, bind_module, parse_module};

    #[test]
    fn executes_function_call_and_returns_value() {
        let parsed = parse_module(
            "Function AddOne(x As Integer) As Integer\nAddOne = x + 1\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_procedure(&lowered.module, 0, vec![Value::Integer(4)]);

        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result.unwrap(), Some(Value::Integer(5)));
    }

    #[test]
    fn executes_byref_arrays_and_intrinsics() {
        let parsed = parse_module(
            "Sub Bump(ByRef value As Integer)\nvalue = value + 1\nEnd Sub\nFunction Main() As Long\nDim values() As Integer\nReDim values(1 To 3)\nvalues(2) = 10\nBump values(2)\nDebug.Print CStr(values(2))\nMain = UBound(values)\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm
            .execute_module_with_output(&lowered.module, "Main")
            .unwrap();

        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result.return_value, Some(Value::Long(3)));
        assert_eq!(result.output, vec!["11".to_string()]);
    }

    #[test]
    fn debug_assert_passes_without_output() {
        let parsed = parse_module(
            "Function Main() As Long\nDim value As Long\nvalue = 3\nDebug.Assert value = 3\nMain = value\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm
            .execute_module_with_output(&lowered.module, "Main")
            .unwrap();

        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result.return_value, Some(Value::Long(3)));
        assert!(result.output.is_empty());
    }

    #[test]
    fn debug_assert_reports_variable_values_and_terminates() {
        let parsed = parse_module(
            "Function Main() As Long\nOn Error Resume Next\nDim leftValue As Long\nDim rightValue As Long\nleftValue = 1\nrightValue = 2\nDebug.Assert leftValue = rightValue\nMain = 99\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let mut context = ThreadContext::new(&lowered.module);
        let error = Vm.invoke(&mut context, 0, Vec::new()).unwrap_err();

        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(error.to_string(), "Debug.Assert failed");
        assert_eq!(
            context.output,
            vec!["Debug.Assert failed: expected leftValue = rightValue got leftValue = 1, rightValue = 2".to_string()]
        );
    }

    #[test]
    fn debug_assert_reports_member_access_values() {
        let parsed = parse_module(
            "Class DataSource\nPublic RecordCount As Long\nEnd Class\nFunction Main() As Long\nDim tData As DataSource\nSet tData = New DataSource\ntData.RecordCount = 3\nDebug.Assert tData.RecordCount > 1000\nMain = 99\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let mut context = ThreadContext::new(&lowered.module);
        let main_index = lowered
            .module
            .procedures
            .iter()
            .position(|procedure| procedure.symbol.name.eq_ignore_ascii_case("Main"))
            .expect("expected Main procedure");
        let error = Vm.invoke(&mut context, main_index, Vec::new()).unwrap_err();

        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(error.to_string(), "Debug.Assert failed");
        assert_eq!(
            context.output,
            vec![
                "Debug.Assert failed: expected tData.RecordCount > 1000 got tData.RecordCount = 3"
                    .to_string()
            ]
        );
    }

    #[test]
    fn debug_builtin_object_supports_late_bound_print() {
        let parsed = parse_module(
            "Sub Main()\nDim logger As Object\nSet logger = Debug\nlogger.Print \"late\"\nEnd Sub\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm
            .execute_module_with_output(&lowered.module, "Main")
            .unwrap();

        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result.output, vec!["late".to_string()]);
    }

    #[test]
    fn executes_optional_named_and_mid_len() {
        let parsed = parse_module(
            "Function Slice(Optional ByVal count As Long = 2, ByVal text As String) As String\nSlice = Mid$(text, 2, count)\nEnd Function\nFunction Main() As Long\nDim text As String\ntext = Slice(text:=\"abcd\")\nMain = Len(text)\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::Long(2)));
    }

    #[test]
    fn executes_optional_constant_expression_defaults() {
        let parsed = parse_module(
            "Const DefaultMode As Long = 2\nFunction ModeName(Optional ByVal mode As Long = DefaultMode) As String\nIf mode = DefaultMode Then\nModeName = \"matching\"\nElse\nModeName = \"other\"\nEnd If\nEnd Function\nFunction Main() As String\nMain = ModeName()\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::String("matching".to_string().into())));
    }

    #[test]
    fn executes_elseif_and_exit_for() {
        let parsed = parse_module(
            "Function Main() As Long\nDim sum As Long\nDim i As Long\nFor i = 1 To 10\nIf i = 2 Then\nsum = sum + 20\nElseIf i = 3 Then\nExit For\nElse\nsum = sum + 1\nEnd If\nNext\nMain = sum\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::Long(21)));
    }

    #[test]
    fn executes_do_loop_and_exit_do() {
        let parsed = parse_module(
            "Function Main() As Long\nDim i As Long\nDo\ni = i + 1\nIf i = 4 Then\nExit Do\nEnd If\nLoop Until i = 10\nMain = i\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::Long(4)));
    }

    #[test]
    fn executes_while_wend_and_exit_sub() {
        let parsed = parse_module(
            "Sub StopEarly()\nDim i As Long\nWhile i < 10\ni = i + 1\nIf i = 3 Then\nExit Sub\nEnd If\nWend\nDebug.Print \"unreachable\"\nEnd Sub\nFunction Main() As Long\nDim i As Long\nWhile i < 5\ni = i + 1\nWend\nStopEarly\nMain = i\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm
            .execute_module_with_output(&lowered.module, "Main")
            .unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result.return_value, Some(Value::Long(5)));
        assert!(result.output.is_empty());
    }

    #[test]
    fn executes_select_case_with_enum_and_const_values() {
        let parsed = parse_module(
            "Const BaseValue As Long = 2\nEnum Color\nColorRed = BaseValue\nColorBlue\nEnd Enum\nFunction Main() As Long\nSelect Case ColorBlue\nCase BaseValue\nMain = 10\nCase ColorRed + 1, 99\nMain = 20\nCase Else\nMain = 30\nEnd Select\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::Long(20)));
    }

    #[test]
    fn executes_module_level_variables() {
        let parsed = parse_module(
            "Private counter As Long\nSub Increment()\ncounter = counter + 1\nEnd Sub\nFunction Main() As Long\nIncrement\nIncrement\nMain = counter\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::Long(2)));
    }

    #[test]
    fn executes_static_local_declarations() {
        let parsed = parse_module(
            "Function NextValue() As Long\nStatic current As Long\ncurrent = current + 1\nNextValue = current\nEnd Function\nFunction Main() As Long\nMain = NextValue() + NextValue()\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::Long(3)));
    }

    #[test]
    fn executes_static_procedure_locals() {
        let parsed = parse_module(
            "Static Function NextValue() As Long\nDim current As Long\ncurrent = current + 1\nNextValue = current\nEnd Function\nFunction Main() As Long\nMain = NextValue() + NextValue()\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::Long(3)));
    }

    #[test]
    fn executes_udt_fields_and_with_block() {
        let parsed = parse_module(
            "Type Point\nX As Long\nY As Long\nEnd Type\nFunction Main() As Long\nDim p As Point\nWith p\n.X = 4\n.Y = .X + 3\nEnd With\nMain = p.Y\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::Long(7)));
    }

    #[test]
    fn executes_nested_with_on_nested_udts() {
        let parsed = parse_module(
            "Type Point\nX As Long\nEnd Type\nType Wrapper\nPoint As Point\nEnd Type\nFunction Main() As Long\nDim w As Wrapper\nWith w\nWith .Point\n.X = 9\nEnd With\nMain = .Point.X\nEnd With\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::Long(9)));
    }

    #[test]
    fn executes_string_concat_with_ampersand() {
        let parsed = parse_module(
            "Function Main() As String\nMain = \"hello\" & \" \" & CStr(42)\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::String("hello 42".to_string().into())));
    }

    #[test]
    fn executes_class_properties_and_methods() {
        let parsed = parse_module(
            "Class Counter\nDim currentValue As Integer\nProperty Get Value() As Integer\nValue = currentValue\nEnd Property\nProperty Let Value(ByVal nextValue As Integer)\ncurrentValue = nextValue\nEnd Property\nSub Increment(ByVal amount As Integer)\ncurrentValue = currentValue + amount\nEnd Sub\nEnd Class\nFunction Main() As Long\nDim counter As Counter\nSet counter = New Counter\ncounter.Value = 2\ncounter.Increment(3)\nMain = counter.Value\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::Long(5)));
    }

    #[test]
    fn executes_late_bound_object_members() {
        let parsed = parse_module(
            "Class Counter\nDim currentValue As Long\nProperty Get Value() As Long\nValue = currentValue\nEnd Property\nProperty Let Value(ByVal nextValue As Long)\ncurrentValue = nextValue\nEnd Property\nSub Increment(ByVal amount As Long)\ncurrentValue = currentValue + amount\nEnd Sub\nEnd Class\nFunction Main() As Long\nDim counter As Object\nSet counter = New Counter\ncounter.Value = 2\ncounter.Increment 3\nMain = counter.Value\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::Long(5)));
    }

    #[test]
    fn executes_late_bound_default_member_invocation() {
        let parsed = parse_module(
            "Function Main() As String\nDim items As Object\nSet items = New Collection\nitems.Add \"alpha\"\nitems.Add \"beta\"\nMain = CStr(items(2))\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::String("beta".to_string().into())));
    }

    #[test]
    fn executes_scripting_dictionary_default_member_assignment_and_chained_call() {
        let parsed = parse_module(
            "Function Main() As Long\nDim dict As Object\nDim key As String\nSet dict = CreateObject(\"Scripting.Dictionary\")\nkey = \"group\"\nIf Not dict.Exists(key) Then Set dict(key) = New Collection\ndict(key).Add 7\nMain = CLng(dict(key).Count)\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::Long(1)));
    }

    #[test]
    fn executes_typename_for_scripting_dictionary_as_dictionary() {
        let parsed = parse_module(
            "Function Main() As String\nDim dict As Object\nSet dict = CreateObject(\"Scripting.Dictionary\")\nMain = TypeName(dict)\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::String("Dictionary".to_string().into())));
    }

    #[test]
    fn executes_scripting_dictionary_stored_internal_object_chained_method_call() {
        let parsed = parse_module(
            "Class Box\nPrivate currentValue As Long\nPublic Sub Touch(ByVal nextValue As Long)\ncurrentValue = nextValue\nEnd Sub\nPublic Property Get Value() As Long\nValue = currentValue\nEnd Property\nEnd Class\nFunction Main() As Long\nDim dict As Object\nSet dict = CreateObject(\"Scripting.Dictionary\")\nSet dict(\"k\") = New Box\ndict(\"k\").Touch 9\nMain = dict(\"k\").Value\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::Long(9)));
    }

    #[test]
    fn executes_scripting_dictionary_access_through_object_field() {
        let parsed = parse_module(
            "Class Box\nPrivate currentValue As Long\nPublic Sub Touch(ByVal nextValue As Long)\ncurrentValue = nextValue\nEnd Sub\nPublic Property Get Value() As Long\nValue = currentValue\nEnd Property\nEnd Class\nPrivate Type TState\nCache As Object\nEnd Type\nClass Holder\nPrivate This As TState\nPublic Function Run() As Long\nIf This.Cache Is Nothing Then Set This.Cache = CreateObject(\"Scripting.Dictionary\")\nSet This.Cache(\"k\") = New Box\nThis.Cache(\"k\").Touch 11\nRun = This.Cache(\"k\").Value\nEnd Function\nEnd Class\nFunction Main() As Long\nDim holder As Holder\nSet holder = New Holder\nMain = holder.Run()\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::Long(11)));
    }

    #[test]
    fn executes_object_property_get_returning_uninitialized_object_field_as_nothing() {
        let parsed = parse_module(
            "Private Type TState\nCache As Object\nEnd Type\nClass Holder\nPrivate This As TState\nPublic Property Get CacheObj() As Object\nSet CacheObj = This.Cache\nEnd Property\nEnd Class\nFunction Main() As String\nDim holder As Holder\nDim obj As Object\nSet holder = New Holder\nSet obj = holder.CacheObj\nMain = TypeName(obj)\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::String("Nothing".to_string().into())));
    }

    #[test]
    fn executes_udt_with_object_field_return_assigned_into_udt_array() {
        let parsed = parse_module(
            "Private Type TokenDefinition\nName As String\nRegexObj As Object\nEnd Type\nPrivate Function GetTokenDefinition() As TokenDefinition\nGetTokenDefinition.Name = \"tok\"\nSet GetTokenDefinition.RegexObj = CreateObject(\"VBScript.RegExp\")\nGetTokenDefinition.RegexObj.Pattern = \"^(?:\\\\d+)\"\nEnd Function\nFunction Main() As String\nDim defs() As TokenDefinition\nReDim defs(1 To 1)\ndefs(1) = GetTokenDefinition()\nMain = defs(1).Name & \":\" & TypeName(defs(1).RegexObj)\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::String("tok:RegExp".to_string().into())));
    }

    #[test]
    fn executes_function_returning_udt_array_with_object_fields() {
        let parsed = parse_module(
            "Private Type TokenDefinition\nName As String\nRegexObj As Object\nEnd Type\nPrivate Function GetTokenDefinition() As TokenDefinition\nGetTokenDefinition.Name = \"tok\"\nSet GetTokenDefinition.RegexObj = CreateObject(\"VBScript.RegExp\")\nEnd Function\nPrivate Function GetTokenDefinitions() As TokenDefinition()\nDim defs() As TokenDefinition\nReDim defs(1 To 1)\ndefs(1) = GetTokenDefinition()\nGetTokenDefinitions = defs\nEnd Function\nFunction Main() As String\nDim defs() As TokenDefinition\ndefs = GetTokenDefinitions()\nMain = defs(1).Name & \":\" & TypeName(defs(1).RegexObj)\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::String("tok:RegExp".to_string().into())));
    }

    #[test]
    fn executes_udt_array_stored_in_private_this_field() {
        let parsed = parse_module(
            "Private Type Inner\nName As String\nEnd Type\nPrivate Type TThis\nTokens() As Inner\nEnd Type\nClass C\nPrivate This As TThis\nPublic Function Run() As String\nDim defs() As Inner\nReDim defs(1 To 1)\ndefs(1).Name = \"x\"\nThis.Tokens = defs\nRun = This.Tokens(1).Name\nEnd Function\nEnd Class\nFunction Main() As String\nDim c As C\nSet c = New C\nMain = c.Run()\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::String("x".to_string().into())));
    }

    #[test]
    fn executes_variant_array_default_index_read_and_write() {
        let parsed = parse_module(
            "Function Main() As Long\nDim arr() As Variant\nDim v As Variant\nReDim arr(1 To 2)\narr(1) = 10\nv = arr\nv(2) = 25\nMain = v(2)\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::Long(25)));
    }

    #[test]
    fn executes_predeclared_class_object_receiver_for_factory_methods() {
        let parsed = parse_module(
            "Class C\nPublic Function Create() As C\nSet Create = Me\nEnd Function\nEnd Class\nFunction Main() As Boolean\nMain = (C.Create Is C)\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::Boolean(true)));
    }

    #[test]
    fn executes_byref_array_element_with_variable_index_and_one_based_bounds() {
        let parsed = parse_module(
            "Private Sub CopyVariant(ByRef dest As Variant, ByVal value As Variant)\ndest = value\nEnd Sub\nFunction Main() As String\nDim tempArgs() As Variant\nDim i As Long\nReDim tempArgs(1 To 1)\ni = 1\nCall CopyVariant(tempArgs(i), \"county\")\nMain = CStr(tempArgs(1))\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::String("county".to_string().into())));
    }

    #[test]
    fn executes_for_loop_with_negative_step_without_running_past_end() {
        let parsed = parse_module(
            "Function Main() As String\nDim i As Long\nFor i = 1 To 1 Step -1\nMain = Main & CStr(i)\nNext i\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::String("1".to_string().into())));
    }

    #[test]
    fn executes_redim_after_array_assignment_inside_negative_step_loop() {
        let parsed = parse_module(
            "Private Sub InitEmpty(ByRef tempArgs() As Variant)\ntempArgs = Array()\nEnd Sub\nPrivate Sub CopyVariant(ByRef dest As Variant, ByVal value As Variant)\ndest = value\nEnd Sub\nFunction Main() As String\nDim tempArgs() As Variant\nDim argCount As Variant\nDim iParamIndex As Long\nCall InitEmpty(tempArgs)\nargCount = 1\nReDim tempArgs(1 To argCount)\nFor iParamIndex = argCount To 1 Step -1\nCall CopyVariant(tempArgs(iParamIndex), \"county\")\nNext iParamIndex\nMain = CStr(tempArgs(1))\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::String("county".to_string().into())));
    }

    #[test]
    fn executes_default_string_coercion_for_regexp_match_object() {
        let parsed = parse_module(
            "Function Main() As String\nDim rx As Object\nDim matches As Object\nSet rx = CreateObject(\"VBScript.RegExp\")\nrx.Pattern = \"(\\d+)\"\nSet matches = rx.Execute(\"123\")\nMain = CStr(matches(0))\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::String("123".to_string().into())));
    }

    #[test]
    fn executes_optional_default_argument_on_internal_class_method() {
        let parsed = parse_module(
            "Class C\nPrivate Function Peek(name As String, Optional offset As Long = 1) As Long\nPeek = offset\nEnd Function\nPublic Function Run() As Long\nRun = Peek(\"x\")\nEnd Function\nEnd Class\nFunction Main() As Long\nDim c As C\nSet c = New C\nMain = c.Run()\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::Long(1)));
    }

    #[derive(Debug)]
    struct CounterAutomation {
        value: Rc<RefCell<i64>>,
    }

    impl ComAdapterContract for CounterAutomation {
        fn type_name(&self) -> &str {
            "Demo.Counter"
        }

        fn resolve_member(&self, dispatch_name: &str) -> VmResult<ComDispatchMember> {
            Ok(ComDispatchMember {
                dispatch_id: match dispatch_name {
                    "Value" => 1,
                    "Increment" => 2,
                    other => panic!("unexpected dispatch name {other}"),
                },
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
                (1, ComInvocationKind::PropertyGet) | (1, ComInvocationKind::MethodInvoke) => {
                    Ok(Some(AutomationValue::Long(*self.value.borrow())))
                }
                (1, ComInvocationKind::PropertyLet) => {
                    let next = match args[0] {
                        AutomationValue::Long(value) => value,
                        AutomationValue::Integer(value) => i64::from(value),
                        ref other => panic!("expected numeric assignment, got {other:?}"),
                    };
                    *self.value.borrow_mut() = next;
                    Ok(None)
                }
                (2, ComInvocationKind::MethodInvoke) => {
                    let amount = match args[0] {
                        AutomationValue::Long(value) => value,
                        AutomationValue::Integer(value) => i64::from(value),
                        ref other => panic!("expected numeric increment, got {other:?}"),
                    };
                    *self.value.borrow_mut() += amount;
                    Ok(Some(AutomationValue::Long(*self.value.borrow())))
                }
                other => panic!("unexpected automation invocation {other:?}"),
            }
        }

        fn default_member_name(&self) -> Option<&str> {
            Some("Value")
        }
    }

    #[test]
    fn executes_createobject_through_automation_host() {
        let parsed = parse_module(
            "Function Main() As Long\nDim counter As Object\nSet counter = CreateObject(\"Demo.Counter\")\ncounter.Value = 2\ncounter.Increment 3\nMain = counter.Value\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let mut automation = AutomationRegistry::new();
        automation.register_creatable_adapter("Demo.Counter", || {
            Ok(Rc::new(CounterAutomation {
                value: Rc::new(RefCell::new(0)),
            }))
        });
        let result = Vm
            .execute_module_in_host(&lowered.module, "Main", Rc::new(automation))
            .unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::Long(5)));
    }

    #[test]
    fn executes_getobject_through_automation_host() {
        let parsed = parse_module(
            "Function Main() As Long\nDim counter As Object\nSet counter = GetObject(\"Demo.Counter\")\nMain = counter.Increment(4)\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let state = Rc::new(RefCell::new(7));
        let mut automation = AutomationRegistry::new();
        let state_for_factory = state.clone();
        automation.register_running_class_adapter("Demo.Counter", move || {
            Ok(Rc::new(CounterAutomation {
                value: state_for_factory.clone(),
            }))
        });
        let result = Vm
            .execute_module_in_host(&lowered.module, "Main", Rc::new(automation))
            .unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::Long(11)));
        assert_eq!(*state.borrow(), 11);
    }

    #[test]
    fn executes_for_each_over_array() {
        let parsed = parse_module(
            "Function Main() As Long\nDim values() As Integer\nDim value As Integer\nReDim values(1 To 3)\nvalues(1) = 4\nvalues(2) = 5\nvalues(3) = 6\nFor Each value In values\nMain = Main + value\nNext\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::Long(15)));
    }

    #[test]
    fn executes_for_each_over_object_count_item_protocol() {
        let parsed = parse_module(
            "Class Bag\nDim values() As Integer\nSub Init()\nReDim values(0 To 2)\nvalues(0) = 2\nvalues(1) = 3\nvalues(2) = 4\nEnd Sub\nProperty Get Count() As Long\nCount = 3\nEnd Property\nProperty Get Item(ByVal index As Long) As Integer\nItem = values(index)\nEnd Property\nEnd Class\nFunction Main() As Long\nDim bag As Bag\nDim value As Integer\nSet bag = New Bag\nbag.Init\nFor Each value In bag\nMain = Main + value\nNext\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::Long(9)));
    }

    #[test]
    fn executes_builtin_collection_members() {
        let parsed = parse_module(
            "Function Main() As String\nDim items As Collection\nSet items = New Collection\nitems.Add \"alpha\"\nitems.Add \"beta\", \"b\"\nitems.Add Item:=\"gamma\", Key:=\"g\", Before:=2\nMain = CStr(items.Count) & \":\" & CStr(items.Item(1)) & \":\" & CStr(items.Item(\"g\"))\nitems.Remove \"b\"\nMain = Main & \":\" & CStr(items.Count) & \":\" & CStr(items.Item(2))\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(Value::String("3:alpha:gamma:2:gamma".to_string().into()))
        );
    }

    #[test]
    fn executes_for_each_over_builtin_collection() {
        let parsed = parse_module(
            "Function Main() As String\nDim items As Collection\nDim value As Variant\nSet items = New Collection\nitems.Add \"a\"\nitems.Add \"b\"\nitems.Add Item:=\"c\", After:=1\nFor Each value In items\nMain = Main & CStr(value)\nNext\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::String("acb".to_string().into())));
    }

    #[test]
    fn executes_interface_dispatch_via_implements() {
        let parsed = parse_module(
            "Class ICounter\nFunction Value() As Long\nEnd Function\nEnd Class\nClass Counter\nImplements ICounter\nFunction ICounter_Value() As Long\nICounter_Value = 7\nEnd Function\nEnd Class\nFunction Main() As Long\nDim counter As ICounter\nSet counter = New Counter\nMain = counter.Value()\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::Long(7)));
    }

    #[test]
    fn executes_withevents_and_raiseevent() {
        let parsed = parse_module(
            "Class Notifier\nEvent Changed(ByVal nextValue As Long)\nSub Fire(ByVal nextValue As Long)\nRaiseEvent Changed(nextValue)\nEnd Sub\nEnd Class\nDim WithEvents watcher As Notifier\nDim observed As Long\nPrivate Sub watcher_Changed(ByVal nextValue As Long)\nobserved = nextValue\nEnd Sub\nFunction Main() As Long\nSet watcher = New Notifier\nwatcher.Fire 9\nMain = observed\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::Long(9)));
    }

    #[test]
    fn executes_gosub_and_return() {
        let parsed = parse_module(
            "Function Main() As Long\nMain = 1\nGoSub handler\nMain = Main + 10\nExit Function\nhandler:\nMain = Main + 2\nReturn\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::Long(13)));
    }

    #[test]
    fn executes_on_error_and_err_intrinsics() {
        let parsed = parse_module(
            "Function Main() As Long\nOn Error Resume Next\nDim values() As Integer\nReDim values(1 To 2)\nMain = values(3)\nDebug.Print Err.Description\nMain = Err.Number\nErr.Clear()\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm
            .execute_module_with_output(&lowered.module, "Main")
            .unwrap();

        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result.return_value, Some(Value::Long(1)));
        assert_eq!(result.output, vec!["array index out of range".to_string()]);
    }

    #[test]
    fn executes_resume_same_statement_and_clears_err() {
        let parsed = parse_module(
            "Function Main() As String\nDim attempt As Long\nOn Error GoTo handler\nattempt = attempt + 1\nMain = CStr(10 / (attempt - 1))\nMain = Main & \":\" & CStr(Err.Number)\nExit Function\nhandler:\nIf attempt = 1 Then\nattempt = 2\nResume\nEnd If\nMain = \"failed\"\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::String("10:0".to_string().into())));
    }

    #[test]
    fn executes_resume_label_with_gosub_handler_flow() {
        let parsed = parse_module(
            "Function Main() As String\nOn Error GoTo handler\nDim values() As Integer\nMain = CStr(values(1))\nExit Function\nhandler:\nGoSub fixup\nResume after_handler\nfixup:\nReDim values(1 To 1)\nvalues(1) = 42\nReturn\nafter_handler:\nMain = CStr(values(1))\nMain = Main & \":\" & CStr(Err.Number)\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::String("42".to_string().into())));
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn executes_on_error_resume_next_for_external_failures() {
        let parsed = parse_module(
            "Declare Function MissingProc Lib \"kernel32\" Alias \"DefinitelyMissingProc\" () As Long\nFunction Main() As String\nOn Error Resume Next\nMain = CStr(MissingProc())\nMain = CStr(Err.Number) & \":\" & CStr(Len(Err.Description) > 0)\nErr.Clear\nMain = Main & \":\" & CStr(Err.Number)\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::String("1:True:0".to_string().into())));
    }

    #[test]
    fn nested_handled_errors_do_not_leave_err_dirty() {
        let parsed = parse_module(
            "Sub Inner()\nOn Error Resume Next\nDim values() As Integer\nDebug.Print CStr(values(1))\nErr.Clear\nEnd Sub\nFunction Main() As String\nInner\nMain = CStr(Err.Number) & \":\" & CStr(Len(Err.Description))\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::String("0:0".to_string().into())));
    }

    #[test]
    fn executes_math_and_conversion_intrinsics() {
        let parsed = parse_module(
            "Function Main() As Double\nMain = CDbl(Abs(-5)) + Sqr(9) + Val(\"12xyz\")\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::Double(20.0)));
    }

    #[test]
    fn executes_financial_payment_and_rate_intrinsics() {
        let parsed = parse_module(
            "Function Main() As String\nDim payment As Double\npayment = Pmt(CDbl(\"0.01\"), 12, 1000)\nMain = FormatNumber(payment, 2) & \":\" & FormatNumber(FV(CDbl(\"0.01\"), 12, payment, 1000), 2) & \":\" & FormatNumber(PV(CDbl(\"0.01\"), 12, payment, 0), 2) & \":\" & FormatNumber(NPer(CDbl(\"0.01\"), payment, 1000, 0), 2) & \":\" & FormatNumber(Rate(12, payment, 1000, 0), 4) & \":\" & FormatNumber(IPmt(CDbl(\"0.01\"), 1, 12, 1000), 2) & \":\" & FormatNumber(PPmt(CDbl(\"0.01\"), 1, 12, 1000), 2)\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(Value::String(
                "-88.85:0.00:1,000.00:12.00:0.0100:-10.00:-78.85"
                    .to_string()
                    .into()
            ))
        );
    }

    #[test]
    fn executes_financial_return_and_depreciation_intrinsics() {
        let parsed = parse_module(
            "Function Main() As String\nDim cashflows As Variant\ncashflows = Array(-100, 60, 60)\nMain = FormatNumber(NPV(CDbl(\"0.1\"), 100, 200, 300), 2) & \":\" & FormatNumber(IRR(cashflows), 4) & \":\" & FormatNumber(MIRR(cashflows, CDbl(\"0.1\"), CDbl(\"0.1\")), 4) & \":\" & FormatNumber(SLN(1000, 100, 5), 2) & \":\" & FormatNumber(SYD(1000, 100, 5, 1), 2) & \":\" & FormatNumber(DDB(1000, 100, 5, 2), 2)\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(Value::String(
                "481.59:0.1307:0.1225:180.00:300.00:240.00"
                    .to_string()
                    .into()
            ))
        );
    }

    #[test]
    fn executes_color_math_helpers() {
        let parsed = parse_module(
            "Function Main() As String\nMain = CStr(RGB(1, 2, 3)) & \":\" & CStr(QBColor(1))\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(Value::String("197121:8388608".to_string().into()))
        );
    }

    #[test]
    fn executes_bankers_rounding_for_integer_conversions() {
        let parsed = parse_module(
            "Function Main() As String\nMain = CStr(CInt(CDbl(\"1.5\"))) & \":\" & CStr(CInt(CDbl(\"2.5\"))) & \":\" & CStr(CLng(CDbl(\"2147483646.6\")))\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(Value::String("2:2:2147483647".to_string().into()))
        );
    }

    #[test]
    fn detects_vb_integer_and_long_overflow() {
        let parsed = parse_module(
            "Function Main() As Long\nDim i As Integer\ni = 32767\ni = i + 1\nMain = 2147483647\nMain = Main + 1\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let error = Vm.execute_module(&lowered.module, "Main").unwrap_err();

        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert!(error.to_string().contains("overflow"));
    }

    #[test]
    fn executes_variant_arithmetic_and_empty_semantics() {
        let parsed = parse_module(
            "Function Main() As String\nDim a As Variant\nDim b As Variant\nDim c As Variant\na = CVar(1)\nb = CVar(2)\nMain = TypeName(a + b) & \":\" & CStr(VarType(a + b)) & \":\" & CStr(CLng(a + b)) & \":\" & CStr(CLng(c + 5))\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(Value::String("Integer:2:3:5".to_string().into()))
        );
    }

    #[test]
    fn executes_null_propagation_and_isnull() {
        let parsed = parse_module(
            "Function Main() As String\nDim v As Variant\nv = Null\nMain = CStr(IsNull(v + 1)) & \":\" & CStr(VarType(v)) & \":\" & TypeName(v)\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(Value::String("True:1:Null".to_string().into()))
        );
    }

    #[test]
    fn executes_cverr_and_iserror() {
        let parsed = parse_module(
            "Function Main() As String\nDim v As Variant\nv = CVErr(5)\nMain = CStr(IsError(v)) & \":\" & CStr(VarType(v)) & \":\" & TypeName(v)\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(Value::String("True:10:Error".to_string().into()))
        );
    }

    #[test]
    fn executes_nothing_inspection_and_comparison() {
        let parsed = parse_module(
            "Class Counter\nEnd Class\nFunction Main() As String\nDim obj As Counter\nSet obj = Nothing\nMain = TypeName(obj) & \":\" & CStr(IsObject(obj)) & \":\" & CStr(obj = Nothing)\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(Value::String("Nothing:True:True".to_string().into()))
        );
    }

    #[test]
    fn executes_mixed_type_coercion_matrix_cases() {
        let parsed = parse_module(
            "Function Main() As String\nDim text As String\nDim numeric As Long\ntext = 42\nnumeric = \"7\"\nMain = text & \":\" & CStr(numeric) & \":\" & CStr(\"2\" + 3) & \":\" & CStr(\"10\" > 2) & \":\" & CStr(True + 1) & \":\" & CStr(\"3\" = 3)\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(Value::String("42:7:5:True:0:True".to_string().into()))
        );
    }

    #[test]
    fn executes_date_currency_and_decimal_conversions() {
        let parsed = parse_module(
            "Function Main() As String\nMain = TypeName(CDate(\"2024-01-10\")) & \":\" & TypeName(CCur(\"12.34\")) & \":\" & TypeName(CDec(\"1.5\"))\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(Value::String("Date:Currency:Decimal".to_string().into()))
        );
    }

    #[test]
    fn executes_date_arithmetic() {
        let parsed = parse_module(
            "Function Main() As String\nMain = CStr(CLng(CDate(\"2024-01-10\") - CDate(\"2024-01-05\"))) & \":\" & CStr(IsDate(CDate(\"2024-01-10\") + 1))\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::String("5:True".to_string().into())));
    }

    #[test]
    fn executes_datetime_component_and_format_intrinsics() {
        let parsed = parse_module(
            "Function Main() As String\nDim dt As Date\ndt = DateSerial(2024, 1, 10) + TimeSerial(12, 5, 9)\nMain = CStr(Year(dt)) & \":\" & CStr(Month(dt)) & \":\" & CStr(Day(dt)) & \":\" & CStr(Hour(dt)) & \":\" & CStr(Minute(dt)) & \":\" & CStr(Second(dt)) & \":\" & FormatDateTime(dt, vbShortDate) & \":\" & FormatDateTime(dt, vbShortTime)\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(Value::String(
                "2024:1:10:12:5:9:01/10/2024:12:05".to_string().into()
            ))
        );
    }

    #[test]
    fn executes_datetime_interval_intrinsics() {
        let parsed = parse_module(
            "Function Main() As String\nDim baseDate As Date\nbaseDate = DateSerial(2024, 1, 10)\nMain = FormatDateTime(DateAdd(\"m\", 1, baseDate), vbShortDate) & \":\" & CStr(DateDiff(\"d\", baseDate, DateAdd(\"m\", 1, baseDate))) & \":\" & CStr(DatePart(\"q\", baseDate)) & \":\" & MonthName(2, True) & \":\" & WeekdayName(4, True, vbSunday)\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(Value::String("02/10/2024:31:1:Feb:Wed".to_string().into()))
        );
    }

    #[test]
    fn executes_weekday_and_timer_intrinsics() {
        let parsed = parse_module(
            "Function Main() As String\nDim sampleDate As Date\nsampleDate = DateSerial(2024, 1, 10)\nMain = CStr(Weekday(sampleDate, vbSunday)) & \":\" & WeekdayName(Weekday(sampleDate, vbSunday), False, vbSunday) & \":\" & CStr(Timer >= 0)\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(Value::String("4:Wednesday:True".to_string().into()))
        );
    }

    #[test]
    fn executes_currency_and_decimal_math() {
        let parsed = parse_module(
            "Function Main() As String\nMain = FormatCurrency(CCur(\"1.25\") + CCur(\"2.5\")) & \":\" & CStr(CDec(\"1.5\") + CDec(\"2.25\"))\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(Value::String("3.7500:3.75".to_string().into()))
        );
    }

    #[test]
    fn executes_format_and_strconv_intrinsics() {
        let parsed = parse_module(
            "Function Main() As String\nMain = FormatNumber(CDbl(\"12.3456\"), 2) & \":\" & FormatPercent(CDbl(\"0.125\"), 1) & \":\" & Format(DateSerial(2024, 1, 10), \"yyyy-mm-dd\") & \":\" & StrConv(\"hello world\", vbProperCase) & \":\" & Format(CCur(\"3.75\"), \"Currency\")\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(Value::String(
                "12.35:12.5%:2024-01-10:Hello World:3.7500"
                    .to_string()
                    .into()
            ))
        );
    }

    #[test]
    fn executes_string_compare_mode_intrinsics() {
        let parsed = parse_module(
            "Function Main() As String\nDim filtered As Variant\nDim pieces As Variant\nfiltered = Filter(Array(\"Alpha\", \"beta\", \"ALPHA\"), \"alpha\", True, vbTextCompare)\npieces = Split(\"AbA\", \"a\", -1, vbTextCompare)\nMain = CStr(InStr(1, \"Alphabet\", \"PH\", vbTextCompare)) & \":\" & Replace(\"Alpha\", \"PH\", \"X\", 1, -1, vbTextCompare) & \":\" & Join(pieces, \"-\") & \":\" & CStr(UBound(filtered) - LBound(filtered) + 1) & \":\" & CStr(StrComp(\"AbC\", \"aBc\", vbTextCompare))\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(Value::String("3:AlXa:-b-:2:0".to_string().into()))
        );
    }

    #[test]
    fn executes_variant_backed_date_arithmetic() {
        let parsed = parse_module(
            "Function Main() As String\nDim v As Variant\nv = CDate(\"2024-01-10\")\nMain = TypeName(v + 1) & \":\" & CStr(IsDate(v + 1))\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::String("Date:True".to_string().into())));
    }

    #[test]
    fn executes_fixed_length_string_assignment_semantics() {
        let parsed = parse_module(
            "Function Main() As String\nDim shortText As String * 4\nDim nulText As String * 5\nshortText = \"ab\"\nnulText = \"ab\" & Chr$(0) & \"cd\"\nMain = shortText & \":\" & CStr(Len(shortText)) & \":\" & Left$(shortText, 2) & \":\" & CStr(InStr(nulText, Chr$(0))) & \":\" & CStr(Len(nulText))\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(Value::String("ab  :4:ab:3:5".to_string().into()))
        );
    }

    #[test]
    fn executes_fixed_length_string_fields_like_vb_storage() {
        let parsed = parse_module(
            "Class BufferHolder\nDim stored As String * 4\nProperty Let Value(ByVal nextValue As String)\nstored = nextValue\nEnd Property\nProperty Get Value() As String\nValue = stored\nEnd Property\nEnd Class\nFunction Main() As String\nDim holder As BufferHolder\nSet holder = New BufferHolder\nholder.Value = \"abcdef\"\nMain = holder.Value & \":\" & CStr(Len(holder.Value))\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::String("abcd:4".to_string().into())));
    }

    #[test]
    fn executes_multidimensional_redim_preserve() {
        let parsed = parse_module(
            "Function Main() As String\nDim values() As Long\nReDim values(1 To 2, 1 To 2)\nvalues(1, 1) = 11\nvalues(1, 2) = 12\nvalues(2, 1) = 21\nvalues(2, 2) = 22\nReDim Preserve values(1 To 2, 1 To 3)\nMain = CStr(values(1, 1)) & \":\" & CStr(values(1, 2)) & \":\" & CStr(values(2, 1)) & \":\" & CStr(values(2, 2)) & \":\" & CStr(values(1, 3))\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(Value::String("11:12:21:22:0".to_string().into()))
        );
    }

    #[test]
    fn rejects_redim_preserve_non_last_dimension_changes() {
        let parsed = parse_module(
            "Function Main() As Long\nDim values() As Long\nReDim values(1 To 2, 1 To 2)\nReDim Preserve values(1 To 3, 1 To 2)\nMain = 1\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let error = Vm.execute_module(&lowered.module, "Main").unwrap_err();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert!(
            error
                .to_string()
                .contains("can only change the upper bound of the last dimension")
        );
    }

    #[test]
    fn executes_zero_length_filter_array_bounds() {
        let parsed = parse_module(
            "Function Main() As String\nDim values As Variant\nvalues = Filter(Array(\"alpha\"), \"z\")\nMain = TypeName(values) & \":\" & CStr(LBound(values)) & \":\" & CStr(UBound(values)) & \":\" & CStr(IsArray(values))\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(Value::String("String():0:-1:True".to_string().into()))
        );
    }

    #[test]
    fn executes_builtin_vba_library_constants() {
        let parsed = parse_module(
            "Function Main() As String\nMain = CStr(StrComp(\"a\", \"A\", vbTextCompare)) & \":\" & CStr(VarType(\"x\") = vbString) & \":\" & CStr(MsgBox(\"hello\", vbOKOnly, \"Title\") = vbOK) & \":\" & CStr(Len(vbCrLf))\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(Value::String("0:True:True:2".to_string().into()))
        );
    }

    #[test]
    fn executes_unallocated_array_bound_error_paths() {
        let parsed = parse_module(
            "Function Main() As String\nDim values() As Integer\nDim marker As Long\nOn Error Resume Next\nMain = CStr(IsArray(values))\nMain = Main & \":\" & CStr(Err.Number)\nmarker = LBound(values)\nMain = Main & \":\" & CStr(Err.Number)\nErr.Clear\nmarker = UBound(values, 0)\nMain = Main & \":\" & CStr(Err.Number)\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::String("True:0:1:1".to_string().into())));
    }

    #[test]
    fn executes_string_pipeline_intrinsics() {
        let parsed = parse_module(
            "Function Main() As String\nMain = Replace(Join(Split(\"alpha,beta,gamma\", \",\"), \"|\"), \"a\", \"x\") & \":\" & CStr(InStrRev(\"bananas\", \"na\"))\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(Value::String("xlphx|betx|gxmmx:5".to_string().into()))
        );
    }

    #[test]
    fn executes_array_and_type_intrinsics() {
        let parsed = parse_module(
            "Function Main() As String\nMain = TypeName(Array(1, 2, 3)) & \":\" & CStr(LBound(Array(1, 2, 3))) & \":\" & CStr(UBound(Array(1, 2, 3))) & \":\" & CStr(VarType(Array(1, 2, 3))) & \":\" & CStr(IsArray(Array(1, 2, 3)))\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(Value::String("Variant():0:2:8192:True".to_string().into()))
        );
    }

    #[test]
    fn executes_file_io_intrinsics() {
        let path = temp_file_path("roundtrip.txt");
        let path_text = path.to_string_lossy().replace('\\', "\\\\");
        let source = format!(
            "Function Main() As String\nDim fileNo As Long\nfileNo = FreeFile()\nOpen \"{path_text}\", \"Output\", fileNo\nPrint fileNo, \"alpha\"\nPrint fileNo, \"beta\"\nClose fileNo\nfileNo = FreeFile()\nOpen \"{path_text}\", \"Input\", fileNo\nMain = CStr(LOF(fileNo)) & \":\" & LineInput(fileNo) & \":\" & CStr(Loc(fileNo)) & \":\" & CStr(EOF(fileNo)) & \":\" & Input(4, fileNo)\nClose fileNo\nEnd Function\n"
        );
        let parsed = parse_module(&source);
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(Value::String("13:alpha:8:False:beta".to_string().into()))
        );

        let file_contents = fs::read_to_string(&path).unwrap();
        assert_eq!(file_contents, "alpha\r\nbeta\r\n");
        let _ = fs::remove_file(path);
    }

    #[test]
    fn executes_native_vb_file_io_statements() {
        let path = temp_file_path("hello_world.txt");
        let path_text = path.to_string_lossy().replace('\\', "\\\\");
        let source = format!(
            "Option Explicit\nSub Main()\nDim outfile\noutfile = FreeFile()\nOpen \"{path_text}\" For Output As #outfile\nPrint #outfile, \"Hello, World!\"\nClose #outfile\nEnd Sub\n"
        );
        let parsed = parse_module(&source);
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, None);
        assert_eq!(fs::read_to_string(&path).unwrap(), "Hello, World!\r\n");
        let _ = fs::remove_file(path);
    }

    #[test]
    fn executes_binary_get_put_and_file_attr() {
        let path = temp_file_path("binary_roundtrip.dat");
        let path_text = path.to_string_lossy().replace('\\', "\\\\");
        let source = format!(
            "Function Main() As String\nDim fileNo As Long\nDim value As Long\nDim name As String * 4\nfileNo = FreeFile()\nOpen \"{path_text}\" For Binary As #fileNo\nPut #fileNo, , CLng(42)\nname = \"AB\"\nPut #fileNo, , name\nvalue = 0\nname = \"\"\nSeek fileNo, 1\nGet #fileNo, , value\nGet #fileNo, , name\nMain = CStr(value) & \":\" & name & \":\" & CStr(Seek(fileNo)) & \":\" & CStr(FileAttr(fileNo, 1))\nClose #fileNo\nEnd Function\n"
        );
        let parsed = parse_module(&source);
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(Value::String("42:AB  :9:32".to_string().into()))
        );
        let _ = fs::remove_file(path);
    }

    #[test]
    fn executes_random_get_put_and_filesystem_metadata_intrinsics() {
        let path = temp_file_path("random_roundtrip.dat");
        let path_text = path.to_string_lossy().replace('\\', "\\\\");
        let source = format!(
            "Type Person\nId As Long\nName As String * 4\nEnd Type\nFunction Main() As String\nDim fileNo As Long\nDim person As Person\nfileNo = FreeFile()\nOpen \"{path_text}\" For Random As #fileNo Len = 8\nperson.Id = 7\nperson.Name = \"AL\"\nPut #fileNo, 2, person\nperson.Id = 0\nperson.Name = \"\"\nGet #fileNo, 2, person\nMain = CStr(person.Id) & \":\" & person.Name & \":\" & CStr(Loc(fileNo)) & \":\" & CStr(FileAttr(fileNo, 1))\nClose #fileNo\nSetAttr \"{path_text}\", vbReadOnly\nMain = Main & \":\" & TypeName(FileDateTime(\"{path_text}\")) & \":\" & CStr(GetAttr(\"{path_text}\") <> vbNormal) & \":\" & CStr(FileLen(\"{path_text}\"))\nSetAttr \"{path_text}\", vbNormal\nEnd Function\n"
        );
        let parsed = parse_module(&source);
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(Value::String("7:AL  :3:4:Date:True:16".to_string().into()))
        );
        let _ = fs::remove_file(path);
    }

    #[test]
    fn executes_conditional_compilation_with_default_constants() {
        let result = execute_main(
            "#If VBA6 Then\nFunction Main() As Long\nMain = 11\nEnd Function\n#Else\nFunction Main() As Long\nMain = 22\nEnd Function\n#End If\n",
        );
        assert_eq!(result, Some(Value::Long(11)));
    }

    #[test]
    fn library_smoke_constants_family() {
        let result = execute_main(
            "Function Main() As String\nMain = vbCrLf & \":\" & CStr(vbTextCompare) & \":\" & CStr(vbMonday) & \":\" & CStr(vbReadOnly) & \":\" & CStr(vbOK) & \":\" & CStr(vbUpperCase) & \":\" & CStr(vbVariant)\nEnd Function\n",
        );
        assert_eq!(
            result,
            Some(Value::String("\r\n:1:2:1:1:1:12".to_string().into()))
        );
    }

    #[test]
    fn library_smoke_datetime_family() {
        let result = execute_main(
            "Function Main() As String\nDim dt As Date\ndt = DateSerial(2024, 1, 10)\nMain = FormatDateTime(DateAdd(\"d\", 2, dt), vbShortDate) & \":\" & WeekdayName(Weekday(dt))\nEnd Function\n",
        );
        assert_eq!(
            result,
            Some(Value::String("01/12/2024:Wednesday".to_string().into()))
        );
    }

    #[test]
    fn library_smoke_strings_family() {
        let result = execute_main(
            "Function Main() As String\nMain = Replace(\"Alpha Beta\", \"a\", \"x\", 1, -1, vbTextCompare) & \":\" & FormatNumber(CDbl(\"12.5\"), 1)\nEnd Function\n",
        );
        assert_eq!(
            result,
            Some(Value::String("xlphx Betx:12.5".to_string().into()))
        );
    }

    #[test]
    fn library_smoke_information_and_interaction_families() {
        let result = execute_main(
            "Function Main() As String\nMain = TypeName(Array(1, 2)) & \":\" & CStr(IsArray(Array(1, 2))) & \":\" & CStr(Choose(2, \"red\", \"green\")) & \":\" & CStr(Switch(False, \"a\", True, \"b\"))\nEnd Function\n",
        );
        assert_eq!(
            result,
            Some(Value::String("Variant():True:green:b".to_string().into()))
        );
    }

    #[test]
    fn library_smoke_collection_family() {
        let result = execute_main(
            "Function Main() As String\nDim items As Collection\nSet items = New Collection\nitems.Add \"first\", \"a\"\nitems.Add \"second\", \"b\"\nMain = CStr(items.Count) & \":\" & CStr(items.Item(\"b\"))\nEnd Function\n",
        );
        assert_eq!(result, Some(Value::String("2:second".to_string().into())));
    }

    #[test]
    fn adapter_dispatch_get_set_and_invoke_work_for_internal_objects() {
        let source = "Class Counter\nDim currentValue As Long\nProperty Get Value() As Long\nValue = currentValue\nEnd Property\nProperty Let Value(ByVal nextValue As Long)\ncurrentValue = nextValue\nEnd Property\nFunction Increment(ByVal amount As Long) As Long\ncurrentValue = currentValue + amount\nIncrement = currentValue\nEnd Function\nEnd Class\nFunction Main() As Long\nMain = 0\nEnd Function\n";
        let parsed = parse_module(source);
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let class = lowered
            .module
            .classes
            .iter()
            .find(|class| class.name.eq_ignore_ascii_case("Counter"))
            .unwrap()
            .clone();
        let object = std::rc::Rc::new(std::cell::RefCell::new(ObjectInstance::new(
            &lowered.module,
            &class,
        )));

        Vm.set_object_member(&lowered.module, &object, "Value", Value::Integer(3))
            .unwrap();
        assert_eq!(
            Vm.get_object_member(&lowered.module, &object, "Value")
                .unwrap(),
            Value::Long(3)
        );
        assert_eq!(
            Vm.invoke_object_member(&lowered.module, &object, "Increment", vec![Value::Long(4)])
                .unwrap(),
            Some(Value::Long(7))
        );
        assert_eq!(
            Vm.get_object_member(&lowered.module, &object, "Value")
                .unwrap(),
            Value::Long(7)
        );
    }

    #[test]
    fn adapter_dispatch_supports_collection_default_member() {
        let module = BytecodeModule {
            version: 1,
            constants: vec![],
            classes: vec![],
            user_types: vec![],
            module_slots: vec![],
            procedures: vec![],
        };
        let object = std::rc::Rc::new(std::cell::RefCell::new(ObjectInstance::new_collection()));

        Vm.invoke_object_member(
            &module,
            &object,
            "Add",
            vec![Value::String("alpha".to_string().into())],
        )
        .unwrap();
        Vm.invoke_object_member(
            &module,
            &object,
            "Add",
            vec![
                Value::String("beta".to_string().into()),
                Value::String("b".to_string().into()),
            ],
        )
        .unwrap();

        assert_eq!(
            Vm.get_object_member(&module, &object, "Count").unwrap(),
            Value::Long(2)
        );
        assert_eq!(
            Vm.invoke_default_object_member(&module, &object, vec![Value::Long(2)])
                .unwrap(),
            Some(Value::Variant(VariantValue::String(
                "beta".to_string().into()
            )))
        );
    }

    #[test]
    fn adapter_dispatch_supports_com_get_set_invoke_and_default_member() {
        struct MockComAdapter;

        impl crate::runtime::com_adapter_contract::ComAdapterContract for MockComAdapter {
            fn type_name(&self) -> &str {
                "Excel.Range"
            }

            fn resolve_member(
                &self,
                dispatch_name: &str,
            ) -> VmResult<crate::runtime::com_adapter_contract::ComDispatchMember> {
                Ok(crate::runtime::com_adapter_contract::ComDispatchMember {
                    dispatch_id: match dispatch_name {
                        "Value" => 1,
                        "Offset" => 2,
                        "Parent" => 3,
                        other => panic!("unexpected dispatch name {other}"),
                    },
                    canonical_name: dispatch_name.to_string(),
                })
            }

            fn invoke(
                &self,
                member: &crate::runtime::com_adapter_contract::ComDispatchMember,
                kind: crate::runtime::com_adapter_contract::ComInvocationKind,
                args: Vec<crate::runtime::com_adapter_contract::AutomationValue>,
            ) -> VmResult<Option<crate::runtime::com_adapter_contract::AutomationValue>>
            {
                match (member.dispatch_id, kind) {
                    (1, crate::runtime::com_adapter_contract::ComInvocationKind::PropertyGet) => {
                        Ok(Some(
                            crate::runtime::com_adapter_contract::AutomationValue::String(
                                "hello".to_string(),
                            ),
                        ))
                    }
                    (1, crate::runtime::com_adapter_contract::ComInvocationKind::PropertyLet) => {
                        assert_eq!(
                            args,
                            vec![crate::runtime::com_adapter_contract::AutomationValue::Long(
                                5
                            )]
                        );
                        Ok(None)
                    }
                    (3, crate::runtime::com_adapter_contract::ComInvocationKind::PropertySet) => {
                        assert_eq!(
                            args,
                            vec![
                                crate::runtime::com_adapter_contract::AutomationValue::Object(None)
                            ]
                        );
                        Ok(None)
                    }
                    (2, crate::runtime::com_adapter_contract::ComInvocationKind::MethodInvoke) => {
                        assert_eq!(
                            args,
                            vec![
                                crate::runtime::com_adapter_contract::AutomationValue::Long(1),
                                crate::runtime::com_adapter_contract::AutomationValue::Long(2),
                            ]
                        );
                        Ok(Some(
                            crate::runtime::com_adapter_contract::AutomationValue::String(
                                "offset".to_string(),
                            ),
                        ))
                    }
                    (1, crate::runtime::com_adapter_contract::ComInvocationKind::MethodInvoke) => {
                        assert!(args.is_empty());
                        Ok(Some(
                            crate::runtime::com_adapter_contract::AutomationValue::String(
                                "hello".to_string(),
                            ),
                        ))
                    }
                    other => panic!("unexpected COM invocation {other:?}"),
                }
            }

            fn default_member_name(&self) -> Option<&str> {
                Some("Value")
            }
        }

        let module = BytecodeModule {
            version: 1,
            constants: vec![],
            classes: vec![],
            user_types: vec![],
            module_slots: vec![],
            procedures: vec![],
        };
        let object = std::rc::Rc::new(std::cell::RefCell::new(ObjectInstance::new_com(
            std::rc::Rc::new(MockComAdapter),
        )));

        assert_eq!(
            Vm.get_object_member(&module, &object, "Value").unwrap(),
            Value::String("hello".to_string().into())
        );
        assert_eq!(
            Vm.get_default_object_member(&module, &object).unwrap(),
            Value::String("hello".to_string().into())
        );
        Vm.set_object_member(&module, &object, "Value", Value::Long(5))
            .unwrap();
        Vm.set_object_member(&module, &object, "Parent", Value::Object(None))
            .unwrap();
        assert_eq!(
            Vm.invoke_object_member(
                &module,
                &object,
                "Offset",
                vec![Value::Long(1), Value::Long(2)]
            )
            .unwrap(),
            Some(Value::String("offset".to_string().into()))
        );
        assert_eq!(
            Vm.invoke_default_object_member(&module, &object, vec![])
                .unwrap(),
            Some(Value::String("hello".to_string().into()))
        );
    }

    #[test]
    fn library_smoke_math_family() {
        let result = execute_main(
            "Function Main() As String\nMain = FormatNumber(Abs(-CDbl(\"12.5\")), 1) & \":\" & FormatNumber(Pmt(CDbl(\"0.01\"), 12, 1000), 2) & \":\" & CStr(RGB(1, 2, 3))\nEnd Function\n",
        );
        assert_eq!(
            result,
            Some(Value::String("12.5:-88.85:197121".to_string().into()))
        );
    }

    #[test]
    fn library_smoke_filesystem_family() {
        let path = temp_file_path("library_smoke.txt");
        let path_text = path.to_string_lossy().replace('\\', "\\\\");
        let source = format!(
            "Function Main() As String\nDim fileNo As Long\nDim value As Long\nfileNo = FreeFile()\nOpen \"{path_text}\" For Binary As #fileNo\nPut #fileNo, , CLng(99)\nSeek fileNo, 1\nGet #fileNo, , value\nClose #fileNo\nMain = CStr(value) & \":\" & CStr(FileLen(\"{path_text}\"))\nEnd Function\n"
        );
        let result = execute_main(&source);
        assert_eq!(result, Some(Value::String("99:4".to_string().into())));
        let _ = fs::remove_file(path);
    }

    #[test]
    fn executes_dialog_intrinsics() {
        let parsed = parse_module(
            "Function Main() As String\nMain = InputBox(\"enter value\", \"Prompt\", \"fallback\") & \":\" & CStr(MsgBox(\"hello\", 0, \"Notice\"))\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm
            .execute_module_with_output(&lowered.module, "Main")
            .unwrap();

        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result.return_value,
            Some(Value::String("fallback:1".to_string().into()))
        );
        assert!(result.output.is_empty());
    }

    #[test]
    fn executes_interaction_intrinsics() {
        let parsed = parse_module(
            "Function Main() As String\nMain = CStr(Choose(2, \"red\", \"green\", \"blue\")) & \":\" & CStr(IIf(1 < 2, \"yes\", \"no\")) & \":\" & CStr(Switch(False, \"a\", 2 > 1, \"b\")) & \":\" & CStr(IsNull(Choose(9, \"x\", \"y\"))) & \":\" & CStr(IsNull(Switch(False, \"x\", False, \"y\")))\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(Value::String("green:yes:b:True:True".to_string().into()))
        );
    }

    #[test]
    fn executes_msgbox_style_results() {
        let parsed = parse_module(
            "Function Main() As String\nMain = CStr(MsgBox(\"hello\", vbOKCancel, \"Notice\") = vbOK) & \":\" & CStr(MsgBox(\"hello\", vbYesNo, \"Notice\") = vbYes) & \":\" & CStr(MsgBox(\"hello\", vbAbortRetryIgnore, \"Notice\") = vbAbort)\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(Value::String("True:True:True".to_string().into()))
        );
    }

    #[test]
    fn executes_shell_intrinsic() {
        let parsed =
            parse_module("Function Main() As Long\nMain = Shell(\"exit 0\")\nEnd Function\n");
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        match result {
            Some(Value::Long(pid)) => assert!(pid > 0),
            other => panic!("expected shell pid result, got {other:?}"),
        }
    }

    #[test]
    fn default_variant_is_empty() {
        let value = Value::default_for_type(crate::TypeSymbol::Variant);
        assert_eq!(value, Value::Variant(VariantValue::Empty));
    }

    fn compile_external_fixture(
        source: &str,
    ) -> (
        crate::frontend::parser::ParseResult,
        crate::semantic::binder::BindResult,
        crate::lowering::LowerResult,
    ) {
        let parsed = parse_module(source);
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        (parsed, bound, lowered)
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn executes_external_windows_api_function() {
        let parsed = parse_module(
            "Declare Function lstrlenA Lib \"kernel32\" Alias \"lstrlenA\" (ByVal lpString As String) As Long\nFunction Main() As Long\nMain = lstrlenA(\"hello\")\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::Long(5)));
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn executes_external_windows_api_with_byval_any() {
        let parsed = parse_module(
            "Declare Function lstrlenA Lib \"kernel32\" Alias \"lstrlenA\" (ByVal lpString As Any) As Long\nFunction Main() As Long\nMain = lstrlenA(\"hello\")\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::Long(5)));
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn executes_external_windows_api_string_buffer_call() {
        let parsed = parse_module(
            "Declare Function GetComputerNameA Lib \"kernel32\" Alias \"GetComputerNameA\" (ByVal lpBuffer As String, ByRef nSize As Long) As Boolean\nFunction Main() As Long\nDim computerName As String * 255\nDim size As Long\nsize = 255\nIf GetComputerNameA(computerName, size) Then\nDebug.Print computerName\nMain = size\nElse\nMain = 0\nEnd If\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm
            .execute_module_with_output(&lowered.module, "Main")
            .unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        match result.return_value {
            Some(Value::Long(size)) => assert!(size > 0),
            other => panic!("expected positive computer name length, got {other:?}"),
        }
        assert_eq!(result.output.len(), 1);
        assert!(!result.output[0].is_empty());
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn executes_external_windows_api_with_implicit_byref_and_literal_temp() {
        let parsed = parse_module(
            "Declare Function GetUserNameA Lib \"advapi32.dll\" (ByVal lpBuffer As String, nSize As Long) As Long\nFunction Main() As String\nDim userName As String * 255\nGetUserNameA userName, 255\nMain = Left$(userName, InStr(userName, Chr$(0)) - 1)\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        match result {
            Some(Value::String(text)) => assert!(!text.is_empty()),
            other => panic!("expected non-empty user name string, got {other:?}"),
        }
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn executes_external_double_signature() {
        let parsed = parse_module(
            "Declare Function sqrt Lib \"msvcrt.dll\" Alias \"sqrt\" (ByVal x As Double) As Double\nFunction Main() As Double\nMain = sqrt(81#)\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::Double(9.0)));
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn executes_external_mixed_scalar_signature() {
        let parsed = parse_module(
            "Declare Function ldexp Lib \"msvcrt.dll\" Alias \"ldexp\" (ByVal value As Double, ByVal exponent As Long) As Double\nFunction Main() As Double\nMain = ldexp(1.5, 3)\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::Double(12.0)));
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn executes_external_string_return_from_pointer() {
        let parsed = parse_module(
            "Declare Function GetCommandLineW Lib \"kernel32\" Alias \"GetCommandLineW\" () As String\nFunction Main() As Long\nMain = Len(GetCommandLineW())\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        match result {
            Some(Value::Long(length)) => assert!(length > 0),
            other => panic!("expected positive command line length, got {other:?}"),
        }
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn executes_external_strptr_call() {
        let parsed = parse_module(
            "Declare Function lstrlenW Lib \"kernel32\" Alias \"lstrlenW\" (ByVal lpString As Any) As Long\nFunction Main() As Long\nDim text As String\ntext = \"hello\"\nMain = lstrlenW(StrPtr(text))\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::Long(5)));
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn executes_external_rtc_call_by_name_against_scripting_dictionary_item() {
        let parsed = parse_module(
            "Private Declare PtrSafe Function rtcCallByName Lib \"VBE7.dll\" Alias \"stdLambda_rtcCallByName\" (ByVal cObj As Object, ByVal sMethod As LongPtr, ByVal eCallType As VbCallType, ByRef pArgs() As Variant, ByVal lcid As Long) As Variant\nFunction Main() As String\nDim dict As Object\nDim args() As Variant\nDim funcName As String\nSet dict = CreateObject(\"Scripting.Dictionary\")\ndict(\"county\") = \"D\"\nReDim args(1 To 1)\nargs(1) = \"county\"\nfuncName = \"item\"\nMain = CStr(rtcCallByName(dict, StrPtr(funcName), 3, args, &H409))\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::String("D".to_string().into())));
    }

    #[test]
    fn local_object_parameter_invocation_beats_same_named_class_method() {
        let parsed = parse_module(
            "Class Formatter\nFunction Match(ByVal value As String) As Object\nDim dict As Object\nSet dict = CreateObject(\"Scripting.Dictionary\")\ndict(0) = \"wrong\"\nSet Match = dict\nEnd Function\nFunction FormatFromMatch(ByVal match As Object) As String\nFormatFromMatch = CStr(match(0))\nEnd Function\nEnd Class\nFunction Main() As String\nDim fmt As Formatter\nDim dict As Object\nSet fmt = New Formatter\nSet dict = CreateObject(\"Scripting.Dictionary\")\ndict(0) = \"right\"\nMain = fmt.FormatFromMatch(dict)\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::String("right".to_string().into())));
    }

    #[test]
    fn select_case_can_skip_string_keys_when_selector_is_numeric() {
        let parsed = parse_module(
            "Function Main() As String\nDim dict As Object\nDim keys As Variant\nDim j As Long\nDim result As String\nSet dict = CreateObject(\"Scripting.Dictionary\")\ndict(0) = \"whole\"\ndict(\"$COUNT\") = 1\ndict(\"$RAW\") = \"raw\"\ndict(1) = \"first\"\nkeys = dict.Keys()\nFor j = 1 To UBound(keys)\nSelect Case keys(j)\nCase \"$RAW\", \"$COUNT\"\nresult = result & \"skip;\"\nCase Else\nresult = result & CStr(keys(j)) & \";\"\nEnd Select\nNext\nMain = result\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::String("skip;skip;1;".to_string().into())));
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn executes_external_varptr_copy_and_writeback() {
        let parsed = parse_module(
            "Declare Sub RtlMoveMemory Lib \"kernel32\" Alias \"RtlMoveMemory\" (ByVal destination As Any, ByVal source As Any, ByVal length As Long)\nFunction Main() As Long\nDim source As Long\nDim target As Long\nsource = 123456\nRtlMoveMemory VarPtr(target), VarPtr(source), 4\nMain = target\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::Long(123456)));
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn executes_external_variant_copy_byref() {
        let parsed = parse_module(
            "Declare Sub RtlMoveMemory Lib \"kernel32\" Alias \"RtlMoveMemory\" (destination As Variant, source As Variant, ByVal length As Long)\nFunction Main() As Long\nDim source As Variant\nDim target As Variant\nsource = 42\nRtlMoveMemory target, source, 24\nMain = CLng(target)\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::Long(42)));
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn executes_external_udt_copy_byref() {
        let parsed = parse_module(
            "Type Point\nX As Long\nY As Long\nEnd Type\nDeclare Sub RtlMoveMemory Lib \"kernel32\" Alias \"RtlMoveMemory\" (destination As Point, source As Point, ByVal length As Long)\nFunction Main() As Long\nDim source As Point\nDim target As Point\nsource.X = 10\nsource.Y = 20\nRtlMoveMemory target, source, 8\nMain = target.X + target.Y\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::Long(30)));
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn executes_external_scalar_array_copy_byref() {
        let parsed = parse_module(
            "Declare Sub RtlMoveMemory Lib \"kernel32\" Alias \"RtlMoveMemory\" (destination() As Long, source() As Long, ByVal length As Long)\nFunction Main() As Long\nDim source() As Long\nDim target() As Long\nReDim source(1)\nReDim target(1)\nsource(0) = 7\nsource(1) = 9\nRtlMoveMemory target, source, 8\nMain = target(0) + target(1)\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::Long(16)));
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn executes_external_callback_with_addressof() {
        let parsed = parse_module(
            "Dim observed As Long\nFunction Main() As Long\nMain = AddressOf CallbackProc\nEnd Function\nPrivate Function CallbackProc(ByVal x As Long, ByVal y As Long, ByVal z As Long, ByVal w As Long) As Long\nobserved = x + y + z\nCallbackProc = x + y + z + w\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let main_index = lowered
            .module
            .procedures
            .iter()
            .position(|procedure| procedure.symbol.name.eq_ignore_ascii_case("Main"))
            .expect("Main procedure");
        let mut context = ThreadContext::new(&lowered.module);
        let result = Vm::invoke_in_context(&mut context, main_index, Vec::new()).unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        let Some(Value::Long(handle)) = result else {
            panic!("expected callback handle return, got {result:?}");
        };

        let context_ptr = &mut context as *mut _ as *mut ();
        let callback_ptr = context
            .callback_state
            .resolve_pointer(handle, context_ptr, invoke_native_callback)
            .expect("callback pointer resolves");
        let callback: extern "system" fn(usize, usize, usize, usize) -> usize =
            unsafe { std::mem::transmute(callback_ptr as usize) };
        let return_value = callback(2, 3, 4, 5);
        context.callback_state.deactivate_all();

        assert_eq!(return_value as i64, 14);
        match context.load_global(0).unwrap().get() {
            Value::Long(observed) => assert_eq!(observed, 9),
            other => panic!("expected observed global update, got {other:?}"),
        }
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn external_declare_corpus_compiles_cleanly() {
        let fixtures = [
            "Declare Function lstrlenA Lib \"kernel32\" Alias \"lstrlenA\" (ByVal lpString As String) As Long\nFunction Main() As Long\nMain = lstrlenA(\"hello\")\nEnd Function\n",
            "Declare Function sqrt Lib \"msvcrt.dll\" Alias \"sqrt\" (ByVal x As Double) As Double\nFunction Main() As Double\nMain = sqrt(81#)\nEnd Function\n",
            "Declare Sub RtlMoveMemory Lib \"kernel32\" Alias \"RtlMoveMemory\" (destination As Variant, source As Variant, ByVal length As Long)\nFunction Main() As Long\nDim source As Variant\nDim target As Variant\nsource = 42\nRtlMoveMemory target, source, 24\nMain = CLng(target)\nEnd Function\n",
            "Declare Sub RtlMoveMemory Lib \"kernel32\" Alias \"RtlMoveMemory\" (destination() As Long, source() As Long, ByVal length As Long)\nFunction Main() As Long\nDim source() As Long\nDim target() As Long\nReDim source(1)\nReDim target(1)\nsource(0) = 7\nsource(1) = 9\nRtlMoveMemory target, source, 8\nMain = target(0) + target(1)\nEnd Function\n",
            "Declare Function EnumWindows Lib \"user32\" (ByVal callback As Any, ByVal lParam As Any) As Long\nFunction Main() As Long\nMain = AddressOf EnumProc\nEnd Function\nPrivate Function EnumProc(ByVal hwnd As Long, ByVal lParam As Long) As Long\nEnumProc = 0\nEnd Function\n",
        ];

        for fixture in fixtures {
            let (parsed, bound, lowered) = compile_external_fixture(fixture);
            assert!(
                parsed.diagnostics.is_empty(),
                "{fixture}\n{:#?}",
                parsed.diagnostics
            );
            assert!(
                bound.diagnostics.is_empty(),
                "{fixture}\n{:#?}",
                bound.diagnostics
            );
            assert!(
                lowered.diagnostics.is_empty(),
                "{fixture}\n{:#?}",
                lowered.diagnostics
            );
        }
    }

    #[cfg(not(all(windows, target_arch = "x86_64")))]
    #[test]
    fn external_declares_fail_with_explicit_platform_diagnostic() {
        let (parsed, bound, lowered) = compile_external_fixture(
            "Declare Function lstrlenA Lib \"kernel32\" Alias \"lstrlenA\" (ByVal lpString As String) As Long\nFunction Main() As Long\nMain = lstrlenA(\"hello\")\nEnd Function\n",
        );
        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);

        let error = Vm.execute_module(&lowered.module, "Main").unwrap_err();
        let message = error.to_string();
        assert!(message.contains("supported only on x86_64 Windows"));
        assert!(message.contains(std::env::consts::ARCH));
        assert!(message.contains(std::env::consts::OS));
    }

    #[test]
    fn executes_objptr_for_internal_object_identity() {
        let parsed = parse_module(
            "Class Box\nEnd Class\nFunction Main() As Long\nDim box As Box\nSet box = New Box\nIf ObjPtr(box) <> 0 Then\nMain = 1\nElse\nMain = 0\nEnd If\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::Long(1)));
    }

    #[test]
    fn executes_l8_class_context_and_vba_qualified_calls() {
        let parsed = parse_module(
            "Class Counter\nDim currentValue As Long\nProperty Get Value() As Long\nValue = currentValue\nEnd Property\nProperty Let Value(ByVal nextValue As Long)\ncurrentValue = nextValue\nEnd Property\nFunction ReadValue() As Long\nReadValue = Value + Me.Value\nEnd Function\nSub WriteValue(ByVal nextValue As Long)\nValue = nextValue\nEnd Sub\nEnd Class\nFunction Main() As Long\nDim counter As Counter\nDim items As Collection\nSet counter = New Counter\nSet items = New Collection\ncounter.WriteValue VBA.FreeFile - VBA.FreeFile + 7\nitems.Add \"x\"\nMain = counter.ReadValue() + items.Count - 1\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(result, Some(Value::Long(14)));
    }

    fn execute_main(source: &str) -> Option<Value> {
        let parsed = parse_module(source);
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let result = Vm.execute_module(&lowered.module, "Main").unwrap();
        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        result
    }

    fn temp_file_path(name: &str) -> std::path::PathBuf {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("vba_{unique}_{name}"))
    }
}
