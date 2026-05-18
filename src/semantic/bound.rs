use crate::frontend::ast::{BinaryOp, ExitKind, LoopConditionKind, ProcedureKind, UnaryOp};
use crate::frontend::source_text::SourceSpan;
use crate::semantic::symbols::{
    ClassSymbol, ConstantSymbol, EnumSymbol, EventSymbol, Intrinsic, ModuleSymbol,
    ModuleVariableSymbol, ProcedureSymbol, UserTypeSymbol, VariableSymbol,
};
use crate::semantic::types::TypeSymbol;

#[derive(Debug, Clone, PartialEq)]
pub struct BoundModule {
    pub symbol: ModuleSymbol,
    pub procedures: Vec<BoundProcedure>,
    pub classes: Vec<ClassSymbol>,
    pub consts: Vec<ConstantSymbol>,
    pub enums: Vec<EnumSymbol>,
    pub user_types: Vec<UserTypeSymbol>,
    pub variables: Vec<ModuleVariableSymbol>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BoundProcedure {
    pub symbol: ProcedureSymbol,
    pub body: Vec<BoundStmt>,
    pub locals: Vec<VariableSymbol>,
    pub labels: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum BoundStmt {
    Block {
        statements: Vec<BoundStmt>,
        span: SourceSpan,
    },
    Label {
        name: String,
        span: SourceSpan,
    },
    VarDecl {
        symbol: VariableSymbol,
        span: SourceSpan,
    },
    ReDim {
        target: BoundExpr,
        bounds: Vec<BoundArrayBound>,
        preserve: bool,
        span: SourceSpan,
    },
    Erase {
        target: VariableSymbol,
        span: SourceSpan,
    },
    SetAssignment {
        target: BoundExpr,
        value: BoundExpr,
        span: SourceSpan,
    },
    Assignment {
        target: BoundExpr,
        value: BoundExpr,
        span: SourceSpan,
    },
    LateBoundAssignment {
        receiver: BoundExpr,
        member: Option<String>,
        args: Vec<BoundArgument>,
        value: BoundExpr,
        span: SourceSpan,
    },
    Call {
        call: BoundCall,
        span: SourceSpan,
    },
    DebugAssert {
        condition: BoundExpr,
        condition_text: String,
        captures: Vec<BoundAssertCapture>,
        span: SourceSpan,
    },
    If {
        condition: BoundExpr,
        then_body: Vec<BoundStmt>,
        else_body: Vec<BoundStmt>,
        span: SourceSpan,
    },
    SelectCase {
        selector: BoundExpr,
        cases: Vec<BoundCaseBlock>,
        else_body: Vec<BoundStmt>,
        span: SourceSpan,
    },
    ForEach {
        variable: VariableSymbol,
        collection: BoundExpr,
        source: BoundForEachSource,
        body: Vec<BoundStmt>,
        span: SourceSpan,
    },
    With {
        target: BoundExpr,
        body: Vec<BoundStmt>,
        span: SourceSpan,
    },
    For {
        variable: VariableSymbol,
        start: BoundExpr,
        end: BoundExpr,
        step: Option<BoundExpr>,
        body: Vec<BoundStmt>,
        span: SourceSpan,
    },
    While {
        condition: BoundExpr,
        body: Vec<BoundStmt>,
        span: SourceSpan,
    },
    DoLoop {
        condition_kind: Option<LoopConditionKind>,
        condition: Option<BoundExpr>,
        test_at_top: bool,
        body: Vec<BoundStmt>,
        span: SourceSpan,
    },
    Exit {
        kind: ExitKind,
        span: SourceSpan,
    },
    OnErrorResumeNext {
        span: SourceSpan,
    },
    OnErrorGoto0 {
        span: SourceSpan,
    },
    OnErrorGotoLabel {
        label: String,
        span: SourceSpan,
    },
    GoTo {
        label: String,
        span: SourceSpan,
    },
    GoSub {
        label: String,
        span: SourceSpan,
    },
    Return {
        span: SourceSpan,
    },
    Resume {
        span: SourceSpan,
    },
    ResumeNext {
        span: SourceSpan,
    },
    ResumeLabel {
        label: String,
        span: SourceSpan,
    },
    RaiseEvent {
        event: EventSymbol,
        args: Vec<BoundArgument>,
        span: SourceSpan,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct BoundCaseBlock {
    pub values: Vec<BoundExpr>,
    pub body: Vec<BoundStmt>,
    pub span: SourceSpan,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BoundArrayBound {
    pub lower: BoundExpr,
    pub upper: BoundExpr,
    pub span: SourceSpan,
}

#[derive(Debug, Clone, PartialEq)]
pub enum BoundForEachSource {
    Array {
        element_type: TypeSymbol,
    },
    Collection {
        element_type: TypeSymbol,
    },
    Object {
        count_member: ProcedureSymbol,
        item_member: ProcedureSymbol,
        element_type: TypeSymbol,
        element_object_class: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct BoundArgument {
    pub expr: BoundExpr,
    pub by_ref: bool,
    pub span: SourceSpan,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BoundAssertCapture {
    pub name: String,
    pub expr: BoundExpr,
}

#[derive(Debug, Clone, PartialEq)]
pub enum BoundCallable {
    Procedure(ProcedureSymbol),
    Method(ProcedureSymbol),
    Intrinsic(Intrinsic),
    LateBound(Option<String>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct BoundCall {
    pub target: BoundCallable,
    pub receiver: Option<Box<BoundExpr>>,
    pub args: Vec<BoundArgument>,
    pub ty: TypeSymbol,
    pub result_object_class: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BoundExpr {
    pub kind: BoundExprKind,
    pub ty: TypeSymbol,
    pub object_class: Option<String>,
    pub span: SourceSpan,
}

#[derive(Debug, Clone, PartialEq)]
pub enum BoundExprKind {
    Variable(VariableSymbol),
    ArrayElement {
        array: Box<BoundExpr>,
        indices: Vec<BoundExpr>,
        element_type: TypeSymbol,
    },
    NewObject {
        class_name: String,
    },
    ClassObject {
        class_name: String,
    },
    BuiltinObject {
        name: String,
    },
    CurrentObject {
        class_name: String,
    },
    HostGlobalObject {
        name: String,
    },
    CallbackAddress {
        procedure: ProcedureSymbol,
    },
    EmptyLiteral,
    NullLiteral,
    NothingLiteral,
    RecordField {
        target: Box<BoundExpr>,
        field_index: usize,
        field_name: String,
        field_type: TypeSymbol,
    },
    LateBoundGet {
        receiver: Box<BoundExpr>,
        member: Option<String>,
    },
    IntegerLiteral(i64),
    DoubleLiteral(f64),
    StringLiteral(String),
    BooleanLiteral(bool),
    Call(BoundCall),
    Unary {
        op: UnaryOp,
        expr: Box<BoundExpr>,
    },
    Binary {
        left: Box<BoundExpr>,
        op: BinaryOp,
        right: Box<BoundExpr>,
    },
    TypeOfIs {
        expr: Box<BoundExpr>,
        type_name: String,
    },
    Conversion {
        expr: Box<BoundExpr>,
        target: TypeSymbol,
    },
}

impl BoundProcedure {
    pub fn kind(&self) -> ProcedureKind {
        self.symbol.kind
    }
}
