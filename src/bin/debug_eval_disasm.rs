use std::path::Path;

use vba::{compile_input_path_in_excel_runtime_default, disassemble_module};

fn main() {
    let path = Path::new(r"C:\codex\vba\tmp_stdlambda_direct.vbp");
    let compiled = compile_input_path_in_excel_runtime_default(path).unwrap();
    println!("{}", compiled.diagnostics.len());
    let module = &compiled.module;
    for (i, constant) in module.constants.iter().enumerate() {
        println!("const[{i}] = {:?}", constant);
    }
    for (index, procedure) in module.procedures.iter().enumerate() {
        if procedure.symbol.name.eq_ignore_ascii_case("evaluate") {
            println!("procedure index={index} name={}", procedure.symbol.name);
            for local in &procedure.local_slots {
                println!("local[{}] {}", local.index, local.symbol.name());
            }
            for (offset, instruction) in procedure.instructions.iter().enumerate() {
                if (1600..=1675).contains(&offset) {
                    println!("{offset:04}: {:?}", instruction);
                }
            }
        }
    }
    let _ = disassemble_module(module);
}
