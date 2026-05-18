use std::cell::RefCell;
use std::rc::Rc;

use crate::bytecode::module::{BytecodeModule, BytecodeProcedure};
use crate::runtime::array::ArrayValue;
use crate::runtime::object::ObjectRef;
use crate::runtime::record::default_cell_for_decl;
use crate::runtime::reference_cell::ReferenceCell;
use crate::runtime::value::Value;
use crate::semantic::types::TypeSymbol;
use crate::vm::{VmError, VmResult};

#[derive(Debug, Clone)]
pub struct CallFrame {
    pub procedure_index: usize,
    pub ip: usize,
    pub self_object: Option<ObjectRef>,
    pub args: Vec<ReferenceCell>,
    pub locals: Vec<ReferenceCell>,
    pub stack: Vec<StackItem>,
    pub gosub_stack: Vec<usize>,
    pub error_handler: ErrorHandler,
    pub last_error_resume_ip: Option<usize>,
    pub last_error_statement_ip: Option<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StackItem {
    Value(Value),
    Ref(ReferenceCell),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorHandler {
    None,
    ResumeNext,
    GoTo(usize),
}

impl CallFrame {
    pub fn new(
        module: &BytecodeModule,
        procedure_index: usize,
        procedure: &BytecodeProcedure,
        self_object: Option<ObjectRef>,
        args: Vec<ReferenceCell>,
    ) -> VmResult<Self> {
        let args = normalize_call_args(procedure, args)?;

        let locals = procedure
            .local_slots
            .iter()
            .map(|slot| {
                default_cell_for_decl(
                    module,
                    slot.symbol.ty(),
                    slot.symbol.array_element_type(),
                    slot.symbol.object_class(),
                    slot.symbol.fixed_string_len(),
                )
            })
            .collect();

        Ok(Self {
            procedure_index,
            ip: 0,
            self_object,
            args,
            locals,
            stack: Vec::with_capacity(procedure.max_stack.max(1)),
            gosub_stack: Vec::new(),
            error_handler: ErrorHandler::None,
            last_error_resume_ip: None,
            last_error_statement_ip: None,
        })
    }

    pub fn load_arg(&self, index: usize) -> VmResult<&ReferenceCell> {
        self.args
            .get(index)
            .ok_or_else(|| VmError::runtime(format!("argument slot {index} out of range")))
    }

    pub fn load_local(&self, index: usize) -> VmResult<&ReferenceCell> {
        self.locals
            .get(index)
            .ok_or_else(|| VmError::runtime(format!("local slot {index} out of range")))
    }

    pub fn load_field(&self, index: usize) -> VmResult<ReferenceCell> {
        self.self_object
            .as_ref()
            .ok_or_else(|| VmError::runtime("field access outside of class instance"))?
            .borrow()
            .field(index)
    }
}

fn normalize_call_args(
    procedure: &BytecodeProcedure,
    args: Vec<ReferenceCell>,
) -> VmResult<Vec<ReferenceCell>> {
    let params = &procedure.symbol.params;
    let Some(last_param) = params.last() else {
        if args.is_empty() {
            return Ok(args);
        }
        return Err(VmError::runtime(format!(
            "procedure `{}` expects {} argument(s) but got {}",
            procedure.symbol.name,
            params.len(),
            args.len()
        )));
    };

    if !last_param.is_param_array {
        if args.len() != params.len() {
            return Err(VmError::runtime(format!(
                "procedure `{}` expects {} argument(s) but got {}",
                procedure.symbol.name,
                params.len(),
                args.len()
            )));
        }
        return Ok(args);
    }

    let fixed_count = params.len().saturating_sub(1);
    if args.len() < fixed_count {
        return Err(VmError::runtime(format!(
            "procedure `{}` expects at least {} argument(s) but got {}",
            procedure.symbol.name,
            fixed_count,
            args.len()
        )));
    }

    if args.len() == params.len()
        && matches!(
            args[fixed_count].get(),
            Value::Array(_) | Value::Variant(crate::runtime::value::VariantValue::Array(_))
        )
    {
        return Ok(args);
    }

    let mut normalized = args[..fixed_count].to_vec();
    let packed = args[fixed_count..]
        .iter()
        .map(ReferenceCell::get)
        .collect::<Vec<_>>();
    normalized.push(ReferenceCell::new(Value::Array(Rc::new(RefCell::new(
        ArrayValue::from_values(TypeSymbol::Variant, packed),
    )))));
    Ok(normalized)
}
