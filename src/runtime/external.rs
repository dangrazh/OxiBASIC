#[cfg(all(windows, target_arch = "x86_64"))]
use std::arch::asm;
use std::ffi::CString;
use std::rc::Rc;

use libloading::Library;

use crate::bytecode::module::BytecodeModule;
use crate::runtime::array::ArrayState;
use crate::runtime::callback::{CallbackInvoker, looks_like_callback_handle};
use crate::runtime::object::{NativeObjectInterop, ObjectInstance};
use crate::runtime::record::RecordRef;
use crate::runtime::reference_cell::ReferenceCell;
use crate::runtime::value::{Value, VariantValue};
use crate::semantic::symbols::{ExternalProcedureSymbol, ParameterSymbol, ProcedureSymbol};
use crate::semantic::types::TypeSymbol;
use crate::vm::{ThreadContext, Vm, VmError, VmResult, invoke_native_callback};

pub fn invoke_external(
    context: &mut ThreadContext<'_>,
    procedure: &ProcedureSymbol,
    args: &[ReferenceCell],
) -> VmResult<Option<Value>> {
    let external = procedure
        .external
        .as_ref()
        .ok_or_else(|| VmError::runtime("procedure is not external"))?;

    if is_rtc_call_by_name(external) {
        return emulate_rtc_call_by_name(context, external, args);
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    {
        invoke_windows_x64(
            context,
            external,
            &procedure.params,
            procedure.return_type,
            args,
        )
    }

    #[cfg(not(all(windows, target_arch = "x86_64")))]
    {
        let _ = (external, args, context);
        Err(VmError::runtime(format!(
            "external DLL calls are currently supported only on x86_64 Windows; current target is {} {}",
            std::env::consts::ARCH,
            std::env::consts::OS
        )))
    }
}

fn is_rtc_call_by_name(external: &ExternalProcedureSymbol) -> bool {
    external
        .entry_name
        .rsplit('_')
        .next()
        .is_some_and(|name| name.eq_ignore_ascii_case("rtcCallByName"))
}

fn emulate_rtc_call_by_name(
    context: &mut ThreadContext<'_>,
    external: &ExternalProcedureSymbol,
    args: &[ReferenceCell],
) -> VmResult<Option<Value>> {
    let [object, method_ptr, call_type, arg_array, _lcid] = args else {
        return Err(VmError::runtime(format!(
            "external function `{}!{}` expected 5 arguments",
            external.lib_name, external.entry_name
        )));
    };

    let object = match object.get() {
        Value::Object(Some(object)) => object,
        Value::Variant(VariantValue::Object(Some(object))) => object,
        Value::Object(None) | Value::Variant(VariantValue::Object(None)) => {
            return Err(VmError::runtime("object variable is Nothing"))
        }
        other => {
            return Err(VmError::runtime(format!(
                "rtcCallByName expects an object receiver, got `{}`",
                other.ty()
            )))
        }
    };

    let method_ptr = match method_ptr.get() {
        Value::Integer(value) => i64::from(value),
        Value::Long(value) => value,
        Value::Variant(VariantValue::Integer(value)) => i64::from(value),
        Value::Variant(VariantValue::Long(value)) => value,
        other => {
            return Err(VmError::runtime(format!(
                "rtcCallByName expects a method-name pointer, got `{}`",
                other.ty()
            )))
        }
    };
    let method_name = context
        .pointer_state
        .resolve_wide_string(method_ptr)
        .ok_or_else(|| VmError::runtime("rtcCallByName received an unknown StrPtr() value"))?;

    let call_type = match call_type.get() {
        Value::Integer(value) => i64::from(value),
        Value::Long(value) => value,
        Value::Variant(VariantValue::Integer(value)) => i64::from(value),
        Value::Variant(VariantValue::Long(value)) => value,
        other => {
            return Err(VmError::runtime(format!(
                "rtcCallByName expects a VbCallType integer, got `{}`",
                other.ty()
            )))
        }
    };

    let call_args = match arg_array.get() {
        Value::Array(array) => array.borrow().values(),
        Value::Variant(VariantValue::Array(array)) => array.borrow().values(),
        Value::Void | Value::Variant(VariantValue::Empty) => Vec::new(),
        other => {
            return Err(VmError::runtime(format!(
                "rtcCallByName expects a Variant() argument array, got `{}`",
                other.ty()
            )))
        }
    };

    let vm = Vm;
    match call_type {
        0 | 1 => vm.invoke_object_member(context.module, &object, &method_name, call_args),
        3 => {
            if call_args.is_empty() {
                vm.get_object_member(context.module, &object, &method_name)
                    .map(Some)
                    .or_else(|_| vm.invoke_object_member(context.module, &object, &method_name, Vec::new()))
            } else {
                vm.invoke_object_member(context.module, &object, &method_name, call_args)
            }
        }
        2 => {
            if call_args.is_empty() {
                vm.get_object_member(context.module, &object, &method_name)
                    .map(Some)
            } else {
                vm.invoke_object_member(context.module, &object, &method_name, call_args)
            }
        }
        4 | 8 => emulate_rtc_call_by_name_setter(
            context,
            &vm,
            &object,
            &method_name,
            call_args,
            call_type == 8,
        ),
        other => Err(VmError::runtime(format!(
            "rtcCallByName does not support VbCallType `{other}`"
        ))),
    }
}

fn emulate_rtc_call_by_name_setter(
    context: &ThreadContext<'_>,
    vm: &Vm,
    object: &Rc<std::cell::RefCell<ObjectInstance>>,
    method_name: &str,
    mut call_args: Vec<Value>,
    _is_object_set: bool,
) -> VmResult<Option<Value>> {
    let Some(value) = call_args.pop() else {
        return Err(VmError::runtime(
            "rtcCallByName setter expects at least one argument",
        ));
    };

    if call_args.is_empty() {
        vm.set_object_member(context.module, object, method_name, value)?;
        return Ok(None);
    }

    Err(VmError::runtime(format!(
        "rtcCallByName indexed setter `{method_name}` is not supported yet"
    )))
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn invoke_windows_x64(
    context: &mut ThreadContext<'_>,
    external: &ExternalProcedureSymbol,
    params: &[ParameterSymbol],
    return_type: TypeSymbol,
    args: &[ReferenceCell],
) -> VmResult<Option<Value>> {
    unsafe {
        let library = Library::new(&external.lib_name).map_err(|error| {
            VmError::runtime(format!(
                "failed to load external library `{}`: {error}",
                external.lib_name
            ))
        })?;

        let symbol_name = CString::new(external.entry_name.as_str()).map_err(|_| {
            VmError::runtime(format!(
                "external entry name `{}` contains interior NUL",
                external.entry_name
            ))
        })?;
        let function = library
            .get::<*const ()>(symbol_name.as_bytes_with_nul())
            .map_err(|error| {
                VmError::runtime(format!(
                    "failed to resolve external entry `{}` from `{}`: {error}",
                    external.entry_name, external.lib_name
                ))
            })?;

        let mut state = MarshalState::new(context.module, external);
        let mut raw_args = params
            .iter()
            .zip(args.iter())
            .enumerate()
            .map(|(index, (param, arg))| state.marshal_arg(index, param, arg))
            .collect::<VmResult<Vec<_>>>()?;
        let context_ptr = context as *mut _ as *mut ();
        state.activate_callbacks(context, context_ptr, invoke_native_callback, &mut raw_args)?;

        let call_result = call_raw(*function, &raw_args);
        state.deactivate_callbacks(context);
        let return_raw = call_result?;
        state.write_back()?;
        context.pointer_state.write_back_all();
        decode_return(return_type, return_raw, external)
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[derive(Debug, Clone, Copy)]
struct RawReturn {
    integer: u64,
    floating: u64,
}

#[cfg(all(windows, target_arch = "x86_64"))]
unsafe fn call_raw(function: *const (), args: &[u64]) -> VmResult<RawReturn> {
    if args.len() > 8 {
        return Err(VmError::runtime(format!(
            "external calls currently support up to 8 arguments, got {}",
            args.len()
        )));
    }

    let reg0 = args.first().copied().unwrap_or_default();
    let reg1 = args.get(1).copied().unwrap_or_default();
    let reg2 = args.get(2).copied().unwrap_or_default();
    let reg3 = args.get(3).copied().unwrap_or_default();
    let stack0 = args.get(4).copied().unwrap_or_default();
    let stack1 = args.get(5).copied().unwrap_or_default();
    let stack2 = args.get(6).copied().unwrap_or_default();
    let stack3 = args.get(7).copied().unwrap_or_default();

    let integer_return: u64;
    let floating_return: u64;
    unsafe {
        asm!(
            "sub rsp, 64",
            "mov [rsp + 32], {stack0}",
            "mov [rsp + 40], {stack1}",
            "mov [rsp + 48], {stack2}",
            "mov [rsp + 56], {stack3}",
            "mov rcx, {reg0}",
            "mov rdx, {reg1}",
            "mov r8, {reg2}",
            "mov r9, {reg3}",
            "movq xmm0, {reg0}",
            "movq xmm1, {reg1}",
            "movq xmm2, {reg2}",
            "movq xmm3, {reg3}",
            "call {function}",
            "movq r10, xmm0",
            "add rsp, 64",
            function = in(reg) function,
            reg0 = in(reg) reg0,
            reg1 = in(reg) reg1,
            reg2 = in(reg) reg2,
            reg3 = in(reg) reg3,
            stack0 = in(reg) stack0,
            stack1 = in(reg) stack1,
            stack2 = in(reg) stack2,
            stack3 = in(reg) stack3,
            lateout("rax") integer_return,
            lateout("r10") floating_return,
            clobber_abi("system"),
        );
    }

    Ok(RawReturn {
        integer: integer_return,
        floating: floating_return,
    })
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn decode_return(
    return_type: TypeSymbol,
    value: RawReturn,
    external: &ExternalProcedureSymbol,
) -> VmResult<Option<Value>> {
    match return_type {
        TypeSymbol::Void => Ok(None),
        TypeSymbol::Any => Ok(Some(Value::Long(value.integer as i64))),
        TypeSymbol::Integer => Ok(Some(Value::Integer(i32::from(value.integer as u16 as i16)))),
        TypeSymbol::Long => Ok(Some(Value::Long(i64::from(value.integer as u32 as i32)))),
        TypeSymbol::Boolean => Ok(Some(Value::Boolean((value.integer as i32) != 0))),
        TypeSymbol::String => decode_string_return(value.integer, external),
        TypeSymbol::Single => Ok(Some(Value::Single(f32::from_bits(value.floating as u32)))),
        TypeSymbol::Double => Ok(Some(Value::Double(f64::from_bits(value.floating)))),
        TypeSymbol::Date => Ok(Some(Value::Date(f64::from_bits(value.floating)))),
        TypeSymbol::Currency => Ok(Some(Value::Currency(value.integer as i64))),
        TypeSymbol::Decimal => Err(VmError::runtime(format!(
            "external function `{}!{}` returning Decimal is not supported yet",
            external.lib_name, external.entry_name
        ))),
        TypeSymbol::Object => {
            if value.integer == 0 {
                Ok(Some(Value::Object(None)))
            } else {
                Ok(Some(Value::Object(Some(std::rc::Rc::new(
                    std::cell::RefCell::new(ObjectInstance::new_opaque_com(
                        "IDispatch",
                        value.integer as usize,
                    )),
                )))))
            }
        }
        TypeSymbol::Variant => Err(VmError::runtime(format!(
            "external function `{}!{}` returning Variant is not supported yet",
            external.lib_name, external.entry_name
        ))),
        TypeSymbol::Array => Err(VmError::runtime(format!(
            "external function `{}!{}` returning arrays is not supported yet",
            external.lib_name, external.entry_name
        ))),
        TypeSymbol::UserDefined => Err(VmError::runtime(format!(
            "external function `{}!{}` returning UDT values is not supported yet",
            external.lib_name, external.entry_name
        ))),
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
struct MarshalState<'a> {
    module: &'a BytecodeModule,
    external: &'a ExternalProcedureSymbol,
    callback_fixups: Vec<(usize, i64)>,
    write_backs: Vec<WriteBack>,
}

#[cfg(all(windows, target_arch = "x86_64"))]
impl<'a> MarshalState<'a> {
    fn new(module: &'a BytecodeModule, external: &'a ExternalProcedureSymbol) -> Self {
        Self {
            module,
            external,
            callback_fixups: Vec::new(),
            write_backs: Vec::new(),
        }
    }

    fn marshal_arg(
        &mut self,
        arg_index: usize,
        param: &ParameterSymbol,
        cell: &ReferenceCell,
    ) -> VmResult<u64> {
        if param.mode == crate::frontend::ast::ParamMode::ByRef {
            return self.marshal_by_ref(param, cell);
        }
        self.marshal_by_val(arg_index, param, cell)
    }

    fn marshal_by_val(
        &mut self,
        arg_index: usize,
        param: &ParameterSymbol,
        cell: &ReferenceCell,
    ) -> VmResult<u64> {
        let value = cell.get();
        match param.ty {
            TypeSymbol::Any => self.marshal_any_by_val(arg_index, cell),
            TypeSymbol::Integer => Ok(match value {
                Value::Integer(value) => encode_i16(value as i16),
                Value::Long(value) => encode_i16(value as i16),
                other => {
                    return Err(unsupported_external_arg(
                        self.external,
                        &param.name,
                        other.ty(),
                    ));
                }
            }),
            TypeSymbol::Long => Ok(match value {
                Value::Long(value) if looks_like_callback_handle(value) => {
                    self.callback_fixups.push((arg_index, value));
                    0
                }
                Value::Integer(value) => encode_i32(value),
                Value::Long(value) => encode_i32(value as i32),
                Value::Boolean(value) => encode_i32(if value { -1 } else { 0 }),
                Value::Object(None) => 0,
                other => {
                    return Err(unsupported_external_arg(
                        self.external,
                        &param.name,
                        other.ty(),
                    ));
                }
            }),
            TypeSymbol::Boolean => Ok(match value {
                Value::Boolean(value) => encode_i32(if value { -1 } else { 0 }),
                Value::Integer(value) => encode_i32(value),
                Value::Long(value) => encode_i32(value as i32),
                other => {
                    return Err(unsupported_external_arg(
                        self.external,
                        &param.name,
                        other.ty(),
                    ));
                }
            }),
            TypeSymbol::Single => Ok(match value {
                Value::Single(value) => u64::from(value.to_bits()),
                other => {
                    return Err(unsupported_external_arg(
                        self.external,
                        &param.name,
                        other.ty(),
                    ));
                }
            }),
            TypeSymbol::Double => Ok(match value {
                Value::Double(value) => value.to_bits(),
                other => {
                    return Err(unsupported_external_arg(
                        self.external,
                        &param.name,
                        other.ty(),
                    ));
                }
            }),
            TypeSymbol::Date => Ok(match value {
                Value::Date(value) => value.to_bits(),
                other => {
                    return Err(unsupported_external_arg(
                        self.external,
                        &param.name,
                        other.ty(),
                    ));
                }
            }),
            TypeSymbol::Currency => Ok(match value {
                Value::Currency(value) => value as u64,
                other => {
                    return Err(unsupported_external_arg(
                        self.external,
                        &param.name,
                        other.ty(),
                    ));
                }
            }),
            TypeSymbol::String => {
                let text = match value {
                    Value::String(value) => value,
                    other => {
                        return Err(unsupported_external_arg(
                            self.external,
                            &param.name,
                            other.ty(),
                        ));
                    }
                };
                self.marshal_string_storage(cell.clone(), text)
            }
            TypeSymbol::Array => Err(VmError::runtime(format!(
                "external parameter `{}` on `{}!{}` does not support ByVal array marshalling; pass a ByRef array or use VarPtr/ByVal Any",
                param.name, self.external.lib_name, self.external.entry_name
            ))),
            TypeSymbol::Object => self.marshal_object_by_val(param, &value),
            TypeSymbol::Variant => Err(VmError::runtime(format!(
                "external parameter `{}` on `{}!{}` does not support ByVal Variant marshalling in the current bridge",
                param.name, self.external.lib_name, self.external.entry_name
            ))),
            TypeSymbol::UserDefined => Err(VmError::runtime(format!(
                "external parameter `{}` on `{}!{}` does not support ByVal UDT marshalling in the current bridge",
                param.name, self.external.lib_name, self.external.entry_name
            ))),
            TypeSymbol::Void | TypeSymbol::Decimal => Err(VmError::runtime(format!(
                "external parameter `{}` on `{}!{}` has unsupported type `{}`",
                param.name, self.external.lib_name, self.external.entry_name, param.ty
            ))),
        }
    }

    fn marshal_by_ref(&mut self, param: &ParameterSymbol, cell: &ReferenceCell) -> VmResult<u64> {
        match param.ty {
            TypeSymbol::Any => self.marshal_any_by_ref(cell),
            TypeSymbol::Integer => {
                let initial = match cell.get() {
                    Value::Integer(value) => value,
                    Value::Long(value) => value as i32,
                    other => {
                        return Err(unsupported_external_arg(
                            self.external,
                            &param.name,
                            other.ty(),
                        ));
                    }
                };
                let mut storage = Box::new(initial);
                let pointer = storage.as_mut() as *mut i32 as u64;
                self.write_backs.push(WriteBack::Integer {
                    cell: cell.clone(),
                    storage,
                });
                Ok(pointer)
            }
            TypeSymbol::Long => {
                let initial = match cell.get() {
                    Value::Integer(value) => value,
                    Value::Long(value) => value as i32,
                    Value::Boolean(value) => {
                        if value {
                            -1
                        } else {
                            0
                        }
                    }
                    other => {
                        return Err(unsupported_external_arg(
                            self.external,
                            &param.name,
                            other.ty(),
                        ));
                    }
                };
                let mut storage = Box::new(initial);
                let pointer = storage.as_mut() as *mut i32 as u64;
                self.write_backs.push(WriteBack::Long {
                    cell: cell.clone(),
                    storage,
                });
                Ok(pointer)
            }
            TypeSymbol::Boolean => {
                let initial = match cell.get() {
                    Value::Boolean(value) => {
                        if value {
                            -1
                        } else {
                            0
                        }
                    }
                    Value::Integer(value) => value,
                    Value::Long(value) => value as i32,
                    other => {
                        return Err(unsupported_external_arg(
                            self.external,
                            &param.name,
                            other.ty(),
                        ));
                    }
                };
                let mut storage = Box::new(initial);
                let pointer = storage.as_mut() as *mut i32 as u64;
                self.write_backs.push(WriteBack::Boolean {
                    cell: cell.clone(),
                    storage,
                });
                Ok(pointer)
            }
            TypeSymbol::Single => {
                let initial = match cell.get() {
                    Value::Single(value) => value,
                    other => {
                        return Err(unsupported_external_arg(
                            self.external,
                            &param.name,
                            other.ty(),
                        ));
                    }
                };
                let mut storage = Box::new(initial);
                let pointer = storage.as_mut() as *mut f32 as u64;
                self.write_backs.push(WriteBack::Single {
                    cell: cell.clone(),
                    storage,
                });
                Ok(pointer)
            }
            TypeSymbol::Double => {
                let initial = match cell.get() {
                    Value::Double(value) => value,
                    other => {
                        return Err(unsupported_external_arg(
                            self.external,
                            &param.name,
                            other.ty(),
                        ));
                    }
                };
                let mut storage = Box::new(initial);
                let pointer = storage.as_mut() as *mut f64 as u64;
                self.write_backs.push(WriteBack::Double {
                    cell: cell.clone(),
                    storage,
                });
                Ok(pointer)
            }
            TypeSymbol::Date => {
                let initial = match cell.get() {
                    Value::Date(value) => value,
                    other => {
                        return Err(unsupported_external_arg(
                            self.external,
                            &param.name,
                            other.ty(),
                        ));
                    }
                };
                let mut storage = Box::new(initial);
                let pointer = storage.as_mut() as *mut f64 as u64;
                self.write_backs.push(WriteBack::Date {
                    cell: cell.clone(),
                    storage,
                });
                Ok(pointer)
            }
            TypeSymbol::Currency => {
                let initial = match cell.get() {
                    Value::Currency(value) => value,
                    other => {
                        return Err(unsupported_external_arg(
                            self.external,
                            &param.name,
                            other.ty(),
                        ));
                    }
                };
                let mut storage = Box::new(initial);
                let pointer = storage.as_mut() as *mut i64 as u64;
                self.write_backs.push(WriteBack::Currency {
                    cell: cell.clone(),
                    storage,
                });
                Ok(pointer)
            }
            TypeSymbol::Array => self.marshal_array_by_ref(param, cell),
            TypeSymbol::Variant => self.marshal_variant_by_ref(param, cell),
            TypeSymbol::Object => Err(VmError::runtime(format!(
                "ByRef external parameter `{}` on `{}!{}` does not support object pointer writeback in the current bridge",
                param.name, self.external.lib_name, self.external.entry_name
            ))),
            TypeSymbol::UserDefined => self.marshal_record_by_ref(param, cell),
            _ => Err(VmError::runtime(format!(
                "ByRef external parameter `{}` on `{}!{}` has unsupported type `{}`",
                param.name, self.external.lib_name, self.external.entry_name, param.ty
            ))),
        }
    }

    fn write_back(self) -> VmResult<()> {
        for write_back in self.write_backs {
            match write_back {
                WriteBack::Integer { cell, storage } => cell.set(Value::Integer(*storage)),
                WriteBack::Long { cell, storage } => cell.set(Value::Long(i64::from(*storage))),
                WriteBack::Boolean { cell, storage } => cell.set(Value::Boolean(*storage != 0)),
                WriteBack::Single { cell, storage } => cell.set(Value::Single(*storage)),
                WriteBack::Double { cell, storage } => cell.set(Value::Double(*storage)),
                WriteBack::Date { cell, storage } => cell.set(Value::Date(*storage)),
                WriteBack::Currency { cell, storage } => cell.set(Value::Currency(*storage)),
                WriteBack::Variant { cell, storage } => {
                    cell.set(value_from_native_variant(*storage)?);
                }
                WriteBack::Record {
                    record,
                    layout,
                    storage,
                } => {
                    write_record_from_bytes(self.module, &record, &layout, &storage)?;
                }
                WriteBack::ArrayI16 { array, storage } => write_array_values(
                    &array,
                    storage
                        .into_iter()
                        .map(|value| Value::Integer(i32::from(value)))
                        .collect(),
                ),
                WriteBack::ArrayI32 { array, storage, ty } => {
                    let values = storage
                        .into_iter()
                        .map(|value| match ty {
                            TypeSymbol::Boolean => Value::Boolean(value != 0),
                            _ => Value::Long(i64::from(value)),
                        })
                        .collect();
                    write_array_values(&array, values);
                }
                WriteBack::ArrayF32 { array, storage } => {
                    write_array_values(&array, storage.into_iter().map(Value::Single).collect())
                }
                WriteBack::ArrayF64 { array, storage, ty } => {
                    let values = storage
                        .into_iter()
                        .map(|value| match ty {
                            TypeSymbol::Date => Value::Date(value),
                            _ => Value::Double(value),
                        })
                        .collect();
                    write_array_values(&array, values);
                }
                WriteBack::ArrayI64 { array, storage, ty } => {
                    let values = storage
                        .into_iter()
                        .map(|value| match ty {
                            TypeSymbol::Currency => Value::Currency(value),
                            _ => Value::Long(value),
                        })
                        .collect();
                    write_array_values(&array, values);
                }
                WriteBack::AnsiString { cell, storage } => {
                    let text = if storage.is_empty() {
                        String::new()
                    } else {
                        String::from_utf8_lossy(&storage[..storage.len().saturating_sub(1)])
                            .into_owned()
                    };
                    cell.set(Value::String(text.into()));
                }
                WriteBack::WideString { cell, storage } => {
                    let text = if storage.is_empty() {
                        String::new()
                    } else {
                        String::from_utf16_lossy(&storage[..storage.len().saturating_sub(1)])
                    };
                    cell.set(Value::String(text.into()));
                }
            }
        }
        Ok(())
    }

    fn marshal_any_by_val(&mut self, arg_index: usize, cell: &ReferenceCell) -> VmResult<u64> {
        match cell.get() {
            Value::Integer(value) => Ok(encode_i32(value)),
            Value::Long(value) if looks_like_callback_handle(value) => {
                self.callback_fixups.push((arg_index, value));
                Ok(0)
            }
            Value::Long(value) => Ok(value as u64),
            Value::Single(value) => Ok(u64::from(value.to_bits())),
            Value::Double(value) => Ok(value.to_bits()),
            Value::Date(value) => Ok(value.to_bits()),
            Value::Currency(value) => Ok(value as u64),
            Value::Boolean(value) => Ok(encode_i32(if value { -1 } else { 0 })),
            Value::Object(None) => Ok(0),
            Value::Object(Some(object)) => marshal_any_object_pointer(self.external, &object),
            Value::String(text) => self.marshal_string_storage(cell.clone(), text),
            Value::Variant(variant) => match variant {
                VariantValue::Integer(value) => Ok(encode_i32(value)),
                VariantValue::Long(value) => Ok(value as u64),
                VariantValue::Single(value) => Ok(u64::from(value.to_bits())),
                VariantValue::Double(value) => Ok(value.to_bits()),
                VariantValue::Date(value) => Ok(value.to_bits()),
                VariantValue::Currency(value) => Ok(value as u64),
                VariantValue::Boolean(value) => Ok(encode_i32(if value { -1 } else { 0 })),
                VariantValue::Object(None) => Ok(0),
                VariantValue::Object(Some(object)) => {
                    marshal_any_object_pointer(self.external, &object)
                }
                VariantValue::String(text) => self.marshal_string_storage(cell.clone(), text),
                other => Err(unsupported_external_arg(
                    self.external,
                    "Any",
                    other.into_unwrapped_value().ty(),
                )),
            },
            other => Err(unsupported_external_arg(self.external, "Any", other.ty())),
        }
    }

    fn marshal_any_by_ref(&mut self, cell: &ReferenceCell) -> VmResult<u64> {
        match cell.get() {
            Value::Integer(value) => {
                let mut storage = Box::new(value);
                let pointer = storage.as_mut() as *mut i32 as u64;
                self.write_backs.push(WriteBack::Integer {
                    cell: cell.clone(),
                    storage,
                });
                Ok(pointer)
            }
            Value::Long(value) => {
                let mut storage = Box::new(value as i32);
                let pointer = storage.as_mut() as *mut i32 as u64;
                self.write_backs.push(WriteBack::Long {
                    cell: cell.clone(),
                    storage,
                });
                Ok(pointer)
            }
            Value::Boolean(value) => {
                let mut storage = Box::new(if value { -1 } else { 0 });
                let pointer = storage.as_mut() as *mut i32 as u64;
                self.write_backs.push(WriteBack::Boolean {
                    cell: cell.clone(),
                    storage,
                });
                Ok(pointer)
            }
            Value::Single(value) => {
                let mut storage = Box::new(value);
                let pointer = storage.as_mut() as *mut f32 as u64;
                self.write_backs.push(WriteBack::Single {
                    cell: cell.clone(),
                    storage,
                });
                Ok(pointer)
            }
            Value::Double(value) => {
                let mut storage = Box::new(value);
                let pointer = storage.as_mut() as *mut f64 as u64;
                self.write_backs.push(WriteBack::Double {
                    cell: cell.clone(),
                    storage,
                });
                Ok(pointer)
            }
            Value::Date(value) => {
                let mut storage = Box::new(value);
                let pointer = storage.as_mut() as *mut f64 as u64;
                self.write_backs.push(WriteBack::Date {
                    cell: cell.clone(),
                    storage,
                });
                Ok(pointer)
            }
            Value::Currency(value) => {
                let mut storage = Box::new(value);
                let pointer = storage.as_mut() as *mut i64 as u64;
                self.write_backs.push(WriteBack::Currency {
                    cell: cell.clone(),
                    storage,
                });
                Ok(pointer)
            }
            Value::String(text) => self.marshal_string_storage(cell.clone(), text),
            other => Err(unsupported_external_arg(self.external, "Any", other.ty())),
        }
    }

    fn marshal_string_storage(
        &mut self,
        cell: ReferenceCell,
        text: impl AsRef<str>,
    ) -> VmResult<u64> {
        let text = text.as_ref();
        if uses_wide_strings(&self.external.entry_name) {
            let mut wide = text.encode_utf16().collect::<Vec<_>>();
            wide.push(0);
            let pointer = wide.as_mut_ptr() as u64;
            self.write_backs.push(WriteBack::WideString {
                cell,
                storage: wide,
            });
            Ok(pointer)
        } else {
            let mut ansi = text.as_bytes().to_vec();
            ansi.push(0);
            let pointer = ansi.as_mut_ptr() as u64;
            self.write_backs.push(WriteBack::AnsiString {
                cell,
                storage: ansi,
            });
            Ok(pointer)
        }
    }

    fn marshal_object_by_val(&mut self, param: &ParameterSymbol, value: &Value) -> VmResult<u64> {
        match value {
            Value::Object(None) | Value::Variant(VariantValue::Object(None)) => Ok(0),
            Value::Object(Some(object)) | Value::Variant(VariantValue::Object(Some(object))) => {
                let borrowed = object.borrow();
                match borrowed.native_interop()? {
                    NativeObjectInterop::ComInterface { pointer, .. } => Ok(pointer as u64),
                    NativeObjectInterop::HostHandle { .. } => Err(VmError::runtime(format!(
                        "external parameter `{}` on `{}!{}` requires a COM interface pointer; host-native handles must use `Any`, `Long`, or `ObjPtr` instead",
                        param.name, self.external.lib_name, self.external.entry_name
                    ))),
                }
            }
            other => Err(unsupported_external_arg(
                self.external,
                &param.name,
                other.ty(),
            )),
        }
    }

    fn marshal_variant_by_ref(
        &mut self,
        param: &ParameterSymbol,
        cell: &ReferenceCell,
    ) -> VmResult<u64> {
        let mut storage = Box::new(native_variant_from_value(
            cell.get(),
            self.external,
            &param.name,
        )?);
        let pointer = storage.as_mut() as *mut NativeVariant as u64;
        self.write_backs.push(WriteBack::Variant {
            cell: cell.clone(),
            storage,
        });
        Ok(pointer)
    }

    fn marshal_record_by_ref(
        &mut self,
        param: &ParameterSymbol,
        cell: &ReferenceCell,
    ) -> VmResult<u64> {
        let record = match cell.get() {
            Value::Record(record) => record,
            Value::Variant(VariantValue::Record(record)) => record,
            other => {
                return Err(unsupported_external_arg(
                    self.external,
                    &param.name,
                    other.ty(),
                ));
            }
        };
        let type_name = param.object_class.as_deref().ok_or_else(|| {
            VmError::runtime(format!(
                "external UDT parameter `{}` on `{}!{}` is missing its type metadata",
                param.name, self.external.lib_name, self.external.entry_name
            ))
        })?;
        let layout = user_type_layout(self.module, type_name)?;
        let mut storage = record_to_bytes(self.module, &record, &layout)?;
        let pointer = storage.as_mut_ptr() as u64;
        self.write_backs.push(WriteBack::Record {
            record,
            layout,
            storage,
        });
        Ok(pointer)
    }

    fn marshal_array_by_ref(
        &mut self,
        param: &ParameterSymbol,
        cell: &ReferenceCell,
    ) -> VmResult<u64> {
        let array = match cell.get() {
            Value::Array(array) => array,
            Value::Variant(VariantValue::Array(array)) => array,
            other => {
                return Err(unsupported_external_arg(
                    self.external,
                    &param.name,
                    other.ty(),
                ));
            }
        };
        let element_type = param.array_element_type.ok_or_else(|| {
            VmError::runtime(format!(
                "external array parameter `{}` on `{}!{}` is missing element type metadata",
                param.name, self.external.lib_name, self.external.entry_name
            ))
        })?;
        let borrowed = array.borrow();
        if borrowed.state != ArrayState::Allocated {
            return Err(VmError::runtime(format!(
                "external array parameter `{}` on `{}!{}` requires an allocated array",
                param.name, self.external.lib_name, self.external.entry_name
            )));
        }
        if borrowed.dimensions.len() != 1 {
            return Err(VmError::runtime(format!(
                "external array parameter `{}` on `{}!{}` currently supports only one-dimensional arrays",
                param.name, self.external.lib_name, self.external.entry_name
            )));
        }
        let values = borrowed.values();
        let storage =
            scalar_array_buffer_from_values(element_type, &values, self.external, &param.name)?;
        drop(borrowed);
        match storage {
            ScalarArrayBuffer::I16(mut storage) => {
                let pointer = storage.as_mut_ptr() as u64;
                self.write_backs
                    .push(WriteBack::ArrayI16 { array, storage });
                Ok(pointer)
            }
            ScalarArrayBuffer::I32(mut storage) => {
                let pointer = storage.as_mut_ptr() as u64;
                self.write_backs.push(WriteBack::ArrayI32 {
                    array,
                    storage,
                    ty: element_type,
                });
                Ok(pointer)
            }
            ScalarArrayBuffer::F32(mut storage) => {
                let pointer = storage.as_mut_ptr() as u64;
                self.write_backs
                    .push(WriteBack::ArrayF32 { array, storage });
                Ok(pointer)
            }
            ScalarArrayBuffer::F64(mut storage) => {
                let pointer = storage.as_mut_ptr() as u64;
                self.write_backs.push(WriteBack::ArrayF64 {
                    array,
                    storage,
                    ty: element_type,
                });
                Ok(pointer)
            }
            ScalarArrayBuffer::I64(mut storage) => {
                let pointer = storage.as_mut_ptr() as u64;
                self.write_backs.push(WriteBack::ArrayI64 {
                    array,
                    storage,
                    ty: element_type,
                });
                Ok(pointer)
            }
        }
    }

    fn activate_callbacks(
        &mut self,
        context: &ThreadContext<'_>,
        context_ptr: *mut (),
        invoker: CallbackInvoker,
        raw_args: &mut [u64],
    ) -> VmResult<()> {
        for (arg_index, handle) in &self.callback_fixups {
            let pointer = context
                .callback_state
                .resolve_pointer(*handle, context_ptr, invoker)
                .ok_or_else(|| {
                    VmError::runtime(format!(
                        "callback handle `{handle}` is not valid in the current execution context"
                    ))
                })?;
            raw_args[*arg_index] = pointer;
        }
        Ok(())
    }

    fn deactivate_callbacks(&mut self, context: &ThreadContext<'_>) {
        context.callback_state.deactivate_all();
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
enum WriteBack {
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
    Variant {
        cell: ReferenceCell,
        storage: Box<NativeVariant>,
    },
    Record {
        record: RecordRef,
        layout: UserTypeLayout,
        storage: Vec<u8>,
    },
    ArrayI16 {
        array: std::rc::Rc<std::cell::RefCell<crate::runtime::array::ArrayValue>>,
        storage: Vec<i16>,
    },
    ArrayI32 {
        array: std::rc::Rc<std::cell::RefCell<crate::runtime::array::ArrayValue>>,
        storage: Vec<i32>,
        ty: TypeSymbol,
    },
    ArrayF32 {
        array: std::rc::Rc<std::cell::RefCell<crate::runtime::array::ArrayValue>>,
        storage: Vec<f32>,
    },
    ArrayF64 {
        array: std::rc::Rc<std::cell::RefCell<crate::runtime::array::ArrayValue>>,
        storage: Vec<f64>,
        ty: TypeSymbol,
    },
    ArrayI64 {
        array: std::rc::Rc<std::cell::RefCell<crate::runtime::array::ArrayValue>>,
        storage: Vec<i64>,
        ty: TypeSymbol,
    },
    AnsiString {
        cell: ReferenceCell,
        storage: Vec<u8>,
    },
    WideString {
        cell: ReferenceCell,
        storage: Vec<u16>,
    },
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[repr(C)]
#[derive(Debug, Clone, Copy)]
struct NativeVariant {
    vt: u16,
    reserved1: u16,
    reserved2: u16,
    reserved3: u16,
    data0: u64,
    data1: u64,
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[derive(Debug, Clone)]
struct UserTypeLayout {
    size: usize,
    fields: Vec<UserTypeFieldLayout>,
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[derive(Debug, Clone)]
struct UserTypeFieldLayout {
    offset: usize,
    field: crate::semantic::symbols::UserFieldSymbol,
    nested: Option<UserTypeLayout>,
}

#[cfg(all(windows, target_arch = "x86_64"))]
enum ScalarArrayBuffer {
    I16(Vec<i16>),
    I32(Vec<i32>),
    F32(Vec<f32>),
    F64(Vec<f64>),
    I64(Vec<i64>),
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn uses_wide_strings(entry_name: &str) -> bool {
    entry_name.ends_with('W')
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn unsupported_external_arg(
    external: &ExternalProcedureSymbol,
    param_name: &str,
    value_type: TypeSymbol,
) -> VmError {
    VmError::runtime(format!(
        "argument `{param_name}` for external function `{}!{}` does not support value type `{value_type}`",
        external.lib_name, external.entry_name
    ))
}

#[cfg(all(windows, target_arch = "x86_64"))]
const VT_EMPTY: u16 = 0;
#[cfg(all(windows, target_arch = "x86_64"))]
const VT_NULL: u16 = 1;
#[cfg(all(windows, target_arch = "x86_64"))]
const VT_I2: u16 = 2;
#[cfg(all(windows, target_arch = "x86_64"))]
const VT_I4: u16 = 3;
#[cfg(all(windows, target_arch = "x86_64"))]
const VT_R4: u16 = 4;
#[cfg(all(windows, target_arch = "x86_64"))]
const VT_R8: u16 = 5;
#[cfg(all(windows, target_arch = "x86_64"))]
const VT_CY: u16 = 6;
#[cfg(all(windows, target_arch = "x86_64"))]
const VT_DATE: u16 = 7;
#[cfg(all(windows, target_arch = "x86_64"))]
const VT_BSTR: u16 = 8;
#[cfg(all(windows, target_arch = "x86_64"))]
const VT_ERROR: u16 = 10;
#[cfg(all(windows, target_arch = "x86_64"))]
const VT_BOOL: u16 = 11;
#[cfg(all(windows, target_arch = "x86_64"))]
const VT_VARIANT_BOOL_TRUE: i16 = -1;
#[cfg(all(windows, target_arch = "x86_64"))]
const VT_DISPATCH: u16 = 9;

#[cfg(all(windows, target_arch = "x86_64"))]
fn native_variant_from_value(
    value: Value,
    external: &ExternalProcedureSymbol,
    param_name: &str,
) -> VmResult<NativeVariant> {
    match value {
        Value::Void => Ok(NativeVariant::new(VT_EMPTY, 0, 0)),
        Value::Integer(value) => Ok(NativeVariant::new(VT_I4, value as i64 as u64, 0)),
        Value::Long(value) => Ok(NativeVariant::new(VT_I4, value as i32 as i64 as u64, 0)),
        Value::Single(value) => Ok(NativeVariant::new(VT_R4, u64::from(value.to_bits()), 0)),
        Value::Double(value) => Ok(NativeVariant::new(VT_R8, value.to_bits(), 0)),
        Value::Date(value) => Ok(NativeVariant::new(VT_DATE, value.to_bits(), 0)),
        Value::Currency(value) => Ok(NativeVariant::new(VT_CY, value as u64, 0)),
        Value::Boolean(value) => Ok(NativeVariant::new(
            VT_BOOL,
            (if value { VT_VARIANT_BOOL_TRUE } else { 0 }) as i64 as u64,
            0,
        )),
        Value::Object(None) => Ok(NativeVariant::new(VT_DISPATCH, 0, 0)),
        Value::Object(Some(object)) => {
            let borrowed = object.borrow();
            match borrowed.native_interop()? {
                NativeObjectInterop::ComInterface { pointer, .. } => {
                    Ok(NativeVariant::new(VT_DISPATCH, pointer as u64, 0))
                }
                NativeObjectInterop::HostHandle { .. } => Err(VmError::runtime(format!(
                    "external Variant parameter `{}` on `{}!{}` only supports COM automation objects; host-native handles must use `Any`, `Long`, or `ObjPtr` instead",
                    param_name, external.lib_name, external.entry_name
                ))),
            }
        }
        Value::Variant(variant) => native_variant_from_variant(variant, external, param_name),
        Value::String(_) => Err(VmError::runtime(format!(
            "external Variant parameter `{}` on `{}!{}` does not yet support String/BSTR marshalling",
            param_name, external.lib_name, external.entry_name
        ))),
        Value::Array(_) => Err(VmError::runtime(format!(
            "external Variant parameter `{}` on `{}!{}` does not yet support array marshalling",
            param_name, external.lib_name, external.entry_name
        ))),
        Value::Record(_) => Err(VmError::runtime(format!(
            "external Variant parameter `{}` on `{}!{}` does not yet support record marshalling",
            param_name, external.lib_name, external.entry_name
        ))),
        Value::Decimal(_) => Err(VmError::runtime(format!(
            "external Variant parameter `{}` on `{}!{}` does not yet support Decimal marshalling",
            param_name, external.lib_name, external.entry_name
        ))),
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn native_variant_from_variant(
    variant: VariantValue,
    external: &ExternalProcedureSymbol,
    param_name: &str,
) -> VmResult<NativeVariant> {
    match variant {
        VariantValue::Empty => Ok(NativeVariant::new(VT_EMPTY, 0, 0)),
        VariantValue::Null => Ok(NativeVariant::new(VT_NULL, 0, 0)),
        VariantValue::Integer(value) => Ok(NativeVariant::new(VT_I4, value as i64 as u64, 0)),
        VariantValue::Long(value) => Ok(NativeVariant::new(VT_I4, value as i32 as i64 as u64, 0)),
        VariantValue::Single(value) => Ok(NativeVariant::new(VT_R4, u64::from(value.to_bits()), 0)),
        VariantValue::Double(value) => Ok(NativeVariant::new(VT_R8, value.to_bits(), 0)),
        VariantValue::Date(value) => Ok(NativeVariant::new(VT_DATE, value.to_bits(), 0)),
        VariantValue::Currency(value) => Ok(NativeVariant::new(VT_CY, value as u64, 0)),
        VariantValue::Boolean(value) => Ok(NativeVariant::new(
            VT_BOOL,
            (if value { VT_VARIANT_BOOL_TRUE } else { 0 }) as i64 as u64,
            0,
        )),
        VariantValue::Error(value) => Ok(NativeVariant::new(VT_ERROR, value as i64 as u64, 0)),
        VariantValue::Object(object) => {
            native_variant_from_value(Value::Object(object), external, param_name)
        }
        VariantValue::String(_) => Err(VmError::runtime(format!(
            "external Variant parameter `{}` on `{}!{}` does not yet support String/BSTR marshalling",
            param_name, external.lib_name, external.entry_name
        ))),
        VariantValue::Array(_) => Err(VmError::runtime(format!(
            "external Variant parameter `{}` on `{}!{}` does not yet support array marshalling",
            param_name, external.lib_name, external.entry_name
        ))),
        VariantValue::Record(_) => Err(VmError::runtime(format!(
            "external Variant parameter `{}` on `{}!{}` does not yet support record marshalling",
            param_name, external.lib_name, external.entry_name
        ))),
        VariantValue::Decimal(_) => Err(VmError::runtime(format!(
            "external Variant parameter `{}` on `{}!{}` does not yet support Decimal marshalling",
            param_name, external.lib_name, external.entry_name
        ))),
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn value_from_native_variant(value: NativeVariant) -> VmResult<Value> {
    match value.vt {
        VT_EMPTY => Ok(Value::Variant(VariantValue::Empty)),
        VT_NULL => Ok(Value::Variant(VariantValue::Null)),
        VT_I2 => Ok(Value::Integer(i32::from(value.data0 as u16 as i16))),
        VT_I4 => Ok(Value::Long(i64::from(value.data0 as u32 as i32))),
        VT_R4 => Ok(Value::Single(f32::from_bits(value.data0 as u32))),
        VT_R8 => Ok(Value::Double(f64::from_bits(value.data0))),
        VT_DATE => Ok(Value::Date(f64::from_bits(value.data0))),
        VT_CY => Ok(Value::Currency(value.data0 as i64)),
        VT_ERROR => Ok(Value::Variant(VariantValue::Error(i32::from(
            value.data0 as u16 as i16,
        )))),
        VT_BOOL => Ok(Value::Boolean((value.data0 as i16) != 0)),
        VT_DISPATCH => {
            if value.data0 == 0 {
                Ok(Value::Object(None))
            } else {
                Ok(Value::Object(Some(std::rc::Rc::new(
                    std::cell::RefCell::new(ObjectInstance::new_opaque_com(
                        "IDispatch",
                        value.data0 as usize,
                    )),
                ))))
            }
        }
        VT_BSTR => Err(VmError::runtime(
            "native Variant BSTR writeback is not supported yet",
        )),
        other => Err(VmError::runtime(format!(
            "native Variant writeback type {} is not supported yet",
            other
        ))),
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
impl NativeVariant {
    fn new(vt: u16, data0: u64, data1: u64) -> Self {
        Self {
            vt,
            reserved1: 0,
            reserved2: 0,
            reserved3: 0,
            data0,
            data1,
        }
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn scalar_array_buffer_from_values(
    element_type: TypeSymbol,
    values: &[Value],
    external: &ExternalProcedureSymbol,
    param_name: &str,
) -> VmResult<ScalarArrayBuffer> {
    match element_type {
        TypeSymbol::Integer => Ok(ScalarArrayBuffer::I16(
            values
                .iter()
                .map(|value| match value {
                    Value::Integer(value) => Ok(*value as i16),
                    _ => Err(unsupported_external_arg(external, param_name, value.ty())),
                })
                .collect::<VmResult<Vec<_>>>()?,
        )),
        TypeSymbol::Long | TypeSymbol::Boolean => Ok(ScalarArrayBuffer::I32(
            values
                .iter()
                .map(|value| match (element_type, value) {
                    (TypeSymbol::Boolean, Value::Boolean(value)) => Ok(if *value { -1 } else { 0 }),
                    (_, Value::Long(value)) => Ok(*value as i32),
                    (_, Value::Integer(value)) => Ok(*value),
                    _ => Err(unsupported_external_arg(external, param_name, value.ty())),
                })
                .collect::<VmResult<Vec<_>>>()?,
        )),
        TypeSymbol::Single => Ok(ScalarArrayBuffer::F32(
            values
                .iter()
                .map(|value| match value {
                    Value::Single(value) => Ok(*value),
                    _ => Err(unsupported_external_arg(external, param_name, value.ty())),
                })
                .collect::<VmResult<Vec<_>>>()?,
        )),
        TypeSymbol::Double | TypeSymbol::Date => Ok(ScalarArrayBuffer::F64(
            values
                .iter()
                .map(|value| match (element_type, value) {
                    (TypeSymbol::Date, Value::Date(value)) => Ok(*value),
                    (_, Value::Double(value)) => Ok(*value),
                    _ => Err(unsupported_external_arg(external, param_name, value.ty())),
                })
                .collect::<VmResult<Vec<_>>>()?,
        )),
        TypeSymbol::Currency => Ok(ScalarArrayBuffer::I64(
            values
                .iter()
                .map(|value| match value {
                    Value::Currency(value) => Ok(*value),
                    _ => Err(unsupported_external_arg(external, param_name, value.ty())),
                })
                .collect::<VmResult<Vec<_>>>()?,
        )),
        other => Err(VmError::runtime(format!(
            "external array parameter `{}` on `{}!{}` does not yet support element type `{}`",
            param_name, external.lib_name, external.entry_name, other
        ))),
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn user_type_layout(module: &BytecodeModule, type_name: &str) -> VmResult<UserTypeLayout> {
    let user_type = module
        .user_types
        .iter()
        .find(|user_type| user_type.name.eq_ignore_ascii_case(type_name))
        .ok_or_else(|| VmError::runtime(format!("unknown type `{type_name}`")))?;
    let mut offset = 0usize;
    let mut max_align = 1usize;
    let mut fields = Vec::with_capacity(user_type.fields.len());
    for field in &user_type.fields {
        let (size, align, nested) = field_layout(module, field)?;
        offset = align_up(offset, align);
        fields.push(UserTypeFieldLayout {
            offset,
            field: field.clone(),
            nested,
        });
        offset += size;
        max_align = max_align.max(align);
    }
    Ok(UserTypeLayout {
        size: align_up(offset, max_align),
        fields,
    })
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn field_layout(
    module: &BytecodeModule,
    field: &crate::semantic::symbols::UserFieldSymbol,
) -> VmResult<(usize, usize, Option<UserTypeLayout>)> {
    if field.array_element_type.is_some() {
        return Err(VmError::runtime(format!(
            "UDT field `{}` uses arrays, which are not supported in external UDT marshalling yet",
            field.name
        )));
    }
    match field.ty {
        TypeSymbol::Integer => Ok((2, 2, None)),
        TypeSymbol::Long | TypeSymbol::Boolean | TypeSymbol::Single => Ok((4, 4, None)),
        TypeSymbol::Double | TypeSymbol::Date | TypeSymbol::Currency => Ok((8, 8, None)),
        TypeSymbol::UserDefined => {
            let nested_name = field.object_class.as_deref().ok_or_else(|| {
                VmError::runtime(format!(
                    "UDT field `{}` is missing nested type metadata",
                    field.name
                ))
            })?;
            let nested = user_type_layout(module, nested_name)?;
            Ok((nested.size, nested.size.min(8).max(1), Some(nested)))
        }
        TypeSymbol::String if field.fixed_string_len.is_some() => Err(VmError::runtime(format!(
            "UDT field `{}` uses fixed-length String, which is not supported in external UDT marshalling yet",
            field.name
        ))),
        other => Err(VmError::runtime(format!(
            "UDT field `{}` has unsupported external-marshalling type `{}`",
            field.name, other
        ))),
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn record_to_bytes(
    module: &BytecodeModule,
    record: &RecordRef,
    layout: &UserTypeLayout,
) -> VmResult<Vec<u8>> {
    let mut storage = vec![0u8; layout.size];
    let borrowed = record.borrow();
    for (index, field_layout) in layout.fields.iter().enumerate() {
        let value = borrowed.field(index)?.get();
        write_field_bytes(module, &mut storage, field_layout, value)?;
    }
    Ok(storage)
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn write_record_from_bytes(
    module: &BytecodeModule,
    record: &RecordRef,
    layout: &UserTypeLayout,
    storage: &[u8],
) -> VmResult<()> {
    let borrowed = record.borrow();
    for (index, field_layout) in layout.fields.iter().enumerate() {
        let cell = borrowed.field(index)?;
        let value = read_field_bytes(module, storage, field_layout)?;
        cell.set(value);
    }
    Ok(())
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn write_field_bytes(
    module: &BytecodeModule,
    storage: &mut [u8],
    layout: &UserTypeFieldLayout,
    value: Value,
) -> VmResult<()> {
    let offset = layout.offset;
    let value_ty = value.ty();
    match (&layout.field.ty, value) {
        (TypeSymbol::Integer, Value::Integer(value)) => {
            storage[offset..offset + 2].copy_from_slice(&(value as i16).to_ne_bytes());
        }
        (TypeSymbol::Long, Value::Long(value)) => {
            storage[offset..offset + 4].copy_from_slice(&(value as i32).to_ne_bytes());
        }
        (TypeSymbol::Boolean, Value::Boolean(value)) => {
            storage[offset..offset + 4]
                .copy_from_slice(&(if value { -1i32 } else { 0i32 }).to_ne_bytes());
        }
        (TypeSymbol::Single, Value::Single(value)) => {
            storage[offset..offset + 4].copy_from_slice(&value.to_ne_bytes());
        }
        (TypeSymbol::Double, Value::Double(value)) | (TypeSymbol::Date, Value::Date(value)) => {
            storage[offset..offset + 8].copy_from_slice(&value.to_ne_bytes());
        }
        (TypeSymbol::Currency, Value::Currency(value)) => {
            storage[offset..offset + 8].copy_from_slice(&value.to_ne_bytes());
        }
        (TypeSymbol::UserDefined, Value::Record(record)) => {
            let nested = layout.nested.as_ref().expect("nested layout");
            let nested_bytes = record_to_bytes(module, &record, nested)?;
            storage[offset..offset + nested.size].copy_from_slice(&nested_bytes);
        }
        _ => {
            return Err(VmError::runtime(format!(
                "UDT field `{}` could not marshal value type `{}`",
                layout.field.name, value_ty
            )));
        }
    }
    Ok(())
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn read_field_bytes(
    module: &BytecodeModule,
    storage: &[u8],
    layout: &UserTypeFieldLayout,
) -> VmResult<Value> {
    let offset = layout.offset;
    Ok(match layout.field.ty {
        TypeSymbol::Integer => Value::Integer(i32::from(i16::from_ne_bytes(
            storage[offset..offset + 2].try_into().unwrap(),
        ))),
        TypeSymbol::Long => Value::Long(i64::from(i32::from_ne_bytes(
            storage[offset..offset + 4].try_into().unwrap(),
        ))),
        TypeSymbol::Boolean => {
            Value::Boolean(i32::from_ne_bytes(storage[offset..offset + 4].try_into().unwrap()) != 0)
        }
        TypeSymbol::Single => Value::Single(f32::from_ne_bytes(
            storage[offset..offset + 4].try_into().unwrap(),
        )),
        TypeSymbol::Double => Value::Double(f64::from_ne_bytes(
            storage[offset..offset + 8].try_into().unwrap(),
        )),
        TypeSymbol::Date => Value::Date(f64::from_ne_bytes(
            storage[offset..offset + 8].try_into().unwrap(),
        )),
        TypeSymbol::Currency => Value::Currency(i64::from_ne_bytes(
            storage[offset..offset + 8].try_into().unwrap(),
        )),
        TypeSymbol::UserDefined => {
            let nested_name = layout.field.object_class.as_deref().ok_or_else(|| {
                VmError::runtime(format!(
                    "UDT field `{}` is missing nested type metadata",
                    layout.field.name
                ))
            })?;
            let nested = layout.nested.as_ref().expect("nested layout");
            let record = crate::runtime::record::instantiate_record(module, nested_name)?;
            write_record_from_bytes(
                module,
                &record,
                nested,
                &storage[offset..offset + nested.size],
            )?;
            Value::Record(record)
        }
        other => {
            return Err(VmError::runtime(format!(
                "UDT field `{}` has unsupported external-marshalling type `{}`",
                layout.field.name, other
            )));
        }
    })
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn align_up(value: usize, align: usize) -> usize {
    let mask = align - 1;
    (value + mask) & !mask
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn write_array_values(
    array: &std::rc::Rc<std::cell::RefCell<crate::runtime::array::ArrayValue>>,
    values: Vec<Value>,
) {
    let borrowed = array.borrow();
    for (cell, value) in borrowed.elements.iter().zip(values.into_iter()) {
        cell.set(value);
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn decode_string_return(
    pointer: u64,
    external: &ExternalProcedureSymbol,
) -> VmResult<Option<Value>> {
    if pointer == 0 {
        return Ok(Some(Value::String(Rc::from(""))));
    }
    let text = unsafe {
        if uses_wide_strings(&external.entry_name) {
            read_wide_c_string(pointer as *const u16)
        } else {
            read_ansi_c_string(pointer as *const u8)
        }
    };
    Ok(Some(Value::String(text.into())))
}

#[cfg(all(windows, target_arch = "x86_64"))]
unsafe fn read_ansi_c_string(pointer: *const u8) -> String {
    let mut len = 0usize;
    while unsafe { *pointer.add(len) } != 0 {
        len += 1;
    }
    let bytes = unsafe { std::slice::from_raw_parts(pointer, len) };
    String::from_utf8_lossy(bytes).into_owned()
}

#[cfg(all(windows, target_arch = "x86_64"))]
unsafe fn read_wide_c_string(pointer: *const u16) -> String {
    let mut len = 0usize;
    while unsafe { *pointer.add(len) } != 0 {
        len += 1;
    }
    let units = unsafe { std::slice::from_raw_parts(pointer, len) };
    String::from_utf16_lossy(units)
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn encode_i16(value: i16) -> u64 {
    value as i64 as u64
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn encode_i32(value: i32) -> u64 {
    value as i64 as u64
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn marshal_any_object_pointer(
    _external: &ExternalProcedureSymbol,
    object: &std::rc::Rc<std::cell::RefCell<ObjectInstance>>,
) -> VmResult<u64> {
    let borrowed = object.borrow();
    match borrowed.native_interop()? {
        NativeObjectInterop::ComInterface { pointer, .. } => Ok(pointer as u64),
        NativeObjectInterop::HostHandle { handle, .. } => Ok(handle.value as u64),
    }
}

#[cfg(test)]
mod tests {
    #[cfg(all(windows, target_arch = "x86_64"))]
    use super::{MarshalState, RawReturn, decode_return};
    #[cfg(all(windows, target_arch = "x86_64"))]
    use crate::runtime::object::{
        HostNativeHandle, HostNativeHandleKind, HostObjectInstance, HostObjectKind, ObjectInstance,
    };
    #[cfg(all(windows, target_arch = "x86_64"))]
    use crate::runtime::reference_cell::ReferenceCell;
    #[cfg(all(windows, target_arch = "x86_64"))]
    use crate::runtime::value::{Value, VariantValue};
    #[cfg(all(windows, target_arch = "x86_64"))]
    use crate::semantic::symbols::{ExternalProcedureSymbol, ParameterSymbol};
    #[cfg(all(windows, target_arch = "x86_64"))]
    use crate::semantic::types::TypeSymbol;
    #[cfg(all(windows, target_arch = "x86_64"))]
    use crate::{bytecode::module::BytecodeModule, frontend::ast::ParamMode};

    #[cfg(all(windows, target_arch = "x86_64"))]
    fn stub_external() -> ExternalProcedureSymbol {
        ExternalProcedureSymbol {
            lib_name: "stub.dll".to_string(),
            entry_name: "stub".to_string(),
        }
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    fn empty_module() -> BytecodeModule {
        BytecodeModule {
            version: 0,
            constants: Vec::new(),
            classes: Vec::new(),
            user_types: Vec::new(),
            module_slots: Vec::new(),
            procedures: Vec::new(),
        }
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn decodes_signed_integer_returns_with_vb_widths() {
        let external = stub_external();
        assert_eq!(
            decode_return(
                TypeSymbol::Integer,
                RawReturn {
                    integer: 0xFFFF,
                    floating: 0,
                },
                &external,
            )
            .unwrap(),
            Some(Value::Integer(-1))
        );
        assert_eq!(
            decode_return(
                TypeSymbol::Long,
                RawReturn {
                    integer: 0xFFFF_FFFF,
                    floating: 0,
                },
                &external,
            )
            .unwrap(),
            Some(Value::Long(-1))
        );
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn decodes_floating_point_returns() {
        let external = stub_external();
        assert_eq!(
            decode_return(
                TypeSymbol::Single,
                RawReturn {
                    integer: 0,
                    floating: u64::from((1.5f32).to_bits()),
                },
                &external,
            )
            .unwrap(),
            Some(Value::Single(1.5))
        );
        assert_eq!(
            decode_return(
                TypeSymbol::Double,
                RawReturn {
                    integer: 0,
                    floating: 12.25f64.to_bits(),
                },
                &external,
            )
            .unwrap(),
            Some(Value::Double(12.25))
        );
        assert_eq!(
            decode_return(
                TypeSymbol::Date,
                RawReturn {
                    integer: 0,
                    floating: 45_000.5f64.to_bits(),
                },
                &external,
            )
            .unwrap(),
            Some(Value::Date(45_000.5))
        );
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn reconstructs_non_null_object_returns_as_opaque_com_objects() {
        let external = stub_external();
        let returned = decode_return(
            TypeSymbol::Object,
            RawReturn {
                integer: 0x1234,
                floating: 0,
            },
            &external,
        )
        .unwrap()
        .expect("object return");
        let Value::Object(Some(object)) = returned else {
            panic!("expected opaque object");
        };
        let borrowed = object.borrow();
        let com = borrowed.com().expect("com object");
        assert_eq!(com.class_name, "IDispatch");
        assert_eq!(com.adapter.native_interface_pointer(), Some(0x1234));
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn marshals_host_native_handles_through_any() {
        let host_object = std::rc::Rc::new(std::cell::RefCell::new(ObjectInstance::new_host(
            HostObjectInstance {
                kind: HostObjectKind::Unknown,
                type_name: "VB.Form".to_string(),
                name: "Form1".to_string(),
                properties: Vec::new(),
                children: Vec::new(),
                controls: None,
                menus: None,
                parent: None,
                native_handle: Some(HostNativeHandle {
                    kind: HostNativeHandleKind::Window,
                    value: 0x4321,
                }),
            },
        )));
        let external = stub_external();
        let module = empty_module();
        let mut state = MarshalState::new(&module, &external);
        let raw = state
            .marshal_arg(
                0,
                &ParameterSymbol {
                    name: "handle".to_string(),
                    ty: TypeSymbol::Any,
                    mode: ParamMode::ByVal,
                    is_optional: false,
                    is_param_array: false,
                    default_value: None,
                    array_element_type: None,
                    object_class: None,
                    fixed_string_len: None,
                },
                &ReferenceCell::new(Value::Object(Some(host_object))),
            )
            .unwrap();
        assert_eq!(raw, 0x4321);
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn variant_dispatch_writeback_reconstructs_opaque_object() {
        let value = super::value_from_native_variant(super::NativeVariant::new(
            super::VT_DISPATCH,
            0x2468,
            0,
        ))
        .unwrap();
        let Value::Object(Some(object)) = value else {
            panic!("expected opaque object");
        };
        let borrowed = object.borrow();
        assert_eq!(
            borrowed
                .com()
                .expect("com object")
                .adapter
                .native_interface_pointer(),
            Some(0x2468)
        );
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn rejects_host_handles_for_object_declares_and_variant_marshalling() {
        let host_object = std::rc::Rc::new(std::cell::RefCell::new(ObjectInstance::new_host(
            HostObjectInstance {
                kind: HostObjectKind::Unknown,
                type_name: "VB.Form".to_string(),
                name: "Form1".to_string(),
                properties: Vec::new(),
                children: Vec::new(),
                controls: None,
                menus: None,
                parent: None,
                native_handle: Some(HostNativeHandle {
                    kind: HostNativeHandleKind::Window,
                    value: 0x9999,
                }),
            },
        )));
        let external = stub_external();
        let module = empty_module();
        let mut state = MarshalState::new(&module, &external);
        let object_param = ParameterSymbol {
            name: "obj".to_string(),
            ty: TypeSymbol::Object,
            mode: ParamMode::ByVal,
            is_optional: false,
            is_param_array: false,
            default_value: None,
            array_element_type: None,
            object_class: None,
            fixed_string_len: None,
        };
        let object_error = state
            .marshal_arg(
                0,
                &object_param,
                &ReferenceCell::new(Value::Object(Some(host_object.clone()))),
            )
            .unwrap_err();
        assert!(
            object_error
                .to_string()
                .contains("requires a COM interface pointer")
        );

        let variant_error = super::native_variant_from_value(
            Value::Variant(VariantValue::Object(Some(host_object))),
            &external,
            "obj",
        )
        .unwrap_err();
        assert!(
            variant_error
                .to_string()
                .contains("only supports COM automation objects")
        );
    }
}
