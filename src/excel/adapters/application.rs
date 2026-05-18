use std::cell::RefCell;
use std::rc::Rc;

use crate::excel::adapters::range::ExcelRangeAdapter;
use crate::excel::adapters::workbook::ExcelWorkbookAdapter;
use crate::excel::adapters::workbooks::ExcelWorkbooksAdapter;
use crate::excel::adapters::worksheet::ExcelWorksheetAdapter;
use crate::excel::adapters::worksheets::ExcelWorksheetsAdapter;
use crate::excel::address::parse_range_address;
use crate::excel::events::{ExcelEventSource, event_source_id};
use crate::excel::model::RangeRef;
use crate::excel::model::SharedExcelState;
use crate::runtime::com_adapter_contract::{
    AutomationValue, ComAdapterContract, ComDispatchMember, ComEventInvocation, ComInvocationKind,
};
use crate::runtime::object::ObjectInstance;
use crate::vm::{VmError, VmResult};

#[derive(Debug, Clone)]
pub struct ExcelApplicationAdapter {
    state: SharedExcelState,
}

impl ExcelApplicationAdapter {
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

    fn worksheet_object(&self, workbook_index: usize, worksheet_index: usize) -> AutomationValue {
        AutomationValue::Object(Some(Rc::new(RefCell::new(ObjectInstance::new_com(
            ExcelWorksheetAdapter::rc(self.state.clone(), workbook_index, worksheet_index),
        )))))
    }

    fn workbooks_object(&self) -> AutomationValue {
        AutomationValue::Object(Some(Rc::new(RefCell::new(ObjectInstance::new_com(
            ExcelWorkbooksAdapter::rc(self.state.clone()),
        )))))
    }

    fn worksheets_object(&self, workbook_index: usize) -> AutomationValue {
        AutomationValue::Object(Some(Rc::new(RefCell::new(ObjectInstance::new_com(
            ExcelWorksheetsAdapter::rc(self.state.clone(), workbook_index),
        )))))
    }

    fn range_object(
        &self,
        workbook_index: usize,
        worksheet_index: usize,
        range: RangeRef,
    ) -> AutomationValue {
        AutomationValue::Object(Some(Rc::new(RefCell::new(ObjectInstance::new_com(
            ExcelRangeAdapter::rc(self.state.clone(), workbook_index, worksheet_index, range),
        )))))
    }

    fn source_id(&self) -> usize {
        event_source_id(self.state.identity_token(), ExcelEventSource::Application)
    }
}

impl ComAdapterContract for ExcelApplicationAdapter {
    fn type_name(&self) -> &str {
        "Excel.Application"
    }

    fn native_interface_pointer(&self) -> Option<usize> {
        Some(self.source_id())
    }

    fn resolve_member(&self, dispatch_name: &str) -> VmResult<ComDispatchMember> {
        let normalized = dispatch_name.to_ascii_lowercase();
        let dispatch_id = match normalized.as_str() {
            "name" => 1,
            "visible" => 2,
            "quit" => 3,
            "activeworkbook" => 4,
            "activesheet" => 5,
            "selection" => 6,
            "workbooks" => 7,
            "worksheets" => 8,
            "range" => 9,
            "cells" => 10,
            "run" => 11,
            _ => {
                return Err(VmError::runtime(format!(
                    "member `{dispatch_name}` not found on Excel.Application"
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
        let state = self.state.borrow();
        match (member.dispatch_id, kind) {
            (1, ComInvocationKind::PropertyGet) | (1, ComInvocationKind::MethodInvoke) => Ok(Some(
                AutomationValue::String(state.application_name.clone()),
            )),
            (2, ComInvocationKind::PropertyGet) | (2, ComInvocationKind::MethodInvoke) => {
                Ok(Some(AutomationValue::Boolean(state.visible)))
            }
            (2, ComInvocationKind::PropertyLet) => {
                let [value] = args.as_slice() else {
                    return Err(VmError::runtime(
                        "Excel.Application.Visible expects exactly one argument",
                    ));
                };
                match value {
                    AutomationValue::Boolean(flag) => {
                        drop(state);
                        self.state.borrow_mut().visible = *flag;
                        Ok(None)
                    }
                    _ => Err(VmError::runtime(
                        "Excel.Application.Visible expects a Boolean value",
                    )),
                }
            }
            (3, ComInvocationKind::MethodInvoke) => {
                if !args.is_empty() {
                    return Err(VmError::runtime(
                        "Excel.Application.Quit does not accept arguments",
                    ));
                }
                Ok(None)
            }
            (11, ComInvocationKind::MethodInvoke) => {
                let _ = args;
                Ok(Some(AutomationValue::Empty))
            }
            (4, ComInvocationKind::PropertyGet) | (4, ComInvocationKind::MethodInvoke) => {
                let workbook_index = state.active_workbook_index.ok_or_else(|| {
                    VmError::runtime("Excel.Application.ActiveWorkbook was not available")
                })?;
                Ok(Some(self.workbook_object(workbook_index)))
            }
            (5, ComInvocationKind::PropertyGet) | (5, ComInvocationKind::MethodInvoke) => {
                let workbook_index = state.active_workbook_index.ok_or_else(|| {
                    VmError::runtime("Excel.Application.ActiveSheet was not available")
                })?;
                let worksheet_index = state
                    .active_workbook()
                    .and_then(|workbook| workbook.active_sheet_index)
                    .ok_or_else(|| {
                        VmError::runtime("Excel.Application.ActiveSheet was not available")
                    })?;
                Ok(Some(self.worksheet_object(workbook_index, worksheet_index)))
            }
            (6, ComInvocationKind::PropertyGet) | (6, ComInvocationKind::MethodInvoke) => {
                let workbook_index = state.active_workbook_index.ok_or_else(|| {
                    VmError::runtime("Excel.Application.Selection was not available")
                })?;
                let workbook = state.active_workbook().ok_or_else(|| {
                    VmError::runtime("Excel.Application.Selection was not available")
                })?;
                let worksheet_index = workbook.active_sheet_index.ok_or_else(|| {
                    VmError::runtime("Excel.Application.Selection was not available")
                })?;
                let range = workbook
                    .selection_for_sheet(worksheet_index)
                    .unwrap_or_else(|| RangeRef::single_cell(1, 1));
                Ok(Some(self.range_object(
                    workbook_index,
                    worksheet_index,
                    range,
                )))
            }
            (7, ComInvocationKind::PropertyGet) | (7, ComInvocationKind::MethodInvoke) => {
                Ok(Some(self.workbooks_object()))
            }
            (8, ComInvocationKind::PropertyGet) | (8, ComInvocationKind::MethodInvoke) => {
                let workbook_index = state.active_workbook_index.ok_or_else(|| {
                    VmError::runtime("Excel.Application.Worksheets was not available")
                })?;
                Ok(Some(self.worksheets_object(workbook_index)))
            }
            (9, ComInvocationKind::MethodInvoke) => {
                let workbook_index = state
                    .active_workbook_index
                    .ok_or_else(|| VmError::runtime("Excel.Application.Range was not available"))?;
                let workbook = state
                    .active_workbook()
                    .ok_or_else(|| VmError::runtime("Excel.Application.Range was not available"))?;
                let worksheet_index = workbook
                    .active_sheet_index
                    .ok_or_else(|| VmError::runtime("Excel.Application.Range was not available"))?;
                let [address] = args.as_slice() else {
                    return Err(VmError::runtime(
                        "Excel.Application.Range expects exactly one address argument",
                    ));
                };
                let AutomationValue::String(address) = address else {
                    return Err(VmError::runtime(
                        "Excel.Application.Range expects a String address",
                    ));
                };
                let range =
                    RangeRef::from_address(parse_range_address(address).map_err(|err| {
                        VmError::runtime(format!("failed to parse Excel range address: {err}"))
                    })?);
                Ok(Some(self.range_object(
                    workbook_index,
                    worksheet_index,
                    range,
                )))
            }
            (10, ComInvocationKind::MethodInvoke) => {
                let workbook_index = state
                    .active_workbook_index
                    .ok_or_else(|| VmError::runtime("Excel.Application.Cells was not available"))?;
                let workbook = state
                    .active_workbook()
                    .ok_or_else(|| VmError::runtime("Excel.Application.Cells was not available"))?;
                let worksheet_index = workbook
                    .active_sheet_index
                    .ok_or_else(|| VmError::runtime("Excel.Application.Cells was not available"))?;
                let [row, column] = args.as_slice() else {
                    return Err(VmError::runtime(
                        "Excel.Application.Cells expects row and column arguments",
                    ));
                };
                let row = numeric_index(row, "row")?;
                let column = numeric_index(column, "column")?;
                Ok(Some(self.range_object(
                    workbook_index,
                    worksheet_index,
                    RangeRef::single_cell(row, column),
                )))
            }
            _ => Err(VmError::runtime(format!(
                "unsupported invocation for Excel.Application member `{}`",
                member.canonical_name
            ))),
        }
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

    fn default_member_name(&self) -> Option<&str> {
        Some("Range")
    }
}

fn numeric_index(value: &AutomationValue, label: &str) -> VmResult<i64> {
    let index = match value {
        AutomationValue::Integer(value) => i64::from(*value),
        AutomationValue::Long(value) => *value,
        AutomationValue::Single(value) => *value as i64,
        AutomationValue::Double(value) => *value as i64,
        AutomationValue::Decimal(value) => *value as i64,
        _ => {
            return Err(VmError::runtime(format!(
                "Excel.Application.Cells expected a numeric {label} argument"
            )));
        }
    };
    if index < 1 {
        return Err(VmError::runtime(format!(
            "Excel.Application.Cells expected a 1-based {label} index, got {index}"
        )));
    }
    Ok(index)
}
