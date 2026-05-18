use crate::frontend::source_text::SourceSpan;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Module {
    pub options: Vec<ModuleOption>,
    pub members: Vec<ModuleMember>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModuleOption {
    Explicit(SourceSpan),
    Base(i64, SourceSpan),
    Compare(String, SourceSpan),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModuleMember {
    Procedure(ProcedureDecl),
    Class(ClassDecl),
    Const(ConstDecl),
    Enum(EnumDecl),
    Type(TypeDecl),
    Var(VarDecl),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessModifier {
    Public,
    Private,
    Friend,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VarStorage {
    Normal,
    Static,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConstDecl {
    pub access: Option<AccessModifier>,
    pub name: String,
    pub type_name: Option<TypeName>,
    pub value: Expr,
    pub span: SourceSpan,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnumDecl {
    pub access: Option<AccessModifier>,
    pub name: String,
    pub members: Vec<EnumMember>,
    pub span: SourceSpan,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnumMember {
    pub name: String,
    pub value: Option<Expr>,
    pub span: SourceSpan,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeDecl {
    pub name: String,
    pub fields: Vec<TypeField>,
    pub span: SourceSpan,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeField {
    pub name: String,
    pub is_dynamic_array: bool,
    pub array_bounds: Option<Vec<ArrayBound>>,
    pub type_name: Option<TypeName>,
    pub span: SourceSpan,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassDecl {
    pub name: String,
    pub implements: Vec<String>,
    pub events: Vec<EventDecl>,
    pub members: Vec<ClassMember>,
    pub span: SourceSpan,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClassMember {
    Field(VarDecl),
    Procedure(ProcedureDecl),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventDecl {
    pub name: String,
    pub params: Vec<Parameter>,
    pub span: SourceSpan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcedureKind {
    Sub,
    Function,
    PropertyGet,
    PropertyLet,
    PropertySet,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamMode {
    ByVal,
    ByRef,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcedureDecl {
    pub access: Option<AccessModifier>,
    pub is_static: bool,
    pub kind: ProcedureKind,
    pub name: String,
    pub params: Vec<Parameter>,
    pub return_type: Option<TypeName>,
    pub return_is_dynamic_array: bool,
    pub body: Vec<Stmt>,
    pub external: Option<ExternalDecl>,
    pub span: SourceSpan,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalDecl {
    pub lib_name: String,
    pub alias: Option<String>,
    pub span: SourceSpan,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parameter {
    pub name: String,
    pub mode: ParamMode,
    pub is_optional: bool,
    pub is_param_array: bool,
    pub is_dynamic_array: bool,
    pub type_name: Option<TypeName>,
    pub default_value: Option<Expr>,
    pub span: SourceSpan,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeName {
    pub name: String,
    pub fixed_length: Option<usize>,
    pub span: SourceSpan,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallArg {
    pub name: Option<String>,
    pub value: Expr,
    pub span: SourceSpan,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArrayBound {
    pub lower: Option<Expr>,
    pub upper: Expr,
    pub span: SourceSpan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoopConditionKind {
    While,
    Until,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitKind {
    Sub,
    Function,
    Property,
    For,
    Do,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stmt {
    Label {
        name: String,
        span: SourceSpan,
    },
    Const(ConstDecl),
    VarDecl(VarDecl),
    VarDeclGroup {
        decls: Vec<VarDecl>,
        span: SourceSpan,
    },
    ReDim {
        preserve: bool,
        target: Expr,
        bounds: Vec<ArrayBound>,
        type_name: Option<TypeName>,
        span: SourceSpan,
    },
    Erase {
        target: Expr,
        span: SourceSpan,
    },
    SetAssignment {
        target: Expr,
        value: Expr,
        span: SourceSpan,
    },
    Assignment {
        target: Expr,
        value: Expr,
        span: SourceSpan,
    },
    Call {
        callee: Expr,
        args: Vec<CallArg>,
        span: SourceSpan,
    },
    If {
        condition: Expr,
        then_body: Vec<Stmt>,
        else_body: Vec<Stmt>,
        span: SourceSpan,
    },
    SelectCase {
        selector: Expr,
        cases: Vec<CaseBlock>,
        else_body: Vec<Stmt>,
        span: SourceSpan,
    },
    For {
        variable: String,
        start: Expr,
        end: Expr,
        step: Option<Expr>,
        body: Vec<Stmt>,
        span: SourceSpan,
    },
    ForEach {
        variable: String,
        collection: Expr,
        body: Vec<Stmt>,
        span: SourceSpan,
    },
    While {
        condition: Expr,
        body: Vec<Stmt>,
        span: SourceSpan,
    },
    DoLoop {
        condition_kind: Option<LoopConditionKind>,
        condition: Option<Expr>,
        test_at_top: bool,
        body: Vec<Stmt>,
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
    OnGoto {
        selector: Expr,
        labels: Vec<String>,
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
    With {
        target: Expr,
        body: Vec<Stmt>,
        span: SourceSpan,
    },
    RaiseEvent {
        name: String,
        args: Vec<CallArg>,
        span: SourceSpan,
    },
}

impl Stmt {
    pub fn span(&self) -> SourceSpan {
        match self {
            Stmt::Label { span, .. }
            | Stmt::Const(ConstDecl { span, .. })
            | Stmt::ReDim { span, .. }
            | Stmt::Erase { span, .. }
            | Stmt::SetAssignment { span, .. }
            | Stmt::Assignment { span, .. }
            | Stmt::Call { span, .. }
            | Stmt::If { span, .. }
            | Stmt::SelectCase { span, .. }
            | Stmt::For { span, .. }
            | Stmt::ForEach { span, .. }
            | Stmt::While { span, .. }
            | Stmt::DoLoop { span, .. }
            | Stmt::Exit { span, .. }
            | Stmt::OnErrorResumeNext { span }
            | Stmt::OnErrorGoto0 { span }
            | Stmt::OnErrorGotoLabel { span, .. }
            | Stmt::OnGoto { span, .. }
            | Stmt::GoTo { span, .. }
            | Stmt::GoSub { span, .. }
            | Stmt::Return { span }
            | Stmt::Resume { span }
            | Stmt::ResumeNext { span }
            | Stmt::ResumeLabel { span, .. }
            | Stmt::With { span, .. }
            | Stmt::RaiseEvent { span, .. }
            | Stmt::VarDeclGroup { span, .. } => *span,
            Stmt::VarDecl(decl) => decl.span,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseBlock {
    pub values: Vec<Expr>,
    pub body: Vec<Stmt>,
    pub span: SourceSpan,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VarDecl {
    pub access: Option<AccessModifier>,
    pub with_events: bool,
    pub storage: VarStorage,
    pub name: String,
    pub auto_new: bool,
    pub is_dynamic_array: bool,
    pub array_bounds: Option<Vec<ArrayBound>>,
    pub type_name: Option<TypeName>,
    pub span: SourceSpan,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Expr {
    Identifier {
        name: String,
        span: SourceSpan,
    },
    IntegerLiteral {
        value: i64,
        span: SourceSpan,
    },
    FloatLiteral {
        value: String,
        span: SourceSpan,
    },
    StringLiteral {
        value: String,
        span: SourceSpan,
    },
    BooleanLiteral {
        value: bool,
        span: SourceSpan,
    },
    NewObject {
        class_name: String,
        span: SourceSpan,
    },
    AddressOf {
        procedure_name: String,
        span: SourceSpan,
    },
    TypeOfIs {
        expr: Box<Expr>,
        type_name: String,
        span: SourceSpan,
    },
    MemberAccess {
        target: Box<Expr>,
        member: String,
        span: SourceSpan,
    },
    Invocation {
        target: Box<Expr>,
        args: Vec<CallArg>,
        span: SourceSpan,
    },
    Unary {
        op: UnaryOp,
        expr: Box<Expr>,
        span: SourceSpan,
    },
    Binary {
        left: Box<Expr>,
        op: BinaryOp,
        right: Box<Expr>,
        span: SourceSpan,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Literal {
    Integer(i64),
    Double(String),
    String(String),
    Boolean(bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Negate,
    Positive,
    Not,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    Is,
    Concat,
    Add,
    Subtract,
    Multiply,
    Divide,
    IntegerDivide,
    Power,
    Modulo,
    And,
    Or,
    Xor,
    Equal,
    NotEqual,
    Like,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
}

impl Expr {
    pub fn span(&self) -> SourceSpan {
        match self {
            Expr::Identifier { span, .. }
            | Expr::IntegerLiteral { span, .. }
            | Expr::FloatLiteral { span, .. }
            | Expr::StringLiteral { span, .. }
            | Expr::BooleanLiteral { span, .. }
            | Expr::NewObject { span, .. }
            | Expr::AddressOf { span, .. }
            | Expr::TypeOfIs { span, .. }
            | Expr::MemberAccess { span, .. }
            | Expr::Invocation { span, .. }
            | Expr::Unary { span, .. }
            | Expr::Binary { span, .. } => *span,
        }
    }

    pub fn as_literal(&self) -> Option<Literal> {
        match self {
            Expr::IntegerLiteral { value, .. } => Some(Literal::Integer(*value)),
            Expr::FloatLiteral { value, .. } => Some(Literal::Double(value.clone())),
            Expr::StringLiteral { value, .. } => Some(Literal::String(value.clone())),
            Expr::BooleanLiteral { value, .. } => Some(Literal::Boolean(*value)),
            Expr::Unary {
                op: UnaryOp::Negate,
                expr,
                ..
            } => match expr.as_literal()? {
                Literal::Integer(value) => Some(Literal::Integer(-value)),
                Literal::Double(value) => Some(Literal::Double(format!(
                    "-{}",
                    value.trim_start_matches('-')
                ))),
                _ => None,
            },
            _ => None,
        }
    }
}
