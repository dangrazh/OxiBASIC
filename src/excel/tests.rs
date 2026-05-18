#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use crate::excel::host::ExcelAutomationHost;
    use crate::excel::model::{CellValue, WorkbookModel, WorksheetModel};
    use crate::excel::persistence::{load_workbook_from_path, save_workbook_to_path};
    use crate::frontend::conditional::ConditionalCompileOptions;
    use crate::host::{
        HostRuntime, HostSession, compile_input_path_in_excel_runtime,
        run_input_path_in_excel_runtime,
    };
    use crate::lowering::lower_module;
    use crate::parse_module;
    use crate::runtime::automation::AutomationHost;
    use crate::semantic::binder::bind_module_with_com_context;
    use crate::semantic::scope::normalize_name;
    use crate::vm::Vm;

    #[test]
    fn excel_host_exposes_application_global_and_type_info() {
        let host = ExcelAutomationHost::new();
        let globals = host.known_globals();
        assert!(
            globals
                .iter()
                .any(|global| global.name.eq_ignore_ascii_case("Application"))
        );
        assert!(
            globals
                .iter()
                .any(|global| global.name.eq_ignore_ascii_case("ActiveWorkbook"))
        );
        assert!(
            globals
                .iter()
                .any(|global| global.name.eq_ignore_ascii_case("ActiveSheet"))
        );
        assert!(
            globals
                .iter()
                .any(|global| global.name.eq_ignore_ascii_case("Selection"))
        );
        assert!(
            globals
                .iter()
                .any(|global| global.name.eq_ignore_ascii_case("Range"))
        );
        assert!(
            globals
                .iter()
                .any(|global| global.name.eq_ignore_ascii_case("Cells"))
        );
        assert!(
            host.known_type_infos()
                .iter()
                .any(|info| info.name.eq_ignore_ascii_case("Excel.Application"))
        );
    }

    #[test]
    fn excel_host_runtime_binds_and_executes_application_name() {
        let parsed =
            parse_module("Function Main() As String\nMain = Application.Name\nEnd Function\n");
        let runtime = HostRuntime::with_excel_host();
        let com_types = runtime
            .automation_host
            .known_type_infos()
            .into_iter()
            .map(|info| (normalize_name(&info.name), info))
            .collect();
        let globals = runtime
            .automation_host
            .known_globals()
            .into_iter()
            .map(|info| (normalize_name(&info.name), info))
            .collect();
        let bound = bind_module_with_com_context(&parsed.module, com_types, globals);
        let lowered = lower_module(&bound.module);
        let result = Vm
            .execute_module_in_host(&lowered.module, "Main", runtime.automation_host)
            .unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(crate::runtime::value::Value::String(
                "Microsoft Excel".to_string().into()
            ))
        );
    }

    #[test]
    fn excel_host_runtime_binds_and_executes_active_workbook_and_sheet() {
        let parsed = parse_module(concat!(
            "Function Main() As String\n",
            "Main = Application.ActiveWorkbook.Name & \":\" & ActiveSheet.Name\n",
            "End Function\n",
        ));
        let runtime = HostRuntime::new(std::rc::Rc::new(ExcelAutomationHost::with_workbook(
            WorkbookModel::with_sheet("BookPhase1", WorksheetModel::new("Overview")),
        )));
        let com_types = runtime
            .automation_host
            .known_type_infos()
            .into_iter()
            .map(|info| (normalize_name(&info.name), info))
            .collect();
        let globals = runtime
            .automation_host
            .known_globals()
            .into_iter()
            .map(|info| (normalize_name(&info.name), info))
            .collect();
        let bound = bind_module_with_com_context(&parsed.module, com_types, globals);
        let lowered = lower_module(&bound.module);
        let result = Vm
            .execute_module_in_host(&lowered.module, "Main", runtime.automation_host)
            .unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(crate::runtime::value::Value::String(
                "BookPhase1:Overview".to_string().into()
            ))
        );
    }

    #[test]
    fn excel_host_runtime_reads_and_writes_scalar_cells() {
        let parsed = parse_module(concat!(
            "Function Main() As String\n",
            "Application.Range(\"A1\").Value2 = \"Hello\"\n",
            "Application.Cells(2, 2).Value = 42\n",
            "Main = ActiveSheet.Range(\"A1\").Value2 & \":\" & CStr(ActiveSheet.Cells(2, 2).Value)\n",
            "End Function\n",
        ));
        let runtime = HostRuntime::with_excel_host();
        let com_types = runtime
            .automation_host
            .known_type_infos()
            .into_iter()
            .map(|info| (normalize_name(&info.name), info))
            .collect();
        let globals = runtime
            .automation_host
            .known_globals()
            .into_iter()
            .map(|info| (normalize_name(&info.name), info))
            .collect();
        let bound = bind_module_with_com_context(&parsed.module, com_types, globals);
        let lowered = lower_module(&bound.module);
        let result = Vm
            .execute_module_in_host(&lowered.module, "Main", runtime.automation_host)
            .unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(crate::runtime::value::Value::String(
                "Hello:42".to_string().into()
            ))
        );
    }

    #[test]
    fn excel_host_runtime_supports_bare_range_and_cells_globals() {
        let parsed = parse_module(concat!(
            "Function Main() As String\n",
            "Range(\"A1\").Value2 = \"Hello\"\n",
            "Cells(2, 2).Value2 = 42\n",
            "Main = CStr(Range(\"A1\").Value2) & \":\" & CStr(Cells(2, 2).Value2)\n",
            "End Function\n",
        ));
        let runtime = HostRuntime::with_excel_host();
        let com_types = runtime
            .automation_host
            .known_type_infos()
            .into_iter()
            .map(|info| (normalize_name(&info.name), info))
            .collect();
        let globals = runtime
            .automation_host
            .known_globals()
            .into_iter()
            .map(|info| (normalize_name(&info.name), info))
            .collect();
        let bound = bind_module_with_com_context(&parsed.module, com_types, globals);
        let lowered = lower_module(&bound.module);
        let result = Vm
            .execute_module_in_host(&lowered.module, "Main", runtime.automation_host)
            .unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(crate::runtime::value::Value::String(
                "Hello:42".to_string().into()
            ))
        );
    }

    #[test]
    fn excel_host_runtime_supports_collections_and_selection() {
        let parsed = parse_module(concat!(
            "Function Main() As String\n",
            "Dim app As Excel.Application\n",
            "Set app = CreateObject(\"Excel.Application\")\n",
            "app.Workbooks.Add\n",
            "app.Worksheets.Add\n",
            "app.Worksheets.Item(\"Sheet2\").Range(\"B3\").Select\n",
            "Main = CStr(app.Workbooks.Count) & \":\" & CStr(app.ActiveWorkbook.Worksheets.Count) & \":\" & app.Selection.Address\n",
            "End Function\n",
        ));
        let runtime = HostRuntime::with_excel_host();
        let com_types = runtime
            .automation_host
            .known_type_infos()
            .into_iter()
            .map(|info| (normalize_name(&info.name), info))
            .collect();
        let globals = runtime
            .automation_host
            .known_globals()
            .into_iter()
            .map(|info| (normalize_name(&info.name), info))
            .collect();
        let bound = bind_module_with_com_context(&parsed.module, com_types, globals);
        let lowered = lower_module(&bound.module);
        let result = Vm
            .execute_module_in_host(&lowered.module, "Main", runtime.automation_host)
            .unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(crate::runtime::value::Value::String(
                "2:2:$B$3".to_string().into()
            ))
        );
    }

    #[test]
    fn excel_host_runtime_reports_used_range() {
        let parsed = parse_module(concat!(
            "Function Main() As String\n",
            "ActiveSheet.Cells(2, 1).Value2 = \"TopLeft\"\n",
            "ActiveSheet.Cells(4, 3).Value2 = \"BottomRight\"\n",
            "Main = ActiveSheet.UsedRange.Address\n",
            "End Function\n",
        ));
        let runtime = HostRuntime::with_excel_host();
        let com_types = runtime
            .automation_host
            .known_type_infos()
            .into_iter()
            .map(|info| (normalize_name(&info.name), info))
            .collect();
        let globals = runtime
            .automation_host
            .known_globals()
            .into_iter()
            .map(|info| (normalize_name(&info.name), info))
            .collect();
        let bound = bind_module_with_com_context(&parsed.module, com_types, globals);
        let lowered = lower_module(&bound.module);
        let result = Vm
            .execute_module_in_host(&lowered.module, "Main", runtime.automation_host)
            .unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(crate::runtime::value::Value::String(
                "$A$2:$C$4".to_string().into()
            ))
        );
    }

    #[test]
    fn excel_host_runtime_roundtrips_multicell_value2_arrays() {
        let parsed = parse_module(concat!(
            "Function Main() As String\n",
            "Dim values() As Variant\n",
            "Dim fetched As Variant\n",
            "ReDim values(1 To 2, 1 To 2)\n",
            "values(1, 1) = \"A1\"\n",
            "values(1, 2) = 12\n",
            "values(2, 1) = True\n",
            "values(2, 2) = 4.5\n",
            "ActiveSheet.Range(\"B2:C3\").Value2 = values\n",
            "fetched = ActiveSheet.Range(\"B2:C3\").Value2\n",
            "Main = CStr(LBound(fetched, 1)) & \":\" & CStr(UBound(fetched, 1)) & \":\" & CStr(LBound(fetched, 2)) & \":\" & CStr(UBound(fetched, 2)) & \":\" & CStr(ActiveSheet.Cells(2, 2).Value2) & \":\" & CStr(ActiveSheet.Cells(2, 3).Value2) & \":\" & CStr(ActiveSheet.Cells(3, 2).Value2) & \":\" & CStr(ActiveSheet.Cells(3, 3).Value2)\n",
            "End Function\n",
        ));
        let runtime = HostRuntime::with_excel_host();
        let com_types = runtime
            .automation_host
            .known_type_infos()
            .into_iter()
            .map(|info| (normalize_name(&info.name), info))
            .collect();
        let globals = runtime
            .automation_host
            .known_globals()
            .into_iter()
            .map(|info| (normalize_name(&info.name), info))
            .collect();
        let bound = bind_module_with_com_context(&parsed.module, com_types, globals);
        let lowered = lower_module(&bound.module);
        let result = Vm
            .execute_module_in_host(&lowered.module, "Main", runtime.automation_host)
            .unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(crate::runtime::value::Value::String(
                "1:2:1:2:A1:12:True:4.5".to_string().into()
            ))
        );
    }

    #[test]
    fn excel_host_runtime_allows_smaller_arrays_into_larger_ranges() {
        let parsed = parse_module(concat!(
            "Function Main() As String\n",
            "Dim values() As Variant\n",
            "ReDim values(1 To 3, 1 To 3)\n",
            "values(1, 1) = \"D\"\n",
            "values(1, 2) = \"040\"\n",
            "values(1, 3) = \"040-1425\"\n",
            "values(2, 1) = \"D\"\n",
            "values(2, 2) = \"029\"\n",
            "values(2, 3) = \"029-0055\"\n",
            "values(3, 1) = \"A\"\n",
            "values(3, 2) = \"100\"\n",
            "values(3, 3) = \"100-1351\"\n",
            "Range(\"A3:C6\").Value2 = values\n",
            "Main = CStr(Cells(3, 1).Value2) & \":\" & CStr(Cells(5, 3).Value2) & \":\" & CStr(Cells(6, 1).Value2)\n",
            "End Function\n",
        ));
        let runtime = HostRuntime::with_excel_host();
        let com_types = runtime
            .automation_host
            .known_type_infos()
            .into_iter()
            .map(|info| (normalize_name(&info.name), info))
            .collect();
        let globals = runtime
            .automation_host
            .known_globals()
            .into_iter()
            .map(|info| (normalize_name(&info.name), info))
            .collect();
        let bound = bind_module_with_com_context(&parsed.module, com_types, globals);
        let lowered = lower_module(&bound.module);
        let result = Vm
            .execute_module_in_host(&lowered.module, "Main", runtime.automation_host)
            .unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(crate::runtime::value::Value::String(
                "D:100-1351:".to_string().into()
            ))
        );
    }

    #[test]
    fn excel_host_runtime_supports_default_collection_members_and_optional_range_args() {
        let parsed = parse_module(concat!(
            "Function Main() As String\n",
            "Dim app As Excel.Application\n",
            "Set app = CreateObject(\"Excel.Application\")\n",
            "app.Workbooks.Add\n",
            "app.Worksheets.Add\n",
            "app.Worksheets(\"Sheet2\").Range(\"B3\").Value2 = \"X\"\n",
            "Main = app.Workbooks(2).Worksheets(2).Range(\"B3\").Offset().Resize().Address & \":\" & CStr(app.Workbooks(2).Worksheets(\"Sheet2\").Range(\"B3\").Value2)\n",
            "End Function\n",
        ));
        let runtime = HostRuntime::with_excel_host();
        let com_types = runtime
            .automation_host
            .known_type_infos()
            .into_iter()
            .map(|info| (normalize_name(&info.name), info))
            .collect();
        let globals = runtime
            .automation_host
            .known_globals()
            .into_iter()
            .map(|info| (normalize_name(&info.name), info))
            .collect();
        let bound = bind_module_with_com_context(&parsed.module, com_types, globals);
        let lowered = lower_module(&bound.module);
        let result = Vm
            .execute_module_in_host(&lowered.module, "Main", runtime.automation_host)
            .unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(crate::runtime::value::Value::String(
                "$B$3:X".to_string().into()
            ))
        );
    }

    #[test]
    fn explicit_excel_runtime_helpers_compile_and_run_path_inputs() {
        let root = temp_excel_dir("excel_runtime_helpers");
        fs::write(
            root.join("main.bas"),
            concat!(
                "Function Main() As String\n",
                "Application.Range(\"A1\").Value2 = \"ok\"\n",
                "Main = Application.Range(\"A1\").Value2\n",
                "End Function\n",
            ),
        )
        .unwrap();

        let compiled = compile_input_path_in_excel_runtime(
            &root.join("main.bas"),
            &ConditionalCompileOptions::default(),
        )
        .unwrap();
        assert!(
            compiled.diagnostics.is_empty(),
            "{:#?}",
            compiled.diagnostics
        );

        let result = run_input_path_in_excel_runtime(
            &root.join("main.bas"),
            &ConditionalCompileOptions::default(),
        )
        .unwrap();
        assert_eq!(
            result.return_value,
            Some(crate::runtime::value::Value::String(
                "ok".to_string().into()
            ))
        );

        let session = HostSession::compile_in_excel_runtime(
            &root.join("main.bas"),
            &ConditionalCompileOptions::default(),
        )
        .unwrap();
        assert_eq!(
            session.run().unwrap().return_value,
            Some(crate::runtime::value::Value::String(
                "ok".to_string().into()
            ))
        );

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn default_runtime_does_not_implicitly_enable_excel_host() {
        let root = temp_excel_dir("default_runtime_without_excel");
        fs::write(
            root.join("main.bas"),
            "Function Main() As String\nMain = Application.Name\nEnd Function\n",
        )
        .unwrap();

        assert!(
            crate::host::run_input_path(&root.join("main.bas"))
                .unwrap_err()
                .to_string()
                .contains("runtime error"),
            "default runtime should not provide the Excel Application object"
        );

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn excel_host_routes_workbook_before_close_event() {
        let parsed = parse_module(concat!(
            "Dim WithEvents book As Excel.Workbook\n",
            "Dim observed As String\n",
            "Private Sub book_BeforeClose()\n",
            "observed = \"closing\"\n",
            "End Sub\n",
            "Function Main() As String\n",
            "Set book = Application.ActiveWorkbook\n",
            "book.Close\n",
            "Main = observed\n",
            "End Function\n",
        ));
        let runtime = HostRuntime::with_excel_host();
        let com_types = runtime
            .automation_host
            .known_type_infos()
            .into_iter()
            .map(|info| (normalize_name(&info.name), info))
            .collect();
        let globals = runtime
            .automation_host
            .known_globals()
            .into_iter()
            .map(|info| (normalize_name(&info.name), info))
            .collect();
        let bound = bind_module_with_com_context(&parsed.module, com_types, globals);
        let lowered = lower_module(&bound.module);
        let result = Vm
            .execute_module_in_host(&lowered.module, "Main", runtime.automation_host)
            .unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(crate::runtime::value::Value::String(
                "closing".to_string().into()
            ))
        );
    }

    #[test]
    fn excel_host_routes_worksheet_change_and_selection_events() {
        let parsed = parse_module(concat!(
            "Dim WithEvents sheet As Excel.Worksheet\n",
            "Dim observed As String\n",
            "Private Sub sheet_Change(ByVal target As Object)\n",
            "observed = target.Address\n",
            "End Sub\n",
            "Private Sub sheet_SelectionChange(ByVal target As Object)\n",
            "observed = observed & \":\" & target.Address\n",
            "End Sub\n",
            "Function Main() As String\n",
            "Set sheet = Application.ActiveSheet\n",
            "sheet.Range(\"B2\").Value2 = \"X\"\n",
            "sheet.Range(\"C3\").Select\n",
            "Main = observed\n",
            "End Function\n",
        ));
        let runtime = HostRuntime::with_excel_host();
        let com_types = runtime
            .automation_host
            .known_type_infos()
            .into_iter()
            .map(|info| (normalize_name(&info.name), info))
            .collect();
        let globals = runtime
            .automation_host
            .known_globals()
            .into_iter()
            .map(|info| (normalize_name(&info.name), info))
            .collect();
        let bound = bind_module_with_com_context(&parsed.module, com_types, globals);
        let lowered = lower_module(&bound.module);
        let result = Vm
            .execute_module_in_host(&lowered.module, "Main", runtime.automation_host)
            .unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(crate::runtime::value::Value::String(
                "$B$2:$C$3".to_string().into()
            ))
        );
    }

    #[test]
    fn excel_host_runtime_opens_xlsx_workbook_from_disk() {
        let root = temp_excel_dir("excel_open_xlsx");
        let path = root.join("opened.xlsx");
        let mut workbook = WorkbookModel::with_sheet("opened.xlsx", WorksheetModel::new("Data"));
        workbook.worksheets.get_mut(0).unwrap().set_cell(
            1,
            1,
            CellValue::String("Hello".to_string()),
        );
        workbook
            .worksheets
            .get_mut(0)
            .unwrap()
            .set_cell(2, 2, CellValue::Number(42.0));
        save_workbook_to_path(&workbook, &path, None).unwrap();

        let parsed = parse_module(&format!(
            concat!(
                "Function Main() As String\n",
                "Dim app As Excel.Application\n",
                "Dim wb As Excel.Workbook\n",
                "Set app = CreateObject(\"Excel.Application\")\n",
                "Set wb = app.Workbooks.Open(\"{}\")\n",
                "Main = wb.Worksheets(1).Range(\"A1\").Value2 & \":\" & CStr(wb.Worksheets(1).Cells(2, 2).Value2)\n",
                "End Function\n"
            ),
            vb_path(&path)
        ));
        let runtime = HostRuntime::with_excel_host();
        let com_types = runtime
            .automation_host
            .known_type_infos()
            .into_iter()
            .map(|info| (normalize_name(&info.name), info))
            .collect();
        let globals = runtime
            .automation_host
            .known_globals()
            .into_iter()
            .map(|info| (normalize_name(&info.name), info))
            .collect();
        let bound = bind_module_with_com_context(&parsed.module, com_types, globals);
        let lowered = lower_module(&bound.module);
        let result = Vm
            .execute_module_in_host(&lowered.module, "Main", runtime.automation_host)
            .unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(crate::runtime::value::Value::String(
                "Hello:42".to_string().into()
            ))
        );

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn excel_host_runtime_saves_xlsx_workbook_to_disk() {
        let root = temp_excel_dir("excel_save_xlsx");
        let path = root.join("saved.xlsx");
        let parsed = parse_module(&format!(
            concat!(
                "Function Main() As String\n",
                "Application.Range(\"A1\").Value2 = \"Saved\"\n",
                "Application.Cells(2, 2).Value2 = True\n",
                "Application.ActiveWorkbook.SaveAs \"{}\"\n",
                "Main = Application.ActiveWorkbook.Path\n",
                "End Function\n"
            ),
            vb_path(&path)
        ));
        let runtime = HostRuntime::with_excel_host();
        let com_types = runtime
            .automation_host
            .known_type_infos()
            .into_iter()
            .map(|info| (normalize_name(&info.name), info))
            .collect();
        let globals = runtime
            .automation_host
            .known_globals()
            .into_iter()
            .map(|info| (normalize_name(&info.name), info))
            .collect();
        let bound = bind_module_with_com_context(&parsed.module, com_types, globals);
        let lowered = lower_module(&bound.module);
        let result = Vm
            .execute_module_in_host(&lowered.module, "Main", runtime.automation_host)
            .unwrap();

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        assert_eq!(
            result,
            Some(crate::runtime::value::Value::String(vb_path(&path).into()))
        );

        let loaded = load_workbook_from_path(&path).unwrap();
        assert_eq!(
            loaded.worksheets.get(0).unwrap().cell(1, 1),
            CellValue::String("Saved".to_string())
        );
        assert_eq!(
            loaded.worksheets.get(0).unwrap().cell(2, 2),
            CellValue::Boolean(true)
        );

        let _ = fs::remove_dir_all(root);
    }

    fn temp_excel_dir(label: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let mut dir = std::env::temp_dir();
        dir.push(format!(
            "vba_excel_{label}_{}_{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn vb_path(path: &Path) -> String {
        path.to_string_lossy().replace('\\', "/")
    }
}
