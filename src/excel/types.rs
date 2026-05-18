use crate::frontend::ast::{ParamMode, ProcedureKind};
use crate::semantic::symbols::{
    AutomationGlobalInfo, ComMemberInfo, ComTypeInfo, ConstantValueSymbol, ParameterSymbol,
};
use crate::semantic::types::TypeSymbol;

pub fn excel_type_infos() -> Vec<ComTypeInfo> {
    vec![
        ComTypeInfo {
            name: "Excel.Application".to_string(),
            members: vec![
                property_get("Name", TypeSymbol::String, None, false),
                property_get("Visible", TypeSymbol::Boolean, None, false),
                property_let("Visible", vec![param("rhs", TypeSymbol::Boolean)], false),
                property_get(
                    "ActiveWorkbook",
                    TypeSymbol::Object,
                    Some("Excel.Workbook"),
                    false,
                ),
                property_get(
                    "ActiveSheet",
                    TypeSymbol::Object,
                    Some("Excel.Worksheet"),
                    false,
                ),
                property_get("Selection", TypeSymbol::Object, Some("Excel.Range"), false),
                property_get(
                    "Workbooks",
                    TypeSymbol::Object,
                    Some("Excel.Workbooks"),
                    false,
                ),
                property_get(
                    "Worksheets",
                    TypeSymbol::Object,
                    Some("Excel.Worksheets"),
                    false,
                ),
                function(
                    "Range",
                    vec![param("address", TypeSymbol::String)],
                    TypeSymbol::Object,
                    Some("Excel.Range"),
                    false,
                ),
                function(
                    "Cells",
                    vec![
                        param("row", TypeSymbol::Long),
                        param("column", TypeSymbol::Long),
                    ],
                    TypeSymbol::Object,
                    Some("Excel.Range"),
                    false,
                ),
                function("Run", vec![param("macro", TypeSymbol::Variant)], TypeSymbol::Variant, None, false),
                sub("Quit", Vec::new()),
            ],
        },
        ComTypeInfo {
            name: "Excel.Workbooks".to_string(),
            members: vec![
                property_get("Count", TypeSymbol::Long, None, false),
                property_get("Item", TypeSymbol::Object, Some("Excel.Workbook"), true)
                    .with_params(vec![param("index", TypeSymbol::Variant)]),
                function(
                    "Add",
                    Vec::new(),
                    TypeSymbol::Object,
                    Some("Excel.Workbook"),
                    false,
                ),
                function(
                    "Open",
                    vec![param("path", TypeSymbol::String)],
                    TypeSymbol::Object,
                    Some("Excel.Workbook"),
                    false,
                ),
            ],
        },
        ComTypeInfo {
            name: "Excel.Workbook".to_string(),
            members: vec![
                property_get("Name", TypeSymbol::String, None, false),
                property_get("Path", TypeSymbol::String, None, false),
                property_get("Saved", TypeSymbol::Boolean, None, false),
                property_get(
                    "Worksheets",
                    TypeSymbol::Object,
                    Some("Excel.Worksheets"),
                    false,
                ),
                property_get(
                    "ActiveSheet",
                    TypeSymbol::Object,
                    Some("Excel.Worksheet"),
                    false,
                ),
                sub("Close", Vec::new()),
                sub("Save", Vec::new()),
                sub("SaveAs", vec![param("path", TypeSymbol::String)]),
            ],
        },
        ComTypeInfo {
            name: "Excel.Worksheets".to_string(),
            members: vec![
                property_get("Count", TypeSymbol::Long, None, false),
                property_get("Item", TypeSymbol::Object, Some("Excel.Worksheet"), true)
                    .with_params(vec![param("index", TypeSymbol::Variant)]),
                function(
                    "Add",
                    Vec::new(),
                    TypeSymbol::Object,
                    Some("Excel.Worksheet"),
                    false,
                ),
            ],
        },
        ComTypeInfo {
            name: "Excel.Worksheet".to_string(),
            members: vec![
                property_get("Name", TypeSymbol::String, None, false),
                property_get("Index", TypeSymbol::Long, None, false),
                property_get("UsedRange", TypeSymbol::Object, Some("Excel.Range"), false),
                function(
                    "Range",
                    vec![param("address", TypeSymbol::String)],
                    TypeSymbol::Object,
                    Some("Excel.Range"),
                    false,
                ),
                function(
                    "Cells",
                    vec![
                        param("row", TypeSymbol::Long),
                        param("column", TypeSymbol::Long),
                    ],
                    TypeSymbol::Object,
                    Some("Excel.Range"),
                    false,
                ),
            ],
        },
        ComTypeInfo {
            name: "Excel.Range".to_string(),
            members: vec![
                property_get("Value", TypeSymbol::Variant, None, true),
                property_let("Value", vec![param("rhs", TypeSymbol::Variant)], true),
                property_get("Value2", TypeSymbol::Variant, None, false),
                property_let("Value2", vec![param("rhs", TypeSymbol::Variant)], false),
                property_get("Row", TypeSymbol::Long, None, false),
                property_get("Column", TypeSymbol::Long, None, false),
                property_get("Count", TypeSymbol::Long, None, false),
                property_get("Address", TypeSymbol::String, None, false),
                property_get("Rows", TypeSymbol::Long, None, false),
                property_get("Columns", TypeSymbol::Long, None, false),
                property_get("Item", TypeSymbol::Object, Some("Excel.Range"), true).with_params(
                    vec![
                        param("row", TypeSymbol::Long),
                        optional_param("column", TypeSymbol::Long, ConstantValueSymbol::Integer(0)),
                    ],
                ),
                function(
                    "Offset",
                    vec![
                        optional_param(
                            "rowOffset",
                            TypeSymbol::Long,
                            ConstantValueSymbol::Integer(0),
                        ),
                        optional_param(
                            "columnOffset",
                            TypeSymbol::Long,
                            ConstantValueSymbol::Integer(0),
                        ),
                    ],
                    TypeSymbol::Object,
                    Some("Excel.Range"),
                    false,
                ),
                function(
                    "Resize",
                    vec![
                        optional_param(
                            "rowSize",
                            TypeSymbol::Long,
                            ConstantValueSymbol::Integer(0),
                        ),
                        optional_param(
                            "columnSize",
                            TypeSymbol::Long,
                            ConstantValueSymbol::Integer(0),
                        ),
                    ],
                    TypeSymbol::Object,
                    Some("Excel.Range"),
                    false,
                ),
                sub("Select", Vec::new()),
            ],
        },
    ]
}

pub fn excel_global_infos(
    has_active_workbook: bool,
    has_active_sheet: bool,
    has_selection: bool,
) -> Vec<AutomationGlobalInfo> {
    let mut globals = vec![
        AutomationGlobalInfo {
            name: "Application".to_string(),
            object_class: "Excel.Application".to_string(),
        },
        AutomationGlobalInfo {
            name: "Range".to_string(),
            object_class: "Excel.Application".to_string(),
        },
        AutomationGlobalInfo {
            name: "Cells".to_string(),
            object_class: "Excel.Application".to_string(),
        },
    ];
    if has_active_workbook {
        globals.push(AutomationGlobalInfo {
            name: "ActiveWorkbook".to_string(),
            object_class: "Excel.Workbook".to_string(),
        });
    }
    if has_active_sheet {
        globals.push(AutomationGlobalInfo {
            name: "ActiveSheet".to_string(),
            object_class: "Excel.Worksheet".to_string(),
        });
    }
    if has_selection {
        globals.push(AutomationGlobalInfo {
            name: "Selection".to_string(),
            object_class: "Excel.Range".to_string(),
        });
    }
    globals
}

trait MemberBuilder {
    fn with_params(self, params: Vec<ParameterSymbol>) -> Self;
}

impl MemberBuilder for ComMemberInfo {
    fn with_params(mut self, params: Vec<ParameterSymbol>) -> Self {
        self.params = params;
        self
    }
}

fn property_get(
    name: &str,
    return_type: TypeSymbol,
    return_object_class: Option<&str>,
    is_default: bool,
) -> ComMemberInfo {
    ComMemberInfo {
        name: name.to_string(),
        dispatch_name: name.to_string(),
        kind: ProcedureKind::PropertyGet,
        params: Vec::new(),
        return_type,
        return_object_class: return_object_class.map(str::to_string),
        is_default,
    }
}

fn property_let(name: &str, params: Vec<ParameterSymbol>, is_default: bool) -> ComMemberInfo {
    ComMemberInfo {
        name: name.to_string(),
        dispatch_name: name.to_string(),
        kind: ProcedureKind::PropertyLet,
        params,
        return_type: TypeSymbol::Void,
        return_object_class: None,
        is_default,
    }
}

fn function(
    name: &str,
    params: Vec<ParameterSymbol>,
    return_type: TypeSymbol,
    return_object_class: Option<&str>,
    is_default: bool,
) -> ComMemberInfo {
    ComMemberInfo {
        name: name.to_string(),
        dispatch_name: name.to_string(),
        kind: ProcedureKind::Function,
        params,
        return_type,
        return_object_class: return_object_class.map(str::to_string),
        is_default,
    }
}

fn sub(name: &str, params: Vec<ParameterSymbol>) -> ComMemberInfo {
    ComMemberInfo {
        name: name.to_string(),
        dispatch_name: name.to_string(),
        kind: ProcedureKind::Sub,
        params,
        return_type: TypeSymbol::Void,
        return_object_class: None,
        is_default: false,
    }
}

fn param(name: &str, ty: TypeSymbol) -> ParameterSymbol {
    ParameterSymbol {
        name: name.to_string(),
        ty,
        mode: ParamMode::ByVal,
        is_optional: false,
        is_param_array: false,
        default_value: None,
        array_element_type: None,
        object_class: None,
        fixed_string_len: None,
    }
}

fn optional_param(
    name: &str,
    ty: TypeSymbol,
    default_value: ConstantValueSymbol,
) -> ParameterSymbol {
    ParameterSymbol {
        name: name.to_string(),
        ty,
        mode: ParamMode::ByVal,
        is_optional: true,
        is_param_array: false,
        default_value: Some(default_value),
        array_element_type: None,
        object_class: None,
        fixed_string_len: None,
    }
}

#[cfg(test)]
mod tests {
    use crate::excel::types::excel_type_infos;

    #[test]
    fn curated_excel_metadata_covers_current_runtime_surface() {
        let infos = excel_type_infos();
        let member_count = infos.iter().map(|info| info.members.len()).sum::<usize>();
        assert!(
            (40..=60).contains(&member_count),
            "expected curated Excel metadata size, got {member_count}"
        );

        let workbooks = infos
            .iter()
            .find(|info| info.name == "Excel.Workbooks")
            .expect("missing Excel.Workbooks");
        assert!(
            workbooks
                .members
                .iter()
                .any(|member| member.name == "Item" && member.is_default),
            "Excel.Workbooks should expose Item as the default member"
        );

        let worksheets = infos
            .iter()
            .find(|info| info.name == "Excel.Worksheets")
            .expect("missing Excel.Worksheets");
        assert!(
            worksheets
                .members
                .iter()
                .any(|member| member.name == "Item" && member.is_default),
            "Excel.Worksheets should expose Item as the default member"
        );

        let range = infos
            .iter()
            .find(|info| info.name == "Excel.Range")
            .expect("missing Excel.Range");
        assert!(
            range
                .members
                .iter()
                .any(|member| member.name == "Value" && member.is_default),
            "Excel.Range should expose Value as the default member"
        );

        let application = infos
            .iter()
            .find(|info| info.name == "Excel.Application")
            .expect("missing Excel.Application");
        let workbooks_member = application
            .members
            .iter()
            .find(|member| member.name == "Workbooks")
            .expect("missing Application.Workbooks");
        assert_eq!(
            workbooks_member.return_object_class.as_deref(),
            Some("Excel.Workbooks")
        );

        let worksheet = infos
            .iter()
            .find(|info| info.name == "Excel.Worksheet")
            .expect("missing Excel.Worksheet");
        let range_member = worksheet
            .members
            .iter()
            .find(|member| member.name == "Range")
            .expect("missing Worksheet.Range");
        assert_eq!(
            range_member.return_object_class.as_deref(),
            Some("Excel.Range")
        );
    }
}
