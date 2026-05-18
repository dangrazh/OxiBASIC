use crate::bytecode::instruction::Instruction;
use crate::bytecode::module::{BytecodeModule, ConstantValue};

pub fn disassemble_module(module: &BytecodeModule) -> String {
    let mut output = String::new();
    output.push_str(&format!("BytecodeModule v{}\n", module.version));

    if !module.constants.is_empty() {
        output.push_str("Constants:\n");
        for (index, constant) in module.constants.iter().enumerate() {
            output.push_str(&format!("  [{index}] {}\n", format_constant(constant)));
        }
    }

    if !module.classes.is_empty() {
        output.push_str("Classes:\n");
        for class in &module.classes {
            output.push_str(&format!("  Class {}\n", class.name));
            for (index, field) in class.fields.iter().enumerate() {
                output.push_str(&format!("    [{index}] {} As {}\n", field.name, field.ty));
            }
        }
    }

    if !module.user_types.is_empty() {
        output.push_str("Types:\n");
        for user_type in &module.user_types {
            output.push_str(&format!("  Type {}\n", user_type.name));
            for (index, field) in user_type.fields.iter().enumerate() {
                output.push_str(&format!("    [{index}] {} As {}\n", field.name, field.ty));
            }
        }
    }

    if !module.module_slots.is_empty() {
        output.push_str("ModuleVars:\n");
        for slot in &module.module_slots {
            output.push_str(&format!(
                "  [{}] {} As {}\n",
                slot.index, slot.symbol.name, slot.symbol.ty
            ));
        }
    }

    for (index, procedure) in module.procedures.iter().enumerate() {
        output.push_str(&format!(
            "Procedure {index}: {} {:?}\n",
            procedure.symbol.name, procedure.kind
        ));
        output.push_str(&format!("  Return: {}\n", procedure.return_type));
        output.push_str(&format!("  MaxStack: {}\n", procedure.max_stack));
        if !procedure.local_slots.is_empty() {
            output.push_str("  Locals:\n");
            for slot in &procedure.local_slots {
                output.push_str(&format!(
                    "    [{}] {} As {}\n",
                    slot.index,
                    slot.symbol.name(),
                    slot.symbol.ty()
                ));
            }
        }
        if !procedure.static_slots.is_empty() {
            output.push_str("  StaticLocals:\n");
            for slot in &procedure.static_slots {
                output.push_str(&format!(
                    "    [{}] {} As {}\n",
                    slot.index,
                    slot.symbol.name(),
                    slot.symbol.ty()
                ));
            }
        }

        output.push_str("  Code:\n");
        for (offset, instruction) in procedure.instructions.iter().enumerate() {
            output.push_str(&format!(
                "    {offset:04}: {}\n",
                format_instruction(instruction)
            ));
        }
    }

    output
}

fn format_constant(constant: &ConstantValue) -> String {
    match constant {
        ConstantValue::Integer(value) => value.to_string(),
        ConstantValue::Double(bits) => f64::from_bits(*bits).to_string(),
        ConstantValue::Str(value) => format!("{value:?}"),
        ConstantValue::Boolean(value) => value.to_string(),
        ConstantValue::Empty => "Empty".to_string(),
        ConstantValue::Null => "Null".to_string(),
        ConstantValue::Nothing => "Nothing".to_string(),
    }
}

fn format_instruction(instruction: &Instruction) -> String {
    match instruction {
        Instruction::Nop => "Nop".to_string(),
        Instruction::LdConst(index) => format!("LdConst {index}"),
        Instruction::NewObject(class_name) => format!("NewObject {class_name}"),
        Instruction::LdClassObject(class_name) => format!("LdClassObject {class_name}"),
        Instruction::LdBuiltinObject(name) => format!("LdBuiltinObject {name}"),
        Instruction::LdCallback(index) => format!("LdCallback {index}"),
        Instruction::LdSelf => "LdSelf".to_string(),
        Instruction::LdHostGlobal(name) => format!("LdHostGlobal {name}"),
        Instruction::LdArg(index) => format!("LdArg {index}"),
        Instruction::StArg(index) => format!("StArg {index}"),
        Instruction::LdArgRef(index) => format!("LdArgRef {index}"),
        Instruction::LdLocal(index) => format!("LdLocal {index}"),
        Instruction::StLocal(index) => format!("StLocal {index}"),
        Instruction::LdLocalRef(index) => format!("LdLocalRef {index}"),
        Instruction::LdStatic(index) => format!("LdStatic {index}"),
        Instruction::StStatic(index) => format!("StStatic {index}"),
        Instruction::LdStaticRef(index) => format!("LdStaticRef {index}"),
        Instruction::LdGlobal(index) => format!("LdGlobal {index}"),
        Instruction::StGlobal(index) => format!("StGlobal {index}"),
        Instruction::LdGlobalRef(index) => format!("LdGlobalRef {index}"),
        Instruction::LdField(index) => format!("LdField {index}"),
        Instruction::StField(index) => format!("StField {index}"),
        Instruction::LdFieldRef(index) => format!("LdFieldRef {index}"),
        Instruction::LdRecordField(index) => format!("LdRecordField {index}"),
        Instruction::StRecordField(index) => format!("StRecordField {index}"),
        Instruction::LdRecordFieldRef(index) => format!("LdRecordFieldRef {index}"),
        Instruction::LdLateMember(name) => format!("LdLateMember {name}"),
        Instruction::LdLateDefaultMember => "LdLateDefaultMember".to_string(),
        Instruction::StLateMember(name, argc) => format!("StLateMember {name} {argc}"),
        Instruction::StLateDefault(argc) => format!("StLateDefault {argc}"),
        Instruction::LdElem(rank) => format!("LdElem {rank}"),
        Instruction::StElem(rank) => format!("StElem {rank}"),
        Instruction::LdElemRef(rank) => format!("LdElemRef {rank}"),
        Instruction::LdArrayLen => "LdArrayLen".to_string(),
        Instruction::LdElemLinear => "LdElemLinear".to_string(),
        Instruction::Concat => "Concat".to_string(),
        Instruction::Like => "Like".to_string(),
        Instruction::Add => "Add".to_string(),
        Instruction::Sub => "Sub".to_string(),
        Instruction::Mul => "Mul".to_string(),
        Instruction::Pow => "Pow".to_string(),
        Instruction::Div => "Div".to_string(),
        Instruction::IntDiv => "IntDiv".to_string(),
        Instruction::Neg => "Neg".to_string(),
        Instruction::Not => "Not".to_string(),
        Instruction::And => "And".to_string(),
        Instruction::Or => "Or".to_string(),
        Instruction::Xor => "Xor".to_string(),
        Instruction::Is => "Is".to_string(),
        Instruction::Eq => "Eq".to_string(),
        Instruction::Ne => "Ne".to_string(),
        Instruction::Lt => "Lt".to_string(),
        Instruction::Le => "Le".to_string(),
        Instruction::Gt => "Gt".to_string(),
        Instruction::Ge => "Ge".to_string(),
        Instruction::Mod => "Mod".to_string(),
        Instruction::Conv(ty) => format!("Conv {ty}"),
        Instruction::TypeOfIs(type_name) => format!("TypeOfIs {type_name}"),
        Instruction::Br(target) => format!("Br {target}"),
        Instruction::BrTrue(target) => format!("BrTrue {target}"),
        Instruction::BrFalse(target) => format!("BrFalse {target}"),
        Instruction::GoSub(target) => format!("GoSub {target}"),
        Instruction::ReturnLabel => "ReturnLabel".to_string(),
        Instruction::Call(index) => format!("Call {index}"),
        Instruction::CallMethod(index) => format!("CallMethod {index}"),
        Instruction::CallLateMember(name, argc) => format!("CallLateMember {name} {argc}"),
        Instruction::CallLateDefault(argc) => format!("CallLateDefault {argc}"),
        Instruction::CallIntrinsic(intrinsic, argc) => {
            format!("CallIntrinsic {intrinsic:?} {argc}")
        }
        Instruction::DebugAssert { expected, actuals } => {
            format!("DebugAssert {expected} => {}", actuals.join(", "))
        }
        Instruction::ReDim(rank) => format!("ReDim {rank}"),
        Instruction::ReDimPreserve(rank) => format!("ReDimPreserve {rank}"),
        Instruction::Erase => "Erase".to_string(),
        Instruction::SetErrResumeNext => "SetErrResumeNext".to_string(),
        Instruction::SetErrHandler(target) => format!("SetErrHandler {target}"),
        Instruction::ClearErrHandler => "ClearErrHandler".to_string(),
        Instruction::Resume => "Resume".to_string(),
        Instruction::ResumeNext => "ResumeNext".to_string(),
        Instruction::ResumeLabel(target) => format!("ResumeLabel {target}"),
        Instruction::RaiseEvent(name, argc) => format!("RaiseEvent {name} {argc}"),
        Instruction::Pop => "Pop".to_string(),
        Instruction::Ret => "Ret".to_string(),
        Instruction::RetVal => "RetVal".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use crate::bytecode::disassembler::disassemble_module;
    use crate::bytecode::instruction::Instruction;
    use crate::bytecode::module::{BytecodeModule, BytecodeProcedure};
    use crate::frontend::ast::ProcedureKind;
    use crate::semantic::symbols::ProcedureSymbol;
    use crate::semantic::types::TypeSymbol;

    #[test]
    fn prints_procedure_and_code() {
        let module = BytecodeModule {
            version: 1,
            constants: vec![],
            classes: vec![],
            user_types: vec![],
            module_slots: vec![],
            procedures: vec![BytecodeProcedure {
                symbol: ProcedureSymbol {
                    access: None,
                    is_static: false,
                    name: "Main".to_string(),
                    kind: ProcedureKind::Sub,
                    params: vec![],
                    return_type: TypeSymbol::Void,
                    return_object_class: None,
                    owner_class: None,
                    external: None,
                },
                kind: ProcedureKind::Sub,
                return_type: TypeSymbol::Void,
                local_slots: vec![],
                static_slots: vec![],
                max_stack: 1,
                instructions: vec![Instruction::Ret],
            }],
        };

        let output = disassemble_module(&module);
        assert!(output.contains("Procedure 0: Main Sub"));
        assert!(output.contains("0000: Ret"));
    }
}
