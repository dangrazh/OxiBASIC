use crate::runtime::com_adapter_contract::AutomationValue;

#[derive(Debug, Clone, PartialEq)]
pub struct PendingExcelEvent {
    pub source_id: usize,
    pub event_name: String,
    pub args: Vec<AutomationValue>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExcelEventSource {
    Application,
    Workbook(usize),
    Worksheet {
        workbook_index: usize,
        worksheet_index: usize,
    },
}

pub fn event_source_id(identity_token: usize, source: ExcelEventSource) -> usize {
    match source {
        ExcelEventSource::Application => identity_token ^ 0x1000,
        ExcelEventSource::Workbook(workbook_index) => {
            identity_token ^ 0x2000 ^ workbook_index.wrapping_mul(131)
        }
        ExcelEventSource::Worksheet {
            workbook_index,
            worksheet_index,
        } => {
            identity_token
                ^ 0x3000
                ^ workbook_index.wrapping_mul(131)
                ^ worksheet_index.wrapping_mul(8_191)
        }
    }
}
