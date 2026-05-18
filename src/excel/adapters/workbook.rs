use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use crate::excel::adapters::worksheet::ExcelWorksheetAdapter;
use crate::excel::adapters::worksheets::ExcelWorksheetsAdapter;
use crate::excel::events::{ExcelEventSource, PendingExcelEvent, event_source_id};
use crate::excel::model::SharedExcelState;
use crate::excel::persistence::save_workbook_to_path;
use crate::runtime::com_adapter_contract::{
    AutomationValue, ComAdapterContract, ComDispatchMember, ComEventInvocation, ComInvocationKind,
};
use crate::runtime::object::ObjectInstance;
use crate::vm::{VmError, VmResult};

#[derive(Debug, Clone)]
pub struct ExcelWorkbookAdapter {
    state: SharedExcelState,
    workbook_index: usize,
}

impl ExcelWorkbookAdapter {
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

    fn worksheets_object(&self) -> AutomationValue {
        AutomationValue::Object(Some(Rc::new(RefCell::new(ObjectInstance::new_com(
            ExcelWorksheetsAdapter::rc(self.state.clone(), self.workbook_index),
        )))))
    }

    fn source_id(&self) -> usize {
        event_source_id(
            self.state.identity_token(),
            ExcelEventSource::Workbook(self.workbook_index),
        )
    }
}

impl ComAdapterContract for ExcelWorkbookAdapter {
    fn type_name(&self) -> &str {
        "Excel.Workbook"
    }

    fn native_interface_pointer(&self) -> Option<usize> {
        Some(self.source_id())
    }

    fn resolve_member(&self, dispatch_name: &str) -> VmResult<ComDispatchMember> {
        let dispatch_id = match dispatch_name.to_ascii_lowercase().as_str() {
            "name" => 1,
            "path" => 2,
            "saved" => 3,
            "activesheet" => 4,
            "worksheets" => 5,
            "close" => 6,
            "save" => 7,
            "saveas" => 8,
            _ => {
                return Err(VmError::runtime(format!(
                    "member `{dispatch_name}` not found on Excel.Workbook"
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
            .ok_or_else(|| VmError::runtime("active workbook index was out of range"))?;
        match (member.dispatch_id, kind) {
            (1, ComInvocationKind::PropertyGet) | (1, ComInvocationKind::MethodInvoke) => {
                Ok(Some(AutomationValue::String(workbook.name.clone())))
            }
            (2, ComInvocationKind::PropertyGet) | (2, ComInvocationKind::MethodInvoke) => Ok(Some(
                AutomationValue::String(workbook.path.clone().unwrap_or_default()),
            )),
            (3, ComInvocationKind::PropertyGet) | (3, ComInvocationKind::MethodInvoke) => {
                Ok(Some(AutomationValue::Boolean(workbook.saved)))
            }
            (4, ComInvocationKind::PropertyGet) | (4, ComInvocationKind::MethodInvoke) => {
                let active_sheet_index = workbook.active_sheet_index.ok_or_else(|| {
                    VmError::runtime("Excel.Workbook.ActiveSheet was not available")
                })?;
                Ok(Some(self.worksheet_object(active_sheet_index)))
            }
            (5, ComInvocationKind::PropertyGet) | (5, ComInvocationKind::MethodInvoke) => {
                Ok(Some(self.worksheets_object()))
            }
            (6, ComInvocationKind::MethodInvoke) => {
                if !args.is_empty() {
                    return Err(VmError::runtime(
                        "Excel.Workbook.Close does not accept arguments in the current runtime",
                    ));
                }
                drop(state);
                self.state.push_pending_event(PendingExcelEvent {
                    source_id: self.source_id(),
                    event_name: "BeforeClose".to_string(),
                    args: Vec::new(),
                });
                Ok(None)
            }
            (7, ComInvocationKind::MethodInvoke) => {
                if !args.is_empty() {
                    return Err(VmError::runtime(
                        "Excel.Workbook.Save does not accept arguments",
                    ));
                }
                let path = workbook.path.clone().ok_or_else(|| {
                    VmError::runtime("Excel.Workbook.Save requires the workbook to have a path")
                })?;
                let template_source = workbook.path.clone();
                let workbook_snapshot = workbook.clone();
                drop(state);
                save_workbook_to_path(
                    &workbook_snapshot,
                    Path::new(&path),
                    template_source.as_deref().map(Path::new),
                )
                .map_err(|err| {
                    VmError::runtime(format!("failed to save workbook `{path}`: {err}"))
                })?;
                let mut state = self.state.borrow_mut();
                let workbook = state
                    .workbooks
                    .get_mut(self.workbook_index)
                    .ok_or_else(|| VmError::runtime("active workbook index was out of range"))?;
                workbook.saved = true;
                Ok(None)
            }
            (8, ComInvocationKind::MethodInvoke) => {
                let [path] = args.as_slice() else {
                    return Err(VmError::runtime(
                        "Excel.Workbook.SaveAs expects exactly one path argument",
                    ));
                };
                let AutomationValue::String(path) = path else {
                    return Err(VmError::runtime(
                        "Excel.Workbook.SaveAs expects a String path",
                    ));
                };
                let template_source = workbook.path.clone();
                let mut workbook_snapshot = workbook.clone();
                workbook_snapshot.path = Some(path.clone());
                workbook_snapshot.name = Path::new(path)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .filter(|name| !name.is_empty())
                    .unwrap_or(path.as_str())
                    .to_string();
                drop(state);
                save_workbook_to_path(
                    &workbook_snapshot,
                    Path::new(path),
                    template_source.as_deref().map(Path::new),
                )
                .map_err(|err| {
                    VmError::runtime(format!("failed to save workbook as `{path}`: {err}"))
                })?;
                let mut state = self.state.borrow_mut();
                let workbook = state
                    .workbooks
                    .get_mut(self.workbook_index)
                    .ok_or_else(|| VmError::runtime("active workbook index was out of range"))?;
                workbook.path = Some(path.clone());
                workbook.name = workbook_snapshot.name;
                workbook.saved = true;
                Ok(None)
            }
            _ => Err(VmError::runtime(format!(
                "unsupported invocation for Excel.Workbook member `{}`",
                member.canonical_name
            ))),
        }
    }

    fn supported_events(&self) -> Vec<String> {
        vec!["BeforeClose".to_string()]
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
