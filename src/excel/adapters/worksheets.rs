use std::cell::RefCell;
use std::rc::Rc;

use crate::excel::adapters::worksheet::ExcelWorksheetAdapter;
use crate::excel::model::{SharedExcelState, WorksheetModel};
use crate::runtime::com_adapter_contract::{
    AutomationValue, ComAdapterContract, ComDispatchMember, ComEventInvocation, ComInvocationKind,
};
use crate::runtime::object::ObjectInstance;
use crate::vm::{VmError, VmResult};

#[derive(Debug, Clone)]
pub struct ExcelWorksheetsAdapter {
    state: SharedExcelState,
    workbook_index: usize,
}

impl ExcelWorksheetsAdapter {
    pub fn new(state: SharedExcelState, workbook_index: usize) -> Self {
        Self {
            state,
            workbook_index,
        }
    }

    pub fn rc(state: SharedExcelState, workbook_index: usize) -> Rc<dyn ComAdapterContract> {
        Rc::new(Self::new(state, workbook_index))
    }

    fn worksheet_object(&self, worksheet_index: usize) -> AutomationValue {
        AutomationValue::Object(Some(Rc::new(RefCell::new(ObjectInstance::new_com(
            ExcelWorksheetAdapter::rc(self.state.clone(), self.workbook_index, worksheet_index),
        )))))
    }

    fn worksheet_index_from_arg(&self, arg: &AutomationValue) -> VmResult<usize> {
        let state = self.state.borrow();
        let workbook = state
            .workbooks
            .get(self.workbook_index)
            .ok_or_else(|| VmError::runtime("workbook index was out of range"))?;
        match arg {
            AutomationValue::String(name) => workbook
                .worksheets
                .find_by_name(name)
                .map(|(index, _)| index)
                .ok_or_else(|| VmError::runtime(format!("worksheet `{name}` was not found"))),
            _ => {
                let index = one_based_index(arg, "worksheet index")?;
                let zero_based = index - 1;
                if zero_based >= workbook.worksheets.count() {
                    return Err(VmError::runtime(format!(
                        "worksheet index {index} was out of range"
                    )));
                }
                Ok(zero_based)
            }
        }
    }
}

impl ComAdapterContract for ExcelWorksheetsAdapter {
    fn type_name(&self) -> &str {
        "Excel.Worksheets"
    }

    fn resolve_member(&self, dispatch_name: &str) -> VmResult<ComDispatchMember> {
        let dispatch_id = match dispatch_name.to_ascii_lowercase().as_str() {
            "count" => 1,
            "item" => 2,
            "add" => 3,
            _ => {
                return Err(VmError::runtime(format!(
                    "member `{dispatch_name}` not found on Excel.Worksheets"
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
            (1, ComInvocationKind::PropertyGet) | (1, ComInvocationKind::MethodInvoke) => {
                let state = self.state.borrow();
                let workbook = state
                    .workbooks
                    .get(self.workbook_index)
                    .ok_or_else(|| VmError::runtime("workbook index was out of range"))?;
                Ok(Some(AutomationValue::Long(
                    workbook.worksheets.count() as i64
                )))
            }
            (2, ComInvocationKind::PropertyGet) | (2, ComInvocationKind::MethodInvoke) => {
                let [index] = args.as_slice() else {
                    return Err(VmError::runtime(
                        "Excel.Worksheets.Item expects exactly one index or name argument",
                    ));
                };
                Ok(Some(
                    self.worksheet_object(self.worksheet_index_from_arg(index)?),
                ))
            }
            (3, ComInvocationKind::MethodInvoke) => {
                if !args.is_empty() {
                    return Err(VmError::runtime(
                        "Excel.Worksheets.Add does not accept arguments in the current runtime",
                    ));
                }
                let mut state = self.state.borrow_mut();
                let workbook = state
                    .workbooks
                    .get_mut(self.workbook_index)
                    .ok_or_else(|| VmError::runtime("workbook index was out of range"))?;
                let next_index = workbook.worksheets.count() + 1;
                let worksheet_index = workbook
                    .worksheets
                    .push(WorksheetModel::new(format!("Sheet{next_index}")));
                workbook.active_sheet_index = Some(worksheet_index);
                workbook.selection = None;
                Ok(Some(self.worksheet_object(worksheet_index)))
            }
            _ => Err(VmError::runtime(format!(
                "unsupported invocation for Excel.Worksheets member `{}`",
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
