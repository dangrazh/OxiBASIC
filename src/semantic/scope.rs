use std::collections::HashMap;

use crate::semantic::symbols::VariableSymbol;

#[derive(Debug, Clone, Default)]
pub struct ProcedureScope {
    variables: HashMap<String, VariableSymbol>,
}

impl ProcedureScope {
    pub fn insert(&mut self, symbol: VariableSymbol) -> Option<VariableSymbol> {
        self.variables.insert(normalize_name(symbol.name()), symbol)
    }

    pub fn lookup(&self, name: &str) -> Option<&VariableSymbol> {
        self.variables.get(&normalize_name(name))
    }
}

pub fn normalize_name(name: &str) -> String {
    name.to_ascii_lowercase()
}
