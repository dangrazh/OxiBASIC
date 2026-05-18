use std::collections::HashMap;

use crate::frontend::ast::{AccessModifier, ParamMode, ProcedureKind, VarStorage};
use crate::semantic::scope::normalize_name;
use crate::semantic::types::TypeSymbol;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Intrinsic {
    DebugPrint,
    Format,
    FormatCurrency,
    FormatDateTime,
    FormatNumber,
    FormatPercent,
    Asc,
    AscB,
    AscW,
    Atn,
    Len,
    LenB,
    Left,
    LeftB,
    Right,
    RightB,
    InStrB,
    MidB,
    LTrim,
    RTrim,
    Trim,
    LCase,
    UCase,
    Space,
    StringFn,
    Chr,
    ChrB,
    ChrW,
    Hex,
    Oct,
    InStr,
    InStrRev,
    Replace,
    Split,
    Join,
    Str,
    StrComp,
    StrConv,
    StrReverse,
    CollectionAdd,
    CollectionCount,
    CollectionItem,
    CollectionRemove,
    Filter,
    Mid,
    CBool,
    CByte,
    CCur,
    CDate,
    CDec,
    CInt,
    CStr,
    CSng,
    CDbl,
    CVar,
    CVErr,
    Val,
    CLng,
    Abs,
    Cos,
    Exp,
    Fix,
    Int,
    LBound,
    Log,
    Rnd,
    Sgn,
    Sin,
    Sqr,
    Tan,
    UBound,
    Array,
    IsArray,
    IsDate,
    IsEmpty,
    IsError,
    IsMissing,
    IsNull,
    IsNumeric,
    IsObject,
    TypeName,
    VarType,
    Close,
    Kill,
    Command,
    Date,
    DateAdd,
    DateDiff,
    DatePart,
    DateSerial,
    DateValue,
    CreateObject,
    Day,
    DoEvents,
    DDB,
    Environ,
    EOF,
    FileAttr,
    FileDateTime,
    FileLen,
    FreeFile,
    FV,
    Get,
    GetObject,
    GetAttr,
    Hour,
    Choose,
    IIf,
    Input,
    InputB,
    InputBox,
    IPmt,
    IRR,
    LineInput,
    Loc,
    LOF,
    Minute,
    MIRR,
    Month,
    MonthName,
    MsgBox,
    Now,
    NPer,
    NPV,
    Open,
    Pmt,
    PPmt,
    Print,
    Put,
    PV,
    QBColor,
    Rate,
    Reset,
    RGB,
    Second,
    Seek,
    SetAttr,
    Shell,
    SLN,
    Switch,
    SYD,
    Time,
    Timer,
    TimeSerial,
    TimeValue,
    VarPtr,
    StrPtr,
    ObjPtr,
    Weekday,
    WeekdayName,
    Write,
    Year,
    ErrNumber,
    ErrDescription,
    ErrClear,
    ErrRaise,
    Dir,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleSymbol {
    pub name: String,
    pub option_explicit: bool,
    pub procedures: Vec<ProcedureSymbol>,
    pub classes: Vec<ClassSymbol>,
    pub consts: Vec<ConstantSymbol>,
    pub enums: Vec<EnumSymbol>,
    pub user_types: Vec<UserTypeSymbol>,
    pub variables: Vec<ModuleVariableSymbol>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConstantSymbol {
    pub name: String,
    pub ty: TypeSymbol,
    pub value: ConstantValueSymbol,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BuiltinConstantFamily {
    Constants,
    ColorConstants,
    SystemColorConstants,
    KeyCodeConstants,
    VbCompareMethod,
    VbDateTimeFormat,
    VbDayOfWeek,
    VbFileAttribute,
    VbMsgBoxStyle,
    VbMsgBoxResult,
    VbStrConv,
    VbTriState,
    VbVarType,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltinConstantSymbol {
    pub family: BuiltinConstantFamily,
    pub symbol: ConstantSymbol,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnumSymbol {
    pub name: String,
    pub members: Vec<EnumMemberSymbol>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnumMemberSymbol {
    pub name: String,
    pub value: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConstantValueSymbol {
    Integer(i64),
    Double(String),
    String(String),
    Boolean(bool),
    Empty,
    Null,
    Nothing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserTypeSymbol {
    pub name: String,
    pub fields: Vec<UserFieldSymbol>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserFieldSymbol {
    pub name: String,
    pub ty: TypeSymbol,
    pub array_element_type: Option<TypeSymbol>,
    pub object_class: Option<String>,
    pub fixed_string_len: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassSymbol {
    pub name: String,
    pub implements: Vec<String>,
    pub events: Vec<EventSymbol>,
    pub fields: Vec<FieldSymbol>,
    pub members: Vec<ProcedureSymbol>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComTypeInfo {
    pub name: String,
    pub members: Vec<ComMemberInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComMemberInfo {
    pub name: String,
    pub dispatch_name: String,
    pub kind: ProcedureKind,
    pub params: Vec<ParameterSymbol>,
    pub return_type: TypeSymbol,
    pub return_object_class: Option<String>,
    pub is_default: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutomationGlobalInfo {
    pub name: String,
    pub object_class: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventSymbol {
    pub name: String,
    pub params: Vec<ParameterSymbol>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldSymbol {
    pub name: String,
    pub with_events: bool,
    pub ty: TypeSymbol,
    pub array_element_type: Option<TypeSymbol>,
    pub object_class: Option<String>,
    pub fixed_string_len: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcedureSymbol {
    pub access: Option<AccessModifier>,
    pub is_static: bool,
    pub name: String,
    pub kind: ProcedureKind,
    pub params: Vec<ParameterSymbol>,
    pub return_type: TypeSymbol,
    pub return_object_class: Option<String>,
    pub owner_class: Option<String>,
    pub external: Option<ExternalProcedureSymbol>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalProcedureSymbol {
    pub lib_name: String,
    pub entry_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParameterSymbol {
    pub name: String,
    pub ty: TypeSymbol,
    pub mode: ParamMode,
    pub is_optional: bool,
    pub is_param_array: bool,
    pub default_value: Option<ConstantValueSymbol>,
    pub array_element_type: Option<TypeSymbol>,
    pub object_class: Option<String>,
    pub fixed_string_len: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalSymbol {
    pub name: String,
    pub ty: TypeSymbol,
    pub is_implicit: bool,
    pub storage: VarStorage,
    pub array_element_type: Option<TypeSymbol>,
    pub object_class: Option<String>,
    pub fixed_string_len: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleVariableSymbol {
    pub access: Option<AccessModifier>,
    pub name: String,
    pub with_events: bool,
    pub ty: TypeSymbol,
    pub array_element_type: Option<TypeSymbol>,
    pub object_class: Option<String>,
    pub fixed_string_len: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaticLocalSymbol {
    pub name: String,
    pub ty: TypeSymbol,
    pub array_element_type: Option<TypeSymbol>,
    pub object_class: Option<String>,
    pub fixed_string_len: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunctionReturnSymbol {
    pub name: String,
    pub ty: TypeSymbol,
    pub object_class: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VariableSymbol {
    Parameter(ParameterSymbol),
    Local(LocalSymbol),
    StaticLocal(StaticLocalSymbol),
    ModuleVariable(ModuleVariableSymbol),
    Field(FieldSymbol),
    FunctionReturn(FunctionReturnSymbol),
}

impl VariableSymbol {
    pub fn name(&self) -> &str {
        match self {
            Self::Parameter(symbol) => &symbol.name,
            Self::Local(symbol) => &symbol.name,
            Self::StaticLocal(symbol) => &symbol.name,
            Self::ModuleVariable(symbol) => &symbol.name,
            Self::Field(symbol) => &symbol.name,
            Self::FunctionReturn(symbol) => &symbol.name,
        }
    }

    pub fn ty(&self) -> TypeSymbol {
        match self {
            Self::Parameter(symbol) => symbol.ty,
            Self::Local(symbol) => symbol.ty,
            Self::StaticLocal(symbol) => symbol.ty,
            Self::ModuleVariable(symbol) => symbol.ty,
            Self::Field(symbol) => symbol.ty,
            Self::FunctionReturn(symbol) => symbol.ty,
        }
    }

    pub fn array_element_type(&self) -> Option<TypeSymbol> {
        match self {
            Self::Parameter(symbol) => symbol.array_element_type,
            Self::Local(symbol) => symbol.array_element_type,
            Self::StaticLocal(symbol) => symbol.array_element_type,
            Self::ModuleVariable(symbol) => symbol.array_element_type,
            Self::Field(symbol) => symbol.array_element_type,
            Self::FunctionReturn(_) => None,
        }
    }

    pub fn object_class(&self) -> Option<&str> {
        match self {
            Self::Parameter(symbol) => symbol.object_class.as_deref(),
            Self::Local(symbol) => symbol.object_class.as_deref(),
            Self::StaticLocal(symbol) => symbol.object_class.as_deref(),
            Self::ModuleVariable(symbol) => symbol.object_class.as_deref(),
            Self::Field(symbol) => symbol.object_class.as_deref(),
            Self::FunctionReturn(symbol) => symbol.object_class.as_deref(),
        }
    }

    pub fn fixed_string_len(&self) -> Option<usize> {
        match self {
            Self::Parameter(symbol) => symbol.fixed_string_len,
            Self::Local(symbol) => symbol.fixed_string_len,
            Self::StaticLocal(symbol) => symbol.fixed_string_len,
            Self::ModuleVariable(symbol) => symbol.fixed_string_len,
            Self::Field(symbol) => symbol.fixed_string_len,
            Self::FunctionReturn(_) => None,
        }
    }

    pub fn is_array(&self) -> bool {
        self.array_element_type().is_some()
    }

    pub fn with_events(&self) -> bool {
        match self {
            Self::ModuleVariable(symbol) => symbol.with_events,
            Self::Field(symbol) => symbol.with_events,
            _ => false,
        }
    }
}

pub fn builtin_constant_symbols() -> HashMap<String, ConstantSymbol> {
    builtin_constant_definitions()
        .into_iter()
        .map(|constant| (normalize_name(&constant.symbol.name), constant.symbol))
        .collect()
}

pub fn builtin_constant_definitions() -> Vec<BuiltinConstantSymbol> {
    let mut symbols = Vec::new();

    for (name, value) in [
        ("vbCr", "\r"),
        ("vbLf", "\n"),
        ("vbCrLf", "\r\n"),
        ("vbNewLine", "\r\n"),
        ("vbTab", "\t"),
        ("vbBack", "\u{8}"),
        ("vbFormFeed", "\u{c}"),
        ("vbNullChar", "\0"),
        ("vbNullString", ""),
    ] {
        push_builtin_string(&mut symbols, BuiltinConstantFamily::Constants, name, value);
    }

    push_builtin_int(
        &mut symbols,
        BuiltinConstantFamily::Constants,
        "vbObjectError",
        TypeSymbol::Long,
        -2147221504,
    );

    for (name, value) in [
        ("vbBlack", 0),
        ("vbRed", 255),
        ("vbGreen", 65280),
        ("vbYellow", 65535),
        ("vbBlue", 16711680),
        ("vbMagenta", 16711935),
        ("vbCyan", 16776960),
        ("vbWhite", 16777215),
    ] {
        push_builtin_int(
            &mut symbols,
            BuiltinConstantFamily::ColorConstants,
            name,
            TypeSymbol::Long,
            value,
        );
    }

    for (name, value) in [
        ("vbScrollBars", -2147483648i64),
        ("vbDesktop", -2147483647),
        ("vbActiveTitleBar", -2147483646),
        ("vbInactiveTitleBar", -2147483645),
        ("vbMenuBar", -2147483644),
        ("vbWindowBackground", -2147483643),
        ("vbWindowFrame", -2147483642),
        ("vbMenuText", -2147483641),
        ("vbWindowText", -2147483640),
        ("vbTitleBarText", -2147483639),
        ("vbActiveBorder", -2147483638),
        ("vbInactiveBorder", -2147483637),
        ("vbApplicationWorkspace", -2147483636),
        ("vbHighlight", -2147483635),
        ("vbHighlightText", -2147483634),
        ("vbButtonFace", -2147483633),
        ("vbButtonShadow", -2147483632),
        ("vbGrayText", -2147483631),
        ("vbButtonText", -2147483630),
        ("vbInactiveCaptionText", -2147483629),
        ("vb3DHighlight", -2147483628),
        ("vb3DDKShadow", -2147483627),
        ("vb3DLight", -2147483626),
        ("vbInfoText", -2147483625),
        ("vbInfoBackground", -2147483624),
    ] {
        push_builtin_int(
            &mut symbols,
            BuiltinConstantFamily::SystemColorConstants,
            name,
            TypeSymbol::Long,
            value,
        );
    }

    for (name, value) in [
        ("vbKeyBack", 8),
        ("vbKeyTab", 9),
        ("vbKeyReturn", 13),
        ("vbKeyShift", 16),
        ("vbKeyControl", 17),
        ("vbKeyMenu", 18),
        ("vbKeyPause", 19),
        ("vbKeyCapital", 20),
        ("vbKeyEscape", 27),
        ("vbKeySpace", 32),
        ("vbKeyPageUp", 33),
        ("vbKeyPageDown", 34),
        ("vbKeyEnd", 35),
        ("vbKeyHome", 36),
        ("vbKeyLeft", 37),
        ("vbKeyUp", 38),
        ("vbKeyRight", 39),
        ("vbKeyDown", 40),
        ("vbKeyInsert", 45),
        ("vbKeyDelete", 46),
        ("vbKey0", 48),
        ("vbKey9", 57),
        ("vbKeyA", 65),
        ("vbKeyZ", 90),
        ("vbKeyF1", 112),
        ("vbKeyF12", 123),
    ] {
        push_builtin_int(
            &mut symbols,
            BuiltinConstantFamily::KeyCodeConstants,
            name,
            TypeSymbol::Long,
            value,
        );
    }

    for (name, value) in [
        ("vbBinaryCompare", 0),
        ("vbTextCompare", 1),
        ("vbDatabaseCompare", 2),
    ] {
        push_builtin_int(
            &mut symbols,
            BuiltinConstantFamily::VbCompareMethod,
            name,
            TypeSymbol::Long,
            value,
        );
    }

    for (name, value) in [
        ("vbGeneralDate", 0),
        ("vbLongDate", 1),
        ("vbShortDate", 2),
        ("vbLongTime", 3),
        ("vbShortTime", 4),
    ] {
        push_builtin_int(
            &mut symbols,
            BuiltinConstantFamily::VbDateTimeFormat,
            name,
            TypeSymbol::Long,
            value,
        );
    }

    for (name, value) in [
        ("vbUseSystemDayOfWeek", 0),
        ("vbSunday", 1),
        ("vbMonday", 2),
        ("vbTuesday", 3),
        ("vbWednesday", 4),
        ("vbThursday", 5),
        ("vbFriday", 6),
        ("vbSaturday", 7),
        ("vbUseSystem", 0),
        ("vbFirstJan1", 1),
        ("vbFirstFourDays", 2),
        ("vbFirstFullWeek", 3),
    ] {
        push_builtin_int(
            &mut symbols,
            BuiltinConstantFamily::VbDayOfWeek,
            name,
            TypeSymbol::Long,
            value,
        );
    }

    for (name, value) in [
        ("vbNormal", 0),
        ("vbReadOnly", 1),
        ("vbHidden", 2),
        ("vbSystem", 4),
        ("vbVolume", 8),
        ("vbDirectory", 16),
        ("vbArchive", 32),
        ("vbAlias", 64),
        ("vbCompressed", 128),
    ] {
        push_builtin_int(
            &mut symbols,
            BuiltinConstantFamily::VbFileAttribute,
            name,
            TypeSymbol::Long,
            value,
        );
    }

    for (name, value) in [
        ("vbOKOnly", 0),
        ("vbOKCancel", 1),
        ("vbAbortRetryIgnore", 2),
        ("vbYesNoCancel", 3),
        ("vbYesNo", 4),
        ("vbRetryCancel", 5),
        ("vbCritical", 16),
        ("vbQuestion", 32),
        ("vbExclamation", 48),
        ("vbInformation", 64),
        ("vbDefaultButton1", 0),
        ("vbDefaultButton2", 256),
        ("vbDefaultButton3", 512),
        ("vbDefaultButton4", 768),
        ("vbApplicationModal", 0),
        ("vbSystemModal", 4096),
        ("vbMsgBoxHelpButton", 16384),
        ("vbMsgBoxSetForeground", 65536),
        ("vbMsgBoxRight", 524288),
        ("vbMsgBoxRtlReading", 1048576),
    ] {
        push_builtin_int(
            &mut symbols,
            BuiltinConstantFamily::VbMsgBoxStyle,
            name,
            TypeSymbol::Long,
            value,
        );
    }

    for (name, value) in [
        ("vbOK", 1),
        ("vbCancel", 2),
        ("vbAbort", 3),
        ("vbRetry", 4),
        ("vbIgnore", 5),
        ("vbYes", 6),
        ("vbNo", 7),
    ] {
        push_builtin_int(
            &mut symbols,
            BuiltinConstantFamily::VbMsgBoxResult,
            name,
            TypeSymbol::Long,
            value,
        );
    }

    for (name, value) in [
        ("vbUpperCase", 1),
        ("vbLowerCase", 2),
        ("vbProperCase", 3),
        ("vbWide", 4),
        ("vbNarrow", 8),
        ("vbKatakana", 16),
        ("vbHiragana", 32),
        ("vbUnicode", 64),
        ("vbFromUnicode", 128),
    ] {
        push_builtin_int(
            &mut symbols,
            BuiltinConstantFamily::VbStrConv,
            name,
            TypeSymbol::Long,
            value,
        );
    }

    for (name, value) in [("vbUseDefault", -2), ("vbTrue", -1), ("vbFalse", 0)] {
        push_builtin_int(
            &mut symbols,
            BuiltinConstantFamily::VbTriState,
            name,
            TypeSymbol::Long,
            value,
        );
    }

    for (name, value) in [
        ("vbEmpty", 0),
        ("vbNull", 1),
        ("vbInteger", 2),
        ("vbLong", 3),
        ("vbSingle", 4),
        ("vbDouble", 5),
        ("vbCurrency", 6),
        ("vbDate", 7),
        ("vbString", 8),
        ("vbObject", 9),
        ("vbError", 10),
        ("vbBoolean", 11),
        ("vbVariant", 12),
        ("vbDataObject", 13),
        ("vbDecimal", 14),
        ("vbByte", 17),
        ("vbUserDefinedType", 36),
        ("vbArray", 8192),
    ] {
        push_builtin_int(
            &mut symbols,
            BuiltinConstantFamily::VbVarType,
            name,
            TypeSymbol::Long,
            value,
        );
    }

    for (name, ty, value) in [
        ("Empty", TypeSymbol::Variant, ConstantValueSymbol::Empty),
        ("Null", TypeSymbol::Variant, ConstantValueSymbol::Null),
        ("Nothing", TypeSymbol::Object, ConstantValueSymbol::Nothing),
    ] {
        symbols.push(BuiltinConstantSymbol {
            family: BuiltinConstantFamily::Constants,
            symbol: ConstantSymbol {
                name: name.to_string(),
                ty,
                value,
            },
        });
    }

    for (name, value) in [
        ("vbLongLong", 20),
        ("vbMethod", 1),
        ("VbMethod", 1),
        ("vbGet", 2),
        ("VbGet", 2),
        ("vbLet", 4),
        ("VbLet", 4),
        ("vbSet", 8),
        ("VbSet", 8),
        ("xlScreen", 1),
        ("xlPrinter", 2),
        ("xlBitmap", 2),
        ("xlPicture", -4147),
    ] {
        push_builtin_int(
            &mut symbols,
            BuiltinConstantFamily::Constants,
            name,
            TypeSymbol::Long,
            value,
        );
    }

    symbols
}

fn push_builtin_int(
    symbols: &mut Vec<BuiltinConstantSymbol>,
    family: BuiltinConstantFamily,
    name: &str,
    ty: TypeSymbol,
    value: i64,
) {
    symbols.push(BuiltinConstantSymbol {
        family,
        symbol: ConstantSymbol {
            name: name.to_string(),
            ty,
            value: ConstantValueSymbol::Integer(value),
        },
    });
}

fn push_builtin_string(
    symbols: &mut Vec<BuiltinConstantSymbol>,
    family: BuiltinConstantFamily,
    name: &str,
    value: &str,
) {
    symbols.push(BuiltinConstantSymbol {
        family,
        symbol: ConstantSymbol {
            name: name.to_string(),
            ty: TypeSymbol::String,
            value: ConstantValueSymbol::String(value.to_string()),
        },
    });
}

#[cfg(test)]
mod tests {
    use crate::semantic::symbols::{
        BuiltinConstantFamily, builtin_constant_definitions, builtin_constant_symbols,
    };

    #[test]
    fn builtin_constant_registry_covers_all_planned_families() {
        let definitions = builtin_constant_definitions();
        let families = definitions
            .iter()
            .map(|definition| definition.family)
            .collect::<std::collections::HashSet<_>>();

        for family in [
            BuiltinConstantFamily::Constants,
            BuiltinConstantFamily::ColorConstants,
            BuiltinConstantFamily::SystemColorConstants,
            BuiltinConstantFamily::KeyCodeConstants,
            BuiltinConstantFamily::VbCompareMethod,
            BuiltinConstantFamily::VbDateTimeFormat,
            BuiltinConstantFamily::VbDayOfWeek,
            BuiltinConstantFamily::VbFileAttribute,
            BuiltinConstantFamily::VbMsgBoxStyle,
            BuiltinConstantFamily::VbMsgBoxResult,
            BuiltinConstantFamily::VbStrConv,
            BuiltinConstantFamily::VbTriState,
            BuiltinConstantFamily::VbVarType,
        ] {
            assert!(families.contains(&family), "missing family {family:?}");
        }
    }

    #[test]
    fn builtin_constant_symbol_lookup_is_case_insensitive() {
        let symbols = builtin_constant_symbols();
        assert!(symbols.contains_key("vbcrlf"));
        assert!(symbols.contains_key("vbtextcompare"));
        assert!(symbols.contains_key("vbreadonly"));
        assert!(symbols.contains_key("vbok"));
        assert!(symbols.contains_key("vbvariant"));
    }
}
