use std::collections::HashMap;

use crate::bytecode::instruction::Instruction;
use crate::bytecode::module::{
    BytecodeModule, BytecodeProcedure, ConstantValue, LocalSlot, ModuleSlot,
};
use crate::frontend::ast::{
    BinaryOp, ExitKind, LoopConditionKind, ProcedureKind, UnaryOp, VarStorage,
};
use crate::frontend::diagnostic::Diagnostic;
use crate::semantic::bound::{
    BoundArgument, BoundArrayBound, BoundCall, BoundCallable, BoundCaseBlock, BoundExpr,
    BoundExprKind, BoundForEachSource, BoundModule, BoundProcedure, BoundStmt,
};
use crate::semantic::scope::normalize_name;
use crate::semantic::symbols::{
    ClassSymbol, Intrinsic, LocalSymbol, ProcedureSymbol, StaticLocalSymbol, VariableSymbol,
};
use crate::semantic::types::TypeSymbol;

#[derive(Debug, Clone, PartialEq)]
pub struct LowerResult {
    pub module: BytecodeModule,
    pub diagnostics: Vec<Diagnostic>,
}

pub fn lower_module(module: &BoundModule) -> LowerResult {
    let mut lowerer = ModuleLowerer::new(module);
    let module = lowerer.lower_module();

    LowerResult {
        module,
        diagnostics: lowerer.diagnostics,
    }
}

struct ModuleLowerer<'a> {
    module: &'a BoundModule,
    constants: Vec<ConstantValue>,
    procedures: HashMap<String, usize>,
    module_slots: Vec<ModuleSlot>,
    global_map: HashMap<String, usize>,
    diagnostics: Vec<Diagnostic>,
}

impl<'a> ModuleLowerer<'a> {
    fn new(module: &'a BoundModule) -> Self {
        let procedures = module
            .procedures
            .iter()
            .enumerate()
            .map(|(index, procedure)| (procedure_key(&procedure.symbol), index))
            .collect();
        let module_slots = module
            .variables
            .iter()
            .cloned()
            .enumerate()
            .map(|(index, symbol)| ModuleSlot { symbol, index })
            .collect::<Vec<_>>();
        let global_map = module_slots
            .iter()
            .map(|slot| (normalize_name(&slot.symbol.name), slot.index))
            .collect();

        Self {
            module,
            constants: Vec::new(),
            procedures,
            module_slots,
            global_map,
            diagnostics: Vec::new(),
        }
    }

    fn lower_module(&mut self) -> BytecodeModule {
        let procedures = self
            .module
            .procedures
            .iter()
            .map(|procedure| self.lower_procedure(procedure))
            .collect();

        BytecodeModule {
            version: 1,
            constants: std::mem::take(&mut self.constants),
            classes: self.module.classes.clone(),
            user_types: self.module.user_types.clone(),
            module_slots: self.module_slots.clone(),
            procedures,
        }
    }

    fn lower_procedure(&mut self, procedure: &BoundProcedure) -> BytecodeProcedure {
        let current_class = procedure
            .symbol
            .owner_class
            .as_ref()
            .and_then(|name| {
                self.module
                    .classes
                    .iter()
                    .find(|class| class.name.eq_ignore_ascii_case(name))
            })
            .cloned();
        let mut context = ProcedureLowerer::new(
            procedure,
            current_class,
            &self.procedures,
            &self.global_map,
            &mut self.constants,
            &mut self.diagnostics,
        );
        context.lower_block(&procedure.body);
        context.mark_label(context.procedure_exit_label);
        match procedure.kind() {
            ProcedureKind::Sub => context.emit(Instruction::Ret),
            ProcedureKind::Function | ProcedureKind::PropertyGet => {
                if let Some(slot) = context.return_slot {
                    context.emit(Instruction::LdLocal(slot));
                    context.emit(Instruction::RetVal);
                } else {
                    context.emit(Instruction::Ret);
                }
            }
            ProcedureKind::PropertyLet | ProcedureKind::PropertySet => {
                context.emit(Instruction::Ret)
            }
        }

        let (instructions, local_slots, static_slots, max_stack) = context.finish();

        BytecodeProcedure {
            symbol: procedure.symbol.clone(),
            kind: procedure.symbol.kind,
            return_type: procedure.symbol.return_type,
            local_slots,
            static_slots,
            max_stack,
            instructions,
        }
    }
}

struct ProcedureLowerer<'a> {
    procedures: &'a HashMap<String, usize>,
    global_map: &'a HashMap<String, usize>,
    constants: &'a mut Vec<ConstantValue>,
    diagnostics: &'a mut Vec<Diagnostic>,
    instructions: Vec<LoweredInstruction>,
    local_slots: Vec<LocalSlot>,
    static_slots: Vec<LocalSlot>,
    local_map: HashMap<String, usize>,
    static_map: HashMap<String, usize>,
    arg_map: HashMap<String, usize>,
    label_map: HashMap<String, usize>,
    field_map: HashMap<String, usize>,
    return_slot: Option<usize>,
    procedure_exit_label: usize,
    next_label: usize,
    stack_depth: usize,
    max_stack: usize,
    loop_stack: Vec<(ExitKind, usize)>,
}

impl<'a> ProcedureLowerer<'a> {
    fn new(
        procedure: &'a BoundProcedure,
        current_class: Option<ClassSymbol>,
        procedures: &'a HashMap<String, usize>,
        global_map: &'a HashMap<String, usize>,
        constants: &'a mut Vec<ConstantValue>,
        diagnostics: &'a mut Vec<Diagnostic>,
    ) -> Self {
        let arg_map = procedure
            .symbol
            .params
            .iter()
            .enumerate()
            .map(|(index, parameter)| (normalize_name(&parameter.name), index))
            .collect();
        let field_map = current_class
            .as_ref()
            .map(|class| {
                class
                    .fields
                    .iter()
                    .enumerate()
                    .map(|(index, field)| (normalize_name(&field.name), index))
                    .collect()
            })
            .unwrap_or_default();

        let mut lowerer = Self {
            procedures,
            global_map,
            constants,
            diagnostics,
            instructions: Vec::new(),
            local_slots: Vec::new(),
            static_slots: Vec::new(),
            local_map: HashMap::new(),
            static_map: HashMap::new(),
            arg_map,
            label_map: HashMap::new(),
            field_map,
            return_slot: None,
            procedure_exit_label: 0,
            next_label: 0,
            stack_depth: 0,
            max_stack: 0,
            loop_stack: Vec::new(),
        };
        lowerer.procedure_exit_label = lowerer.new_label();

        for label in &procedure.labels {
            lowerer.new_named_label(label);
        }

        lowerer
    }

    fn finish(self) -> (Vec<Instruction>, Vec<LocalSlot>, Vec<LocalSlot>, usize) {
        let label_offsets = self.resolve_labels();
        let instructions = self
            .instructions
            .into_iter()
            .filter_map(|instruction| match instruction {
                LoweredInstruction::Instruction(instruction) => {
                    Some(patch_instruction(instruction, &label_offsets))
                }
                LoweredInstruction::Label(_) => None,
            })
            .collect();

        (
            instructions,
            self.local_slots,
            self.static_slots,
            self.max_stack,
        )
    }

    fn resolve_labels(&self) -> HashMap<usize, usize> {
        let mut offsets = HashMap::new();
        let mut instruction_offset = 0;

        for entry in &self.instructions {
            match entry {
                LoweredInstruction::Instruction(_) => instruction_offset += 1,
                LoweredInstruction::Label(label) => {
                    offsets.insert(*label, instruction_offset);
                }
            }
        }

        offsets
    }

    fn lower_block(&mut self, statements: &[BoundStmt]) {
        for statement in statements {
            if !matches!(statement, BoundStmt::Label { .. }) {
                self.emit(Instruction::Nop);
            }
            self.lower_stmt(statement);
        }
    }

    fn lower_stmt(&mut self, stmt: &BoundStmt) {
        match stmt {
            BoundStmt::Block { statements, .. } => self.lower_block(statements),
            BoundStmt::Label { name, .. } => self.mark_named_label(name),
            BoundStmt::VarDecl { symbol, .. } => match symbol {
                VariableSymbol::StaticLocal(local) => {
                    self.ensure_static_slot(local);
                }
                _ => {
                    self.ensure_local_slot(symbol);
                }
            },
            BoundStmt::ReDim {
                target,
                bounds,
                preserve,
                ..
            } => self.lower_redim(target, bounds, *preserve),
            BoundStmt::Erase { target, .. } => self.lower_erase(target),
            BoundStmt::SetAssignment { target, value, .. }
            | BoundStmt::Assignment { target, value, .. } => self.lower_assignment(target, value),
            BoundStmt::LateBoundAssignment {
                receiver,
                member,
                args,
                value,
                ..
            } => self.lower_late_bound_assignment(receiver, member.as_deref(), args, value),
            BoundStmt::Call { call, .. } => {
                self.lower_call(call);
                if call.ty != TypeSymbol::Void {
                    self.emit(Instruction::Pop);
                }
            }
            BoundStmt::DebugAssert {
                condition,
                condition_text,
                captures,
                ..
            } => {
                self.lower_expr(condition);
                for capture in captures {
                    self.lower_expr(&capture.expr);
                }
                self.emit(Instruction::DebugAssert {
                    expected: condition_text.clone(),
                    actuals: captures
                        .iter()
                        .map(|capture| capture.name.clone())
                        .collect(),
                });
            }
            BoundStmt::If {
                condition,
                then_body,
                else_body,
                ..
            } => self.lower_if(condition, then_body, else_body),
            BoundStmt::SelectCase {
                selector,
                cases,
                else_body,
                ..
            } => self.lower_select_case(selector, cases, else_body),
            BoundStmt::ForEach {
                variable,
                collection,
                source,
                body,
                ..
            } => self.lower_for_each(variable, collection, source, body),
            BoundStmt::With { body, .. } => self.lower_block(body),
            BoundStmt::For {
                variable,
                start,
                end,
                step,
                body,
                ..
            } => self.lower_for(variable, start, end, step.as_ref(), body),
            BoundStmt::While {
                condition, body, ..
            } => self.lower_while(condition, body),
            BoundStmt::DoLoop {
                condition_kind,
                condition,
                test_at_top,
                body,
                ..
            } => self.lower_do_loop(*condition_kind, condition.as_ref(), *test_at_top, body),
            BoundStmt::Exit { kind, .. } => self.lower_exit(*kind),
            BoundStmt::OnErrorResumeNext { .. } => self.emit(Instruction::SetErrResumeNext),
            BoundStmt::OnErrorGoto0 { .. } => self.emit(Instruction::ClearErrHandler),
            BoundStmt::OnErrorGotoLabel { label, span } => {
                if let Some(target) = self.named_label(label) {
                    self.emit(Instruction::SetErrHandler(target));
                } else {
                    self.diagnostics.push(Diagnostic::error(
                        format!("unknown error handler label `{label}`"),
                        *span,
                    ));
                }
            }
            BoundStmt::GoTo { label, span } => {
                if let Some(target) = self.named_label(label) {
                    self.emit(Instruction::Br(target));
                } else {
                    self.diagnostics.push(Diagnostic::error(
                        format!("unknown GoTo label `{label}`"),
                        *span,
                    ));
                }
            }
            BoundStmt::GoSub { label, span } => {
                if let Some(target) = self.named_label(label) {
                    self.emit(Instruction::GoSub(target));
                } else {
                    self.diagnostics.push(Diagnostic::error(
                        format!("unknown GoSub label `{label}`"),
                        *span,
                    ));
                }
            }
            BoundStmt::Return { .. } => self.emit(Instruction::ReturnLabel),
            BoundStmt::Resume { .. } => self.emit(Instruction::Resume),
            BoundStmt::ResumeNext { .. } => self.emit(Instruction::ResumeNext),
            BoundStmt::ResumeLabel { label, span } => {
                if let Some(target) = self.named_label(label) {
                    self.emit(Instruction::ResumeLabel(target));
                } else {
                    self.diagnostics.push(Diagnostic::error(
                        format!("unknown resume label `{label}`"),
                        *span,
                    ));
                }
            }
            BoundStmt::RaiseEvent { event, args, .. } => self.lower_raise_event(event, args),
        }
    }

    fn lower_redim(&mut self, target: &BoundExpr, bounds: &[BoundArrayBound], preserve: bool) {
        self.emit_assignable_ref(target);
        for bound in bounds {
            self.lower_expr(&bound.lower);
            self.lower_expr(&bound.upper);
        }
        self.emit(if preserve {
            Instruction::ReDimPreserve(bounds.len())
        } else {
            Instruction::ReDim(bounds.len())
        });
    }

    fn lower_erase(&mut self, target: &VariableSymbol) {
        self.emit_load_variable_ref(target);
        self.emit(Instruction::Erase);
    }

    fn lower_assignment(&mut self, target: &BoundExpr, value: &BoundExpr) {
        match &target.kind {
            BoundExprKind::Variable(symbol) => {
                self.lower_expr(value);
                self.emit_store_variable(symbol);
            }
            BoundExprKind::ArrayElement { array, indices, .. } => {
                self.emit_assignable_ref(array);
                for index in indices {
                    self.lower_expr(index);
                }
                self.lower_expr(value);
                self.emit(Instruction::StElem(indices.len()));
            }
            BoundExprKind::RecordField {
                target,
                field_index,
                ..
            } => {
                self.lower_expr(target);
                self.lower_expr(value);
                self.emit(Instruction::StRecordField(*field_index));
            }
            _ => unreachable!("binder only emits assignable targets"),
        }
    }

    fn emit_assignable_ref(&mut self, expr: &BoundExpr) {
        match &expr.kind {
            BoundExprKind::Variable(symbol) => self.emit_load_variable_ref(symbol),
            BoundExprKind::RecordField {
                target,
                field_index,
                ..
            } => {
                self.lower_expr(target);
                self.emit(Instruction::LdRecordFieldRef(*field_index));
            }
            _ => unreachable!("binder guarantees assignable reference targets"),
        }
    }

    fn lower_late_bound_assignment(
        &mut self,
        receiver: &BoundExpr,
        member: Option<&str>,
        args: &[BoundArgument],
        value: &BoundExpr,
    ) {
        self.lower_expr(receiver);
        for arg in args {
            self.lower_expr(&arg.expr);
        }
        self.lower_expr(value);
        self.emit(match member {
            Some(member) => Instruction::StLateMember(member.to_string(), args.len()),
            None => Instruction::StLateDefault(args.len()),
        });
    }

    fn lower_if(
        &mut self,
        condition: &BoundExpr,
        then_body: &[BoundStmt],
        else_body: &[BoundStmt],
    ) {
        let else_label = self.new_label();
        let end_label = self.new_label();

        self.lower_expr(condition);
        self.emit_branch_false(else_label);
        self.lower_block(then_body);
        if !else_body.is_empty() {
            self.emit_branch(end_label);
        }
        self.mark_label(else_label);
        self.lower_block(else_body);
        if !else_body.is_empty() {
            self.mark_label(end_label);
        }
    }

    fn lower_select_case(
        &mut self,
        selector: &BoundExpr,
        cases: &[BoundCaseBlock],
        else_body: &[BoundStmt],
    ) {
        let selector_slot = self.allocate_temp_local("$select", selector.ty);
        self.lower_expr(selector);
        self.emit(Instruction::StLocal(selector_slot));

        let end_label = self.new_label();
        let mut next_case_label = self.new_label();

        for case in cases {
            self.mark_label(next_case_label);
            let case_body_label = self.new_label();
            let case_miss_label = self.new_label();

            for value in &case.values {
                self.emit(Instruction::LdLocal(selector_slot));
                self.lower_expr(value);
                self.emit(Instruction::Eq);
                self.emit_branch_true(case_body_label);
            }

            self.emit_branch(case_miss_label);
            self.mark_label(case_body_label);
            self.lower_block(&case.body);
            self.emit_branch(end_label);
            next_case_label = case_miss_label;
        }

        self.mark_label(next_case_label);
        self.lower_block(else_body);
        self.mark_label(end_label);
    }

    fn lower_for(
        &mut self,
        variable: &VariableSymbol,
        start: &BoundExpr,
        end: &BoundExpr,
        step: Option<&BoundExpr>,
        body: &[BoundStmt],
    ) {
        self.lower_expr(start);
        self.emit_store_variable(variable);

        let end_slot = self.allocate_temp_local("$for_end", end.ty);
        self.lower_expr(end);
        self.emit(Instruction::StLocal(end_slot));

        let step_slot =
            self.allocate_temp_local("$for_step", step.map_or(variable.ty(), |expr| expr.ty));
        if let Some(step) = step {
            self.lower_expr(step);
        } else {
            let one = self.intern_constant(ConstantValue::Integer(1));
            self.emit(Instruction::LdConst(one));
            if variable.ty() != TypeSymbol::Integer {
                self.emit(Instruction::Conv(variable.ty()));
            }
        }
        self.emit(Instruction::StLocal(step_slot));

        let loop_label = self.new_label();
        let exit_label = self.new_label();
        let negative_step_label = self.new_label();
        let condition_done_label = self.new_label();
        self.loop_stack.push((ExitKind::For, exit_label));
        self.mark_label(loop_label);

        let zero = self.intern_constant(ConstantValue::Integer(0));
        self.emit(Instruction::LdLocal(step_slot));
        self.emit(Instruction::LdConst(zero));
        self.emit(Instruction::Lt);
        self.emit_branch_true(negative_step_label);

        self.emit_load_variable(variable);
        self.emit(Instruction::LdLocal(end_slot));
        self.emit(Instruction::Gt);
        self.emit_branch_true(exit_label);
        self.emit_branch(condition_done_label);

        self.mark_label(negative_step_label);
        self.emit_load_variable(variable);
        self.emit(Instruction::LdLocal(end_slot));
        self.emit(Instruction::Lt);
        self.emit_branch_true(exit_label);
        self.mark_label(condition_done_label);

        self.lower_block(body);

        self.emit_load_variable(variable);
        self.emit(Instruction::LdLocal(step_slot));
        self.emit(Instruction::Add);
        self.emit_store_variable(variable);
        self.emit_branch(loop_label);
        self.mark_label(exit_label);
        let _ = self.loop_stack.pop();
    }

    fn lower_for_each(
        &mut self,
        variable: &VariableSymbol,
        collection: &BoundExpr,
        source: &BoundForEachSource,
        body: &[BoundStmt],
    ) {
        match source {
            BoundForEachSource::Array { element_type } => {
                let collection_slot =
                    self.allocate_temp_local("$foreach_collection", TypeSymbol::Array);
                let index_slot = self.allocate_temp_local("$foreach_index", TypeSymbol::Long);
                let len_slot = self.allocate_temp_local("$foreach_len", TypeSymbol::Long);

                self.lower_expr(collection);
                self.emit(Instruction::StLocal(collection_slot));

                self.emit(Instruction::LdLocal(collection_slot));
                self.emit(Instruction::LdArrayLen);
                self.emit(Instruction::StLocal(len_slot));

                let zero = self.intern_constant(ConstantValue::Integer(0));
                self.emit(Instruction::LdConst(zero));
                self.emit(Instruction::Conv(TypeSymbol::Long));
                self.emit(Instruction::StLocal(index_slot));

                let loop_label = self.new_label();
                let exit_label = self.new_label();
                self.loop_stack.push((ExitKind::For, exit_label));
                self.mark_label(loop_label);

                self.emit(Instruction::LdLocal(index_slot));
                self.emit(Instruction::LdLocal(len_slot));
                self.emit(Instruction::Ge);
                self.emit_branch_true(exit_label);

                self.emit(Instruction::LdLocal(collection_slot));
                self.emit(Instruction::LdLocal(index_slot));
                self.emit(Instruction::LdElemLinear);
                if variable.ty() != *element_type {
                    self.emit(Instruction::Conv(variable.ty()));
                }
                self.emit_store_variable(variable);

                self.lower_block(body);

                let one = self.intern_constant(ConstantValue::Integer(1));
                self.emit(Instruction::LdLocal(index_slot));
                self.emit(Instruction::LdConst(one));
                self.emit(Instruction::Conv(TypeSymbol::Long));
                self.emit(Instruction::Add);
                self.emit(Instruction::StLocal(index_slot));
                self.emit_branch(loop_label);
                self.mark_label(exit_label);
                let _ = self.loop_stack.pop();
            }
            BoundForEachSource::Collection { element_type } => {
                let collection_slot =
                    self.allocate_temp_local("$foreach_collection", TypeSymbol::Object);
                let index_slot = self.allocate_temp_local("$foreach_index", TypeSymbol::Long);
                let end_slot = self.allocate_temp_local("$foreach_end", TypeSymbol::Long);

                self.lower_expr(collection);
                self.emit(Instruction::StLocal(collection_slot));

                self.emit(Instruction::LdLocal(collection_slot));
                self.emit(Instruction::CallIntrinsic(Intrinsic::CollectionCount, 1));
                self.emit(Instruction::Conv(TypeSymbol::Long));
                let one = self.intern_constant(ConstantValue::Integer(1));
                self.emit(Instruction::LdConst(one));
                self.emit(Instruction::Conv(TypeSymbol::Long));
                self.emit(Instruction::Add);
                self.emit(Instruction::StLocal(end_slot));

                self.emit(Instruction::LdConst(one));
                self.emit(Instruction::Conv(TypeSymbol::Long));
                self.emit(Instruction::StLocal(index_slot));

                let loop_label = self.new_label();
                let exit_label = self.new_label();
                self.loop_stack.push((ExitKind::For, exit_label));
                self.mark_label(loop_label);

                self.emit(Instruction::LdLocal(index_slot));
                self.emit(Instruction::LdLocal(end_slot));
                self.emit(Instruction::Ge);
                self.emit_branch_true(exit_label);

                self.emit(Instruction::LdLocal(collection_slot));
                self.emit(Instruction::LdLocal(index_slot));
                self.emit(Instruction::CallIntrinsic(Intrinsic::CollectionItem, 2));
                if variable.ty() != *element_type {
                    self.emit(Instruction::Conv(variable.ty()));
                }
                self.emit_store_variable(variable);

                self.lower_block(body);

                self.emit(Instruction::LdLocal(index_slot));
                self.emit(Instruction::LdConst(one));
                self.emit(Instruction::Conv(TypeSymbol::Long));
                self.emit(Instruction::Add);
                self.emit(Instruction::StLocal(index_slot));
                self.emit_branch(loop_label);
                self.mark_label(exit_label);
                let _ = self.loop_stack.pop();
            }
            BoundForEachSource::Object {
                count_member,
                item_member,
                element_type,
                ..
            } => {
                let collection_slot =
                    self.allocate_temp_local("$foreach_collection", TypeSymbol::Object);
                let index_slot = self.allocate_temp_local("$foreach_index", TypeSymbol::Long);
                let count_slot = self.allocate_temp_local("$foreach_count", TypeSymbol::Long);

                self.lower_expr(collection);
                self.emit(Instruction::StLocal(collection_slot));

                self.emit(Instruction::LdLocal(collection_slot));
                if let Some(index) = self.procedures.get(&procedure_key(count_member)) {
                    self.emit(Instruction::CallMethod(*index));
                }
                if count_member.return_type != TypeSymbol::Long {
                    self.emit(Instruction::Conv(TypeSymbol::Long));
                }
                self.emit(Instruction::StLocal(count_slot));

                let zero = self.intern_constant(ConstantValue::Integer(0));
                self.emit(Instruction::LdConst(zero));
                self.emit(Instruction::Conv(TypeSymbol::Long));
                self.emit(Instruction::StLocal(index_slot));

                let loop_label = self.new_label();
                let exit_label = self.new_label();
                self.loop_stack.push((ExitKind::For, exit_label));
                self.mark_label(loop_label);

                self.emit(Instruction::LdLocal(index_slot));
                self.emit(Instruction::LdLocal(count_slot));
                self.emit(Instruction::Ge);
                self.emit_branch_true(exit_label);

                self.emit(Instruction::LdLocal(collection_slot));
                self.emit(Instruction::LdLocal(index_slot));
                if item_member.params[0].ty != TypeSymbol::Long {
                    self.emit(Instruction::Conv(item_member.params[0].ty));
                }
                if let Some(index) = self.procedures.get(&procedure_key(item_member)) {
                    self.emit(Instruction::CallMethod(*index));
                }
                if variable.ty() != *element_type {
                    self.emit(Instruction::Conv(variable.ty()));
                }
                self.emit_store_variable(variable);

                self.lower_block(body);

                let one = self.intern_constant(ConstantValue::Integer(1));
                self.emit(Instruction::LdLocal(index_slot));
                self.emit(Instruction::LdConst(one));
                self.emit(Instruction::Conv(TypeSymbol::Long));
                self.emit(Instruction::Add);
                self.emit(Instruction::StLocal(index_slot));
                self.emit_branch(loop_label);
                self.mark_label(exit_label);
                let _ = self.loop_stack.pop();
            }
        }
    }

    fn lower_while(&mut self, condition: &BoundExpr, body: &[BoundStmt]) {
        let loop_label = self.new_label();
        let exit_label = self.new_label();
        self.mark_label(loop_label);
        self.lower_expr(condition);
        self.emit_branch_false(exit_label);
        self.lower_block(body);
        self.emit_branch(loop_label);
        self.mark_label(exit_label);
    }

    fn lower_do_loop(
        &mut self,
        condition_kind: Option<LoopConditionKind>,
        condition: Option<&BoundExpr>,
        test_at_top: bool,
        body: &[BoundStmt],
    ) {
        let loop_label = self.new_label();
        let exit_label = self.new_label();
        self.loop_stack.push((ExitKind::Do, exit_label));
        self.mark_label(loop_label);
        if test_at_top {
            self.lower_loop_condition(condition_kind, condition, exit_label);
        }
        self.lower_block(body);
        if !test_at_top {
            self.lower_loop_condition(condition_kind, condition, exit_label);
        }
        self.emit_branch(loop_label);
        self.mark_label(exit_label);
        let _ = self.loop_stack.pop();
    }

    fn lower_loop_condition(
        &mut self,
        condition_kind: Option<LoopConditionKind>,
        condition: Option<&BoundExpr>,
        exit_label: usize,
    ) {
        match (condition_kind, condition) {
            (Some(LoopConditionKind::While), Some(condition)) => {
                self.lower_expr(condition);
                self.emit_branch_false(exit_label);
            }
            (Some(LoopConditionKind::Until), Some(condition)) => {
                self.lower_expr(condition);
                self.emit_branch_true(exit_label);
            }
            _ => {}
        }
    }

    fn lower_exit(&mut self, kind: ExitKind) {
        match kind {
            ExitKind::Sub | ExitKind::Function | ExitKind::Property => {
                self.emit_branch(self.procedure_exit_label)
            }
            ExitKind::For | ExitKind::Do => {
                if let Some((_, exit_label)) = self
                    .loop_stack
                    .iter()
                    .rev()
                    .find(|(loop_kind, _)| *loop_kind == kind)
                {
                    self.emit_branch(*exit_label);
                }
            }
        }
    }

    fn lower_call(&mut self, call: &BoundCall) {
        match &call.target {
            BoundCallable::Procedure(procedure) => {
                for (index, arg) in call.args.iter().enumerate() {
                    self.lower_argument(
                        arg,
                        procedure.external.is_some(),
                        procedure.params.get(index),
                    );
                }
                if let Some(index) = self.procedures.get(&procedure_key(procedure)) {
                    self.emit(Instruction::Call(*index));
                }
            }
            BoundCallable::Method(procedure) => {
                if let Some(receiver) = &call.receiver {
                    self.lower_expr(receiver);
                }
                for (index, arg) in call.args.iter().enumerate() {
                    self.lower_argument(
                        arg,
                        procedure.external.is_some(),
                        procedure.params.get(index),
                    );
                }
                if let Some(index) = self.procedures.get(&procedure_key(procedure)) {
                    self.emit(Instruction::CallMethod(*index));
                }
            }
            BoundCallable::Intrinsic(intrinsic) => {
                for arg in &call.args {
                    self.lower_argument(arg, false, None);
                }
                self.emit(Instruction::CallIntrinsic(*intrinsic, call.args.len()));
            }
            BoundCallable::LateBound(member) => {
                if let Some(receiver) = &call.receiver {
                    self.lower_expr(receiver);
                }
                for arg in &call.args {
                    self.lower_expr(&arg.expr);
                }
                self.emit(match member {
                    Some(member) => Instruction::CallLateMember(member.clone(), call.args.len()),
                    None => Instruction::CallLateDefault(call.args.len()),
                });
            }
        }
    }

    fn lower_raise_event(
        &mut self,
        event: &crate::semantic::symbols::EventSymbol,
        args: &[BoundArgument],
    ) {
        for (index, arg) in args.iter().enumerate() {
            self.lower_argument(arg, false, event.params.get(index));
        }
        self.emit(Instruction::RaiseEvent(event.name.clone(), args.len()));
    }

    fn lower_argument(
        &mut self,
        arg: &BoundArgument,
        is_external: bool,
        param: Option<&crate::semantic::symbols::ParameterSymbol>,
    ) {
        if arg.by_ref {
            match &arg.expr.kind {
                BoundExprKind::Variable(symbol) => self.emit_load_variable_ref(symbol),
                BoundExprKind::ArrayElement { array, indices, .. } => {
                    self.emit_assignable_ref(array);
                    for index in indices {
                        self.lower_expr(index);
                    }
                    self.emit(Instruction::LdElemRef(indices.len()));
                }
                BoundExprKind::RecordField {
                    target,
                    field_index,
                    ..
                } => {
                    self.lower_expr(target);
                    self.emit(Instruction::LdRecordFieldRef(*field_index));
                }
                _ => unreachable!("binder guarantees ByRef arguments are assignable"),
            }
        } else if is_external
            && param.is_some_and(|param| param.ty == TypeSymbol::String)
            && matches!(
                arg.expr.kind,
                BoundExprKind::Variable(_) | BoundExprKind::ArrayElement { .. }
            )
        {
            match &arg.expr.kind {
                BoundExprKind::Variable(symbol) => self.emit_load_variable_ref(symbol),
                BoundExprKind::ArrayElement { array, indices, .. } => {
                    self.emit_assignable_ref(array);
                    for index in indices {
                        self.lower_expr(index);
                    }
                    self.emit(Instruction::LdElemRef(indices.len()));
                }
                _ => unreachable!(),
            }
        } else {
            self.lower_expr(&arg.expr);
        }
    }

    fn lower_expr(&mut self, expr: &BoundExpr) {
        match &expr.kind {
            BoundExprKind::Variable(symbol) => self.emit_load_variable(symbol),
            BoundExprKind::ArrayElement { array, indices, .. } => {
                self.lower_expr(array);
                for index in indices {
                    self.lower_expr(index);
                }
                self.emit(Instruction::LdElem(indices.len()));
            }
            BoundExprKind::NewObject { class_name } => {
                self.emit(Instruction::NewObject(class_name.clone()));
            }
            BoundExprKind::ClassObject { class_name } => {
                self.emit(Instruction::LdClassObject(class_name.clone()));
            }
            BoundExprKind::BuiltinObject { name } => {
                self.emit(Instruction::LdBuiltinObject(name.clone()));
            }
            BoundExprKind::CallbackAddress { procedure } => {
                if let Some(index) = self.procedures.get(&procedure_key(procedure)) {
                    self.emit(Instruction::LdCallback(*index));
                }
            }
            BoundExprKind::CurrentObject { .. } => {
                self.emit(Instruction::LdSelf);
            }
            BoundExprKind::HostGlobalObject { name } => {
                self.emit(Instruction::LdHostGlobal(name.clone()));
            }
            BoundExprKind::EmptyLiteral => {
                let index = self.intern_constant(ConstantValue::Empty);
                self.emit(Instruction::LdConst(index));
            }
            BoundExprKind::NullLiteral => {
                let index = self.intern_constant(ConstantValue::Null);
                self.emit(Instruction::LdConst(index));
            }
            BoundExprKind::NothingLiteral => {
                let index = self.intern_constant(ConstantValue::Nothing);
                self.emit(Instruction::LdConst(index));
            }
            BoundExprKind::RecordField {
                target,
                field_index,
                ..
            } => {
                self.lower_expr(target);
                self.emit(Instruction::LdRecordField(*field_index));
            }
            BoundExprKind::LateBoundGet { receiver, member } => {
                self.lower_expr(receiver);
                self.emit(match member {
                    Some(member) => Instruction::LdLateMember(member.clone()),
                    None => Instruction::LdLateDefaultMember,
                });
            }
            BoundExprKind::IntegerLiteral(value) => {
                let index = self.intern_constant(ConstantValue::Integer(*value));
                self.emit(Instruction::LdConst(index));
            }
            BoundExprKind::DoubleLiteral(value) => {
                let index = self.intern_constant(ConstantValue::Double(value.to_bits()));
                self.emit(Instruction::LdConst(index));
            }
            BoundExprKind::StringLiteral(value) => {
                let index = self.intern_constant(ConstantValue::Str(value.clone()));
                self.emit(Instruction::LdConst(index));
            }
            BoundExprKind::BooleanLiteral(value) => {
                let index = self.intern_constant(ConstantValue::Boolean(*value));
                self.emit(Instruction::LdConst(index));
            }
            BoundExprKind::Call(call) => self.lower_call(call),
            BoundExprKind::Unary { op, expr } => {
                self.lower_expr(expr);
                match op {
                    UnaryOp::Negate => self.emit(Instruction::Neg),
                    UnaryOp::Not => self.emit(Instruction::Not),
                    UnaryOp::Positive => {}
                }
            }
            BoundExprKind::Binary { left, op, right } => {
                self.lower_expr(left);
                self.lower_expr(right);
                self.emit(binary_instruction(*op));
            }
            BoundExprKind::TypeOfIs { expr, type_name } => {
                self.lower_expr(expr);
                self.emit(Instruction::TypeOfIs(type_name.clone()));
            }
            BoundExprKind::Conversion { expr, target } => {
                self.lower_expr(expr);
                self.emit(Instruction::Conv(*target));
            }
        }
    }

    fn emit_load_variable(&mut self, symbol: &VariableSymbol) {
        match symbol {
            VariableSymbol::Parameter(_) => {
                let index = self.parameter_index(symbol.name());
                self.emit(Instruction::LdArg(index));
            }
            VariableSymbol::ModuleVariable(global) => {
                let index = self.global_index(&global.name);
                self.emit(Instruction::LdGlobal(index));
            }
            VariableSymbol::StaticLocal(local) => {
                let slot = self.ensure_static_slot(local);
                self.emit(Instruction::LdStatic(slot));
            }
            VariableSymbol::Field(field) => {
                let index = self.field_index(&field.name);
                self.emit(Instruction::LdField(index));
            }
            VariableSymbol::Local(_) | VariableSymbol::FunctionReturn(_) => {
                let slot = self.ensure_local_slot(symbol);
                self.emit(Instruction::LdLocal(slot));
            }
        }
    }

    fn emit_load_variable_ref(&mut self, symbol: &VariableSymbol) {
        match symbol {
            VariableSymbol::Parameter(_) => {
                let index = self.parameter_index(symbol.name());
                self.emit(Instruction::LdArgRef(index));
            }
            VariableSymbol::ModuleVariable(global) => {
                let index = self.global_index(&global.name);
                self.emit(Instruction::LdGlobalRef(index));
            }
            VariableSymbol::StaticLocal(local) => {
                let slot = self.ensure_static_slot(local);
                self.emit(Instruction::LdStaticRef(slot));
            }
            VariableSymbol::Field(field) => {
                let index = self.field_index(&field.name);
                self.emit(Instruction::LdFieldRef(index));
            }
            VariableSymbol::Local(_) | VariableSymbol::FunctionReturn(_) => {
                let slot = self.ensure_local_slot(symbol);
                self.emit(Instruction::LdLocalRef(slot));
            }
        }
    }

    fn emit_store_variable(&mut self, symbol: &VariableSymbol) {
        match symbol {
            VariableSymbol::Parameter(_) => {
                let index = self.parameter_index(symbol.name());
                self.emit(Instruction::StArg(index));
            }
            VariableSymbol::ModuleVariable(global) => {
                let index = self.global_index(&global.name);
                self.emit(Instruction::StGlobal(index));
            }
            VariableSymbol::StaticLocal(local) => {
                let slot = self.ensure_static_slot(local);
                self.emit(Instruction::StStatic(slot));
            }
            VariableSymbol::Field(field) => {
                let index = self.field_index(&field.name);
                self.emit(Instruction::StField(index));
            }
            VariableSymbol::Local(_) | VariableSymbol::FunctionReturn(_) => {
                let slot = self.ensure_local_slot(symbol);
                self.emit(Instruction::StLocal(slot));
            }
        }
    }

    fn ensure_local_slot(&mut self, symbol: &VariableSymbol) -> usize {
        let key = local_key(symbol);
        if let Some(slot) = self.local_map.get(&key) {
            return *slot;
        }

        let slot = self.local_slots.len();
        self.local_slots.push(LocalSlot {
            symbol: symbol.clone(),
            index: slot,
        });
        self.local_map.insert(key, slot);
        if matches!(symbol, VariableSymbol::FunctionReturn(_)) {
            self.return_slot = Some(slot);
        }
        slot
    }

    fn ensure_static_slot(&mut self, symbol: &StaticLocalSymbol) -> usize {
        let key = format!("static:{}", normalize_name(&symbol.name));
        if let Some(slot) = self.static_map.get(&key) {
            return *slot;
        }

        let slot = self.static_slots.len();
        self.static_slots.push(LocalSlot {
            symbol: VariableSymbol::StaticLocal(symbol.clone()),
            index: slot,
        });
        self.static_map.insert(key, slot);
        slot
    }

    fn allocate_temp_local(&mut self, name: &str, ty: TypeSymbol) -> usize {
        let temp = VariableSymbol::Local(LocalSymbol {
            name: format!("{name}#{}", self.local_slots.len()),
            ty,
            is_implicit: true,
            storage: VarStorage::Normal,
            array_element_type: None,
            object_class: None,
            fixed_string_len: None,
        });
        self.ensure_local_slot(&temp)
    }

    fn intern_constant(&mut self, constant: ConstantValue) -> usize {
        if let Some(index) = self.constants.iter().position(|value| value == &constant) {
            return index;
        }

        let index = self.constants.len();
        self.constants.push(constant);
        index
    }

    fn new_label(&mut self) -> usize {
        let label = self.next_label;
        self.next_label += 1;
        label
    }

    fn mark_label(&mut self, label: usize) {
        self.instructions.push(LoweredInstruction::Label(label));
    }

    fn mark_named_label(&mut self, name: &str) {
        let label = self
            .named_label(name)
            .unwrap_or_else(|| self.new_named_label(name));
        self.mark_label(label);
    }

    fn named_label(&self, name: &str) -> Option<usize> {
        self.label_map.get(&normalize_name(name)).copied()
    }

    fn new_named_label(&mut self, name: &str) -> usize {
        let label = self.new_label();
        self.label_map.insert(normalize_name(name), label);
        label
    }

    fn emit_branch(&mut self, label: usize) {
        self.instructions
            .push(LoweredInstruction::Instruction(Instruction::Br(label)));
    }

    fn emit_branch_true(&mut self, label: usize) {
        self.stack_effect(-1);
        self.instructions
            .push(LoweredInstruction::Instruction(Instruction::BrTrue(label)));
    }

    fn emit_branch_false(&mut self, label: usize) {
        self.stack_effect(-1);
        self.instructions
            .push(LoweredInstruction::Instruction(Instruction::BrFalse(label)));
    }

    fn emit(&mut self, instruction: Instruction) {
        self.stack_effect(stack_delta(&instruction));
        self.instructions
            .push(LoweredInstruction::Instruction(instruction));
    }

    fn stack_effect(&mut self, delta: isize) {
        if delta.is_negative() {
            self.stack_depth = self.stack_depth.saturating_sub(delta.unsigned_abs());
        } else {
            self.stack_depth += delta as usize;
            self.max_stack = self.max_stack.max(self.stack_depth);
        }
    }

    fn parameter_index(&self, name: &str) -> usize {
        self.arg_map[&normalize_name(name)]
    }

    fn field_index(&self, name: &str) -> usize {
        self.field_map[&normalize_name(name)]
    }

    fn global_index(&self, name: &str) -> usize {
        self.global_map[&normalize_name(name)]
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum LoweredInstruction {
    Instruction(Instruction),
    Label(usize),
}

fn patch_instruction(instruction: Instruction, labels: &HashMap<usize, usize>) -> Instruction {
    match instruction {
        Instruction::Br(label) => Instruction::Br(labels[&label]),
        Instruction::BrTrue(label) => Instruction::BrTrue(labels[&label]),
        Instruction::BrFalse(label) => Instruction::BrFalse(labels[&label]),
        Instruction::GoSub(label) => Instruction::GoSub(labels[&label]),
        Instruction::SetErrHandler(label) => Instruction::SetErrHandler(labels[&label]),
        other => other,
    }
}

fn binary_instruction(op: BinaryOp) -> Instruction {
    match op {
        BinaryOp::Is => Instruction::Is,
        BinaryOp::Concat => Instruction::Concat,
        BinaryOp::Add => Instruction::Add,
        BinaryOp::Subtract => Instruction::Sub,
        BinaryOp::Multiply => Instruction::Mul,
        BinaryOp::Divide => Instruction::Div,
        BinaryOp::IntegerDivide => Instruction::IntDiv,
        BinaryOp::Power => Instruction::Pow,
        BinaryOp::Modulo => Instruction::Mod,
        BinaryOp::And => Instruction::And,
        BinaryOp::Or => Instruction::Or,
        BinaryOp::Xor => Instruction::Xor,
        BinaryOp::Equal => Instruction::Eq,
        BinaryOp::NotEqual => Instruction::Ne,
        BinaryOp::Like => Instruction::Like,
        BinaryOp::Less => Instruction::Lt,
        BinaryOp::LessEqual => Instruction::Le,
        BinaryOp::Greater => Instruction::Gt,
        BinaryOp::GreaterEqual => Instruction::Ge,
    }
}

fn stack_delta(instruction: &Instruction) -> isize {
    match instruction {
        Instruction::Nop => 0,
        Instruction::LdConst(_)
        | Instruction::NewObject(_)
        | Instruction::LdClassObject(_)
        | Instruction::LdBuiltinObject(_)
        | Instruction::LdCallback(_)
        | Instruction::LdSelf
        | Instruction::LdHostGlobal(_)
        | Instruction::LdArg(_)
        | Instruction::LdArgRef(_)
        | Instruction::LdLocal(_)
        | Instruction::LdLocalRef(_)
        | Instruction::LdStatic(_)
        | Instruction::LdStaticRef(_)
        | Instruction::LdGlobal(_)
        | Instruction::LdGlobalRef(_)
        | Instruction::LdField(_)
        | Instruction::LdFieldRef(_)
        | Instruction::LdRecordField(_)
        | Instruction::LdRecordFieldRef(_)
        | Instruction::LdLateMember(_)
        | Instruction::LdLateDefaultMember => 1,
        Instruction::StArg(_)
        | Instruction::StLocal(_)
        | Instruction::StStatic(_)
        | Instruction::StGlobal(_)
        | Instruction::StField(_)
        | Instruction::StRecordField(_)
        | Instruction::Pop => -1,
        Instruction::StLateMember(_, argc) | Instruction::StLateDefault(argc) => {
            -((*argc as isize) + 2)
        }
        Instruction::LdElem(rank) => -(*rank as isize),
        Instruction::StElem(rank) => -((*rank as isize) + 2),
        Instruction::LdElemRef(rank) => -(*rank as isize),
        Instruction::LdArrayLen => 0,
        Instruction::LdElemLinear => -1,
        Instruction::Concat
        | Instruction::Like
        | Instruction::And
        | Instruction::Or
        | Instruction::Xor
        | Instruction::Add
        | Instruction::Sub
        | Instruction::Mul
        | Instruction::Pow
        | Instruction::Div
        | Instruction::IntDiv
        | Instruction::Mod
        | Instruction::Is
        | Instruction::Eq
        | Instruction::Ne
        | Instruction::Lt
        | Instruction::Le
        | Instruction::Gt
        | Instruction::Ge => -1,
        Instruction::Neg | Instruction::Not | Instruction::Conv(_) | Instruction::TypeOfIs(_) => 0,
        Instruction::Br(_) => 0,
        Instruction::BrTrue(_) | Instruction::BrFalse(_) => -1,
        Instruction::GoSub(_) | Instruction::ReturnLabel => 0,
        Instruction::Call(_) => 0,
        Instruction::CallMethod(_) => -1,
        Instruction::CallLateMember(_, argc) | Instruction::CallLateDefault(argc) => {
            -(*argc as isize)
        }
        Instruction::CallIntrinsic(_, argc) => 1 - (*argc as isize),
        Instruction::DebugAssert { actuals, .. } => -((actuals.len() + 1) as isize),
        Instruction::RaiseEvent(_, argc) => -(*argc as isize),
        Instruction::ReDim(rank) | Instruction::ReDimPreserve(rank) => -((rank * 2) as isize),
        Instruction::Erase => -1,
        Instruction::SetErrResumeNext
        | Instruction::SetErrHandler(_)
        | Instruction::ClearErrHandler
        | Instruction::Resume
        | Instruction::ResumeNext
        | Instruction::ResumeLabel(_) => 0,
        Instruction::Ret => 0,
        Instruction::RetVal => -1,
    }
}

fn local_key(symbol: &VariableSymbol) -> String {
    match symbol {
        VariableSymbol::Local(local) => format!("local:{}", normalize_name(&local.name)),
        VariableSymbol::StaticLocal(local) => format!("static:{}", normalize_name(&local.name)),
        VariableSymbol::ModuleVariable(global) => {
            format!("global:{}", normalize_name(&global.name))
        }
        VariableSymbol::FunctionReturn(symbol) => format!("ret:{}", normalize_name(&symbol.name)),
        VariableSymbol::Parameter(parameter) => {
            format!("param:{}", normalize_name(&parameter.name))
        }
        VariableSymbol::Field(field) => format!("field:{}", normalize_name(&field.name)),
    }
}

fn procedure_key(symbol: &ProcedureSymbol) -> String {
    let owner = symbol
        .owner_class
        .as_deref()
        .map(normalize_name)
        .unwrap_or_else(|| "<module>".to_string());
    format!(
        "{owner}:{}:{}",
        symbol.kind as u8,
        normalize_name(&symbol.name)
    )
}

#[cfg(test)]
mod tests {
    use crate::bytecode::instruction::Instruction;
    use crate::lowering::lower_module;
    use crate::{bind_module, disassemble_module, parse_module};

    #[test]
    fn lowers_intrinsics_arrays_and_byref() {
        let parsed = parse_module(
            "Sub Bump(ByRef value As Integer)\nvalue = value + 1\nEnd Sub\nFunction Main() As Long\nDim values() As Integer\nReDim values(1 To 3)\nvalues(2) = 10\nBump values(2)\nMain = UBound(values)\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);

        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(lowered.diagnostics.is_empty(), "{:#?}", lowered.diagnostics);
        let main = &lowered.module.procedures[1];
        assert!(
            main.instructions
                .iter()
                .any(|instruction| matches!(instruction, Instruction::ReDim(1)))
        );
        assert!(
            main.instructions
                .iter()
                .any(|instruction| matches!(instruction, Instruction::LdElemRef(1)))
        );
        assert!(
            main.instructions
                .iter()
                .any(|instruction| matches!(instruction, Instruction::CallIntrinsic(_, _)))
        );
    }

    #[test]
    fn disassembler_shows_new_instructions() {
        let parsed = parse_module(
            "Function Main() As Long\nDim values() As Integer\nReDim values(1 To 2)\nMain = LBound(values)\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        let lowered = lower_module(&bound.module);
        let output = disassemble_module(&lowered.module);

        assert!(output.contains("ReDim 1"));
        assert!(output.contains("CallIntrinsic LBound 1"));
    }
}
