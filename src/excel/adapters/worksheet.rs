use std::cell::RefCell;
use std::rc::Rc;

use crate::excel::adapters::range::ExcelRangeAdapter;
use crate::excel::address::parse_range_address;
use crate::excel::events::{ExcelEventSource, event_source_id};
use crate::excel::model::RangeRef;
use crate::excel::model::SharedExcelState;
use crate::runtime::com_adapter_contract::{
    AutomationValue, ComAdapterContract, ComDispatchMember, ComEventInvocation, ComInvocationKind,
};
use crate::vm::{VmError, VmResult};

#[derive(Debug, Clone)]
pub struct ExcelWorksheetAdapter {
    state: SharedExcelState,
    workbook_index: usize,
    worksheet_index: usize,
}

impl ExcelWorksheetAdapter {
    pub fn new(state: SharedExcelState, workbook_index: usize, worksheet_index: usize) -> Self {
        Self {
            state,
            workbook_index,
            worksheet_index,
        }
    }

    pub fn rc(
        state: SharedExcelState,
        workbook_index: usize,
        worksheet_index: usize,
    ) -> Rc<dyn ComAdapterContract> {
        Rc::new(Self::new(state, workbook_index, worksheet_index))
    }

    fn range_object(&self, range: RangeRef) -> AutomationValue {
        AutomationValue::Object(Some(Rc::new(RefCell::new(
            crate::runtime::object::ObjectInstance::new_com(ExcelRangeAdapter::rc(
                self.state.clone(),
                self.workbook_index,
                self.worksheet_index,
                range,
            )),
        ))))
    }

    fn source_id(&self) -> usize {
        event_source_id(
            self.state.identity_token(),
            ExcelEventSource::Worksheet {
                workbook_index: self.workbook_index,
                worksheet_index: self.worksheet_index,
            },
        )
    }
}

impl ComAdapterContract for ExcelWorksheetAdapter {
    fn type_name(&self) -> &str {
        "Excel.Worksheet"
    }

    fn native_interface_pointer(&self) -> Option<usize> {
        Some(self.source_id())
    }

    fn resolve_member(&self, dispatch_name: &str) -> VmResult<ComDispatchMember> {
        let dispatch_id = match dispatch_name.to_ascii_lowercase().as_str() {
            "name" => 1,
            "index" => 2,
            "usedrange" => 3,
            "range" => 4,
            "cells" => 5,
            _ => {
                return Err(VmError::runtime(format!(
                    "member `{dispatch_name}` not found on Excel.Worksheet"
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
        let workbook = state
            .workbooks
            .get(self.workbook_index)
            .ok_or_else(|| VmError::runtime("workbook index was out of range"))?;
        let worksheet = workbook
            .worksheets
            .get(self.worksheet_index)
            .ok_or_else(|| VmError::runtime("worksheet index was out of range"))?;
        match (member.dispatch_id, kind) {
            (1, ComInvocationKind::PropertyGet) | (1, ComInvocationKind::MethodInvoke) => {
                Ok(Some(AutomationValue::String(worksheet.name.clone())))
            }
            (2, ComInvocationKind::PropertyGet) | (2, ComInvocationKind::MethodInvoke) => Ok(Some(
                AutomationValue::Long((self.worksheet_index + 1) as i64),
            )),
            (3, ComInvocationKind::PropertyGet) | (3, ComInvocationKind::MethodInvoke) => {
                let range = worksheet
                    .used_range()
                    .unwrap_or_else(|| RangeRef::single_cell(1, 1));
                Ok(Some(self.range_object(range)))
            }
            (4, ComInvocationKind::MethodInvoke) => {
                let [address] = args.as_slice() else {
                    return Err(VmError::runtime(
                        "Excel.Worksheet.Range expects exactly one address argument",
                    ));
                };
                let AutomationValue::String(address) = address else {
                    return Err(VmError::runtime(
                        "Excel.Worksheet.Range expects a String address",
                    ));
                };
                let range =
                    RangeRef::from_address(parse_range_address(address).map_err(|err| {
                        VmError::runtime(format!("failed to parse Excel range address: {err}"))
                    })?);
                Ok(Some(self.range_object(range)))
            }
            (5, ComInvocationKind::MethodInvoke) => {
                let [row, column] = args.as_slice() else {
                    return Err(VmError::runtime(
                        "Excel.Worksheet.Cells expects row and column arguments",
                    ));
                };
                let row = numeric_index(row, "row")?;
                let column = numeric_index(column, "column")?;
                Ok(Some(self.range_object(RangeRef::single_cell(row, column))))
            }
            _ => Err(VmError::runtime(format!(
                "unsupported invocation for Excel.Worksheet member `{}`",
                member.canonical_name
            ))),
        }
    }

    fn supported_events(&self) -> Vec<String> {
        vec!["Change".to_string(), "SelectionChange".to_string()]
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

fn numeric_index(value: &AutomationValue, label: &str) -> VmResult<i64> {
    let index = match value {
        AutomationValue::Integer(value) => i64::from(*value),
        AutomationValue::Long(value) => *value,
        AutomationValue::Single(value) => *value as i64,
        AutomationValue::Double(value) => *value as i64,
        AutomationValue::Decimal(value) => *value as i64,
        _ => {
            return Err(VmError::runtime(format!(
                "Excel.Worksheet.Cells expected a numeric {label} argument"
            )));
        }
    };
    if index < 1 {
        return Err(VmError::runtime(format!(
            "Excel.Worksheet.Cells expected a 1-based {label} index, got {index}"
        )));
    }
    Ok(index)
}
