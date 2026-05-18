use std::cell::{Ref, RefCell, RefMut};
use std::collections::HashMap;
use std::rc::Rc;

use crate::excel::address::{CellAddress, RangeAddress};
use crate::excel::events::PendingExcelEvent;
use crate::semantic::scope::normalize_name;

#[derive(Debug, Clone, PartialEq)]
pub struct ExcelAppModel {
    pub application_name: String,
    pub visible: bool,
    pub workbooks: WorkbookCollection,
    pub active_workbook_index: Option<usize>,
}

impl Default for ExcelAppModel {
    fn default() -> Self {
        Self::new_empty()
    }
}

impl ExcelAppModel {
    pub fn new_empty() -> Self {
        Self {
            application_name: "Microsoft Excel".to_string(),
            visible: false,
            workbooks: WorkbookCollection::default(),
            active_workbook_index: None,
        }
    }

    pub fn with_workbook(workbook: WorkbookModel) -> Self {
        Self {
            application_name: "Microsoft Excel".to_string(),
            visible: false,
            workbooks: WorkbookCollection::from_vec(vec![workbook]),
            active_workbook_index: Some(0),
        }
    }

    pub fn active_workbook(&self) -> Option<&WorkbookModel> {
        self.active_workbook_index
            .and_then(|index| self.workbooks.get(index))
    }

    pub fn active_workbook_mut(&mut self) -> Option<&mut WorkbookModel> {
        self.active_workbook_index
            .and_then(|index| self.workbooks.get_mut(index))
    }

    pub fn active_sheet(&self) -> Option<&WorksheetModel> {
        self.active_workbook().and_then(WorkbookModel::active_sheet)
    }

    pub fn active_sheet_mut(&mut self) -> Option<&mut WorksheetModel> {
        self.active_workbook_mut()
            .and_then(WorkbookModel::active_sheet_mut)
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct WorkbookCollection {
    items: Vec<WorkbookModel>,
}

impl WorkbookCollection {
    pub fn from_vec(items: Vec<WorkbookModel>) -> Self {
        Self { items }
    }

    pub fn count(&self) -> usize {
        self.items.len()
    }

    pub fn get(&self, index: usize) -> Option<&WorkbookModel> {
        self.items.get(index)
    }

    pub fn get_mut(&mut self, index: usize) -> Option<&mut WorkbookModel> {
        self.items.get_mut(index)
    }

    pub fn find_by_name(&self, name: &str) -> Option<(usize, &WorkbookModel)> {
        let key = normalize_name(name);
        self.items
            .iter()
            .enumerate()
            .find(|(_, workbook)| normalize_name(&workbook.name) == key)
    }

    pub fn push(&mut self, workbook: WorkbookModel) -> usize {
        self.items.push(workbook);
        self.items.len() - 1
    }

    pub fn iter(&self) -> impl Iterator<Item = &WorkbookModel> {
        self.items.iter()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct WorkbookModel {
    pub name: String,
    pub path: Option<String>,
    pub saved: bool,
    pub worksheets: WorksheetCollection,
    pub active_sheet_index: Option<usize>,
    pub selection: Option<SelectionState>,
}

impl WorkbookModel {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            path: None,
            saved: true,
            worksheets: WorksheetCollection::from_vec(vec![WorksheetModel::new("Sheet1")]),
            active_sheet_index: Some(0),
            selection: Some(SelectionState::new(0, RangeRef::single_cell(1, 1))),
        }
    }

    pub fn with_sheet(name: impl Into<String>, worksheet: WorksheetModel) -> Self {
        Self {
            name: name.into(),
            path: None,
            saved: true,
            worksheets: WorksheetCollection::from_vec(vec![worksheet]),
            active_sheet_index: Some(0),
            selection: Some(SelectionState::new(0, RangeRef::single_cell(1, 1))),
        }
    }

    pub fn active_sheet(&self) -> Option<&WorksheetModel> {
        match self.active_sheet_index {
            Some(index) => self.worksheets.get(index),
            None if self.worksheets.count() > 0 => self.worksheets.get(0),
            None => None,
        }
    }

    pub fn active_sheet_mut(&mut self) -> Option<&mut WorksheetModel> {
        match self.active_sheet_index {
            Some(index) => self.worksheets.get_mut(index),
            None if self.worksheets.count() > 0 => self.worksheets.get_mut(0),
            None => None,
        }
    }

    pub fn set_selection(&mut self, selection: SelectionState) {
        self.selection = Some(selection);
    }

    pub fn selection_for_sheet(&self, worksheet_index: usize) -> Option<RangeRef> {
        self.selection
            .filter(|selection| selection.worksheet_index == worksheet_index)
            .map(|selection| selection.range)
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct WorksheetCollection {
    items: Vec<WorksheetModel>,
}

impl WorksheetCollection {
    pub fn from_vec(items: Vec<WorksheetModel>) -> Self {
        Self { items }
    }

    pub fn count(&self) -> usize {
        self.items.len()
    }

    pub fn get(&self, index: usize) -> Option<&WorksheetModel> {
        self.items.get(index)
    }

    pub fn get_mut(&mut self, index: usize) -> Option<&mut WorksheetModel> {
        self.items.get_mut(index)
    }

    pub fn find_by_name(&self, name: &str) -> Option<(usize, &WorksheetModel)> {
        let key = normalize_name(name);
        self.items
            .iter()
            .enumerate()
            .find(|(_, worksheet)| normalize_name(&worksheet.name) == key)
    }

    pub fn push(&mut self, worksheet: WorksheetModel) -> usize {
        self.items.push(worksheet);
        self.items.len() - 1
    }

    pub fn iter(&self) -> impl Iterator<Item = &WorksheetModel> {
        self.items.iter()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct WorksheetModel {
    pub name: String,
    cells: HashMap<(i64, i64), CellValue>,
}

impl WorksheetModel {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            cells: HashMap::new(),
        }
    }

    pub fn cell(&self, row: i64, column: i64) -> CellValue {
        self.cells
            .get(&(row, column))
            .cloned()
            .unwrap_or(CellValue::Empty)
    }

    pub fn set_cell(&mut self, row: i64, column: i64, value: CellValue) {
        if value == CellValue::Empty {
            self.cells.remove(&(row, column));
        } else {
            self.cells.insert((row, column), value);
        }
    }

    pub fn clear_cell(&mut self, row: i64, column: i64) {
        self.cells.remove(&(row, column));
    }

    pub fn used_cells(&self) -> impl Iterator<Item = (&(i64, i64), &CellValue)> {
        self.cells.iter()
    }

    pub fn used_range(&self) -> Option<RangeRef> {
        let mut used = self.used_cells();
        let ((first_row, first_column), _) = used.next()?;
        let mut min_row = *first_row;
        let mut max_row = *first_row;
        let mut min_column = *first_column;
        let mut max_column = *first_column;

        for ((row, column), _) in used {
            min_row = min_row.min(*row);
            max_row = max_row.max(*row);
            min_column = min_column.min(*column);
            max_column = max_column.max(*column);
        }

        Some(RangeRef::new(
            CellAddress {
                row: min_row,
                column: min_column,
            },
            CellAddress {
                row: max_row,
                column: max_column,
            },
        ))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum CellValue {
    Empty,
    String(String),
    Number(f64),
    Boolean(bool),
    Error(i32),
    Date(f64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RangeRef {
    pub start: CellAddress,
    pub end: CellAddress,
}

impl RangeRef {
    pub fn new(start: CellAddress, end: CellAddress) -> Self {
        Self {
            start: CellAddress {
                row: start.row.min(end.row),
                column: start.column.min(end.column),
            },
            end: CellAddress {
                row: start.row.max(end.row),
                column: start.column.max(end.column),
            },
        }
    }

    pub fn single_cell(row: i64, column: i64) -> Self {
        let cell = CellAddress { row, column };
        Self {
            start: cell,
            end: cell,
        }
    }

    pub fn from_address(address: RangeAddress) -> Self {
        Self::new(address.start, address.end)
    }

    pub fn row_count(&self) -> i64 {
        self.end.row - self.start.row + 1
    }

    pub fn column_count(&self) -> i64 {
        self.end.column - self.start.column + 1
    }

    pub fn cell_count(&self) -> i64 {
        self.row_count() * self.column_count()
    }

    pub fn is_single_cell(&self) -> bool {
        self.start == self.end
    }

    pub fn offset(&self, row_offset: i64, column_offset: i64) -> Option<Self> {
        Some(Self::new(
            CellAddress::new(
                self.start.row.checked_add(row_offset)?,
                self.start.column.checked_add(column_offset)?,
            )
            .ok()?,
            CellAddress::new(
                self.end.row.checked_add(row_offset)?,
                self.end.column.checked_add(column_offset)?,
            )
            .ok()?,
        ))
    }

    pub fn resize(&self, row_size: i64, column_size: i64) -> Option<Self> {
        if row_size < 1 || column_size < 1 {
            return None;
        }
        Some(Self::new(
            self.start,
            CellAddress::new(
                self.start.row.checked_add(row_size - 1)?,
                self.start.column.checked_add(column_size - 1)?,
            )
            .ok()?,
        ))
    }

    pub fn item(&self, row: i64, column: Option<i64>) -> Option<Self> {
        if row < 1 {
            return None;
        }

        let target = match column {
            Some(column) => {
                if column < 1 || row > self.row_count() || column > self.column_count() {
                    return None;
                }
                CellAddress::new(self.start.row + row - 1, self.start.column + column - 1).ok()?
            }
            None => {
                let zero_based = row - 1;
                let row_offset = zero_based / self.column_count();
                let column_offset = zero_based % self.column_count();
                if row_offset >= self.row_count() {
                    return None;
                }
                CellAddress::new(
                    self.start.row + row_offset,
                    self.start.column + column_offset,
                )
                .ok()?
            }
        };

        Some(Self::new(target, target))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelectionState {
    pub worksheet_index: usize,
    pub range: RangeRef,
}

impl SelectionState {
    pub fn new(worksheet_index: usize, range: RangeRef) -> Self {
        Self {
            worksheet_index,
            range,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SharedExcelState {
    model: Rc<RefCell<ExcelAppModel>>,
    pending_events: Rc<RefCell<Vec<PendingExcelEvent>>>,
}

impl SharedExcelState {
    pub fn new(model: ExcelAppModel) -> Self {
        Self {
            model: Rc::new(RefCell::new(model)),
            pending_events: Rc::new(RefCell::new(Vec::new())),
        }
    }

    pub fn borrow(&self) -> Ref<'_, ExcelAppModel> {
        self.model.borrow()
    }

    pub fn borrow_mut(&self) -> RefMut<'_, ExcelAppModel> {
        self.model.borrow_mut()
    }

    pub fn identity_token(&self) -> usize {
        Rc::as_ptr(&self.model) as usize
    }

    pub fn push_pending_event(&self, event: PendingExcelEvent) {
        self.pending_events.borrow_mut().push(event);
    }

    pub fn take_pending_events(&self) -> Vec<PendingExcelEvent> {
        self.pending_events.borrow_mut().drain(..).collect()
    }
}

#[cfg(test)]
mod tests {
    use crate::excel::address::{CellAddress, RangeAddress};
    use crate::excel::model::{
        CellValue, ExcelAppModel, RangeRef, SelectionState, WorkbookModel, WorksheetModel,
    };

    #[test]
    fn workbook_and_worksheet_lookup_are_case_insensitive() {
        let model = ExcelAppModel::with_workbook(WorkbookModel::with_sheet(
            "BookCase",
            WorksheetModel::new("Summary"),
        ));

        let (workbook_index, workbook) = model
            .workbooks
            .find_by_name("bookcase")
            .expect("expected workbook lookup");
        assert_eq!(workbook_index, 0);
        let (worksheet_index, worksheet) = workbook
            .worksheets
            .find_by_name("summary")
            .expect("expected worksheet lookup");
        assert_eq!(worksheet_index, 0);
        assert_eq!(worksheet.name, "Summary");
    }

    #[test]
    fn worksheet_cell_roundtrip_and_empty_removal_work() {
        let mut worksheet = WorksheetModel::new("Sheet1");
        worksheet.set_cell(1, 1, CellValue::String("hello".to_string()));
        worksheet.set_cell(2, 1, CellValue::Number(42.5));
        worksheet.set_cell(3, 1, CellValue::Boolean(true));
        worksheet.set_cell(4, 1, CellValue::Error(2042));
        worksheet.set_cell(5, 1, CellValue::Date(45200.25));

        assert_eq!(worksheet.cell(1, 1), CellValue::String("hello".to_string()));
        assert_eq!(worksheet.cell(2, 1), CellValue::Number(42.5));
        assert_eq!(worksheet.cell(3, 1), CellValue::Boolean(true));
        assert_eq!(worksheet.cell(4, 1), CellValue::Error(2042));
        assert_eq!(worksheet.cell(5, 1), CellValue::Date(45200.25));

        worksheet.set_cell(1, 1, CellValue::Empty);
        assert_eq!(worksheet.cell(1, 1), CellValue::Empty);
        assert_eq!(worksheet.used_cells().count(), 4);
    }

    #[test]
    fn selection_and_range_are_canonicalized() {
        let range = RangeRef::from_address(RangeAddress {
            start: CellAddress { row: 5, column: 4 },
            end: CellAddress { row: 2, column: 1 },
        });
        assert_eq!(range.start.row, 2);
        assert_eq!(range.start.column, 1);
        assert_eq!(range.end.row, 5);
        assert_eq!(range.end.column, 4);

        let mut workbook = WorkbookModel::new("Book1");
        workbook.set_selection(SelectionState::new(0, range));
        assert_eq!(workbook.selection.unwrap().range, range);
    }

    #[test]
    fn used_range_and_range_math_work() {
        let mut worksheet = WorksheetModel::new("Sheet1");
        worksheet.set_cell(4, 2, CellValue::String("x".to_string()));
        worksheet.set_cell(6, 5, CellValue::Number(10.0));
        let used = worksheet.used_range().expect("expected used range");
        assert_eq!(used.start.row, 4);
        assert_eq!(used.start.column, 2);
        assert_eq!(used.end.row, 6);
        assert_eq!(used.end.column, 5);

        let range = RangeRef::single_cell(2, 3).offset(1, 2).unwrap();
        assert_eq!(range.start.row, 3);
        assert_eq!(range.start.column, 5);

        let resized = RangeRef::single_cell(2, 3).resize(2, 4).unwrap();
        assert_eq!(resized.row_count(), 2);
        assert_eq!(resized.column_count(), 4);

        let item = resized.item(2, Some(3)).unwrap();
        assert_eq!(item.start.row, 3);
        assert_eq!(item.start.column, 5);
    }
}
