use std::cell::RefCell;
use std::rc::Rc;

use crate::excel::address::index_to_column_label;
use crate::excel::events::{ExcelEventSource, PendingExcelEvent, event_source_id};
use crate::excel::model::{CellValue, RangeRef, SelectionState, SharedExcelState};
use crate::runtime::com_adapter_contract::{
    AutomationArray, AutomationValue, ComAdapterContract, ComDispatchMember, ComEventInvocation,
    ComInvocationKind,
};
use crate::runtime::object::ObjectInstance;
use crate::runtime::value::{Value, VariantValue};
use crate::runtime::{array::ArrayDimension, com_adapter_contract::value_from_automation};
use crate::vm::{VmError, VmResult};

#[derive(Debug, Clone)]
pub struct ExcelRangeAdapter {
    state: SharedExcelState,
    workbook_index: usize,
    worksheet_index: usize,
    range: RangeRef,
}

impl ExcelRangeAdapter {
    pub fn new(
        state: SharedExcelState,
        workbook_index: usize,
        worksheet_index: usize,
        range: RangeRef,
    ) -> Self {
        Self {
            state,
            workbook_index,
            worksheet_index,
            range,
        }
    }

    pub fn rc(
        state: SharedExcelState,
        workbook_index: usize,
        worksheet_index: usize,
        range: RangeRef,
    ) -> Rc<dyn ComAdapterContract> {
        Rc::new(Self::new(state, workbook_index, worksheet_index, range))
    }

    fn range_object(&self, range: RangeRef) -> AutomationValue {
        AutomationValue::Object(Some(Rc::new(RefCell::new(ObjectInstance::new_com(
            Self::rc(
                self.state.clone(),
                self.workbook_index,
                self.worksheet_index,
                range,
            ),
        )))))
    }

    fn worksheet_source_id(&self) -> usize {
        event_source_id(
            self.state.identity_token(),
            ExcelEventSource::Worksheet {
                workbook_index: self.workbook_index,
                worksheet_index: self.worksheet_index,
            },
        )
    }
}

impl ComAdapterContract for ExcelRangeAdapter {
    fn type_name(&self) -> &str {
        "Excel.Range"
    }

    fn resolve_member(&self, dispatch_name: &str) -> VmResult<ComDispatchMember> {
        let dispatch_id = match dispatch_name.to_ascii_lowercase().as_str() {
            "value" => 1,
            "value2" => 2,
            "row" => 3,
            "column" => 4,
            "count" => 5,
            "address" => 6,
            "item" => 7,
            "offset" => 8,
            "resize" => 9,
            "select" => 10,
            "rows" => 11,
            "columns" => 12,
            _ => {
                return Err(VmError::runtime(format!(
                    "member `{dispatch_name}` not found on Excel.Range"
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
            (1, ComInvocationKind::PropertyGet)
            | (1, ComInvocationKind::MethodInvoke)
            | (2, ComInvocationKind::PropertyGet)
            | (2, ComInvocationKind::MethodInvoke) => {
                let state = self.state.borrow();
                let worksheet = worksheet(&state, self.workbook_index, self.worksheet_index)?;
                Ok(Some(read_range_value(worksheet, self.range)?))
            }
            (1, ComInvocationKind::PropertyLet) | (2, ComInvocationKind::PropertyLet) => {
                let [value] = args.as_slice() else {
                    return Err(VmError::runtime(
                        "Excel.Range.Value expects exactly one right-hand-side argument",
                    ));
                };
                let mut state = self.state.borrow_mut();
                let workbook = workbook_mut(&mut state, self.workbook_index)?;
                let worksheet = workbook
                    .worksheets
                    .get_mut(self.worksheet_index)
                    .ok_or_else(|| VmError::runtime("worksheet index was out of range"))?;
                write_range_value(worksheet, self.range, value)?;
                workbook.saved = false;
                let changed_range = self.range_object(self.range);
                drop(state);
                self.state.push_pending_event(PendingExcelEvent {
                    source_id: self.worksheet_source_id(),
                    event_name: "Change".to_string(),
                    args: vec![changed_range],
                });
                Ok(None)
            }
            (3, ComInvocationKind::PropertyGet) | (3, ComInvocationKind::MethodInvoke) => {
                Ok(Some(AutomationValue::Long(self.range.start.row)))
            }
            (4, ComInvocationKind::PropertyGet) | (4, ComInvocationKind::MethodInvoke) => {
                Ok(Some(AutomationValue::Long(self.range.start.column)))
            }
            (5, ComInvocationKind::PropertyGet) | (5, ComInvocationKind::MethodInvoke) => {
                Ok(Some(AutomationValue::Long(self.range.cell_count())))
            }
            (6, ComInvocationKind::PropertyGet) | (6, ComInvocationKind::MethodInvoke) => {
                Ok(Some(AutomationValue::String(range_address(self.range)?)))
            }
            (7, ComInvocationKind::PropertyGet) | (7, ComInvocationKind::MethodInvoke) => {
                let row = long_arg(args.first(), "row")?;
                let column = optional_long_arg(args.get(1))?;
                let column = if column == Some(0) { None } else { column };
                let item = self.range.item(row, column).ok_or_else(|| {
                    VmError::runtime("Excel.Range.Item indexes were outside the current range")
                })?;
                Ok(Some(self.range_object(item)))
            }
            (8, ComInvocationKind::MethodInvoke) => {
                let row_offset = optional_long_arg(args.first())?.unwrap_or(0);
                let column_offset = optional_long_arg(args.get(1))?.unwrap_or(0);
                let shifted = self
                    .range
                    .offset(row_offset, column_offset)
                    .ok_or_else(|| {
                        VmError::runtime("Excel.Range.Offset moved the range outside the sheet")
                    })?;
                Ok(Some(self.range_object(shifted)))
            }
            (9, ComInvocationKind::MethodInvoke) => {
                let row_size = optional_long_arg(args.first())?.unwrap_or(self.range.row_count());
                let column_size =
                    optional_long_arg(args.get(1))?.unwrap_or(self.range.column_count());
                let row_size = if row_size == 0 {
                    self.range.row_count()
                } else {
                    row_size
                };
                let column_size = if column_size == 0 {
                    self.range.column_count()
                } else {
                    column_size
                };
                let resized = self.range.resize(row_size, column_size).ok_or_else(|| {
                    VmError::runtime("Excel.Range.Resize expected positive row and column sizes")
                })?;
                Ok(Some(self.range_object(resized)))
            }
            (10, ComInvocationKind::MethodInvoke) => {
                let mut state = self.state.borrow_mut();
                state.active_workbook_index = Some(self.workbook_index);
                let workbook = workbook_mut(&mut state, self.workbook_index)?;
                workbook.active_sheet_index = Some(self.worksheet_index);
                workbook.set_selection(SelectionState::new(self.worksheet_index, self.range));
                let selected_range = self.range_object(self.range);
                drop(state);
                self.state.push_pending_event(PendingExcelEvent {
                    source_id: self.worksheet_source_id(),
                    event_name: "SelectionChange".to_string(),
                    args: vec![selected_range],
                });
                Ok(None)
            }
            (11, ComInvocationKind::PropertyGet) | (11, ComInvocationKind::MethodInvoke) => {
                Ok(Some(AutomationValue::Long(self.range.row_count())))
            }
            (12, ComInvocationKind::PropertyGet) | (12, ComInvocationKind::MethodInvoke) => {
                Ok(Some(AutomationValue::Long(self.range.column_count())))
            }
            _ => Err(VmError::runtime(format!(
                "unsupported invocation for Excel.Range member `{}`",
                member.canonical_name
            ))),
        }
    }

    fn default_member_name(&self) -> Option<&str> {
        Some("Value")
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

fn workbook_mut<'a>(
    state: &'a mut crate::excel::model::ExcelAppModel,
    workbook_index: usize,
) -> VmResult<&'a mut crate::excel::model::WorkbookModel> {
    state
        .workbooks
        .get_mut(workbook_index)
        .ok_or_else(|| VmError::runtime("workbook index was out of range"))
}

fn worksheet<'a>(
    state: &'a crate::excel::model::ExcelAppModel,
    workbook_index: usize,
    worksheet_index: usize,
) -> VmResult<&'a crate::excel::model::WorksheetModel> {
    state
        .workbooks
        .get(workbook_index)
        .ok_or_else(|| VmError::runtime("workbook index was out of range"))?
        .worksheets
        .get(worksheet_index)
        .ok_or_else(|| VmError::runtime("worksheet index was out of range"))
}

fn read_range_value(
    worksheet: &crate::excel::model::WorksheetModel,
    range: RangeRef,
) -> VmResult<AutomationValue> {
    if range.is_single_cell() {
        return Ok(automation_from_cell_value(
            worksheet.cell(range.start.row, range.start.column),
        ));
    }
    let mut values = Vec::with_capacity(range.cell_count() as usize);
    for row in range.start.row..=range.end.row {
        for column in range.start.column..=range.end.column {
            values.push(automation_from_cell_value(worksheet.cell(row, column)));
        }
    }
    Ok(AutomationValue::Array(AutomationArray {
        dimensions: vec![
            ArrayDimension {
                lower: 1,
                upper: range.row_count() as i32,
            },
            ArrayDimension {
                lower: 1,
                upper: range.column_count() as i32,
            },
        ],
        values,
    }))
}

fn write_range_value(
    worksheet: &mut crate::excel::model::WorksheetModel,
    range: RangeRef,
    value: &AutomationValue,
) -> VmResult<()> {
    if range.is_single_cell() {
        worksheet.set_cell(
            range.start.row,
            range.start.column,
            cell_value_from_automation(value)?,
        );
        return Ok(());
    }

    let AutomationValue::Array(array) = value else {
        return Err(VmError::runtime(
            "multi-cell Excel.Range.Value/Value2 assignment expects a 2-D array",
        ));
    };
    write_automation_array_to_range(worksheet, range, array)?;
    Ok(())
}

fn write_automation_array_to_range(
    worksheet: &mut crate::excel::model::WorksheetModel,
    range: RangeRef,
    array: &AutomationArray,
) -> VmResult<()> {
    if array.dimensions.len() != 2 {
        return Err(VmError::runtime(
            "Excel.Range.Value/Value2 assignment expects a 2-D array",
        ));
    }
    let expected_rows = range.row_count();
    let expected_columns = range.column_count();
    let actual_rows = i64::from(array.dimensions[0].upper - array.dimensions[0].lower + 1);
    let actual_columns = i64::from(array.dimensions[1].upper - array.dimensions[1].lower + 1);
    if actual_rows > expected_rows || actual_columns > expected_columns {
        return Err(VmError::runtime(format!(
            "Excel.Range.Value/Value2 assignment expected at most a {expected_rows}x{expected_columns} array but received a {actual_rows}x{actual_columns} array"
        )));
    }
    if (actual_rows * actual_columns) as usize != array.values.len() {
        return Err(VmError::runtime(
            "Excel.Range.Value/Value2 assignment received an invalid flattened array payload",
        ));
    }

    let mut offset = 0usize;
    for row in range.start.row..(range.start.row + actual_rows) {
        for column in range.start.column..(range.start.column + actual_columns) {
            worksheet.set_cell(
                row,
                column,
                cell_value_from_automation(&array.values[offset])?,
            );
            offset += 1;
        }
    }
    Ok(())
}

fn automation_from_cell_value(value: CellValue) -> AutomationValue {
    match value {
        CellValue::Empty => AutomationValue::Empty,
        CellValue::String(value) => AutomationValue::String(value),
        CellValue::Number(value) => AutomationValue::Double(value),
        CellValue::Boolean(value) => AutomationValue::Boolean(value),
        CellValue::Error(value) => AutomationValue::Error(value),
        CellValue::Date(value) => AutomationValue::Date(value),
    }
}

fn cell_value_from_automation(value: &AutomationValue) -> VmResult<CellValue> {
    Ok(match value {
        AutomationValue::Empty | AutomationValue::Missing | AutomationValue::Null => {
            CellValue::Empty
        }
        AutomationValue::Integer(value) => CellValue::Number(f64::from(*value)),
        AutomationValue::Long(value) => CellValue::Number(*value as f64),
        AutomationValue::Single(value) => CellValue::Number(f64::from(*value)),
        AutomationValue::Double(value) => CellValue::Number(*value),
        AutomationValue::Currency(value) => CellValue::Number(*value as f64),
        AutomationValue::Decimal(value) => CellValue::Number(*value),
        AutomationValue::Date(value) => CellValue::Date(*value),
        AutomationValue::Boolean(value) => CellValue::Boolean(*value),
        AutomationValue::String(value) => CellValue::String(value.clone()),
        AutomationValue::Error(value) => CellValue::Error(*value),
        AutomationValue::Array(array) => {
            let value = value_from_automation(AutomationValue::Array(array.clone()))?;
            let display = match value {
                Value::Array(_) => {
                    return Err(VmError::runtime(
                        "single-cell Excel.Range.Value/Value2 does not accept array values",
                    ));
                }
                Value::Variant(VariantValue::Array(_)) => {
                    return Err(VmError::runtime(
                        "single-cell Excel.Range.Value/Value2 does not accept array values",
                    ));
                }
                other => other,
            };
            return cell_value_from_value(display);
        }
        AutomationValue::Object(_) => {
            return Err(VmError::runtime(
                "object values are not supported for Excel.Range.Value/Value2",
            ));
        }
    })
}

fn cell_value_from_value(value: Value) -> VmResult<CellValue> {
    Ok(match value {
        Value::Void => CellValue::Empty,
        Value::Integer(value) => CellValue::Number(f64::from(value)),
        Value::Long(value) => CellValue::Number(value as f64),
        Value::Single(value) => CellValue::Number(f64::from(value)),
        Value::Double(value) => CellValue::Number(value),
        Value::Date(value) => CellValue::Date(value),
        Value::Currency(value) => CellValue::Number(value as f64),
        Value::Decimal(value) => CellValue::Number(value),
        Value::Boolean(value) => CellValue::Boolean(value),
        Value::String(value) => CellValue::String(value.to_string()),
        Value::Variant(VariantValue::Empty) | Value::Variant(VariantValue::Null) => {
            CellValue::Empty
        }
        Value::Variant(VariantValue::Integer(value)) => CellValue::Number(f64::from(value)),
        Value::Variant(VariantValue::Long(value)) => CellValue::Number(value as f64),
        Value::Variant(VariantValue::Single(value)) => CellValue::Number(f64::from(value)),
        Value::Variant(VariantValue::Double(value)) => CellValue::Number(value),
        Value::Variant(VariantValue::Date(value)) => CellValue::Date(value),
        Value::Variant(VariantValue::Currency(value)) => CellValue::Number(value as f64),
        Value::Variant(VariantValue::Decimal(value)) => CellValue::Number(value),
        Value::Variant(VariantValue::Boolean(value)) => CellValue::Boolean(value),
        Value::Variant(VariantValue::String(value)) => CellValue::String(value.to_string()),
        Value::Variant(VariantValue::Error(value)) => CellValue::Error(value),
        Value::Array(_) | Value::Variant(VariantValue::Array(_)) => {
            return Err(VmError::runtime(
                "single-cell Excel.Range.Value/Value2 does not accept array values",
            ));
        }
        Value::Object(_) | Value::Variant(VariantValue::Object(_)) => {
            return Err(VmError::runtime(
                "object values are not supported for Excel.Range.Value/Value2",
            ));
        }
        Value::Record(_) | Value::Variant(VariantValue::Record(_)) => {
            return Err(VmError::runtime(
                "record values are not supported for Excel.Range.Value/Value2",
            ));
        }
    })
}

fn range_address(range: RangeRef) -> VmResult<String> {
    let start = absolute_cell_address(range.start.row, range.start.column)?;
    if range.is_single_cell() {
        return Ok(start);
    }
    let end = absolute_cell_address(range.end.row, range.end.column)?;
    Ok(format!("{start}:{end}"))
}

fn absolute_cell_address(row: i64, column: i64) -> VmResult<String> {
    Ok(format!(
        "${}${row}",
        index_to_column_label(column).map_err(|err| {
            VmError::runtime(format!("failed to format range address: {err}"))
        })?
    ))
}

fn long_arg(value: Option<&AutomationValue>, label: &str) -> VmResult<i64> {
    optional_long_arg(value)?.ok_or_else(|| {
        VmError::runtime(format!(
            "Excel.Range member expected a numeric `{label}` argument"
        ))
    })
}

fn optional_long_arg(value: Option<&AutomationValue>) -> VmResult<Option<i64>> {
    let Some(value) = value else {
        return Ok(None);
    };
    Ok(Some(match value {
        AutomationValue::Missing => return Ok(None),
        AutomationValue::Integer(value) => i64::from(*value),
        AutomationValue::Long(value) => *value,
        AutomationValue::Single(value) => *value as i64,
        AutomationValue::Double(value) => *value as i64,
        AutomationValue::Decimal(value) => *value as i64,
        _ => return Err(VmError::runtime("Excel.Range expected a numeric argument")),
    }))
}
