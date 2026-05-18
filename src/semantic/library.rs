use crate::semantic::symbols::Intrinsic;
use crate::semantic::types::TypeSymbol;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryFamily {
    Core,
    Collection,
    DateTime,
    FileSystem,
    Information,
    Interaction,
    Math,
    Strings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibrarySupport {
    Implemented,
    Partial,
    Unsupported,
}

pub fn intrinsic_library_family(intrinsic: Intrinsic) -> LibraryFamily {
    match intrinsic {
        Intrinsic::CollectionAdd
        | Intrinsic::CollectionCount
        | Intrinsic::CollectionItem
        | Intrinsic::CollectionRemove => LibraryFamily::Collection,
        Intrinsic::Date
        | Intrinsic::DateAdd
        | Intrinsic::DateDiff
        | Intrinsic::DatePart
        | Intrinsic::DateSerial
        | Intrinsic::DateValue
        | Intrinsic::Day
        | Intrinsic::FileDateTime
        | Intrinsic::Hour
        | Intrinsic::Minute
        | Intrinsic::Month
        | Intrinsic::MonthName
        | Intrinsic::Now
        | Intrinsic::Second
        | Intrinsic::Time
        | Intrinsic::Timer
        | Intrinsic::TimeSerial
        | Intrinsic::TimeValue
        | Intrinsic::Weekday
        | Intrinsic::WeekdayName
        | Intrinsic::Year => LibraryFamily::DateTime,
        Intrinsic::Close
        | Intrinsic::Kill
        | Intrinsic::EOF
        | Intrinsic::FileAttr
        | Intrinsic::FileLen
        | Intrinsic::FreeFile
        | Intrinsic::Get
        | Intrinsic::GetAttr
        | Intrinsic::Input
        | Intrinsic::InputB
        | Intrinsic::LineInput
        | Intrinsic::Loc
        | Intrinsic::LOF
        | Intrinsic::Open
        | Intrinsic::Print
        | Intrinsic::Put
        | Intrinsic::Reset
        | Intrinsic::Seek
        | Intrinsic::SetAttr
        | Intrinsic::Write => LibraryFamily::FileSystem,
        Intrinsic::IsArray
        | Intrinsic::IsDate
        | Intrinsic::IsEmpty
        | Intrinsic::IsError
        | Intrinsic::IsMissing
        | Intrinsic::IsNull
        | Intrinsic::IsNumeric
        | Intrinsic::IsObject
        | Intrinsic::TypeName
        | Intrinsic::VarType => LibraryFamily::Information,
        Intrinsic::Choose
        | Intrinsic::Command
        | Intrinsic::CreateObject
        | Intrinsic::DoEvents
        | Intrinsic::Environ
        | Intrinsic::GetObject
        | Intrinsic::IIf
        | Intrinsic::InputBox
        | Intrinsic::MsgBox
        | Intrinsic::Shell
        | Intrinsic::Switch => LibraryFamily::Interaction,
        Intrinsic::Abs
        | Intrinsic::Atn
        | Intrinsic::CBool
        | Intrinsic::CByte
        | Intrinsic::CCur
        | Intrinsic::CDate
        | Intrinsic::CDbl
        | Intrinsic::CDec
        | Intrinsic::CInt
        | Intrinsic::CLng
        | Intrinsic::Cos
        | Intrinsic::CSng
        | Intrinsic::CVErr
        | Intrinsic::DDB
        | Intrinsic::Exp
        | Intrinsic::Fix
        | Intrinsic::FV
        | Intrinsic::Int
        | Intrinsic::IPmt
        | Intrinsic::IRR
        | Intrinsic::Log
        | Intrinsic::MIRR
        | Intrinsic::NPer
        | Intrinsic::NPV
        | Intrinsic::Pmt
        | Intrinsic::PPmt
        | Intrinsic::PV
        | Intrinsic::QBColor
        | Intrinsic::Rate
        | Intrinsic::RGB
        | Intrinsic::Rnd
        | Intrinsic::Sgn
        | Intrinsic::Sin
        | Intrinsic::SLN
        | Intrinsic::Sqr
        | Intrinsic::SYD
        | Intrinsic::Tan
        | Intrinsic::Val => LibraryFamily::Math,
        Intrinsic::Asc
        | Intrinsic::AscB
        | Intrinsic::AscW
        | Intrinsic::Array
        | Intrinsic::CStr
        | Intrinsic::Chr
        | Intrinsic::ChrB
        | Intrinsic::ChrW
        | Intrinsic::Filter
        | Intrinsic::Format
        | Intrinsic::FormatCurrency
        | Intrinsic::FormatDateTime
        | Intrinsic::FormatNumber
        | Intrinsic::FormatPercent
        | Intrinsic::Hex
        | Intrinsic::InStr
        | Intrinsic::InStrB
        | Intrinsic::InStrRev
        | Intrinsic::Join
        | Intrinsic::LBound
        | Intrinsic::LCase
        | Intrinsic::Left
        | Intrinsic::LeftB
        | Intrinsic::Len
        | Intrinsic::LenB
        | Intrinsic::LTrim
        | Intrinsic::Mid
        | Intrinsic::MidB
        | Intrinsic::Oct
        | Intrinsic::Replace
        | Intrinsic::Right
        | Intrinsic::RightB
        | Intrinsic::RTrim
        | Intrinsic::Space
        | Intrinsic::Split
        | Intrinsic::Str
        | Intrinsic::StrComp
        | Intrinsic::StrConv
        | Intrinsic::StringFn
        | Intrinsic::StrReverse
        | Intrinsic::Trim
        | Intrinsic::UBound
        | Intrinsic::UCase => LibraryFamily::Strings,
        Intrinsic::CVar
        | Intrinsic::DebugPrint
        | Intrinsic::ErrClear
        | Intrinsic::ErrDescription
        | Intrinsic::ErrNumber
        | Intrinsic::ErrRaise
        | Intrinsic::ObjPtr
        | Intrinsic::StrPtr
        | Intrinsic::VarPtr => LibraryFamily::Core,
        Intrinsic::Dir => LibraryFamily::FileSystem,
    }
}

pub fn intrinsic_support(intrinsic: Intrinsic) -> LibrarySupport {
    match intrinsic {
        Intrinsic::CByte | Intrinsic::DoEvents => LibrarySupport::Unsupported,
        Intrinsic::Format
        | Intrinsic::FormatCurrency
        | Intrinsic::FormatDateTime
        | Intrinsic::FormatNumber
        | Intrinsic::FormatPercent
        | Intrinsic::GetObject
        | Intrinsic::Get
        | Intrinsic::Put
        | Intrinsic::SetAttr
        | Intrinsic::StrConv => LibrarySupport::Partial,
        _ => LibrarySupport::Implemented,
    }
}

pub fn intrinsic_return_type(intrinsic: Intrinsic, first_arg: Option<TypeSymbol>) -> TypeSymbol {
    match intrinsic {
        Intrinsic::DebugPrint
        | Intrinsic::CollectionAdd
        | Intrinsic::CollectionRemove
        | Intrinsic::Close
        | Intrinsic::Kill
        | Intrinsic::Get
        | Intrinsic::Open
        | Intrinsic::Print
        | Intrinsic::Put
        | Intrinsic::Reset
        | Intrinsic::SetAttr
        | Intrinsic::Write
        | Intrinsic::ErrClear
        | Intrinsic::ErrRaise => TypeSymbol::Void,
        Intrinsic::Asc
        | Intrinsic::AscB
        | Intrinsic::AscW
        | Intrinsic::Len
        | Intrinsic::LenB
        | Intrinsic::CLng
        | Intrinsic::CInt
        | Intrinsic::Sgn
        | Intrinsic::CollectionCount
        | Intrinsic::InStr
        | Intrinsic::InStrB
        | Intrinsic::InStrRev
        | Intrinsic::StrComp
        | Intrinsic::LBound
        | Intrinsic::UBound
        | Intrinsic::ErrNumber
        | Intrinsic::DateDiff
        | Intrinsic::DatePart
        | Intrinsic::Day
        | Intrinsic::FileAttr
        | Intrinsic::FileLen
        | Intrinsic::FreeFile
        | Intrinsic::GetAttr
        | Intrinsic::Hour
        | Intrinsic::Loc
        | Intrinsic::LOF
        | Intrinsic::Minute
        | Intrinsic::Month
        | Intrinsic::MsgBox
        | Intrinsic::QBColor
        | Intrinsic::RGB
        | Intrinsic::Second
        | Intrinsic::Seek
        | Intrinsic::Shell
        | Intrinsic::ObjPtr
        | Intrinsic::StrPtr
        | Intrinsic::VarPtr
        | Intrinsic::VarType
        | Intrinsic::Weekday
        | Intrinsic::Year => TypeSymbol::Long,
        Intrinsic::Mid
        | Intrinsic::MidB
        | Intrinsic::Left
        | Intrinsic::LeftB
        | Intrinsic::Right
        | Intrinsic::RightB
        | Intrinsic::LTrim
        | Intrinsic::RTrim
        | Intrinsic::Trim
        | Intrinsic::LCase
        | Intrinsic::UCase
        | Intrinsic::Space
        | Intrinsic::StringFn
        | Intrinsic::Chr
        | Intrinsic::ChrB
        | Intrinsic::ChrW
        | Intrinsic::Hex
        | Intrinsic::Oct
        | Intrinsic::Join
        | Intrinsic::Str
        | Intrinsic::StrReverse
        | Intrinsic::Replace
        | Intrinsic::StrConv
        | Intrinsic::CStr
        | Intrinsic::ErrDescription
        | Intrinsic::TypeName
        | Intrinsic::Format
        | Intrinsic::FormatCurrency
        | Intrinsic::FormatDateTime
        | Intrinsic::FormatNumber
        | Intrinsic::FormatPercent
        | Intrinsic::Command
        | Intrinsic::Environ
        | Intrinsic::Input
        | Intrinsic::InputB
        | Intrinsic::InputBox
        | Intrinsic::LineInput
        | Intrinsic::MonthName
        | Intrinsic::WeekdayName
        | Intrinsic::Dir => TypeSymbol::String,
        Intrinsic::Date
        | Intrinsic::DateValue
        | Intrinsic::Now
        | Intrinsic::Time
        | Intrinsic::TimeValue
        | Intrinsic::DateAdd
        | Intrinsic::DateSerial
        | Intrinsic::TimeSerial
        | Intrinsic::CDate
        | Intrinsic::FileDateTime => TypeSymbol::Date,
        Intrinsic::CBool
        | Intrinsic::EOF
        | Intrinsic::IsArray
        | Intrinsic::IsDate
        | Intrinsic::IsEmpty
        | Intrinsic::IsError
        | Intrinsic::IsMissing
        | Intrinsic::IsNull
        | Intrinsic::IsNumeric
        | Intrinsic::IsObject => TypeSymbol::Boolean,
        Intrinsic::CSng | Intrinsic::Rnd | Intrinsic::Timer => TypeSymbol::Single,
        Intrinsic::CreateObject | Intrinsic::GetObject => TypeSymbol::Object,
        Intrinsic::Atn
        | Intrinsic::Cos
        | Intrinsic::Exp
        | Intrinsic::Int
        | Intrinsic::Log
        | Intrinsic::Sin
        | Intrinsic::Sqr
        | Intrinsic::Tan
        | Intrinsic::CDbl
        | Intrinsic::Val => TypeSymbol::Double,
        Intrinsic::Array | Intrinsic::Split | Intrinsic::Filter => TypeSymbol::Array,
        Intrinsic::CVar
        | Intrinsic::Abs
        | Intrinsic::Fix
        | Intrinsic::CollectionItem
        | Intrinsic::Choose
        | Intrinsic::IIf
        | Intrinsic::Switch => first_arg.unwrap_or(TypeSymbol::Variant),
        Intrinsic::CCur => TypeSymbol::Currency,
        Intrinsic::CDec => TypeSymbol::Decimal,
        Intrinsic::CByte
        | Intrinsic::CVErr
        | Intrinsic::DDB
        | Intrinsic::DoEvents
        | Intrinsic::FV
        | Intrinsic::IPmt
        | Intrinsic::IRR
        | Intrinsic::MIRR
        | Intrinsic::NPer
        | Intrinsic::NPV
        | Intrinsic::Pmt
        | Intrinsic::PPmt
        | Intrinsic::PV
        | Intrinsic::Rate
        | Intrinsic::SLN
        | Intrinsic::SYD => TypeSymbol::Double,
    }
}

pub fn unsupported_intrinsic_message(intrinsic: Intrinsic) -> String {
    let family = library_family_label(intrinsic_library_family(intrinsic));
    match intrinsic_support(intrinsic) {
        LibrarySupport::Unsupported => {
            format!("{intrinsic:?} is not supported yet by the current {family} runtime")
        }
        LibrarySupport::Partial => {
            format!("{intrinsic:?} is only partially implemented in the current {family} runtime")
        }
        LibrarySupport::Implemented => {
            format!("{intrinsic:?} is not expected to fail as unsupported in the current runtime")
        }
    }
}

pub fn library_family_label(family: LibraryFamily) -> &'static str {
    match family {
        LibraryFamily::Core => "core",
        LibraryFamily::Collection => "collection",
        LibraryFamily::DateTime => "date/time",
        LibraryFamily::FileSystem => "file-system",
        LibraryFamily::Information => "information",
        LibraryFamily::Interaction => "interaction",
        LibraryFamily::Math => "math",
        LibraryFamily::Strings => "string",
    }
}

/// Metadata for a built-in VBA function exposed in the LSP.
#[derive(Debug, Clone, Copy)]
pub struct IntrinsicInfo {
    /// Canonical display name (e.g. `"Left"`).
    pub name: &'static str,
    /// VBA-style signature (e.g. `"Function Left(String, Length As Long) As String"`).
    pub signature: &'static str,
    /// One-line description of the function.
    pub description: &'static str,
}

/// Returns `true` for intrinsics that are standalone callable functions in the
/// VBA namespace.  Returns `false` for internal dispatch targets (`Debug.Print`,
/// `Err.*`, `Collection.*`).
pub fn is_standalone_intrinsic(intrinsic: Intrinsic) -> bool {
    !matches!(
        intrinsic,
        Intrinsic::DebugPrint
            | Intrinsic::ErrClear
            | Intrinsic::ErrDescription
            | Intrinsic::ErrNumber
            | Intrinsic::ErrRaise
            | Intrinsic::CollectionAdd
            | Intrinsic::CollectionCount
            | Intrinsic::CollectionItem
            | Intrinsic::CollectionRemove
    )
}

/// Returns every standalone intrinsic variant.
pub fn standalone_intrinsics() -> &'static [Intrinsic] {
    &[
        // Math / Conversion
        Intrinsic::Abs,
        Intrinsic::Atn,
        Intrinsic::CBool,
        Intrinsic::CByte,
        Intrinsic::CCur,
        Intrinsic::CDate,
        Intrinsic::CDbl,
        Intrinsic::CDec,
        Intrinsic::CInt,
        Intrinsic::CLng,
        Intrinsic::Cos,
        Intrinsic::CSng,
        Intrinsic::CStr,
        Intrinsic::CVar,
        Intrinsic::CVErr,
        Intrinsic::DDB,
        Intrinsic::Exp,
        Intrinsic::Fix,
        Intrinsic::FV,
        Intrinsic::Int,
        Intrinsic::IPmt,
        Intrinsic::IRR,
        Intrinsic::Log,
        Intrinsic::MIRR,
        Intrinsic::NPer,
        Intrinsic::NPV,
        Intrinsic::Pmt,
        Intrinsic::PPmt,
        Intrinsic::PV,
        Intrinsic::QBColor,
        Intrinsic::Rate,
        Intrinsic::RGB,
        Intrinsic::Rnd,
        Intrinsic::Sgn,
        Intrinsic::Sin,
        Intrinsic::SLN,
        Intrinsic::Sqr,
        Intrinsic::SYD,
        Intrinsic::Tan,
        Intrinsic::Val,
        // Strings
        Intrinsic::Asc,
        Intrinsic::AscB,
        Intrinsic::AscW,
        Intrinsic::Array,
        Intrinsic::Chr,
        Intrinsic::ChrB,
        Intrinsic::ChrW,
        Intrinsic::Filter,
        Intrinsic::Format,
        Intrinsic::FormatCurrency,
        Intrinsic::FormatDateTime,
        Intrinsic::FormatNumber,
        Intrinsic::FormatPercent,
        Intrinsic::Hex,
        Intrinsic::InStr,
        Intrinsic::InStrB,
        Intrinsic::InStrRev,
        Intrinsic::Join,
        Intrinsic::LBound,
        Intrinsic::LCase,
        Intrinsic::Left,
        Intrinsic::LeftB,
        Intrinsic::Len,
        Intrinsic::LenB,
        Intrinsic::LTrim,
        Intrinsic::Mid,
        Intrinsic::MidB,
        Intrinsic::Oct,
        Intrinsic::Replace,
        Intrinsic::Right,
        Intrinsic::RightB,
        Intrinsic::RTrim,
        Intrinsic::Space,
        Intrinsic::Split,
        Intrinsic::Str,
        Intrinsic::StrComp,
        Intrinsic::StrConv,
        Intrinsic::StringFn,
        Intrinsic::StrReverse,
        Intrinsic::Trim,
        Intrinsic::UBound,
        Intrinsic::UCase,
        // DateTime
        Intrinsic::Date,
        Intrinsic::DateAdd,
        Intrinsic::DateDiff,
        Intrinsic::DatePart,
        Intrinsic::DateSerial,
        Intrinsic::DateValue,
        Intrinsic::Day,
        Intrinsic::FileDateTime,
        Intrinsic::Hour,
        Intrinsic::Minute,
        Intrinsic::Month,
        Intrinsic::MonthName,
        Intrinsic::Now,
        Intrinsic::Second,
        Intrinsic::Time,
        Intrinsic::Timer,
        Intrinsic::TimeSerial,
        Intrinsic::TimeValue,
        Intrinsic::Weekday,
        Intrinsic::WeekdayName,
        Intrinsic::Year,
        // Information
        Intrinsic::IsArray,
        Intrinsic::IsDate,
        Intrinsic::IsEmpty,
        Intrinsic::IsError,
        Intrinsic::IsMissing,
        Intrinsic::IsNull,
        Intrinsic::IsNumeric,
        Intrinsic::IsObject,
        Intrinsic::TypeName,
        Intrinsic::VarType,
        // Interaction
        Intrinsic::Choose,
        Intrinsic::Command,
        Intrinsic::CreateObject,
        Intrinsic::DoEvents,
        Intrinsic::Environ,
        Intrinsic::GetObject,
        Intrinsic::IIf,
        Intrinsic::InputBox,
        Intrinsic::MsgBox,
        Intrinsic::Shell,
        Intrinsic::Switch,
        // FileSystem
        Intrinsic::Close,
        Intrinsic::Dir,
        Intrinsic::EOF,
        Intrinsic::FileAttr,
        Intrinsic::FileLen,
        Intrinsic::FreeFile,
        Intrinsic::Get,
        Intrinsic::GetAttr,
        Intrinsic::Input,
        Intrinsic::InputB,
        Intrinsic::LineInput,
        Intrinsic::Loc,
        Intrinsic::LOF,
        Intrinsic::Open,
        Intrinsic::Print,
        Intrinsic::Put,
        Intrinsic::Reset,
        Intrinsic::Seek,
        Intrinsic::SetAttr,
        Intrinsic::Write,
        // Core
        Intrinsic::ObjPtr,
        Intrinsic::StrPtr,
        Intrinsic::VarPtr,
    ]
}

/// Returns the display name, VBA signature, and description for a built-in
/// function.  Every `Intrinsic` variant is covered so this is safe to call
/// unconditionally.
pub fn intrinsic_info(intrinsic: Intrinsic) -> IntrinsicInfo {
    match intrinsic {
        // ── Math / Conversion ──────────────────────────────────────────
        Intrinsic::Abs => IntrinsicInfo {
            name: "Abs",
            signature: "Function Abs(Number) As Variant",
            description: "Returns the absolute value of a number.",
        },
        Intrinsic::Atn => IntrinsicInfo {
            name: "Atn",
            signature: "Function Atn(Number As Double) As Double",
            description: "Returns the arctangent of a number, in radians.",
        },
        Intrinsic::CBool => IntrinsicInfo {
            name: "CBool",
            signature: "Function CBool(Expression) As Boolean",
            description: "Converts an expression to a Boolean.",
        },
        Intrinsic::CByte => IntrinsicInfo {
            name: "CByte",
            signature: "Function CByte(Expression) As Byte",
            description: "Converts an expression to a Byte.",
        },
        Intrinsic::CCur => IntrinsicInfo {
            name: "CCur",
            signature: "Function CCur(Expression) As Currency",
            description: "Converts an expression to a Currency.",
        },
        Intrinsic::CDate => IntrinsicInfo {
            name: "CDate",
            signature: "Function CDate(Expression) As Date",
            description: "Converts an expression to a Date.",
        },
        Intrinsic::CDbl => IntrinsicInfo {
            name: "CDbl",
            signature: "Function CDbl(Expression) As Double",
            description: "Converts an expression to a Double.",
        },
        Intrinsic::CDec => IntrinsicInfo {
            name: "CDec",
            signature: "Function CDec(Expression) As Decimal",
            description: "Converts an expression to a Decimal.",
        },
        Intrinsic::CInt => IntrinsicInfo {
            name: "CInt",
            signature: "Function CInt(Expression) As Integer",
            description: "Converts an expression to an Integer.",
        },
        Intrinsic::CLng => IntrinsicInfo {
            name: "CLng",
            signature: "Function CLng(Expression) As Long",
            description: "Converts an expression to a Long.",
        },
        Intrinsic::Cos => IntrinsicInfo {
            name: "Cos",
            signature: "Function Cos(Number As Double) As Double",
            description: "Returns the cosine of an angle specified in radians.",
        },
        Intrinsic::CSng => IntrinsicInfo {
            name: "CSng",
            signature: "Function CSng(Expression) As Single",
            description: "Converts an expression to a Single.",
        },
        Intrinsic::CStr => IntrinsicInfo {
            name: "CStr",
            signature: "Function CStr(Expression) As String",
            description: "Converts an expression to a String.",
        },
        Intrinsic::CVar => IntrinsicInfo {
            name: "CVar",
            signature: "Function CVar(Expression) As Variant",
            description: "Converts an expression to a Variant.",
        },
        Intrinsic::CVErr => IntrinsicInfo {
            name: "CVErr",
            signature: "Function CVErr(ErrorNumber As Long) As Variant",
            description: "Returns a Variant of subtype Error containing the specified error number.",
        },
        Intrinsic::DDB => IntrinsicInfo {
            name: "DDB",
            signature: "Function DDB(Cost As Double, Salvage As Double, Life As Double, Period As Double, [Factor As Double]) As Double",
            description: "Returns the depreciation of an asset using the double-declining balance method.",
        },
        Intrinsic::Exp => IntrinsicInfo {
            name: "Exp",
            signature: "Function Exp(Number As Double) As Double",
            description: "Returns e raised to a power.",
        },
        Intrinsic::Fix => IntrinsicInfo {
            name: "Fix",
            signature: "Function Fix(Number) As Variant",
            description: "Returns the integer portion of a number. For negative numbers, returns the first negative integer greater than or equal to the number.",
        },
        Intrinsic::FV => IntrinsicInfo {
            name: "FV",
            signature: "Function FV(Rate As Double, NPer As Double, Pmt As Double, [PV As Double], [Type As Long]) As Double",
            description: "Returns the future value of an annuity based on periodic fixed payments and a fixed interest rate.",
        },
        Intrinsic::Int => IntrinsicInfo {
            name: "Int",
            signature: "Function Int(Number) As Variant",
            description: "Returns the integer portion of a number. For negative numbers, returns the first negative integer less than or equal to the number.",
        },
        Intrinsic::IPmt => IntrinsicInfo {
            name: "IPmt",
            signature: "Function IPmt(Rate As Double, Per As Double, NPer As Double, PV As Double, [FV As Double], [Type As Long]) As Double",
            description: "Returns the interest payment for a given period of an annuity.",
        },
        Intrinsic::IRR => IntrinsicInfo {
            name: "IRR",
            signature: "Function IRR(Values() As Double, [Guess As Double]) As Double",
            description: "Returns the internal rate of return for a series of periodic cash flows.",
        },
        Intrinsic::Log => IntrinsicInfo {
            name: "Log",
            signature: "Function Log(Number As Double) As Double",
            description: "Returns the natural logarithm of a number.",
        },
        Intrinsic::MIRR => IntrinsicInfo {
            name: "MIRR",
            signature: "Function MIRR(Values() As Double, FinanceRate As Double, ReinvestRate As Double) As Double",
            description: "Returns the modified internal rate of return for a series of periodic cash flows.",
        },
        Intrinsic::NPer => IntrinsicInfo {
            name: "NPer",
            signature: "Function NPer(Rate As Double, Pmt As Double, PV As Double, [FV As Double], [Type As Long]) As Double",
            description: "Returns the number of periods for an annuity.",
        },
        Intrinsic::NPV => IntrinsicInfo {
            name: "NPV",
            signature: "Function NPV(Rate As Double, Values() As Double) As Double",
            description: "Returns the net present value of an investment based on a discount rate and a series of future payments and receipts.",
        },
        Intrinsic::Pmt => IntrinsicInfo {
            name: "Pmt",
            signature: "Function Pmt(Rate As Double, NPer As Double, PV As Double, [FV As Double], [Type As Long]) As Double",
            description: "Returns the payment for an annuity based on periodic fixed payments and a fixed interest rate.",
        },
        Intrinsic::PPmt => IntrinsicInfo {
            name: "PPmt",
            signature: "Function PPmt(Rate As Double, Per As Double, NPer As Double, PV As Double, [FV As Double], [Type As Long]) As Double",
            description: "Returns the principal payment for a given period of an annuity.",
        },
        Intrinsic::PV => IntrinsicInfo {
            name: "PV",
            signature: "Function PV(Rate As Double, NPer As Double, Pmt As Double, [FV As Double], [Type As Long]) As Double",
            description: "Returns the present value of an annuity.",
        },
        Intrinsic::QBColor => IntrinsicInfo {
            name: "QBColor",
            signature: "Function QBColor(Color As Long) As Long",
            description: "Returns the RGB color code corresponding to a QBasic color number (0\u{2013}15).",
        },
        Intrinsic::Rate => IntrinsicInfo {
            name: "Rate",
            signature: "Function Rate(NPer As Double, Pmt As Double, PV As Double, [FV As Double], [Type As Long], [Guess As Double]) As Double",
            description: "Returns the interest rate per period for an annuity.",
        },
        Intrinsic::RGB => IntrinsicInfo {
            name: "RGB",
            signature: "Function RGB(Red As Long, Green As Long, Blue As Long) As Long",
            description: "Returns a Long representing an RGB color value.",
        },
        Intrinsic::Rnd => IntrinsicInfo {
            name: "Rnd",
            signature: "Function Rnd([Number As Single]) As Single",
            description: "Returns a random number between 0 and 1.",
        },
        Intrinsic::Sgn => IntrinsicInfo {
            name: "Sgn",
            signature: "Function Sgn(Number) As Long",
            description: "Returns the sign of a number: \u{2013}1, 0, or 1.",
        },
        Intrinsic::Sin => IntrinsicInfo {
            name: "Sin",
            signature: "Function Sin(Number As Double) As Double",
            description: "Returns the sine of an angle specified in radians.",
        },
        Intrinsic::SLN => IntrinsicInfo {
            name: "SLN",
            signature: "Function SLN(Cost As Double, Salvage As Double, Life As Double) As Double",
            description: "Returns the straight-line depreciation of an asset for a single period.",
        },
        Intrinsic::Sqr => IntrinsicInfo {
            name: "Sqr",
            signature: "Function Sqr(Number As Double) As Double",
            description: "Returns the square root of a number.",
        },
        Intrinsic::SYD => IntrinsicInfo {
            name: "SYD",
            signature: "Function SYD(Cost As Double, Salvage As Double, Life As Double, Period As Double) As Double",
            description: "Returns the sum-of-years\u{2019} digits depreciation of an asset for a specified period.",
        },
        Intrinsic::Tan => IntrinsicInfo {
            name: "Tan",
            signature: "Function Tan(Number As Double) As Double",
            description: "Returns the tangent of an angle specified in radians.",
        },
        Intrinsic::Val => IntrinsicInfo {
            name: "Val",
            signature: "Function Val(String As String) As Double",
            description: "Returns the numbers contained in a string as a numeric value.",
        },

        // ── Strings ────────────────────────────────────────────────────
        Intrinsic::Asc => IntrinsicInfo {
            name: "Asc",
            signature: "Function Asc(String As String) As Long",
            description: "Returns the character code for the first character of a string.",
        },
        Intrinsic::AscB => IntrinsicInfo {
            name: "AscB",
            signature: "Function AscB(String As String) As Long",
            description: "Returns the byte value of the first byte in a string.",
        },
        Intrinsic::AscW => IntrinsicInfo {
            name: "AscW",
            signature: "Function AscW(String As String) As Long",
            description: "Returns the Unicode character code for the first character of a string.",
        },
        Intrinsic::Array => IntrinsicInfo {
            name: "Array",
            signature: "Function Array(ArgList) As Variant()",
            description: "Returns a Variant containing an array.",
        },
        Intrinsic::Chr => IntrinsicInfo {
            name: "Chr",
            signature: "Function Chr(CharCode As Long) As String",
            description: "Returns the character associated with the specified character code.",
        },
        Intrinsic::ChrB => IntrinsicInfo {
            name: "ChrB",
            signature: "Function ChrB(CharCode As Long) As String",
            description: "Returns a single-byte string from a byte value.",
        },
        Intrinsic::ChrW => IntrinsicInfo {
            name: "ChrW",
            signature: "Function ChrW(CharCode As Long) As String",
            description: "Returns the character associated with the specified Unicode character code.",
        },
        Intrinsic::Filter => IntrinsicInfo {
            name: "Filter",
            signature: "Function Filter(SourceArray() As String, Match As String, [Include As Boolean], [Compare As VbCompareMethod]) As String()",
            description: "Returns a zero-based array of strings matching a filter criterion.",
        },
        Intrinsic::Format => IntrinsicInfo {
            name: "Format",
            signature: "Function Format(Expression, [Format As String], [FirstDayOfWeek As VbDayOfWeek], [FirstWeekOfYear As VbFirstWeekOfYear]) As String",
            description: "Formats an expression according to a format string.",
        },
        Intrinsic::FormatCurrency => IntrinsicInfo {
            name: "FormatCurrency",
            signature: "Function FormatCurrency(Expression, [NumDigitsAfterDecimal As Long], [IncludeLeadingDigit As VbTriState], [UseParensForNegativeNumbers As VbTriState], [GroupDigits As VbTriState]) As String",
            description: "Formats an expression as a currency value.",
        },
        Intrinsic::FormatDateTime => IntrinsicInfo {
            name: "FormatDateTime",
            signature: "Function FormatDateTime(Date, [NamedFormat As VbDateTimeFormat]) As String",
            description: "Formats an expression as a date or time.",
        },
        Intrinsic::FormatNumber => IntrinsicInfo {
            name: "FormatNumber",
            signature: "Function FormatNumber(Expression, [NumDigitsAfterDecimal As Long], [IncludeLeadingDigit As VbTriState], [UseParensForNegativeNumbers As VbTriState], [GroupDigits As VbTriState]) As String",
            description: "Formats an expression as a number.",
        },
        Intrinsic::FormatPercent => IntrinsicInfo {
            name: "FormatPercent",
            signature: "Function FormatPercent(Expression, [NumDigitsAfterDecimal As Long], [IncludeLeadingDigit As VbTriState], [UseParensForNegativeNumbers As VbTriState], [GroupDigits As VbTriState]) As String",
            description: "Formats an expression as a percentage.",
        },
        Intrinsic::Hex => IntrinsicInfo {
            name: "Hex",
            signature: "Function Hex(Number) As String",
            description: "Returns a string representing the hexadecimal value of a number.",
        },
        Intrinsic::InStr => IntrinsicInfo {
            name: "InStr",
            signature: "Function InStr([Start As Long], String1 As String, String2 As String, [Compare As VbCompareMethod]) As Long",
            description: "Returns the position of the first occurrence of one string within another.",
        },
        Intrinsic::InStrB => IntrinsicInfo {
            name: "InStrB",
            signature: "Function InStrB([Start As Long], String1 As String, String2 As String, [Compare As VbCompareMethod]) As Long",
            description: "Returns the byte position of the first occurrence of one string within another.",
        },
        Intrinsic::InStrRev => IntrinsicInfo {
            name: "InStrRev",
            signature: "Function InStrRev(StringCheck As String, StringMatch As String, [Start As Long], [Compare As VbCompareMethod]) As Long",
            description: "Returns the position of the last occurrence of one string within another, searching from the end.",
        },
        Intrinsic::Join => IntrinsicInfo {
            name: "Join",
            signature: "Function Join(SourceArray() As String, [Delimiter As String]) As String",
            description: "Joins the elements of an array into a single string with an optional delimiter.",
        },
        Intrinsic::LBound => IntrinsicInfo {
            name: "LBound",
            signature: "Function LBound(ArrayName, [Dimension As Long]) As Long",
            description: "Returns the smallest available subscript for the indicated dimension of an array.",
        },
        Intrinsic::LCase => IntrinsicInfo {
            name: "LCase",
            signature: "Function LCase(String As String) As String",
            description: "Returns a string converted to lowercase.",
        },
        Intrinsic::Left => IntrinsicInfo {
            name: "Left",
            signature: "Function Left(String As String, Length As Long) As String",
            description: "Returns a specified number of characters from the left side of a string.",
        },
        Intrinsic::LeftB => IntrinsicInfo {
            name: "LeftB",
            signature: "Function LeftB(String As String, Length As Long) As String",
            description: "Returns a specified number of bytes from the left side of a string.",
        },
        Intrinsic::Len => IntrinsicInfo {
            name: "Len",
            signature: "Function Len(Expression) As Long",
            description: "Returns the number of characters in a string, or the bytes required to store a variable.",
        },
        Intrinsic::LenB => IntrinsicInfo {
            name: "LenB",
            signature: "Function LenB(Expression) As Long",
            description: "Returns the number of bytes in a string or required to store a variable.",
        },
        Intrinsic::LTrim => IntrinsicInfo {
            name: "LTrim",
            signature: "Function LTrim(String As String) As String",
            description: "Returns a copy of a string with leading spaces removed.",
        },
        Intrinsic::Mid => IntrinsicInfo {
            name: "Mid",
            signature: "Function Mid(String As String, Start As Long, [Length As Long]) As String",
            description: "Returns a specified number of characters from a string.",
        },
        Intrinsic::MidB => IntrinsicInfo {
            name: "MidB",
            signature: "Function MidB(String As String, Start As Long, [Length As Long]) As String",
            description: "Returns a specified number of bytes from a string.",
        },
        Intrinsic::Oct => IntrinsicInfo {
            name: "Oct",
            signature: "Function Oct(Number) As String",
            description: "Returns a string representing the octal value of a number.",
        },
        Intrinsic::Replace => IntrinsicInfo {
            name: "Replace",
            signature: "Function Replace(Expression As String, Find As String, Replace As String, [Start As Long], [Count As Long], [Compare As VbCompareMethod]) As String",
            description: "Returns a string in which a specified substring has been replaced with another substring.",
        },
        Intrinsic::Right => IntrinsicInfo {
            name: "Right",
            signature: "Function Right(String As String, Length As Long) As String",
            description: "Returns a specified number of characters from the right side of a string.",
        },
        Intrinsic::RightB => IntrinsicInfo {
            name: "RightB",
            signature: "Function RightB(String As String, Length As Long) As String",
            description: "Returns a specified number of bytes from the right side of a string.",
        },
        Intrinsic::RTrim => IntrinsicInfo {
            name: "RTrim",
            signature: "Function RTrim(String As String) As String",
            description: "Returns a copy of a string with trailing spaces removed.",
        },
        Intrinsic::Space => IntrinsicInfo {
            name: "Space",
            signature: "Function Space(Number As Long) As String",
            description: "Returns a string consisting of the specified number of spaces.",
        },
        Intrinsic::Split => IntrinsicInfo {
            name: "Split",
            signature: "Function Split(Expression As String, [Delimiter As String], [Limit As Long], [Compare As VbCompareMethod]) As String()",
            description: "Returns a zero-based one-dimensional array of substrings.",
        },
        Intrinsic::Str => IntrinsicInfo {
            name: "Str",
            signature: "Function Str(Number) As String",
            description: "Returns the string representation of a number.",
        },
        Intrinsic::StrComp => IntrinsicInfo {
            name: "StrComp",
            signature: "Function StrComp(String1 As String, String2 As String, [Compare As VbCompareMethod]) As Long",
            description: "Returns an integer indicating the result of a string comparison.",
        },
        Intrinsic::StrConv => IntrinsicInfo {
            name: "StrConv",
            signature: "Function StrConv(String As String, Conversion As VbStrConv, [LocaleID As Long]) As String",
            description: "Returns a string converted as specified (e.g. uppercase, lowercase, Unicode).",
        },
        Intrinsic::StringFn => IntrinsicInfo {
            name: "String",
            signature: "Function String(Number As Long, Character) As String",
            description: "Returns a string of a specified length made up of a repeating character.",
        },
        Intrinsic::StrReverse => IntrinsicInfo {
            name: "StrReverse",
            signature: "Function StrReverse(Expression As String) As String",
            description: "Returns a string with the character order reversed.",
        },
        Intrinsic::Trim => IntrinsicInfo {
            name: "Trim",
            signature: "Function Trim(String As String) As String",
            description: "Returns a copy of a string with leading and trailing spaces removed.",
        },
        Intrinsic::UBound => IntrinsicInfo {
            name: "UBound",
            signature: "Function UBound(ArrayName, [Dimension As Long]) As Long",
            description: "Returns the largest available subscript for the indicated dimension of an array.",
        },
        Intrinsic::UCase => IntrinsicInfo {
            name: "UCase",
            signature: "Function UCase(String As String) As String",
            description: "Returns a string converted to uppercase.",
        },

        // ── DateTime ───────────────────────────────────────────────────
        Intrinsic::Date => IntrinsicInfo {
            name: "Date",
            signature: "Function Date() As Date",
            description: "Returns the current system date.",
        },
        Intrinsic::DateAdd => IntrinsicInfo {
            name: "DateAdd",
            signature: "Function DateAdd(Interval As String, Number As Double, Date As Date) As Date",
            description: "Returns a Date to which a specified time interval has been added.",
        },
        Intrinsic::DateDiff => IntrinsicInfo {
            name: "DateDiff",
            signature: "Function DateDiff(Interval As String, Date1 As Date, Date2 As Date, [FirstDayOfWeek As VbDayOfWeek], [FirstWeekOfYear As VbFirstWeekOfYear]) As Long",
            description: "Returns the number of time intervals between two dates.",
        },
        Intrinsic::DatePart => IntrinsicInfo {
            name: "DatePart",
            signature: "Function DatePart(Interval As String, Date As Date, [FirstDayOfWeek As VbDayOfWeek], [FirstWeekOfYear As VbFirstWeekOfYear]) As Long",
            description: "Returns a specified part of a given date.",
        },
        Intrinsic::DateSerial => IntrinsicInfo {
            name: "DateSerial",
            signature: "Function DateSerial(Year As Long, Month As Long, Day As Long) As Date",
            description: "Returns a Date for a specified year, month, and day.",
        },
        Intrinsic::DateValue => IntrinsicInfo {
            name: "DateValue",
            signature: "Function DateValue(Date As String) As Date",
            description: "Converts a string to a Date.",
        },
        Intrinsic::Day => IntrinsicInfo {
            name: "Day",
            signature: "Function Day(Date As Date) As Long",
            description: "Returns the day of the month (1\u{2013}31) from a date expression.",
        },
        Intrinsic::FileDateTime => IntrinsicInfo {
            name: "FileDateTime",
            signature: "Function FileDateTime(PathName As String) As Date",
            description: "Returns the date and time when a file was last modified.",
        },
        Intrinsic::Hour => IntrinsicInfo {
            name: "Hour",
            signature: "Function Hour(Time) As Long",
            description: "Returns the hour component (0\u{2013}23) of a time expression.",
        },
        Intrinsic::Minute => IntrinsicInfo {
            name: "Minute",
            signature: "Function Minute(Time) As Long",
            description: "Returns the minute component (0\u{2013}59) of a time expression.",
        },
        Intrinsic::Month => IntrinsicInfo {
            name: "Month",
            signature: "Function Month(Date As Date) As Long",
            description: "Returns the month (1\u{2013}12) from a date expression.",
        },
        Intrinsic::MonthName => IntrinsicInfo {
            name: "MonthName",
            signature: "Function MonthName(Month As Long, [Abbreviate As Boolean]) As String",
            description: "Returns the name of the specified month.",
        },
        Intrinsic::Now => IntrinsicInfo {
            name: "Now",
            signature: "Function Now() As Date",
            description: "Returns the current system date and time.",
        },
        Intrinsic::Second => IntrinsicInfo {
            name: "Second",
            signature: "Function Second(Time) As Long",
            description: "Returns the second component (0\u{2013}59) of a time expression.",
        },
        Intrinsic::Time => IntrinsicInfo {
            name: "Time",
            signature: "Function Time() As Date",
            description: "Returns the current system time.",
        },
        Intrinsic::Timer => IntrinsicInfo {
            name: "Timer",
            signature: "Function Timer() As Single",
            description: "Returns the number of seconds elapsed since midnight.",
        },
        Intrinsic::TimeSerial => IntrinsicInfo {
            name: "TimeSerial",
            signature: "Function TimeSerial(Hour As Long, Minute As Long, Second As Long) As Date",
            description: "Returns a Date containing the time for a specified hour, minute, and second.",
        },
        Intrinsic::TimeValue => IntrinsicInfo {
            name: "TimeValue",
            signature: "Function TimeValue(Time As String) As Date",
            description: "Converts a string to a time value.",
        },
        Intrinsic::Weekday => IntrinsicInfo {
            name: "Weekday",
            signature: "Function Weekday(Date As Date, [FirstDayOfWeek As VbDayOfWeek]) As Long",
            description: "Returns a number representing the day of the week.",
        },
        Intrinsic::WeekdayName => IntrinsicInfo {
            name: "WeekdayName",
            signature: "Function WeekdayName(Weekday As Long, [Abbreviate As Boolean], [FirstDayOfWeek As VbDayOfWeek]) As String",
            description: "Returns the name of the specified weekday.",
        },
        Intrinsic::Year => IntrinsicInfo {
            name: "Year",
            signature: "Function Year(Date As Date) As Long",
            description: "Returns the year from a date expression.",
        },

        // ── Information ────────────────────────────────────────────────
        Intrinsic::IsArray => IntrinsicInfo {
            name: "IsArray",
            signature: "Function IsArray(VarName) As Boolean",
            description: "Returns True if a variable is an array.",
        },
        Intrinsic::IsDate => IntrinsicInfo {
            name: "IsDate",
            signature: "Function IsDate(Expression) As Boolean",
            description: "Returns True if an expression can be converted to a date.",
        },
        Intrinsic::IsEmpty => IntrinsicInfo {
            name: "IsEmpty",
            signature: "Function IsEmpty(Expression) As Boolean",
            description: "Returns True if a variable has been initialized (is Empty).",
        },
        Intrinsic::IsError => IntrinsicInfo {
            name: "IsError",
            signature: "Function IsError(Expression) As Boolean",
            description: "Returns True if an expression is an error value.",
        },
        Intrinsic::IsMissing => IntrinsicInfo {
            name: "IsMissing",
            signature: "Function IsMissing(ArgName) As Boolean",
            description: "Returns True if an optional Variant argument was not passed to a procedure.",
        },
        Intrinsic::IsNull => IntrinsicInfo {
            name: "IsNull",
            signature: "Function IsNull(Expression) As Boolean",
            description: "Returns True if an expression contains Null.",
        },
        Intrinsic::IsNumeric => IntrinsicInfo {
            name: "IsNumeric",
            signature: "Function IsNumeric(Expression) As Boolean",
            description: "Returns True if an expression can be evaluated as a number.",
        },
        Intrinsic::IsObject => IntrinsicInfo {
            name: "IsObject",
            signature: "Function IsObject(Expression) As Boolean",
            description: "Returns True if an expression references an object.",
        },
        Intrinsic::TypeName => IntrinsicInfo {
            name: "TypeName",
            signature: "Function TypeName(VarName) As String",
            description: "Returns a string describing the data type of a variable.",
        },
        Intrinsic::VarType => IntrinsicInfo {
            name: "VarType",
            signature: "Function VarType(VarName) As Long",
            description: "Returns a value indicating the subtype of a variable.",
        },

        // ── Interaction ────────────────────────────────────────────────
        Intrinsic::Choose => IntrinsicInfo {
            name: "Choose",
            signature: "Function Choose(Index As Single, Choice1, [Choice2], ...) As Variant",
            description: "Selects and returns a value from a list of arguments based on an index.",
        },
        Intrinsic::Command => IntrinsicInfo {
            name: "Command",
            signature: "Function Command() As String",
            description: "Returns the argument portion of the command line used to launch the application.",
        },
        Intrinsic::CreateObject => IntrinsicInfo {
            name: "CreateObject",
            signature: "Function CreateObject(Class As String, [ServerName As String]) As Object",
            description: "Creates and returns a reference to a COM/Automation object.",
        },
        Intrinsic::DoEvents => IntrinsicInfo {
            name: "DoEvents",
            signature: "Function DoEvents() As Long",
            description: "Yields execution so the operating system can process other events.",
        },
        Intrinsic::Environ => IntrinsicInfo {
            name: "Environ",
            signature: "Function Environ(Expression) As String",
            description: "Returns the value of an operating system environment variable.",
        },
        Intrinsic::GetObject => IntrinsicInfo {
            name: "GetObject",
            signature: "Function GetObject([PathName As String], [Class As String]) As Object",
            description: "Returns a reference to an existing COM/Automation object or a file.",
        },
        Intrinsic::IIf => IntrinsicInfo {
            name: "IIf",
            signature: "Function IIf(Expression As Boolean, TruePart, FalsePart) As Variant",
            description: "Returns one of two values depending on the evaluation of an expression.",
        },
        Intrinsic::InputBox => IntrinsicInfo {
            name: "InputBox",
            signature: "Function InputBox(Prompt As String, [Title As String], [Default As String], [XPos As Long], [YPos As Long], [HelpFile As String], [Context As Long]) As String",
            description: "Displays an input dialog box and returns the entered text.",
        },
        Intrinsic::MsgBox => IntrinsicInfo {
            name: "MsgBox",
            signature: "Function MsgBox(Prompt As String, [Buttons As VbMsgBoxStyle], [Title As String], [HelpFile As String], [Context As Long]) As VbMsgBoxResult",
            description: "Displays a message dialog box and returns the button clicked by the user.",
        },
        Intrinsic::Shell => IntrinsicInfo {
            name: "Shell",
            signature: "Function Shell(PathName As String, [WindowStyle As Long]) As Long",
            description: "Runs an executable program and returns the program\u{2019}s task ID.",
        },
        Intrinsic::Switch => IntrinsicInfo {
            name: "Switch",
            signature: "Function Switch(Expr1, Value1, [Expr2, Value2], ...) As Variant",
            description: "Evaluates a list of expression/value pairs and returns the value associated with the first True expression.",
        },

        // ── FileSystem ─────────────────────────────────────────────────
        Intrinsic::Close => IntrinsicInfo {
            name: "Close",
            signature: "Sub Close([FileNumber])",
            description: "Closes one or more files opened with the Open statement.",
        },
        Intrinsic::Kill => IntrinsicInfo {
            name: "Kill",
            signature: "Sub Kill(PathName As String)",
            description: "Deletes a file from disk.",
        },
        Intrinsic::Dir => IntrinsicInfo {
            name: "Dir",
            signature: "Function Dir([PathName As String], [Attributes As VbFileAttribute]) As String",
            description: "Returns the name of a file or directory matching a pattern.",
        },
        Intrinsic::EOF => IntrinsicInfo {
            name: "EOF",
            signature: "Function EOF(FileNumber As Long) As Boolean",
            description: "Returns True if the end of a file has been reached.",
        },
        Intrinsic::FileAttr => IntrinsicInfo {
            name: "FileAttr",
            signature: "Function FileAttr(FileNumber As Long, ReturnType As Long) As Long",
            description: "Returns file mode information for an open file.",
        },
        Intrinsic::FileLen => IntrinsicInfo {
            name: "FileLen",
            signature: "Function FileLen(PathName As String) As Long",
            description: "Returns the length of a file in bytes.",
        },
        Intrinsic::FreeFile => IntrinsicInfo {
            name: "FreeFile",
            signature: "Function FreeFile([RangeNumber As Long]) As Long",
            description: "Returns the next available file number.",
        },
        Intrinsic::Get => IntrinsicInfo {
            name: "Get",
            signature: "Sub Get(FileNumber As Long, [RecNumber As Long], VarName)",
            description: "Reads data from an open disk file into a variable.",
        },
        Intrinsic::GetAttr => IntrinsicInfo {
            name: "GetAttr",
            signature: "Function GetAttr(PathName As String) As Long",
            description: "Returns the attributes of a file or directory.",
        },
        Intrinsic::Input => IntrinsicInfo {
            name: "Input",
            signature: "Function Input(Number As Long, FileNumber As Long) As String",
            description: "Reads a specified number of characters from a file.",
        },
        Intrinsic::InputB => IntrinsicInfo {
            name: "InputB",
            signature: "Function InputB(Number As Long, FileNumber As Long) As String",
            description: "Reads a specified number of bytes from a file.",
        },
        Intrinsic::LineInput => IntrinsicInfo {
            name: "Line Input",
            signature: "Sub Line Input(FileNumber As Long, VarName As String)",
            description: "Reads a single line from an open sequential file into a variable.",
        },
        Intrinsic::Loc => IntrinsicInfo {
            name: "Loc",
            signature: "Function Loc(FileNumber As Long) As Long",
            description: "Returns the current read/write position within an open file.",
        },
        Intrinsic::LOF => IntrinsicInfo {
            name: "LOF",
            signature: "Function LOF(FileNumber As Long) As Long",
            description: "Returns the size, in bytes, of an open file.",
        },
        Intrinsic::Open => IntrinsicInfo {
            name: "Open",
            signature: "Sub Open(PathName As String, Mode, [Access], [Lock], FileNumber As Long, [Len As Long])",
            description: "Opens a file for input, output, or random access.",
        },
        Intrinsic::Print => IntrinsicInfo {
            name: "Print",
            signature: "Sub Print(FileNumber As Long, OutputList)",
            description: "Writes display-formatted data to a sequential file.",
        },
        Intrinsic::Put => IntrinsicInfo {
            name: "Put",
            signature: "Sub Put(FileNumber As Long, [RecNumber As Long], VarName)",
            description: "Writes data from a variable to a disk file.",
        },
        Intrinsic::Reset => IntrinsicInfo {
            name: "Reset",
            signature: "Sub Reset()",
            description: "Closes all disk files opened with the Open statement.",
        },
        Intrinsic::Seek => IntrinsicInfo {
            name: "Seek",
            signature: "Function Seek(FileNumber As Long) As Long",
            description: "Returns or sets the current read/write position within an open file.",
        },
        Intrinsic::SetAttr => IntrinsicInfo {
            name: "SetAttr",
            signature: "Sub SetAttr(PathName As String, Attributes As VbFileAttribute)",
            description: "Sets attribute information for a file.",
        },
        Intrinsic::Write => IntrinsicInfo {
            name: "Write",
            signature: "Sub Write(FileNumber As Long, OutputList)",
            description: "Writes data to a sequential file with standard delimiters.",
        },

        // ── Core ───────────────────────────────────────────────────────
        Intrinsic::ObjPtr => IntrinsicInfo {
            name: "ObjPtr",
            signature: "Function ObjPtr(ObjectVar As Object) As Long",
            description: "Returns the address of an object reference.",
        },
        Intrinsic::StrPtr => IntrinsicInfo {
            name: "StrPtr",
            signature: "Function StrPtr(StringVar As String) As Long",
            description: "Returns the address of the string data (BSTR pointer).",
        },
        Intrinsic::VarPtr => IntrinsicInfo {
            name: "VarPtr",
            signature: "Function VarPtr(VarName) As Long",
            description: "Returns the address of a variable.",
        },

        // ── Internal dispatch (not standalone) ─────────────────────────
        Intrinsic::DebugPrint => IntrinsicInfo {
            name: "Debug.Print",
            signature: "Sub Debug.Print(OutputList)",
            description: "Prints text to the Immediate window.",
        },
        Intrinsic::ErrNumber => IntrinsicInfo {
            name: "Err.Number",
            signature: "Property Err.Number As Long",
            description: "Returns or sets a numeric value specifying an error.",
        },
        Intrinsic::ErrDescription => IntrinsicInfo {
            name: "Err.Description",
            signature: "Property Err.Description As String",
            description: "Returns or sets a string describing an error.",
        },
        Intrinsic::ErrClear => IntrinsicInfo {
            name: "Err.Clear",
            signature: "Sub Err.Clear()",
            description: "Clears all property settings of the Err object.",
        },
        Intrinsic::ErrRaise => IntrinsicInfo {
            name: "Err.Raise",
            signature: "Sub Err.Raise(Number As Long, [Source As String], [Description As String], [HelpFile As String], [HelpContext As Long])",
            description: "Generates a run-time error.",
        },
        Intrinsic::CollectionAdd => IntrinsicInfo {
            name: "Collection.Add",
            signature: "Sub Collection.Add(Item, [Key As String], [Before], [After])",
            description: "Adds a member to a Collection object.",
        },
        Intrinsic::CollectionCount => IntrinsicInfo {
            name: "Collection.Count",
            signature: "Property Collection.Count As Long",
            description: "Returns the number of objects in a Collection.",
        },
        Intrinsic::CollectionItem => IntrinsicInfo {
            name: "Collection.Item",
            signature: "Function Collection.Item(Index) As Variant",
            description: "Returns a specific member of a Collection by index or key.",
        },
        Intrinsic::CollectionRemove => IntrinsicInfo {
            name: "Collection.Remove",
            signature: "Sub Collection.Remove(Index)",
            description: "Removes a member from a Collection object.",
        },
    }
}
