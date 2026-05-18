use crate::bytecode::instruction::Instruction;
use crate::frontend::ast::ProcedureKind;
use crate::semantic::symbols::{
    ClassSymbol, ModuleVariableSymbol, ProcedureSymbol, UserTypeSymbol, VariableSymbol,
};
use crate::semantic::types::TypeSymbol;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BytecodeModule {
    pub version: u32,
    pub constants: Vec<ConstantValue>,
    pub classes: Vec<ClassSymbol>,
    pub user_types: Vec<UserTypeSymbol>,
    pub module_slots: Vec<ModuleSlot>,
    pub procedures: Vec<BytecodeProcedure>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConstantValue {
    Integer(i64),
    Double(u64),
    Str(String),
    Boolean(bool),
    Empty,
    Null,
    Nothing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalSlot {
    pub symbol: VariableSymbol,
    pub index: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleSlot {
    pub symbol: ModuleVariableSymbol,
    pub index: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BytecodeProcedure {
    pub symbol: ProcedureSymbol,
    pub kind: ProcedureKind,
    pub return_type: TypeSymbol,
    pub local_slots: Vec<LocalSlot>,
    pub static_slots: Vec<LocalSlot>,
    pub max_stack: usize,
    pub instructions: Vec<Instruction>,
}
