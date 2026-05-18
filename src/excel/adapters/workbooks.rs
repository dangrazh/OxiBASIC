use std::cell::RefCell;
use std::rc::Rc;

use crate::excel::adapters::workbook::ExcelWorkbookAdapter;
use crate::excel::model::{SharedExcelState, WorkbookModel};
use crate::excel::persistence::load_workbook_from_path;
use crate::runtime::com_adapter_contract::{
    AutomationValue, ComAdapterContract, ComDispatchMember, ComEventInvocation, ComInvocationKind,
};
use crate::runtime::object::ObjectInstance;
use crate::vm::{VmError, VmResult};

#[derive(Debug, Clone)]
pub struct ExcelWorkbooksAdapter {
    state: SharedExcelState,
}

impl ExcelWorkbooksAdapter {
    pub fn new(state: SharedExcelState) -> Self {
        Self { state }
    }

    pub fn rc(state: SharedExcelState) -> Rc<dyn ComAdapterContract> {
        Rc::new(Self::new(state))
    }

    fn workbook_object(&self, workbook_index: usize) -> AutomationValue {
        AutomationValue::Object(Some(Rc::new(RefCell::new(ObjectInstance::new_com(
            ExcelWorkbookAdapter::rc(self.state.clone(), workbook_index),
        )))))
    }

    fn workbook_index_from_arg(&self, arg: &AutomationValue) -> VmResult<usize> {
        let state = self.state.borrow();
        match arg {
            AutomationValue::String(name) => state
                .workbooks
                .find_by_name(name)
                .map(|(index, _)| index)
                .ok_or_else(|| VmError::runtime(format!("workbook `{name}` was not found"))),
            _ => {
                let index = one_based_index(arg, "workbook index")?;
                let zero_based = index - 1;
                if zero_based >= state.workbooks.count() {
                    return Err(VmError::runtime(format!(
                        "workbook index {index} was out of range"
                    )));
                }
                Ok(zero_based)
            }
        }
    }
}

impl ComAdapterContract for ExcelWorkbooksAdapter {
    fn type_name(&self) -> &str {
        "Excel.Workbooks"
    }

    fn resolve_member(&self, dispatch_name: &str) -> VmResult<ComDispatchMember> {
        let dispatch_id = match dispatch_name.to_ascii_lowercase().as_str() {
            "count" => 1,
            "item" => 2,
            "add" => 3,
            "open" => 4,
            _ => {
                return Err(VmError::runtime(format!(
                    "member `{dispatch_name}` not found on Excel.Workbooks"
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
            (1, ComInvocationKind::PropertyGet) | (1, ComInvocationKind::MethodInvoke) => Ok(Some(
                AutomationValue::Long(self.state.borrow().workbooks.count() as i64),
            )),
            (2, ComInvocationKind::PropertyGet) | (2, ComInvocationKind::MethodInvoke) => {
                let [index] = args.as_slice() else {
                    return Err(VmError::runtime(
                        "Excel.Workbooks.Item expects exactly one index or name argument",
                    ));
                };
                Ok(Some(
                    self.workbook_object(self.workbook_index_from_arg(index)?),
                ))
            }
            (3, ComInvocationKind::MethodInvoke) => {
                if !args.is_empty() {
                    return Err(VmError::runtime(
                        "Excel.Workbooks.Add does not accept arguments in the current runtime",
                    ));
                }
                let mut state = self.state.borrow_mut();
                let next_index = state.workbooks.count() + 1;
                let workbook_index = state
                    .workbooks
                    .push(WorkbookModel::new(format!("Book{next_index}")));
                state.active_workbook_index = Some(workbook_index);
                Ok(Some(self.workbook_object(workbook_index)))
            }
            (4, ComInvocationKind::MethodInvoke) => {
                let [path] = args.as_slice() else {
                    return Err(VmError::runtime(
                        "Excel.Workbooks.Open expects exactly one path argument",
                    ));
                };
                let AutomationValue::String(path) = path else {
                    return Err(VmError::runtime(
                        "Excel.Workbooks.Open expects a String path",
                    ));
                };
                let workbook =
                    load_workbook_from_path(std::path::Path::new(path)).map_err(|err| {
                        VmError::runtime(format!("failed to open workbook `{path}`: {err}"))
                    })?;
                let mut state = self.state.borrow_mut();
                let workbook_index = state.workbooks.push(workbook);
                state.active_workbook_index = Some(workbook_index);
                Ok(Some(self.workbook_object(workbook_index)))
            }
            _ => Err(VmError::runtime(format!(
                "unsupported invocation for Excel.Workbooks member `{}`",
                member.canonical_name
            ))),
        }
    }

    fn default_member_name(&self) -> Option<&str> {
        Some("Item")
    }

    fn take_pending_events(&self) -> VmResult<Vec<ComEventInvocation>> {
        Ok(self
            .state
            .take_pending_events()
            .into_iter()
            .map(|event| ComEventInvocation {
                source_id_override: Some(event.source_id),
                event_name: event.event_name,
                args: event.args,
            })
            .collect())
    }
}

fn one_based_index(value: &AutomationValue, label: &str) -> VmResult<usize> {
    let raw = match value {
        AutomationValue::Integer(value) => i64::from(*value),
        AutomationValue::Long(value) => *value,
        AutomationValue::Single(value) => *value as i64,
        AutomationValue::Double(value) => *value as i64,
        AutomationValue::Decimal(value) => *value as i64,
        _ => {
            return Err(VmError::runtime(format!(
                "{label} must be a numeric 1-based index"
            )));
        }
    };

    if raw < 1 {
        return Err(VmError::runtime(format!(
            "{label} must be 1-based, got {raw}"
        )));
    }
    Ok(raw as usize)
}
