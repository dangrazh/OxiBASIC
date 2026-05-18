use crate::frontend::ast::{
    CallArg, ClassDecl, ClassMember, Expr, Module, ModuleMember, ProcedureDecl, ProcedureKind,
    Stmt, VarDecl,
};

#[derive(Debug, Default)]
pub struct AstPrinter {
    output: String,
}

impl AstPrinter {
    pub fn print_module(mut self, module: &Module) -> String {
        for option in &module.options {
            self.line(0, &format!("Option {option:?}"));
        }

        for member in &module.members {
            match member {
                ModuleMember::Procedure(procedure) => self.print_procedure(procedure),
                ModuleMember::Class(class) => self.print_class(class),
                ModuleMember::Type(type_decl) => {
                    self.line(0, &format!("Type {}", type_decl.name));
                    for field in &type_decl.fields {
                        self.line(1, &field.name);
                    }
                }
                ModuleMember::Var(var) => self.line(0, &format!("Var {}", var.name)),
                ModuleMember::Const(const_decl) => {
                    self.line(
                        0,
                        &format!(
                            "Const {} = {}",
                            const_decl.name,
                            self.expr_text(&const_decl.value)
                        ),
                    );
                }
                ModuleMember::Enum(enum_decl) => {
                    self.line(0, &format!("Enum {}", enum_decl.name));
                    for member in &enum_decl.members {
                        let text = member
                            .value
                            .as_ref()
                            .map(|value| format!("{} = {}", member.name, self.expr_text(value)))
                            .unwrap_or_else(|| member.name.clone());
                        self.line(1, &text);
                    }
                }
            }
        }

        self.output
    }

    fn print_class(&mut self, class: &ClassDecl) {
        self.line(0, &format!("Class {}", class.name));
        for interface in &class.implements {
            self.line(1, &format!("Implements {}", interface));
        }
        for event_decl in &class.events {
            self.line(1, &format!("Event {}", event_decl.name));
        }
        for member in &class.members {
            match member {
                ClassMember::Field(field) => self.line(
                    1,
                    &format!(
                        "{}{}{}",
                        if field.access.is_some() { "" } else { "Dim " },
                        if field.with_events { "WithEvents " } else { "" },
                        field.name
                    ),
                ),
                ClassMember::Procedure(procedure) => self.print_procedure_at_indent(1, procedure),
            }
        }
    }

    fn print_procedure(&mut self, procedure: &ProcedureDecl) {
        self.print_procedure_at_indent(0, procedure);
    }

    fn print_procedure_at_indent(&mut self, indent: usize, procedure: &ProcedureDecl) {
        let kind = match procedure.kind {
            ProcedureKind::Sub => "Sub",
            ProcedureKind::Function => "Function",
            ProcedureKind::PropertyGet => "Property Get",
            ProcedureKind::PropertyLet => "Property Let",
            ProcedureKind::PropertySet => "Property Set",
        };

        self.line(indent, &format!("{kind} {}", procedure.name));
        for statement in &procedure.body {
            self.print_stmt(indent + 1, statement);
        }
    }

    fn print_stmt(&mut self, indent: usize, stmt: &Stmt) {
        match stmt {
            Stmt::Label { name, .. } => self.line(indent, &format!("Label {name}:")),
            Stmt::Const(decl) => {
                self.line(
                    indent,
                    &format!("Const {} = {}", decl.name, self.expr_text(&decl.value)),
                );
            }
            Stmt::VarDecl(VarDecl { name, .. }) => self.line(indent, &format!("Dim {name}")),
            Stmt::VarDeclGroup { decls, .. } => {
                for decl in decls {
                    self.line(indent, &format!("Dim {}", decl.name));
                }
            }
            Stmt::ReDim {
                preserve,
                target,
                bounds,
                ..
            } => {
                let keyword = if *preserve { "ReDim Preserve" } else { "ReDim" };
                let bounds = bounds
                    .iter()
                    .map(|bound| match &bound.lower {
                        Some(lower) => {
                            format!(
                                "{} To {}",
                                self.expr_text(lower),
                                self.expr_text(&bound.upper)
                            )
                        }
                        None => self.expr_text(&bound.upper),
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                self.line(
                    indent,
                    &format!("{keyword} {}({bounds})", self.expr_text(target)),
                );
            }
            Stmt::Erase { target, .. } => {
                self.line(indent, &format!("Erase {}", self.expr_text(target)));
            }
            Stmt::SetAssignment { target, value, .. } => {
                self.line(
                    indent,
                    &format!("Set {} = {}", self.expr_text(target), self.expr_text(value)),
                );
            }
            Stmt::Assignment { target, value, .. } => {
                self.line(
                    indent,
                    &format!(
                        "Assign {} = {}",
                        self.expr_text(target),
                        self.expr_text(value)
                    ),
                );
            }
            Stmt::Call { callee, args, .. } => {
                let args = args
                    .iter()
                    .map(|arg| self.call_arg_text(arg))
                    .collect::<Vec<_>>()
                    .join(", ");
                self.line(indent, &format!("Call {}({args})", self.expr_text(callee)));
            }
            Stmt::If {
                condition,
                then_body,
                else_body,
                ..
            } => {
                self.line(indent, &format!("If {}", self.expr_text(condition)));
                for stmt in then_body {
                    self.print_stmt(indent + 1, stmt);
                }
                if !else_body.is_empty() {
                    self.line(indent, "Else");
                    for stmt in else_body {
                        self.print_stmt(indent + 1, stmt);
                    }
                }
            }
            Stmt::SelectCase {
                selector,
                cases,
                else_body,
                ..
            } => {
                self.line(indent, &format!("Select Case {}", self.expr_text(selector)));
                for case in cases {
                    let values = case
                        .values
                        .iter()
                        .map(|value| self.expr_text(value))
                        .collect::<Vec<_>>()
                        .join(", ");
                    self.line(indent + 1, &format!("Case {values}"));
                    for stmt in &case.body {
                        self.print_stmt(indent + 2, stmt);
                    }
                }
                if !else_body.is_empty() {
                    self.line(indent + 1, "Case Else");
                    for stmt in else_body {
                        self.print_stmt(indent + 2, stmt);
                    }
                }
            }
            Stmt::For {
                variable,
                start,
                end,
                body,
                ..
            } => {
                self.line(
                    indent,
                    &format!(
                        "For {variable} = {} To {}",
                        self.expr_text(start),
                        self.expr_text(end)
                    ),
                );
                for stmt in body {
                    self.print_stmt(indent + 1, stmt);
                }
            }
            Stmt::ForEach {
                variable,
                collection,
                body,
                ..
            } => {
                self.line(
                    indent,
                    &format!("For Each {variable} In {}", self.expr_text(collection)),
                );
                for stmt in body {
                    self.print_stmt(indent + 1, stmt);
                }
            }
            Stmt::While {
                condition, body, ..
            } => {
                self.line(indent, &format!("While {}", self.expr_text(condition)));
                for stmt in body {
                    self.print_stmt(indent + 1, stmt);
                }
            }
            Stmt::DoLoop {
                condition_kind,
                condition,
                test_at_top,
                body,
                ..
            } => {
                let header = match (condition_kind, condition, test_at_top) {
                    (Some(kind), Some(condition), true) => {
                        format!("Do {kind:?} {}", self.expr_text(condition))
                    }
                    _ => "Do".to_string(),
                };
                self.line(indent, &header);
                for stmt in body {
                    self.print_stmt(indent + 1, stmt);
                }
                if let (Some(kind), Some(condition), false) =
                    (condition_kind, condition, test_at_top)
                {
                    self.line(
                        indent,
                        &format!("Loop {kind:?} {}", self.expr_text(condition)),
                    );
                } else {
                    self.line(indent, "Loop");
                }
            }
            Stmt::Exit { kind, .. } => self.line(indent, &format!("Exit {kind:?}")),
            Stmt::OnErrorResumeNext { .. } => self.line(indent, "On Error Resume Next"),
            Stmt::OnErrorGoto0 { .. } => self.line(indent, "On Error GoTo 0"),
            Stmt::OnErrorGotoLabel { label, .. } => {
                self.line(indent, &format!("On Error GoTo {label}"));
            }
            Stmt::OnGoto {
                selector, labels, ..
            } => self.line(
                indent,
                &format!("On {} GoTo {}", self.expr_text(selector), labels.join(", ")),
            ),
            Stmt::GoTo { label, .. } => self.line(indent, &format!("GoTo {label}")),
            Stmt::GoSub { label, .. } => self.line(indent, &format!("GoSub {label}")),
            Stmt::Return { .. } => self.line(indent, "Return"),
            Stmt::Resume { .. } => self.line(indent, "Resume"),
            Stmt::ResumeNext { .. } => self.line(indent, "Resume Next"),
            Stmt::ResumeLabel { label, .. } => self.line(indent, &format!("Resume {label}")),
            Stmt::With { target, body, .. } => {
                self.line(indent, &format!("With {}", self.expr_text(target)));
                for stmt in body {
                    self.print_stmt(indent + 1, stmt);
                }
            }
            Stmt::RaiseEvent { name, args, .. } => {
                let args = args
                    .iter()
                    .map(|arg| self.call_arg_text(arg))
                    .collect::<Vec<_>>()
                    .join(", ");
                self.line(indent, &format!("RaiseEvent {name}({args})"));
            }
        }
    }

    fn expr_text(&self, expr: &Expr) -> String {
        match expr {
            Expr::Identifier { name, .. } => name.clone(),
            Expr::IntegerLiteral { value, .. } => value.to_string(),
            Expr::FloatLiteral { value, .. } => value.clone(),
            Expr::StringLiteral { value, .. } => format!("{value:?}"),
            Expr::BooleanLiteral { value, .. } => value.to_string(),
            Expr::NewObject { class_name, .. } => format!("New {class_name}"),
            Expr::AddressOf { procedure_name, .. } => format!("AddressOf {procedure_name}"),
            Expr::TypeOfIs {
                expr, type_name, ..
            } => format!("TypeOf {} Is {type_name}", self.expr_text(expr)),
            Expr::MemberAccess { target, member, .. } => {
                format!("{}.{}", self.expr_text(target), member)
            }
            Expr::Invocation { target, args, .. } => {
                let args = args
                    .iter()
                    .map(|arg| self.call_arg_text(arg))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("{}({args})", self.expr_text(target))
            }
            Expr::Unary { op, expr, .. } => format!("{op:?} {}", self.expr_text(expr)),
            Expr::Binary {
                left, op, right, ..
            } => format!(
                "({} {op:?} {})",
                self.expr_text(left),
                self.expr_text(right)
            ),
        }
    }

    fn call_arg_text(&self, arg: &CallArg) -> String {
        match &arg.name {
            Some(name) => format!("{name}:={}", self.expr_text(&arg.value)),
            None => self.expr_text(&arg.value),
        }
    }

    fn line(&mut self, indent: usize, text: &str) {
        self.output.push_str(&"  ".repeat(indent));
        self.output.push_str(text);
        self.output.push('\n');
    }
}

#[cfg(test)]
mod tests {
    use super::AstPrinter;
    use crate::frontend::parser::parse_module;

    #[test]
    fn prints_simple_module() {
        let parsed = parse_module("Sub Main()\nDim value As Integer\nvalue = 1\nEnd Sub\n");
        let output = AstPrinter::default().print_module(&parsed.module);

        assert!(parsed.diagnostics.is_empty());
        assert!(output.contains("Sub Main"));
        assert!(output.contains("Assign value = 1"));
    }
}
