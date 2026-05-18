use std::fmt;
use std::rc::Rc;

use crate::excel::adapters::application::ExcelApplicationAdapter;
use crate::excel::adapters::range::ExcelRangeAdapter;
use crate::excel::adapters::workbook::ExcelWorkbookAdapter;
use crate::excel::adapters::worksheet::ExcelWorksheetAdapter;
use crate::excel::model::{ExcelAppModel, RangeRef, SharedExcelState, WorkbookModel};
use crate::excel::types::{excel_global_infos, excel_type_infos};
use crate::runtime::automation::AutomationHost;
use crate::runtime::object::{ObjectInstance, ObjectRef};
use crate::semantic::scope::normalize_name;
use crate::semantic::symbols::{AutomationGlobalInfo, ComTypeInfo};
use crate::vm::VmResult;
use std::cell::RefCell;

pub struct ExcelAutomationHost {
    state: SharedExcelState,
}

impl ExcelAutomationHost {
    pub fn new() -> Self {
        Self::with_workbook(WorkbookModel::new("Book1"))
    }

    pub fn new_empty() -> Self {
        Self {
            state: SharedExcelState::new(ExcelAppModel::new_empty()),
        }
    }

    pub fn with_workbook(workbook: WorkbookModel) -> Self {
        Self {
            state: SharedExcelState::new(ExcelAppModel::with_workbook(workbook)),
        }
    }

    pub fn rc() -> Rc<dyn AutomationHost> {
        Rc::new(Self::new())
    }

    pub fn runtime() -> crate::host::HostRuntime {
        crate::host::HostRuntime::new(Self::rc())
    }

    pub fn runtime_with_workbook(workbook: WorkbookModel) -> crate::host::HostRuntime {
        crate::host::HostRuntime::new(Rc::new(Self::with_workbook(workbook)))
    }

    fn application_object(&self) -> ObjectRef {
        Rc::new(RefCell::new(ObjectInstance::new_com(
            ExcelApplicationAdapter::rc(self.state.clone()),
        )))
    }

    fn active_workbook_object(&self) -> Option<ObjectRef> {
        let workbook_index = self.state.borrow().active_workbook_index?;
        Some(Rc::new(RefCell::new(ObjectInstance::new_com(
            ExcelWorkbookAdapter::rc(self.state.clone(), workbook_index),
        ))))
    }

    fn active_sheet_object(&self) -> Option<ObjectRef> {
        let state = self.state.borrow();
        let workbook_index = state.active_workbook_index?;
        let worksheet_index = state.active_workbook()?.active_sheet_index?;
        drop(state);
        Some(Rc::new(RefCell::new(ObjectInstance::new_com(
            ExcelWorksheetAdapter::rc(self.state.clone(), workbook_index, worksheet_index),
        ))))
    }

    fn selection_object(&self) -> Option<ObjectRef> {
        let state = self.state.borrow();
        let workbook_index = state.active_workbook_index?;
        let workbook = state.active_workbook()?;
        let worksheet_index = workbook.active_sheet_index?;
        let range = workbook
            .selection_for_sheet(worksheet_index)
            .unwrap_or_else(|| RangeRef::single_cell(1, 1));
        drop(state);
        Some(Rc::new(RefCell::new(ObjectInstance::new_com(
            ExcelRangeAdapter::rc(self.state.clone(), workbook_index, worksheet_index, range),
        ))))
    }
}

impl fmt::Debug for ExcelAutomationHost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExcelAutomationHost").finish()
    }
}

impl AutomationHost for ExcelAutomationHost {
    fn create_object(
        &self,
        prog_id: &str,
        remote_server: Option<&str>,
    ) -> VmResult<Option<ObjectRef>> {
        if remote_server.is_some() {
            return Err(crate::vm::VmError::runtime(
                "remote automation servers are not supported in the current runtime",
            ));
        }
        if prog_id.eq_ignore_ascii_case("Excel.Application") {
            return Ok(Some(self.application_object()));
        }
        Ok(None)
    }

    fn get_object(
        &self,
        _path_name: Option<&str>,
        _class_name: Option<&str>,
    ) -> VmResult<Option<ObjectRef>> {
        Ok(None)
    }

    fn global_object(&self, name: &str) -> VmResult<Option<ObjectRef>> {
        match normalize_name(name).as_str() {
            "application" => Ok(Some(self.application_object())),
            "range" => Ok(Some(self.application_object())),
            "cells" => Ok(Some(self.application_object())),
            "activeworkbook" => Ok(self.active_workbook_object()),
            "activesheet" => Ok(self.active_sheet_object()),
            "selection" => Ok(self.selection_object()),
            _ => Ok(None),
        }
    }

    fn known_type_infos(&self) -> Vec<ComTypeInfo> {
        excel_type_infos()
    }

    fn known_globals(&self) -> Vec<AutomationGlobalInfo> {
        let state = self.state.borrow();
        excel_global_infos(
            state.active_workbook().is_some(),
            state.active_sheet().is_some(),
            state
                .active_workbook()
                .and_then(|workbook| workbook.active_sheet_index)
                .is_some(),
        )
    }
}

impl Default for ExcelAutomationHost {
    fn default() -> Self {
        Self::new()
    }
}
