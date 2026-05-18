pub mod bytecode;
pub mod excel;
pub mod frontend;
pub mod host;
pub mod lowering;
pub mod lsp;
pub mod runtime;
pub mod semantic;
pub mod vm;

pub use bytecode::disassembler::disassemble_module;
pub use bytecode::instruction::{Instruction, OpCode};
pub use bytecode::module::{BytecodeModule, BytecodeProcedure, ConstantValue, LocalSlot};
pub use excel::host::ExcelAutomationHost;
pub use frontend::ast::{
    AccessModifier, ArrayBound, BinaryOp, CallArg, CaseBlock, ConstDecl, EnumDecl, EnumMember,
    Expr, Literal, Module, ModuleMember, ModuleOption, ParamMode, Parameter, ProcedureDecl,
    ProcedureKind, Stmt, TypeDecl, TypeField, TypeName, UnaryOp, VarDecl, VarStorage,
};
pub use frontend::ast_printer::AstPrinter;
pub use frontend::conditional::{
    ConditionalCompileOptions, ConditionalCompileResult, ConditionalValue, preprocess_conditionals,
};
pub use frontend::diagnostic::{Diagnostic, Severity};
pub use frontend::lexer::lex;
pub use frontend::parser::{parse_module, parse_module_with_options};
pub use frontend::source_text::{SourceLocation, SourceSpan, SourceText};
pub use host::{
    HostError, HostResult, HostRuntime, HostSession, ProjectCompileResult, ProjectDefinition,
    ProjectDiagnostic, ProjectFile, ProjectFileKind, ProjectForm, ProjectStartup,
    compile_input_path, compile_input_path_in_excel_runtime,
    compile_input_path_in_excel_runtime_default, compile_input_path_in_runtime,
    compile_input_path_with_options, parse_vbp_project, run_input_path,
    run_input_path_in_excel_runtime, run_input_path_in_excel_runtime_default,
    run_input_path_in_runtime, run_input_path_with_options,
};
pub use lowering::{LowerResult, lower_module};
pub use lsp::{
    AnalyzedDocument, CompletionItem, DocumentSymbolInfo, HoverInfo, PreparedDocumentKind,
    ProjectContext, SymbolDefinition, SymbolKindInfo, analyze_document,
    analyze_document_in_project, build_project_context,
};
pub use runtime::automation::{AutomationHost, AutomationRegistry, NullAutomationHost};
pub use runtime::com_adapter_contract::{
    ComAdapterContract, ComDispatchMember, ComEventInvocation, ComInvocationKind,
};
pub use runtime::com_object_adapter::ComObjectAdapter;
pub use runtime::conversion::convert_value;
pub use runtime::internal_object_adapter::InternalObjectAdapter;
pub use runtime::object_adapter::{
    ObjectAdapter, ObjectBuiltinDispatch, ObjectComDispatch, ObjectFieldDispatch,
    ObjectGetDispatch, ObjectInvokeDispatch, ObjectProcedureDispatch, ObjectSetDispatch,
};
pub use runtime::reference_cell::ReferenceCell;
pub use runtime::value::{Value, VariantValue};
pub use semantic::binder::{
    BindResult, bind_module, bind_module_with_com_context, bind_module_with_com_types,
};
pub use semantic::bound::{BoundExpr, BoundModule, BoundProcedure, BoundStmt};
pub use semantic::library::{
    LibraryFamily, LibrarySupport, intrinsic_library_family, intrinsic_return_type,
    intrinsic_support, library_family_label, unsupported_intrinsic_message,
};
pub use semantic::symbols::{
    AutomationGlobalInfo, ComMemberInfo, ComTypeInfo, ConstantSymbol, ConstantValueSymbol,
    EnumMemberSymbol, EnumSymbol, Intrinsic, LocalSymbol, ModuleSymbol, ModuleVariableSymbol,
    ParameterSymbol, ProcedureSymbol, StaticLocalSymbol, UserFieldSymbol, UserTypeSymbol,
    VariableSymbol,
};
pub use semantic::types::TypeSymbol;
pub use vm::{ExecutionResult, Vm, VmError, VmResult};
