use crate::frontend::ast::{
    AccessModifier, ArrayBound, BinaryOp, CallArg, CaseBlock, ClassDecl, ClassMember, ConstDecl,
    EnumDecl, EnumMember, EventDecl, ExitKind, Expr, LoopConditionKind, Module, ModuleMember,
    ModuleOption, ParamMode, Parameter, ProcedureDecl, ProcedureKind, Stmt, TypeDecl, TypeField,
    TypeName, UnaryOp, VarDecl, VarStorage,
};
use crate::frontend::conditional::{ConditionalCompileOptions, preprocess_conditionals};
use crate::frontend::diagnostic::Diagnostic;
use crate::frontend::lexer::lex;
use crate::frontend::source_text::{SourceSpan, SourceText};
use crate::frontend::token::{Token, TokenKind};

#[derive(Debug, Clone)]
pub struct ParseResult {
    pub source: SourceText,
    pub module: Module,
    pub diagnostics: Vec<Diagnostic>,
}

pub fn parse_module(text: &str) -> ParseResult {
    parse_module_with_options(text, &ConditionalCompileOptions::default())
}

pub fn parse_module_with_options(text: &str, options: &ConditionalCompileOptions) -> ParseResult {
    let source = SourceText::new(text);
    let preprocessed = preprocess_conditionals(text, options);
    let flattened = collapse_line_continuations(&preprocessed.processed_text);
    let lex_result = lex(&flattened);
    let mut parser = Parser::new(
        source.clone(),
        lex_result.tokens,
        preprocessed
            .diagnostics
            .into_iter()
            .chain(lex_result.diagnostics)
            .collect(),
    );
    let module = parser.parse_module();

    ParseResult {
        source,
        module,
        diagnostics: parser.diagnostics,
    }
}

struct Parser {
    source: SourceText,
    tokens: Vec<Token>,
    position: usize,
    diagnostics: Vec<Diagnostic>,
}

impl Parser {
    fn new(source: SourceText, tokens: Vec<Token>, diagnostics: Vec<Diagnostic>) -> Self {
        Self {
            source,
            tokens,
            position: 0,
            diagnostics,
        }
    }

    fn parse_module(&mut self) -> Module {
        let mut options = Vec::new();
        let mut members = Vec::new();

        self.skip_separators();

        while self.at(TokenKind::KwOption) {
            if let Some(option) = self.parse_option() {
                options.push(option);
            }
            self.skip_separators();
        }

        while !self.at(TokenKind::EndOfFile) {
            if let Some(member) = self.parse_member() {
                members.push(member);
            } else {
                self.advance();
            }
            self.skip_separators();
        }

        Module { options, members }
    }

    fn parse_option(&mut self) -> Option<ModuleOption> {
        let start = self.expect(TokenKind::KwOption, "expected `Option`")?;
        match self.current().kind {
            TokenKind::KwExplicit => {
                self.advance();
                Some(ModuleOption::Explicit(start.span))
            }
            TokenKind::Identifier if self.current().text.eq_ignore_ascii_case("Base") => {
                self.advance();
                let value = self.expect(
                    TokenKind::IntegerLiteral,
                    "expected integer after `Option Base`",
                )?;
                Some(ModuleOption::Base(
                    value.text.parse().unwrap_or(0),
                    start.span.merge(value.span),
                ))
            }
            TokenKind::Identifier if self.current().text.eq_ignore_ascii_case("Compare") => {
                self.advance();
                let mode =
                    self.expect_identifier("expected compare mode after `Option Compare`")?;
                Some(ModuleOption::Compare(
                    mode.text,
                    start.span.merge(mode.span),
                ))
            }
            _ => {
                self.error_current("expected `Explicit`, `Base`, or `Compare` after `Option`");
                None
            }
        }
    }

    fn parse_member(&mut self) -> Option<ModuleMember> {
        let access = self.parse_access_modifier();
        let is_static = self.eat(TokenKind::KwStatic).is_some();
        let with_events = self.eat(TokenKind::KwWithEvents).is_some();
        match self.current().kind {
            TokenKind::KwSub | TokenKind::KwFunction | TokenKind::KwProperty => self
                .parse_procedure(false, access, is_static)
                .map(ModuleMember::Procedure),
            TokenKind::KwDeclare => self
                .parse_external_procedure(access)
                .map(ModuleMember::Procedure),
            TokenKind::KwClass => self.parse_class_decl().map(ModuleMember::Class),
            TokenKind::KwConst => self.parse_const_decl(access).map(ModuleMember::Const),
            TokenKind::KwEnum => self.parse_enum_decl(access).map(ModuleMember::Enum),
            TokenKind::KwType => self.parse_type_decl().map(ModuleMember::Type),
            TokenKind::KwDim => self
                .parse_var_decl_list(
                    access,
                    if is_static {
                        VarStorage::Static
                    } else {
                        VarStorage::Normal
                    },
                    true,
                    with_events,
                )
                .and_then(|mut decls| decls.drain(..).next().map(ModuleMember::Var)),
            TokenKind::Identifier if access.is_some() || with_events => self
                .parse_var_decl_list(
                    access,
                    if is_static {
                        VarStorage::Static
                    } else {
                        VarStorage::Normal
                    },
                    false,
                    with_events,
                )
                .and_then(|mut decls| decls.drain(..).next().map(ModuleMember::Var)),
            _ => {
                self.error_current("expected a module member");
                None
            }
        }
    }

    fn parse_const_decl(&mut self, access: Option<AccessModifier>) -> Option<ConstDecl> {
        let start = self.expect(TokenKind::KwConst, "expected `Const`")?;
        let name = self.expect_identifier("expected constant name")?;
        let type_name = if self.eat(TokenKind::KwAs).is_some() {
            self.parse_type_name()
        } else {
            None
        };
        self.expect(TokenKind::Eq, "expected `=` in `Const` declaration")?;
        let value = self.parse_expr()?;
        let span = start.span.merge(value.span());
        self.consume_optional_terminators();

        Some(ConstDecl {
            access,
            name: name.text,
            type_name,
            value,
            span,
        })
    }

    fn parse_enum_decl(&mut self, access: Option<AccessModifier>) -> Option<EnumDecl> {
        let start = self.expect(TokenKind::KwEnum, "expected `Enum`")?;
        let name = self.expect_identifier("expected enum name")?;
        self.consume_statement_terminator("expected newline after enum declaration");
        let mut members = Vec::new();

        while !self.at(TokenKind::EndOfFile) {
            self.skip_separators();
            if self.at(TokenKind::KwEnd) && self.peek_kind(1) == Some(TokenKind::KwEnum) {
                break;
            }

            let member_name = self.expect_identifier("expected enum member name")?;
            let value = if self.eat(TokenKind::Eq).is_some() {
                Some(self.parse_expr()?)
            } else {
                None
            };
            let span = value.as_ref().map_or(member_name.span, |value| {
                member_name.span.merge(value.span())
            });
            members.push(EnumMember {
                name: member_name.text,
                value,
                span,
            });
            self.consume_optional_terminators();
        }

        let end = self.expect(TokenKind::KwEnd, "expected `End Enum`")?;
        self.expect(TokenKind::KwEnum, "expected `Enum` after `End`")?;
        self.consume_optional_terminators();

        Some(EnumDecl {
            access,
            name: name.text,
            members,
            span: start.span.merge(end.span),
        })
    }

    fn parse_type_decl(&mut self) -> Option<TypeDecl> {
        let start = self.expect(TokenKind::KwType, "expected `Type`")?;
        let name = self.expect_identifier("expected type name")?;
        self.consume_statement_terminator("expected newline after type declaration");
        let mut fields = Vec::new();

        while !self.at(TokenKind::EndOfFile) {
            self.skip_separators();
            if self.at(TokenKind::KwEnd) && self.peek_kind(1) == Some(TokenKind::KwType) {
                break;
            }

            let field_name = self.expect_declaration_name("expected field name")?;
            let (is_dynamic_array, array_bounds, declarator_span) =
                self.parse_array_declarator()?;
            let type_name = if self.eat(TokenKind::KwAs).is_some() {
                self.parse_type_name()
            } else {
                None
            };
            let span = type_name.as_ref().map_or(field_name.span, |type_name| {
                declarator_span
                    .unwrap_or(field_name.span)
                    .merge(type_name.span)
            });
            fields.push(TypeField {
                name: field_name.text,
                is_dynamic_array,
                array_bounds,
                type_name,
                span,
            });
            self.consume_optional_terminators();
        }

        let end = self.expect(TokenKind::KwEnd, "expected `End Type`")?;
        self.expect(TokenKind::KwType, "expected `Type` after `End`")?;
        self.consume_optional_terminators();

        Some(TypeDecl {
            name: name.text,
            fields,
            span: start.span.merge(end.span),
        })
    }

    fn parse_class_decl(&mut self) -> Option<ClassDecl> {
        let start = self.expect(TokenKind::KwClass, "expected `Class`")?;
        let name = self.expect_identifier("expected class name")?;
        self.consume_statement_terminator("expected newline after class declaration");
        let mut implements = Vec::new();
        let mut events = Vec::new();
        let mut members = Vec::new();

        while !self.at(TokenKind::EndOfFile) {
            self.skip_separators();
            if self.at(TokenKind::KwEnd) && self.peek_kind(1) == Some(TokenKind::KwClass) {
                break;
            }
            if self.at(TokenKind::KwImplements) {
                self.advance();
                let interface =
                    self.expect_identifier("expected interface name after `Implements`")?;
                implements.push(interface.text);
                self.consume_optional_terminators();
                continue;
            }
            if self.at(TokenKind::KwEvent) {
                if let Some(event_decl) = self.parse_event_decl() {
                    events.push(event_decl);
                }
                self.consume_optional_terminators();
                continue;
            }
            let access = self.parse_access_modifier();
            if self.at(TokenKind::KwEvent) {
                if let Some(event_decl) = self.parse_event_decl() {
                    events.push(event_decl);
                }
                self.consume_optional_terminators();
                continue;
            }
            let is_static = self.eat(TokenKind::KwStatic).is_some();
            let with_events = self.eat(TokenKind::KwWithEvents).is_some();
            if self.at(TokenKind::KwDim)
                || with_events
                || (access.is_some() && self.at(TokenKind::Identifier))
            {
                if let Some(fields) = self.parse_var_decl_list(
                    access,
                    if is_static {
                        VarStorage::Static
                    } else {
                        VarStorage::Normal
                    },
                    self.at(TokenKind::KwDim),
                    with_events,
                ) {
                    members.extend(fields.into_iter().map(ClassMember::Field));
                }
            } else if matches!(
                self.current().kind,
                TokenKind::KwSub | TokenKind::KwFunction | TokenKind::KwProperty
            ) {
                if let Some(proc) = self.parse_procedure(true, access, is_static) {
                    members.push(ClassMember::Procedure(proc));
                }
            } else {
                self.error_current("expected a class member");
                self.recover_statement();
            }
            self.consume_optional_terminators();
        }

        let end = self.expect(TokenKind::KwEnd, "expected `End Class`")?;
        self.expect(TokenKind::KwClass, "expected `Class` after `End`")?;
        self.consume_optional_terminators();

        Some(ClassDecl {
            name: name.text,
            implements,
            events,
            members,
            span: start.span.merge(end.span),
        })
    }

    fn parse_event_decl(&mut self) -> Option<EventDecl> {
        let start = self.expect(TokenKind::KwEvent, "expected `Event`")?;
        let name = self.expect_identifier("expected event name")?;
        self.expect(TokenKind::LParen, "expected `(` after event name")?;
        let params = self.parse_parameter_list();
        let end = self.expect(TokenKind::RParen, "expected `)` after event parameters")?;
        Some(EventDecl {
            name: name.text,
            params,
            span: start.span.merge(end.span),
        })
    }

    fn parse_procedure(
        &mut self,
        in_class: bool,
        access: Option<AccessModifier>,
        is_static: bool,
    ) -> Option<ProcedureDecl> {
        let start = self.current().clone();
        let kind = match self.current().kind {
            TokenKind::KwSub => {
                self.advance();
                ProcedureKind::Sub
            }
            TokenKind::KwFunction => {
                self.advance();
                ProcedureKind::Function
            }
            TokenKind::KwProperty => {
                self.advance();
                match self.current().kind {
                    TokenKind::KwGet => {
                        self.advance();
                        ProcedureKind::PropertyGet
                    }
                    TokenKind::KwLet => {
                        self.advance();
                        ProcedureKind::PropertyLet
                    }
                    TokenKind::KwSet => {
                        self.advance();
                        ProcedureKind::PropertySet
                    }
                    _ => {
                        self.error_current("expected `Get`, `Let`, or `Set` after `Property`");
                        return None;
                    }
                }
            }
            _ => return None,
        };

        if !in_class
            && matches!(
                kind,
                ProcedureKind::PropertyGet
                    | ProcedureKind::PropertyLet
                    | ProcedureKind::PropertySet
            )
        {
            self.error_current("properties are only valid inside classes");
        }

        let name = self.expect_identifier("expected procedure name")?;
        self.expect(TokenKind::LParen, "expected `(` after procedure name")?;
        let params = self.parse_parameter_list();
        self.expect(TokenKind::RParen, "expected `)` after parameter list")?;

        let (return_type, return_is_dynamic_array) =
            if matches!(kind, ProcedureKind::Function | ProcedureKind::PropertyGet)
                && self.eat(TokenKind::KwAs).is_some()
            {
                let (return_type, is_dynamic_array) = self.parse_type_name_with_array_suffix()?;
                (Some(return_type), is_dynamic_array)
            } else {
                (None, false)
            };

        self.consume_statement_terminator("expected end of procedure declaration");
        let body = self.parse_block_until_end(kind);
        let end_token = self.expect(TokenKind::KwEnd, "expected `End` to close procedure")?;
        match kind.end_token() {
            TokenKind::KwSub => {
                self.expect(TokenKind::KwSub, "expected `Sub` after `End`")?;
            }
            TokenKind::KwFunction => {
                self.expect(TokenKind::KwFunction, "expected `Function` after `End`")?;
            }
            TokenKind::KwProperty => {
                self.expect(TokenKind::KwProperty, "expected `Property` after `End`")?;
            }
            _ => unreachable!(),
        }
        self.consume_optional_terminators();

        Some(ProcedureDecl {
            access,
            is_static,
            kind,
            name: name.text,
            params,
            return_type,
            return_is_dynamic_array,
            body,
            external: None,
            span: start.span.merge(end_token.span),
        })
    }

    fn parse_external_procedure(
        &mut self,
        access: Option<AccessModifier>,
    ) -> Option<ProcedureDecl> {
        let start = self.expect(TokenKind::KwDeclare, "expected `Declare`")?;
        if self.current().kind == TokenKind::Identifier
            && self.current().text.eq_ignore_ascii_case("PtrSafe")
        {
            self.advance();
        }
        let kind = match self.current().kind {
            TokenKind::KwSub => {
                self.advance();
                ProcedureKind::Sub
            }
            TokenKind::KwFunction => {
                self.advance();
                ProcedureKind::Function
            }
            _ => {
                self.error_current("expected `Sub` or `Function` after `Declare`");
                return None;
            }
        };

        let name = self.expect_identifier("expected external procedure name")?;
        self.expect(TokenKind::KwLib, "expected `Lib` in external declaration")?;
        let lib_name =
            self.parse_string_literal_value("external library name must be a string literal")?;
        let alias = if self.eat(TokenKind::KwAlias).is_some() {
            Some(self.parse_string_literal_value("external alias must be a string literal")?)
        } else {
            None
        };
        self.expect(
            TokenKind::LParen,
            "expected `(` after external procedure name",
        )?;
        let params = self.parse_parameter_list();
        self.expect(TokenKind::RParen, "expected `)` after parameter list")?;
        let (return_type, return_is_dynamic_array) =
            if matches!(kind, ProcedureKind::Function) && self.eat(TokenKind::KwAs).is_some() {
                let (return_type, is_dynamic_array) = self.parse_type_name_with_array_suffix()?;
                (Some(return_type), is_dynamic_array)
            } else {
                (None, false)
            };
        self.consume_optional_terminators();

        let external_span = alias
            .as_ref()
            .map_or(lib_name.1, |(_, span)| lib_name.1.merge(*span));

        let span = start
            .span
            .merge(return_type.as_ref().map_or(name.span, |ty| ty.span));

        Some(ProcedureDecl {
            access,
            is_static: false,
            kind,
            name: name.text,
            params,
            return_type,
            return_is_dynamic_array,
            body: Vec::new(),
            external: Some(crate::frontend::ast::ExternalDecl {
                lib_name: lib_name.0,
                alias: alias.map(|(value, _)| value),
                span: external_span,
            }),
            span,
        })
    }

    fn parse_parameter_list(&mut self) -> Vec<Parameter> {
        let mut parameters = Vec::new();

        while !self.at(TokenKind::RParen) && !self.at(TokenKind::EndOfFile) {
            let is_optional = self.eat(TokenKind::KwOptional).is_some();
            let is_param_array = self.eat(TokenKind::KwParamArray).is_some();
            let mode = if self.eat(TokenKind::KwByRef).is_some() {
                ParamMode::ByRef
            } else if self.eat(TokenKind::KwByVal).is_some() {
                ParamMode::ByVal
            } else {
                ParamMode::ByRef
            };

            let Some(name) = self.expect_identifier("expected parameter name") else {
                break;
            };

            let mut is_dynamic_array = false;
            if self.eat(TokenKind::LParen).is_some() {
                if self
                    .expect(
                        TokenKind::RParen,
                        "expected `)` after parameter array declarator",
                    )
                    .is_none()
                {
                    break;
                }
                is_dynamic_array = true;
            }

            let mut type_name = if self.eat(TokenKind::KwAs).is_some() {
                self.parse_type_name()
            } else {
                None
            };
            if is_param_array {
                is_dynamic_array = true;
                if type_name.is_none() {
                    type_name = Some(TypeName {
                        name: "Variant".to_string(),
                        fixed_length: None,
                        span: name.span,
                    });
                }
            }

            let default_value = if self.eat(TokenKind::Eq).is_some() {
                let Some(expr) = self.parse_expr() else {
                    break;
                };
                Some(expr)
            } else {
                None
            };

            let span = type_name
                .as_ref()
                .map_or(name.span, |type_name| name.span.merge(type_name.span));
            parameters.push(Parameter {
                name: name.text,
                mode,
                is_optional,
                is_param_array,
                is_dynamic_array,
                type_name,
                default_value,
                span,
            });

            if self.eat(TokenKind::Comma).is_none() {
                break;
            }
        }

        parameters
    }

    fn parse_type_name(&mut self) -> Option<TypeName> {
        self.parse_type_name_with_array_suffix().map(|(ty, _)| ty)
    }

    fn parse_type_name_with_array_suffix(&mut self) -> Option<(TypeName, bool)> {
        let (name, name_span) = self.parse_qualified_identifier("expected type name")?;
        let (fixed_length, span) = if name.eq_ignore_ascii_case("String")
            && self.eat(TokenKind::Star).is_some()
        {
            let length = self.expect(TokenKind::IntegerLiteral, "expected fixed string length")?;
            (
                Some(length.text.parse::<usize>().unwrap_or(0)),
                name_span.merge(length.span),
            )
        } else {
            (None, name_span)
        };
        let mut is_dynamic_array = false;
        let span = if self.at(TokenKind::LParen) && self.peek_kind(1) == Some(TokenKind::RParen) {
            let open = self.advance().span;
            let close = self.advance().span;
            is_dynamic_array = true;
            span.merge(open).merge(close)
        } else {
            span
        };
        Some((
            TypeName {
                name,
                fixed_length,
                span,
            },
            is_dynamic_array,
        ))
    }

    fn parse_qualified_identifier(&mut self, message: &str) -> Option<(String, SourceSpan)> {
        let first = self.expect_identifier(message)?;
        let mut name = first.text.clone();
        let mut span = first.span;
        while self.eat(TokenKind::Dot).is_some() {
            let next = self.expect_identifier(message)?;
            name.push('.');
            name.push_str(&next.text);
            span = span.merge(next.span);
        }
        Some((name, span))
    }

    fn parse_string_literal_value(
        &mut self,
        message: &str,
    ) -> Option<(String, crate::frontend::source_text::SourceSpan)> {
        let token = self.expect(TokenKind::StringLiteral, message)?;
        let value = token.text[1..token.text.len().saturating_sub(1)].replace("\"\"", "\"");
        Some((value, token.span))
    }

    fn parse_block_until_end(&mut self, kind: ProcedureKind) -> Vec<Stmt> {
        let mut statements = Vec::new();

        while !self.at(TokenKind::EndOfFile) {
            if self.at(TokenKind::KwEnd) && self.peek_kind(1) == Some(kind.end_token()) {
                break;
            }

            self.skip_separators();
            if self.at(TokenKind::KwEnd) && self.peek_kind(1) == Some(kind.end_token()) {
                break;
            }
            if self.at(TokenKind::EndOfFile) {
                break;
            }

            if let Some(statement) = self.parse_stmt() {
                statements.push(statement);
            } else {
                self.recover_statement();
            }
            self.consume_optional_terminators();
        }

        statements
    }

    fn parse_stmt(&mut self) -> Option<Stmt> {
        if self.at(TokenKind::Identifier) && self.peek_kind(1) == Some(TokenKind::Colon) {
            let name = self.advance().clone();
            let colon = self.advance().clone();
            return Some(Stmt::Label {
                name: name.text,
                span: name.span.merge(colon.span),
            });
        }

        match self.current().kind {
            TokenKind::KwDim => self.parse_var_decl_stmt(VarStorage::Normal),
            TokenKind::KwStatic => self.parse_var_decl_stmt(VarStorage::Static),
            TokenKind::KwConst => self.parse_const_stmt(),
            TokenKind::KwIf => self.parse_if_stmt(),
            TokenKind::KwSelect => self.parse_select_case_stmt(),
            TokenKind::KwFor => self.parse_for_stmt(),
            TokenKind::KwWhile => self.parse_while_stmt(),
            TokenKind::KwDo => self.parse_do_loop_stmt(),
            TokenKind::KwExit => self.parse_exit_stmt(),
            TokenKind::KwReDim => self.parse_redim_stmt(),
            TokenKind::KwErase => self.parse_erase_stmt(),
            TokenKind::KwOn => self.parse_on_error_stmt(),
            TokenKind::KwGoTo => self.parse_goto_stmt(),
            TokenKind::KwGoSub => self.parse_gosub_stmt(),
            TokenKind::KwReturn => self.parse_return_stmt(),
            TokenKind::KwResume => self.parse_resume_stmt(),
            TokenKind::KwRaiseEvent => self.parse_raise_event_stmt(),
            TokenKind::KwSet => self.parse_set_assignment_stmt(),
            TokenKind::KwLet => self.parse_let_assignment_stmt(),
            TokenKind::KwWith => self.parse_with_stmt(),
            TokenKind::KwCall => self.parse_call_stmt(true),
            TokenKind::KwGet if self.peek_kind(1) == Some(TokenKind::Hash) => self.parse_get_stmt(),
            TokenKind::Identifier if self.current_text_is("open") && self.is_native_open_stmt() => {
                self.parse_open_stmt()
            }
            TokenKind::Identifier
                if self.current_text_is("print") && self.peek_kind(1) == Some(TokenKind::Hash) =>
            {
                self.parse_print_stmt()
            }
            TokenKind::Identifier
                if self.current_text_is("close") && self.peek_kind(1) == Some(TokenKind::Hash) =>
            {
                self.parse_close_stmt()
            }
            TokenKind::Identifier
                if self.current_text_is("put") && self.peek_kind(1) == Some(TokenKind::Hash) =>
            {
                self.parse_put_stmt()
            }
            _ => self.parse_assignment_or_call_stmt(),
        }
    }

    fn parse_open_stmt(&mut self) -> Option<Stmt> {
        let open_token = self.expect_identifier("expected `Open`")?;
        let path = self.parse_expr()?;
        self.expect(TokenKind::KwFor, "expected `For` in `Open` statement")?;
        let mode = self.expect_identifier("expected file mode after `For`")?;
        self.expect(TokenKind::KwAs, "expected `As` in `Open` statement")?;
        let file_number = self.parse_file_handle_expr()?;
        let record_len = if self.current_text_is("len") {
            self.advance();
            self.expect(TokenKind::Eq, "expected `=` after `Len`")?;
            Some(self.parse_expr()?)
        } else {
            None
        };
        let mode_expr = Expr::StringLiteral {
            value: mode.text.clone(),
            span: mode.span,
        };
        let span = record_len
            .as_ref()
            .map(|expr| open_token.span.merge(expr.span()))
            .unwrap_or_else(|| open_token.span.merge(file_number.span()));

        let mut args = vec![
            CallArg {
                name: None,
                span: path.span(),
                value: path,
            },
            CallArg {
                name: None,
                span: mode_expr.span(),
                value: mode_expr,
            },
            CallArg {
                name: None,
                span: file_number.span(),
                value: file_number,
            },
        ];
        if let Some(record_len) = record_len {
            args.push(CallArg {
                name: None,
                span: record_len.span(),
                value: record_len,
            });
        }

        Some(Stmt::Call {
            callee: Expr::Identifier {
                name: open_token.text,
                span: open_token.span,
            },
            args,
            span,
        })
    }

    fn parse_print_stmt(&mut self) -> Option<Stmt> {
        let print_token = self.expect_identifier("expected `Print`")?;
        let file_number = self.parse_file_handle_expr()?;
        let mut args = vec![CallArg {
            name: None,
            span: file_number.span(),
            value: file_number,
        }];

        if self.eat(TokenKind::Comma).is_some() {
            args.extend(self.parse_native_call_args()?);
        }

        let span = args
            .last()
            .map(|arg| print_token.span.merge(arg.span))
            .unwrap_or(print_token.span);

        Some(Stmt::Call {
            callee: Expr::Identifier {
                name: print_token.text,
                span: print_token.span,
            },
            args,
            span,
        })
    }

    fn parse_close_stmt(&mut self) -> Option<Stmt> {
        let close_token = self.expect_identifier("expected `Close`")?;
        let args = if self.at_statement_terminator() {
            Vec::new()
        } else {
            let file_number = self.parse_file_handle_expr()?;
            vec![CallArg {
                name: None,
                span: file_number.span(),
                value: file_number,
            }]
        };
        let span = args
            .last()
            .map(|arg| close_token.span.merge(arg.span))
            .unwrap_or(close_token.span);

        Some(Stmt::Call {
            callee: Expr::Identifier {
                name: close_token.text,
                span: close_token.span,
            },
            args,
            span,
        })
    }

    fn parse_get_stmt(&mut self) -> Option<Stmt> {
        let get_token = self.expect(TokenKind::KwGet, "expected `Get`")?;
        let file_number = self.parse_file_handle_expr()?;
        let (position, target) = self.parse_native_transfer_args()?;
        let span = get_token.span.merge(target.span());
        Some(self.native_file_call(
            "Get",
            get_token.span,
            span,
            vec![file_number, position, target],
        ))
    }

    fn parse_put_stmt(&mut self) -> Option<Stmt> {
        let put_token = self.expect_identifier("expected `Put`")?;
        let file_number = self.parse_file_handle_expr()?;
        let (position, value) = self.parse_native_transfer_args()?;
        let span = put_token.span.merge(value.span());
        Some(self.native_file_call(
            "Put",
            put_token.span,
            span,
            vec![file_number, position, value],
        ))
    }

    fn parse_native_transfer_args(&mut self) -> Option<(Expr, Expr)> {
        self.expect(TokenKind::Comma, "expected `,` after file number")?;
        let position = if self.at(TokenKind::Comma) {
            Expr::Identifier {
                name: "Empty".to_string(),
                span: self.current().span,
            }
        } else {
            self.parse_expr()?
        };
        self.expect(TokenKind::Comma, "expected `,` before transfer target")?;
        let value = self.parse_expr()?;
        Some((position, value))
    }

    fn native_file_call(
        &self,
        name: &str,
        callee_span: crate::frontend::source_text::SourceSpan,
        span: crate::frontend::source_text::SourceSpan,
        values: Vec<Expr>,
    ) -> Stmt {
        Stmt::Call {
            callee: Expr::Identifier {
                name: name.to_string(),
                span: callee_span,
            },
            args: values
                .into_iter()
                .map(|value| CallArg {
                    name: None,
                    span: value.span(),
                    value,
                })
                .collect(),
            span,
        }
    }

    fn parse_var_decl_stmt(&mut self, storage: VarStorage) -> Option<Stmt> {
        let decls = self.parse_var_decl_list(None, storage, true, false)?;
        if decls.len() == 1 {
            return decls.into_iter().next().map(Stmt::VarDecl);
        }
        let span = decls
            .first()
            .zip(decls.last())
            .map(|(first, last)| first.span.merge(last.span))?;
        Some(Stmt::VarDeclGroup { decls, span })
    }

    fn parse_const_stmt(&mut self) -> Option<Stmt> {
        self.parse_const_decl(None).map(Stmt::Const)
    }

    fn parse_var_decl_list(
        &mut self,
        access: Option<AccessModifier>,
        storage: VarStorage,
        require_dim_keyword: bool,
        mut with_events: bool,
    ) -> Option<Vec<VarDecl>> {
        let start = if require_dim_keyword {
            match storage {
                VarStorage::Static => self.expect(TokenKind::KwStatic, "expected `Static`")?,
                VarStorage::Normal => self.expect(TokenKind::KwDim, "expected `Dim`")?,
            }
        } else {
            self.current().clone()
        };
        if !require_dim_keyword && self.at(TokenKind::KwDim) {
            self.advance();
        }
        if self.eat(TokenKind::KwWithEvents).is_some() {
            with_events = true;
        }

        let mut decls = Vec::new();
        loop {
            let name = self.expect_identifier("expected variable name")?;
            let (is_dynamic_array, array_bounds, declarator_span) =
                self.parse_array_declarator()?;
            let (auto_new, type_name) = if self.eat(TokenKind::KwAs).is_some() {
                let auto_new = self.eat(TokenKind::KwNew).is_some();
                (auto_new, self.parse_type_name())
            } else {
                (false, None)
            };
            let span = type_name
                .as_ref()
                .map_or(start.span.merge(name.span), |type_name| {
                    start
                        .span
                        .merge(declarator_span.unwrap_or(name.span))
                        .merge(type_name.span)
                });

            decls.push(VarDecl {
                access,
                with_events,
                storage,
                name: name.text,
                auto_new,
                is_dynamic_array,
                array_bounds,
                type_name,
                span,
            });

            if self.eat(TokenKind::Comma).is_none() {
                break;
            }
        }

        Some(decls)
    }

    fn parse_array_declarator(
        &mut self,
    ) -> Option<(bool, Option<Vec<ArrayBound>>, Option<SourceSpan>)> {
        if self.eat(TokenKind::LParen).is_none() {
            return Some((false, None, None));
        }

        let open = self.previous().span;
        if self.eat(TokenKind::RParen).is_some() {
            return Some((true, None, Some(open.merge(self.previous().span))));
        }

        let bounds = self.parse_array_bounds()?;
        let close = self.expect(TokenKind::RParen, "expected `)` after array declarator")?;
        Some((false, Some(bounds), Some(open.merge(close.span))))
    }

    fn parse_access_modifier(&mut self) -> Option<AccessModifier> {
        if self.eat(TokenKind::KwPublic).is_some() {
            Some(AccessModifier::Public)
        } else if self.eat(TokenKind::KwPrivate).is_some() {
            Some(AccessModifier::Private)
        } else if self.eat(TokenKind::KwFriend).is_some() {
            Some(AccessModifier::Friend)
        } else {
            None
        }
    }

    fn parse_redim_stmt(&mut self) -> Option<Stmt> {
        let start = self.expect(TokenKind::KwReDim, "expected `ReDim`")?;
        let preserve = self.eat(TokenKind::KwPreserve).is_some();
        let target = self.parse_redim_target_expr()?;
        self.expect(TokenKind::LParen, "expected `(` after array name")?;
        let bounds = self.parse_array_bounds()?;
        let closing = self.expect(TokenKind::RParen, "expected `)` after bounds")?;
        let type_name = if self.eat(TokenKind::KwAs).is_some() {
            self.parse_type_name()
        } else {
            None
        };
        let span = start.span.merge(
            type_name
                .as_ref()
                .map_or(closing.span, |type_name| type_name.span),
        );

        Some(Stmt::ReDim {
            preserve,
            target,
            bounds,
            type_name,
            span,
        })
    }

    fn parse_redim_target_expr(&mut self) -> Option<Expr> {
        let mut expr = self.parse_primary_expr()?;
        while self.eat(TokenKind::Dot).is_some() {
            let member = self.expect_member_name("expected member name after `.`")?;
            let span = expr.span().merge(member.span);
            expr = Expr::MemberAccess {
                target: Box::new(expr),
                member: member.text,
                span,
            };
        }
        Some(expr)
    }

    fn parse_erase_stmt(&mut self) -> Option<Stmt> {
        let start = self.expect(TokenKind::KwErase, "expected `Erase`")?;
        let target = self.parse_expr()?;
        let span = start.span.merge(target.span());
        Some(Stmt::Erase { target, span })
    }

    fn parse_array_bounds(&mut self) -> Option<Vec<ArrayBound>> {
        let mut bounds = Vec::new();
        loop {
            let start_expr = self.parse_expr()?;
            let (lower, upper) = if self.eat(TokenKind::KwTo).is_some() {
                let upper = self.parse_expr()?;
                (Some(start_expr), upper)
            } else {
                (None, start_expr)
            };
            let span = lower
                .as_ref()
                .map_or(upper.span(), |lower| lower.span().merge(upper.span()));
            bounds.push(ArrayBound { lower, upper, span });

            if self.eat(TokenKind::Comma).is_none() {
                break;
            }
        }
        Some(bounds)
    }

    fn parse_on_error_stmt(&mut self) -> Option<Stmt> {
        let start = self.expect(TokenKind::KwOn, "expected `On`")?;
        if self.eat(TokenKind::KwError).is_none() {
            let selector = self.parse_expr()?;
            self.expect(TokenKind::KwGoTo, "expected `GoTo` after `On` selector")?;
            let first = self.expect_identifier("expected label after `GoTo`")?;
            let mut labels = vec![first.text];
            let mut end_span = first.span;
            while self.eat(TokenKind::Comma).is_some() {
                let label = self.expect_identifier("expected label after `,`")?;
                end_span = label.span;
                labels.push(label.text);
            }
            return Some(Stmt::OnGoto {
                selector,
                labels,
                span: start.span.merge(end_span),
            });
        }
        if self.eat(TokenKind::KwResume).is_some() {
            self.expect(TokenKind::KwNext, "expected `Next` after `Resume`")?;
            return Some(Stmt::OnErrorResumeNext { span: start.span });
        }

        self.expect(TokenKind::KwGoTo, "expected `GoTo` or `Resume Next`")?;
        if self.at(TokenKind::IntegerLiteral) && self.current().text == "0" {
            let end = self.advance().clone();
            return Some(Stmt::OnErrorGoto0 {
                span: start.span.merge(end.span),
            });
        }

        let label = self.expect_identifier("expected error handler label")?;
        Some(Stmt::OnErrorGotoLabel {
            label: label.text,
            span: start.span.merge(label.span),
        })
    }

    fn parse_resume_stmt(&mut self) -> Option<Stmt> {
        let start = self.expect(TokenKind::KwResume, "expected `Resume`")?;
        if self.eat(TokenKind::KwNext).is_some() {
            return Some(Stmt::ResumeNext { span: start.span });
        }
        if self.at(TokenKind::Identifier) {
            let label = self.advance().clone();
            return Some(Stmt::ResumeLabel {
                label: label.text,
                span: start.span.merge(label.span),
            });
        }
        Some(Stmt::Resume { span: start.span })
    }

    fn parse_gosub_stmt(&mut self) -> Option<Stmt> {
        let start = self.expect(TokenKind::KwGoSub, "expected `GoSub`")?;
        let label = self.expect_identifier("expected label after `GoSub`")?;
        Some(Stmt::GoSub {
            label: label.text,
            span: start.span.merge(label.span),
        })
    }

    fn parse_goto_stmt(&mut self) -> Option<Stmt> {
        let start = self.expect(TokenKind::KwGoTo, "expected `GoTo`")?;
        let label = self.expect_identifier("expected label after `GoTo`")?;
        Some(Stmt::GoTo {
            label: label.text,
            span: start.span.merge(label.span),
        })
    }

    fn parse_return_stmt(&mut self) -> Option<Stmt> {
        let token = self.expect(TokenKind::KwReturn, "expected `Return`")?;
        Some(Stmt::Return { span: token.span })
    }

    fn parse_raise_event_stmt(&mut self) -> Option<Stmt> {
        let start = self.expect(TokenKind::KwRaiseEvent, "expected `RaiseEvent`")?;
        let name = self.expect_identifier("expected event name after `RaiseEvent`")?;
        let mut args = Vec::new();
        let span = if self.eat(TokenKind::LParen).is_some() {
            if !self.at(TokenKind::RParen) {
                args.push(self.parse_call_arg()?);
                while self.eat(TokenKind::Comma).is_some() {
                    args.push(self.parse_call_arg()?);
                }
            }
            let end = self.expect(TokenKind::RParen, "expected `)` after event arguments")?;
            start.span.merge(end.span)
        } else {
            start.span.merge(name.span)
        };
        Some(Stmt::RaiseEvent {
            name: name.text,
            args,
            span,
        })
    }

    fn parse_set_assignment_stmt(&mut self) -> Option<Stmt> {
        let start = self.expect(TokenKind::KwSet, "expected `Set`")?;
        let target = self.parse_postfix_expr()?;
        self.expect(TokenKind::Eq, "expected `=` in `Set` assignment")?;
        let value = self.parse_expr()?;
        let value_span = value.span();
        Some(Stmt::SetAssignment {
            target,
            value,
            span: start.span.merge(value_span),
        })
    }

    fn parse_let_assignment_stmt(&mut self) -> Option<Stmt> {
        let start = self.expect(TokenKind::KwLet, "expected `Let`")?;
        let stmt = self.parse_assignment_or_call_stmt()?;
        match stmt {
            Stmt::Assignment { target, value, span } => Some(Stmt::Assignment {
                target,
                value,
                span: start.span.merge(span),
            }),
            _ => {
                self.diagnostics.push(Diagnostic::error(
                    "`Let` requires an assignment target",
                    start.span,
                ));
                None
            }
        }
    }

    fn parse_with_stmt(&mut self) -> Option<Stmt> {
        let start = self.expect(TokenKind::KwWith, "expected `With`")?;
        let target = self.parse_expr()?;
        self.consume_statement_terminator("expected newline after `With`");
        let body = self.parse_statements_until(&[TokenKind::KwEnd]);
        let end = self.expect(TokenKind::KwEnd, "expected `End With`")?;
        self.expect(TokenKind::KwWith, "expected `With` after `End`")?;

        Some(Stmt::With {
            target,
            body,
            span: start.span.merge(end.span),
        })
    }

    fn parse_if_stmt(&mut self) -> Option<Stmt> {
        let start = self.expect(TokenKind::KwIf, "expected `If`")?;
        let condition = self.parse_expr()?;
        self.expect(TokenKind::KwThen, "expected `Then`")?;

        if !self.at_statement_terminator()
            && !self.at(TokenKind::KwElseIf)
            && !self.at(TokenKind::KwEnd)
            && !self.at(TokenKind::EndOfFile)
        {
            let then_body = if self.at(TokenKind::KwElse) {
                Vec::new()
            } else {
                self.parse_inline_statement_list(true)?
            };
            let mut span = start
                .span
                .merge(then_body.last().map(Stmt::span).unwrap_or(start.span));
            let else_body = if self.at(TokenKind::KwElse) {
                self.advance();
                let body = if self.at_statement_terminator()
                    || self.at(TokenKind::KwEnd)
                    || self.at(TokenKind::KwElseIf)
                    || self.at(TokenKind::EndOfFile)
                {
                    Vec::new()
                } else {
                    self.parse_inline_statement_list(false)?
                };
                if let Some(last) = body.last() {
                    span = span.merge(last.span());
                }
                body
            } else {
                Vec::new()
            };
            self.consume_optional_terminators();
            return Some(Stmt::If {
                condition,
                then_body,
                else_body,
                span,
            });
        }

        let mut branches = Vec::new();
        self.consume_statement_terminator("expected newline after `Then`");
        let then_body = self.parse_statements_until(&[
            TokenKind::KwElse,
            TokenKind::KwElseIf,
            TokenKind::KwEnd,
        ]);
        branches.push((start.span, condition, then_body));

        while self.at(TokenKind::KwElseIf) {
            let elseif = self.advance().clone();
            let condition = self.parse_expr()?;
            self.expect(TokenKind::KwThen, "expected `Then`")?;
            self.consume_statement_terminator("expected newline after `ElseIf`");
            let body = self.parse_statements_until(&[
                TokenKind::KwElse,
                TokenKind::KwElseIf,
                TokenKind::KwEnd,
            ]);
            branches.push((elseif.span, condition, body));
        }

        let else_body = if self.at(TokenKind::KwElse) {
            self.advance();
            self.consume_statement_terminator("expected newline after `Else`");
            self.parse_statements_until(&[TokenKind::KwEnd])
        } else {
            Vec::new()
        };

        let end_token = self.expect(TokenKind::KwEnd, "expected `End If`")?;
        self.expect(TokenKind::KwIf, "expected `If` after `End`")?;

        let mut current_else = else_body;
        for (branch_span, condition, then_body) in branches.into_iter().rev() {
            current_else = vec![Stmt::If {
                condition,
                then_body,
                else_body: current_else,
                span: branch_span.merge(end_token.span),
            }];
        }

        match current_else.len() {
            1 => current_else.pop(),
            _ => None,
        }
    }

    fn parse_select_case_stmt(&mut self) -> Option<Stmt> {
        let start = self.expect(TokenKind::KwSelect, "expected `Select`")?;
        self.expect(TokenKind::KwCase, "expected `Case` after `Select`")?;
        let selector = self.parse_expr()?;
        self.consume_statement_terminator("expected newline after `Select Case`");

        let mut cases = Vec::new();
        let mut else_body = Vec::new();

        while !self.at(TokenKind::EndOfFile) {
            self.skip_separators();
            if self.at(TokenKind::KwEnd) && self.peek_kind(1) == Some(TokenKind::KwSelect) {
                break;
            }

            let case_token = self.expect(TokenKind::KwCase, "expected `Case`")?;
            if self.eat(TokenKind::KwElse).is_some() {
                self.consume_statement_terminator("expected newline after `Case Else`");
                else_body = self.parse_statements_until(&[TokenKind::KwEnd]);
                break;
            }

            let values = self.parse_case_values()?;
            self.consume_statement_terminator("expected newline after `Case`");
            let body = self.parse_statements_until(&[TokenKind::KwCase, TokenKind::KwEnd]);
            let span = values
                .last()
                .map(|value| case_token.span.merge(value.span()))
                .unwrap_or(case_token.span);
            cases.push(CaseBlock { values, body, span });
        }

        let end = self.expect(TokenKind::KwEnd, "expected `End Select`")?;
        self.expect(TokenKind::KwSelect, "expected `Select` after `End`")?;

        Some(Stmt::SelectCase {
            selector,
            cases,
            else_body,
            span: start.span.merge(end.span),
        })
    }

    fn parse_case_values(&mut self) -> Option<Vec<Expr>> {
        let mut values = Vec::new();
        values.push(self.parse_expr()?);
        while self.eat(TokenKind::Comma).is_some() {
            values.push(self.parse_expr()?);
        }
        Some(values)
    }

    fn parse_for_stmt(&mut self) -> Option<Stmt> {
        let start = self.expect(TokenKind::KwFor, "expected `For`")?;
        if self.eat(TokenKind::KwEach).is_some() {
            let variable = self.expect_identifier("expected loop variable after `For Each`")?;
            self.expect(TokenKind::KwIn, "expected `In` after `For Each` variable")?;
            let collection = self.parse_expr()?;
            self.consume_statement_terminator("expected newline after `For Each` statement");

            let body = self.parse_statements_until(&[TokenKind::KwNext]);
            let end_token = self.expect(TokenKind::KwNext, "expected `Next`")?;
            if self.at(TokenKind::Identifier) {
                self.advance();
            }

            return Some(Stmt::ForEach {
                variable: variable.text,
                collection,
                body,
                span: start.span.merge(end_token.span),
            });
        }

        let variable = self.expect_identifier("expected loop variable")?;
        self.expect(TokenKind::Eq, "expected `=` in `For` statement")?;
        let start_expr = self.parse_expr()?;
        self.expect(TokenKind::KwTo, "expected `To` in `For` statement")?;
        let end_expr = self.parse_expr()?;
        let step = if self.eat(TokenKind::KwStep).is_some() {
            Some(self.parse_expr()?)
        } else {
            None
        };
        self.consume_statement_terminator("expected newline after `For` statement");

        let body = self.parse_statements_until(&[TokenKind::KwNext]);
        let end_token = self.expect(TokenKind::KwNext, "expected `Next`")?;
        if self.at(TokenKind::Identifier) {
            self.advance();
        }

        Some(Stmt::For {
            variable: variable.text,
            start: start_expr,
            end: end_expr,
            step,
            body,
            span: start.span.merge(end_token.span),
        })
    }

    fn parse_while_stmt(&mut self) -> Option<Stmt> {
        let start = self.expect(TokenKind::KwWhile, "expected `While`")?;
        let condition = self.parse_expr()?;
        self.consume_statement_terminator("expected newline after `While`");
        let body = self.parse_statements_until(&[TokenKind::KwWend]);
        let end_token = self.expect(TokenKind::KwWend, "expected `Wend`")?;

        Some(Stmt::While {
            condition,
            body,
            span: start.span.merge(end_token.span),
        })
    }

    fn parse_do_loop_stmt(&mut self) -> Option<Stmt> {
        let start = self.expect(TokenKind::KwDo, "expected `Do`")?;
        let (condition_kind, condition, test_at_top) =
            if let Some(condition_kind) = self.parse_loop_condition_kind() {
                (Some(condition_kind), Some(self.parse_expr()?), true)
            } else {
                (None, None, true)
            };
        self.consume_statement_terminator("expected newline after `Do`");
        let body = self.parse_statements_until(&[TokenKind::KwLoop]);
        let loop_token = self.expect(TokenKind::KwLoop, "expected `Loop`")?;
        let (condition_kind, condition, test_at_top) = if condition.is_some() {
            (condition_kind, condition, test_at_top)
        } else if let Some(post_kind) = self.parse_loop_condition_kind() {
            (Some(post_kind), Some(self.parse_expr()?), false)
        } else {
            (None, None, true)
        };

        Some(Stmt::DoLoop {
            condition_kind,
            condition,
            test_at_top,
            body,
            span: start.span.merge(loop_token.span),
        })
    }

    fn parse_exit_stmt(&mut self) -> Option<Stmt> {
        let start = self.expect(TokenKind::KwExit, "expected `Exit`")?;
        let kind = match self.current().kind {
            TokenKind::KwSub => {
                self.advance();
                ExitKind::Sub
            }
            TokenKind::KwFunction => {
                self.advance();
                ExitKind::Function
            }
            TokenKind::KwProperty => {
                self.advance();
                ExitKind::Property
            }
            TokenKind::KwFor => {
                self.advance();
                ExitKind::For
            }
            TokenKind::KwDo => {
                self.advance();
                ExitKind::Do
            }
            _ => {
                self.error_current(
                    "expected `Sub`, `Function`, `Property`, `For`, or `Do` after `Exit`",
                );
                return None;
            }
        };

        Some(Stmt::Exit {
            kind,
            span: start.span.merge(self.previous().span),
        })
    }

    fn parse_loop_condition_kind(&mut self) -> Option<LoopConditionKind> {
        if self.eat(TokenKind::KwWhile).is_some() {
            Some(LoopConditionKind::While)
        } else if self.eat(TokenKind::KwUntil).is_some() {
            Some(LoopConditionKind::Until)
        } else {
            None
        }
    }

    fn parse_statements_until(&mut self, end_tokens: &[TokenKind]) -> Vec<Stmt> {
        let mut statements = Vec::new();

        loop {
            self.skip_separators();
            if self.at(TokenKind::EndOfFile) || end_tokens.contains(&self.current().kind) {
                break;
            }

            if let Some(statement) = self.parse_stmt() {
                statements.push(statement);
            } else {
                self.recover_statement();
            }
            self.consume_optional_terminators();
        }

        statements
    }

    fn parse_assignment_or_call_stmt(&mut self) -> Option<Stmt> {
        let checkpoint = self.position;
        let target = self.parse_postfix_expr()?;
        if self.eat(TokenKind::Eq).is_some() {
            let value = self.parse_expr()?;
            let span = target.span().merge(value.span());
            return Some(Stmt::Assignment {
                target,
                value,
                span,
            });
        }

        self.position = checkpoint;
        let expr = self.parse_expr()?;
        let args = if self.at_inline_statement_terminator() {
            Vec::new()
        } else {
            self.parse_call_args()?
        };

        Some(Stmt::Call {
            span: if let Some(last_arg) = args.last() {
                expr.span().merge(last_arg.span)
            } else {
                expr.span()
            },
            callee: expr,
            args,
        })
    }

    fn parse_call_stmt(&mut self, saw_call_keyword: bool) -> Option<Stmt> {
        let call_span = if saw_call_keyword {
            self.expect(TokenKind::KwCall, "expected `Call`")
                .map(|token| token.span)
        } else {
            None
        };

        let callee = self.parse_expr()?;
        let args = if self.at_inline_statement_terminator() {
            Vec::new()
        } else {
            self.parse_call_args()?
        };

        let span = if let Some(last_arg) = args.last() {
            call_span.unwrap_or(callee.span()).merge(last_arg.span)
        } else {
            call_span.unwrap_or(callee.span()).merge(callee.span())
        };

        Some(Stmt::Call { callee, args, span })
    }

    fn parse_call_args(&mut self) -> Option<Vec<CallArg>> {
        let mut args = Vec::new();
        args.push(self.parse_optional_call_arg()?);
        while self.eat(TokenKind::Comma).is_some() {
            args.push(self.parse_optional_call_arg()?);
        }
        Some(args)
    }

    fn parse_native_call_args(&mut self) -> Option<Vec<CallArg>> {
        let mut args = Vec::new();
        args.push(self.parse_optional_native_call_arg()?);
        while self.eat(TokenKind::Comma).is_some() {
            args.push(self.parse_optional_native_call_arg()?);
        }
        Some(args)
    }

    fn parse_optional_call_arg(&mut self) -> Option<CallArg> {
        if self.at(TokenKind::Comma) || self.at(TokenKind::RParen) {
            let value = self.empty_expr(self.current().span);
            return Some(CallArg {
                name: None,
                span: value.span(),
                value,
            });
        }
        self.parse_call_arg()
    }

    fn parse_optional_native_call_arg(&mut self) -> Option<CallArg> {
        if self.at(TokenKind::Comma) || self.at(TokenKind::RParen) {
            let value = self.empty_expr(self.current().span);
            return Some(CallArg {
                name: None,
                span: value.span(),
                value,
            });
        }
        self.parse_native_call_arg()
    }

    fn parse_native_call_arg(&mut self) -> Option<CallArg> {
        self.eat(TokenKind::KwByVal);
        self.eat(TokenKind::KwByRef);
        let value = self.parse_expr()?;
        Some(CallArg {
            name: None,
            span: value.span(),
            value,
        })
    }

    fn parse_call_arg(&mut self) -> Option<CallArg> {
        if self.at(TokenKind::Identifier) && self.peek_kind(1) == Some(TokenKind::ColonEq) {
            let name = self.advance().text.clone();
            let name_span = self.advance().span;
            let value = self.parse_expr()?;
            return Some(CallArg {
                name: Some(name),
                span: name_span.merge(value.span()),
                value,
            });
        }

        self.eat(TokenKind::KwByVal);
        self.eat(TokenKind::KwByRef);
        let value = self.parse_expr()?;
        Some(CallArg {
            name: None,
            span: value.span(),
            value,
        })
    }

    fn parse_expr(&mut self) -> Option<Expr> {
        self.parse_binary_expr(0)
    }

    fn parse_binary_expr(&mut self, min_precedence: u8) -> Option<Expr> {
        let mut left = self.parse_unary_expr()?;

        while let Some((op, precedence)) = self.current_binary_op() {
            if precedence < min_precedence {
                break;
            }

            self.advance();
            let right = self.parse_binary_expr(precedence + 1)?;
            let span = left.span().merge(right.span());
            left = Expr::Binary {
                left: Box::new(left),
                op,
                right: Box::new(right),
                span,
            };
        }

        Some(left)
    }

    fn parse_unary_expr(&mut self) -> Option<Expr> {
        let current = self.current().clone();
        match current.kind {
            TokenKind::Plus | TokenKind::Minus => {
                let op = match current.kind {
                    TokenKind::Plus => UnaryOp::Positive,
                    TokenKind::Minus => UnaryOp::Negate,
                    _ => unreachable!(),
                };
                self.advance();
                let expr = self.parse_unary_expr()?;
                let span = current.span.merge(expr.span());
                return Some(Expr::Unary {
                    op,
                    expr: Box::new(expr),
                    span,
                });
            }
            TokenKind::KwNot => {
                self.advance();
                let expr = self.parse_binary_expr(3)?;
                let span = current.span.merge(expr.span());
                return Some(Expr::Unary {
                    op: UnaryOp::Not,
                    expr: Box::new(expr),
                    span,
                });
            }
            _ => {}
        }

        self.parse_postfix_expr()
    }

    fn parse_postfix_expr(&mut self) -> Option<Expr> {
        let mut expr = self.parse_primary_expr()?;

        loop {
            if self.eat(TokenKind::Dot).is_some() {
                let member = self.expect_member_name("expected member name after `.`")?;
                let span = expr.span().merge(member.span);
                expr = Expr::MemberAccess {
                    target: Box::new(expr),
                    member: member.text,
                    span,
                };
                continue;
            }

            if self.eat(TokenKind::LParen).is_some() {
                let mut args = Vec::new();
                if !self.at(TokenKind::RParen) {
                    args.push(self.parse_optional_call_arg()?);
                    while self.eat(TokenKind::Comma).is_some() {
                        args.push(self.parse_optional_call_arg()?);
                    }
                }
                let closing = self.expect(TokenKind::RParen, "expected `)` after argument list")?;
                let span = expr.span().merge(closing.span);
                expr = Expr::Invocation {
                    target: Box::new(expr),
                    args,
                    span,
                };
                continue;
            }

            break;
        }

        Some(expr)
    }

    fn parse_primary_expr(&mut self) -> Option<Expr> {
        let token = self.current().clone();
        match token.kind {
            TokenKind::KwTypeOf => {
                let start = self.advance().clone();
                let expr = self.parse_postfix_expr()?;
                self.expect(TokenKind::KwIs, "expected `Is` in `TypeOf` expression")?;
                let (type_name, type_span) =
                    self.parse_qualified_identifier("expected type name after `Is`")?;
                Some(Expr::TypeOfIs {
                    expr: Box::new(expr),
                    type_name,
                    span: start.span.merge(type_span),
                })
            }
            TokenKind::Dot => {
                let dot = self.advance().clone();
                let member = self.expect_member_name("expected member name after `.`")?;
                Some(Expr::MemberAccess {
                    target: Box::new(Expr::Identifier {
                        name: "$with".to_string(),
                        span: dot.span,
                    }),
                    member: member.text,
                    span: dot.span.merge(member.span),
                })
            }
            TokenKind::Identifier => {
                self.advance();
                Some(Expr::Identifier {
                    name: token.text,
                    span: token.span,
                })
            }
            TokenKind::Hash => {
                self.advance();
                self.parse_postfix_expr()
            }
            TokenKind::IntegerLiteral => {
                self.advance();
                let digits = token.text.trim_end_matches(['&', '%', '!', '#', '@']);
                let value = if digits.starts_with("&H") || digits.starts_with("&h") {
                    i64::from_str_radix(&digits[2..], 16).unwrap_or(0)
                } else if digits.starts_with("&O") || digits.starts_with("&o") {
                    i64::from_str_radix(&digits[2..], 8).unwrap_or(0)
                } else {
                    digits.parse().unwrap_or(0)
                };
                Some(Expr::IntegerLiteral {
                    value,
                    span: token.span,
                })
            }
            TokenKind::FloatLiteral => {
                self.advance();
                Some(Expr::FloatLiteral {
                    value: token.text.trim_end_matches(['!', '#', '@']).to_string(),
                    span: token.span,
                })
            }
            TokenKind::StringLiteral => {
                self.advance();
                let value = token.text[1..token.text.len().saturating_sub(1)].replace("\"\"", "\"");
                Some(Expr::StringLiteral {
                    value,
                    span: token.span,
                })
            }
            TokenKind::KwTrue | TokenKind::KwFalse => {
                self.advance();
                Some(Expr::BooleanLiteral {
                    value: token.kind == TokenKind::KwTrue,
                    span: token.span,
                })
            }
            TokenKind::KwNew => {
                let start = self.advance().clone();
                let (class_name, class_span) =
                    self.parse_qualified_identifier("expected class name after `New`")?;
                Some(Expr::NewObject {
                    class_name,
                    span: start.span.merge(class_span),
                })
            }
            TokenKind::KwAddressOf => {
                let start = self.advance().clone();
                let (procedure_name, procedure_span) =
                    self.parse_qualified_identifier("expected procedure name after `AddressOf`")?;
                Some(Expr::AddressOf {
                    procedure_name,
                    span: start.span.merge(procedure_span),
                })
            }
            TokenKind::LParen => {
                self.advance();
                let expr = self.parse_expr()?;
                self.expect(TokenKind::RParen, "expected `)` after expression")?;
                Some(expr)
            }
            _ => {
                self.error_current("expected expression");
                None
            }
        }
    }

    fn empty_expr(&self, span: SourceSpan) -> Expr {
        Expr::Identifier {
            name: "Empty".to_string(),
            span,
        }
    }

    fn current_binary_op(&self) -> Option<(BinaryOp, u8)> {
        match self.current().kind {
            TokenKind::Caret => Some((BinaryOp::Power, 6)),
            TokenKind::Star => Some((BinaryOp::Multiply, 5)),
            TokenKind::Slash => Some((BinaryOp::Divide, 5)),
            TokenKind::Backslash => Some((BinaryOp::IntegerDivide, 5)),
            TokenKind::KwMod => Some((BinaryOp::Modulo, 5)),
            TokenKind::Ampersand => Some((BinaryOp::Concat, 4)),
            TokenKind::Plus => Some((BinaryOp::Add, 4)),
            TokenKind::Minus => Some((BinaryOp::Subtract, 4)),
            TokenKind::Eq => Some((BinaryOp::Equal, 3)),
            TokenKind::Ne => Some((BinaryOp::NotEqual, 3)),
            TokenKind::KwLike => Some((BinaryOp::Like, 3)),
            TokenKind::Lt => Some((BinaryOp::Less, 3)),
            TokenKind::Le => Some((BinaryOp::LessEqual, 3)),
            TokenKind::Gt => Some((BinaryOp::Greater, 3)),
            TokenKind::Ge => Some((BinaryOp::GreaterEqual, 3)),
            TokenKind::KwIs => Some((BinaryOp::Is, 3)),
            TokenKind::KwAnd => Some((BinaryOp::And, 2)),
            TokenKind::KwOr => Some((BinaryOp::Or, 1)),
            TokenKind::KwXor => Some((BinaryOp::Xor, 1)),
            _ => None,
        }
    }

    fn skip_separators(&mut self) {
        while self.at(TokenKind::Newline) || self.at(TokenKind::Colon) {
            self.advance();
        }
    }

    fn consume_optional_terminators(&mut self) {
        while self.at(TokenKind::Newline) || self.at(TokenKind::Colon) {
            self.advance();
        }
    }

    fn consume_statement_terminator(&mut self, message: &str) {
        if self.at_statement_terminator() {
            self.consume_optional_terminators();
        } else {
            self.error_current(message);
        }
    }

    fn at_statement_terminator(&self) -> bool {
        matches!(
            self.current().kind,
            TokenKind::Newline | TokenKind::Colon | TokenKind::EndOfFile
        )
    }

    fn at_inline_statement_terminator(&self) -> bool {
        self.at_statement_terminator()
            || self.at(TokenKind::KwElse)
            || self.at(TokenKind::KwElseIf)
    }

    fn recover_statement(&mut self) {
        while !self.at_statement_terminator() && !self.at(TokenKind::EndOfFile) {
            self.advance();
        }
        self.consume_optional_terminators();
    }

    fn expect(&mut self, kind: TokenKind, message: &str) -> Option<Token> {
        if self.at(kind) {
            Some(self.advance().clone())
        } else {
            self.error_current(message);
            None
        }
    }

    fn expect_identifier(&mut self, message: &str) -> Option<Token> {
        self.expect(TokenKind::Identifier, message)
    }

    fn expect_declaration_name(&mut self, message: &str) -> Option<Token> {
        if matches!(
            self.current().kind,
            TokenKind::Identifier | TokenKind::KwType
        ) {
            Some(self.advance().clone())
        } else {
            self.error_current(message);
            None
        }
    }

    fn expect_member_name(&mut self, message: &str) -> Option<Token> {
        if can_be_member_name(self.current().kind) {
            Some(self.advance().clone())
        } else {
            self.error_current(message);
            None
        }
    }

    fn parse_inline_statement_list(&mut self, stop_on_else: bool) -> Option<Vec<Stmt>> {
        let mut statements = Vec::new();
        loop {
            if self.at(TokenKind::EndOfFile)
                || self.at(TokenKind::Newline)
                || self.at(TokenKind::KwEnd)
                || self.at(TokenKind::KwElseIf)
                || (stop_on_else && self.at(TokenKind::KwElse))
            {
                break;
            }

            let stmt = self.parse_stmt()?;
            statements.push(stmt);

            if self.eat(TokenKind::Colon).is_some() {
                continue;
            }
            break;
        }
        Some(statements)
    }

    fn parse_file_handle_expr(&mut self) -> Option<Expr> {
        self.expect(TokenKind::Hash, "expected `#` before file number")?;
        self.parse_postfix_expr()
    }

    fn eat(&mut self, kind: TokenKind) -> Option<Token> {
        if self.at(kind) {
            Some(self.advance().clone())
        } else {
            None
        }
    }

    fn at(&self, kind: TokenKind) -> bool {
        self.current().kind == kind
    }

    fn peek_kind(&self, offset: usize) -> Option<TokenKind> {
        self.tokens
            .get(self.position + offset)
            .map(|token| token.kind)
    }

    fn current(&self) -> &Token {
        self.tokens
            .get(self.position)
            .unwrap_or_else(|| self.tokens.last().expect("parser always has EOF token"))
    }

    fn previous(&self) -> &Token {
        let index = self.position.saturating_sub(1);
        self.tokens
            .get(index)
            .unwrap_or_else(|| self.tokens.first().expect("parser always has tokens"))
    }

    fn current_text_is(&self, text: &str) -> bool {
        self.current().text.eq_ignore_ascii_case(text)
    }

    fn is_native_open_stmt(&self) -> bool {
        let mut index = self.position + 1;
        while let Some(token) = self.tokens.get(index) {
            match token.kind {
                TokenKind::Newline | TokenKind::Colon | TokenKind::EndOfFile => return false,
                TokenKind::KwFor => return true,
                _ => index += 1,
            }
        }
        false
    }

    fn advance(&mut self) -> &Token {
        let current_index = self.position;
        if self.position < self.tokens.len().saturating_sub(1) {
            self.position += 1;
        }
        &self.tokens[current_index]
    }

    fn error_current(&mut self, message: &str) {
        let span = self
            .tokens
            .get(self.position)
            .map(|token| token.span)
            .unwrap_or_else(|| self.source.span(self.source.len(), self.source.len()));
        self.diagnostics.push(Diagnostic::error(message, span));
    }
}

fn collapse_line_continuations(text: &str) -> String {
    let mut result = String::new();
    let mut pending = String::new();
    let mut consumed_continuation_lines = 0usize;

    for line in text.lines() {
        let trimmed = line.trim_end_matches([' ', '\t']);
        if let Some(without_marker) = trimmed.strip_suffix('_') {
            pending.push_str(without_marker.trim_end_matches([' ', '\t']));
            pending.push(' ');
            consumed_continuation_lines += 1;
        } else {
            result.push_str(&pending);
            result.push_str(line);
            result.push('\n');
            for _ in 0..consumed_continuation_lines {
                result.push('\n');
            }
            pending.clear();
            consumed_continuation_lines = 0;
        }
    }

    if !pending.is_empty() {
        result.push_str(&pending);
        result.push('\n');
        for _ in 0..consumed_continuation_lines {
            result.push('\n');
        }
    }

    result
}

fn can_be_member_name(kind: TokenKind) -> bool {
    !matches!(
        kind,
        TokenKind::EndOfFile
            | TokenKind::Newline
            | TokenKind::Colon
            | TokenKind::ColonEq
            | TokenKind::Comma
            | TokenKind::Dot
            | TokenKind::LParen
            | TokenKind::RParen
            | TokenKind::Hash
            | TokenKind::Ampersand
            | TokenKind::Plus
            | TokenKind::Minus
            | TokenKind::Star
            | TokenKind::Slash
            | TokenKind::Backslash
            | TokenKind::Eq
            | TokenKind::Lt
            | TokenKind::Gt
            | TokenKind::Le
            | TokenKind::Ge
            | TokenKind::Ne
            | TokenKind::IntegerLiteral
            | TokenKind::StringLiteral
    )
}

trait ProcedureKindExt {
    fn end_token(self) -> TokenKind;
}

impl ProcedureKindExt for ProcedureKind {
    fn end_token(self) -> TokenKind {
        match self {
            ProcedureKind::Sub => TokenKind::KwSub,
            ProcedureKind::Function => TokenKind::KwFunction,
            ProcedureKind::PropertyGet
            | ProcedureKind::PropertyLet
            | ProcedureKind::PropertySet => TokenKind::KwProperty,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::parse_module;
    use crate::frontend::ast::{
        BinaryOp, ClassMember, ExitKind, Expr, ModuleMember, ParamMode, Stmt,
    };
    use crate::frontend::conditional::{ConditionalCompileOptions, ConditionalValue};
    use std::collections::HashMap;

    #[test]
    fn parses_class_and_property() {
        let parsed = parse_module(
            "Class Counter\nDim value As Integer\nProperty Get Value() As Integer\nValue = value\nEnd Property\nEnd Class\n",
        );

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        let ModuleMember::Class(class) = &parsed.module.members[0] else {
            panic!("expected class");
        };
        assert_eq!(class.name, "Counter");
        assert_eq!(class.members.len(), 2);
    }

    #[test]
    fn parses_optional_byref_and_redim() {
        let parsed = parse_module(
            "Sub Main(Optional ByVal name As String = \"x\", ByRef values() As Integer)\nReDim Preserve values(1 To 3)\nEnd Sub\n",
        );

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        let ModuleMember::Procedure(procedure) = &parsed.module.members[0] else {
            panic!("expected procedure");
        };
        assert_eq!(procedure.params[0].mode, ParamMode::ByVal);
        assert!(procedure.params[0].is_optional);
        assert!(procedure.params[1].is_dynamic_array);
        assert!(matches!(
            procedure.body[0],
            Stmt::ReDim { preserve: true, .. }
        ));
    }

    #[test]
    fn parses_named_args_invocation_and_on_error() {
        let parsed = parse_module(
            "Function Main() As Integer\nOn Error Resume Next\nhandler:\nSet obj = New Counter\nMain = AddOne(value:=1)\nResume Next\nEnd Function\n",
        );

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        let ModuleMember::Procedure(procedure) = &parsed.module.members[0] else {
            panic!("expected procedure");
        };
        assert!(matches!(procedure.body[0], Stmt::OnErrorResumeNext { .. }));
        assert!(matches!(procedure.body[1], Stmt::Label { .. }));
        assert!(matches!(procedure.body[2], Stmt::SetAssignment { .. }));
        let Stmt::Assignment { value, .. } = &procedure.body[3] else {
            panic!("expected assignment");
        };
        let Expr::Invocation { args, .. } = value else {
            panic!("expected invocation expr");
        };
        assert_eq!(args[0].name.as_deref(), Some("value"));
    }

    #[test]
    fn parses_resume_forms() {
        let parsed = parse_module(
            "Function Main() As Long\nOn Error GoTo handler\nResume\nhandler:\nResume Next\nResume done\ndone:\nEnd Function\n",
        );

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        let ModuleMember::Procedure(procedure) = &parsed.module.members[0] else {
            panic!("expected procedure");
        };
        assert!(matches!(procedure.body[1], Stmt::Resume { .. }));
        assert!(matches!(procedure.body[3], Stmt::ResumeNext { .. }));
        assert!(matches!(procedure.body[4], Stmt::ResumeLabel { .. }));
    }

    #[test]
    fn parses_string_concat_operator() {
        let parsed =
            parse_module("Function Main() As String\nMain = \"a\" & \"b\"\nEnd Function\n");

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        let ModuleMember::Procedure(procedure) = &parsed.module.members[0] else {
            panic!("expected procedure");
        };
        let Stmt::Assignment { value, .. } = &procedure.body[0] else {
            panic!("expected assignment");
        };
        let Expr::Binary { op, .. } = value else {
            panic!("expected binary expression");
        };
        assert_eq!(*op, BinaryOp::Concat);
    }

    #[test]
    fn parses_native_file_io_statements() {
        let parsed = parse_module(
            "Sub Main()\nDim outfile\nDim value As Long\noutfile = FreeFile()\nOpen \"output.txt\" For Random As #outfile Len = 8\nPut #outfile, , value\nGet #outfile, , value\nClose #outfile\nEnd Sub\n",
        );

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        let ModuleMember::Procedure(procedure) = &parsed.module.members[0] else {
            panic!("expected procedure");
        };
        assert_eq!(procedure.body.len(), 7);
        let Stmt::Call { callee, args, .. } = &procedure.body[3] else {
            panic!("expected Open call");
        };
        let Expr::Identifier { name, .. } = callee else {
            panic!("expected identifier callee");
        };
        assert_eq!(name, "Open");
        assert_eq!(args.len(), 4);

        let Stmt::Call { callee, args, .. } = &procedure.body[4] else {
            panic!("expected Put call");
        };
        let Expr::Identifier { name, .. } = callee else {
            panic!("expected identifier callee");
        };
        assert_eq!(name, "Put");
        assert_eq!(args.len(), 3);

        let Stmt::Call { callee, args, .. } = &procedure.body[5] else {
            panic!("expected Get call");
        };
        let Expr::Identifier { name, .. } = callee else {
            panic!("expected identifier callee");
        };
        assert_eq!(name, "Get");
        assert_eq!(args.len(), 3);

        let Stmt::Call { callee, args, .. } = &procedure.body[6] else {
            panic!("expected Close call");
        };
        let Expr::Identifier { name, .. } = callee else {
            panic!("expected identifier callee");
        };
        assert_eq!(name, "Close");
        assert_eq!(args.len(), 1);
    }

    #[test]
    fn parses_hash_file_handles_in_expression_calls() {
        let parsed = parse_module("Sub Main()\nstFileContent = Input(LOF(lFn), #lFn)\nEnd Sub\n");

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
    }

    #[test]
    fn parses_hex_integer_literals_in_expressions() {
        let parsed = parse_module(
            "Sub Main()\nlCharCode = abExpression(i) Or (&H100 * abExpression(i + 1))\nEnd Sub\n",
        );

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
    }

    #[test]
    fn parses_redim_as_declaration_and_numeric_suffixes() {
        let parsed = parse_module(
            "Sub Main()\nReDim values(0 To 3) As Long\nCopyMemory ByVal ptr, 0&, 4\nEnd Sub\n",
        );

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        let ModuleMember::Procedure(procedure) = &parsed.module.members[0] else {
            panic!("expected procedure");
        };
        let Stmt::ReDim {
            target,
            type_name,
            bounds,
            ..
        } = &procedure.body[0]
        else {
            panic!("expected redim");
        };
        let Expr::Identifier { name, .. } = target else {
            panic!("expected identifier target");
        };
        assert_eq!(name, "values");
        assert_eq!(type_name.as_ref().map(|ty| ty.name.as_str()), Some("Long"));
        assert_eq!(bounds.len(), 1);

        let Stmt::Call { args, .. } = &procedure.body[1] else {
            panic!("expected call");
        };
        let Expr::IntegerLiteral { value, .. } = &args[1].value else {
            panic!("expected integer literal");
        };
        assert_eq!(*value, 0);
    }

    #[test]
    fn parses_external_declare_function() {
        let parsed = parse_module(
            "Declare Function lstrlenA Lib \"kernel32\" Alias \"lstrlenA\" (ByVal lpString As String) As Long\n",
        );

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        let ModuleMember::Procedure(procedure) = &parsed.module.members[0] else {
            panic!("expected procedure");
        };
        let external = procedure.external.as_ref().expect("expected external");
        assert_eq!(procedure.name, "lstrlenA");
        assert_eq!(external.lib_name, "kernel32");
        assert_eq!(external.alias.as_deref(), Some("lstrlenA"));
    }

    #[test]
    fn parses_external_declare_with_any_signature() {
        let parsed = parse_module(
            "Declare Function GetProcAddress Lib \"kernel32\" (ByVal hModule As Any, ByVal lpProcName As Any) As Any\n",
        );

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        let ModuleMember::Procedure(procedure) = &parsed.module.members[0] else {
            panic!("expected procedure");
        };
        assert_eq!(
            procedure.params[0]
                .type_name
                .as_ref()
                .map(|ty| ty.name.as_str()),
            Some("Any")
        );
        assert_eq!(
            procedure.params[1]
                .type_name
                .as_ref()
                .map(|ty| ty.name.as_str()),
            Some("Any")
        );
        assert_eq!(
            procedure.return_type.as_ref().map(|ty| ty.name.as_str()),
            Some("Any")
        );
    }

    #[test]
    fn parses_external_declare_with_object_and_array_params() {
        let parsed = parse_module(
            "Private Declare PtrSafe Function rtcCallByName Lib \"VBE7.dll\" (ByVal cObj As Object, ByVal sMethod As LongPtr, ByVal eCallType As VbCallType, ByRef pArgs() As Variant, ByVal lcid As Long) As Variant\n",
        );

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
    }

    #[test]
    fn parses_wrapped_class_with_hoisted_declare_and_const() {
        let parsed = parse_module(
            "Private Declare PtrSafe Function rtcCallByName Lib \"VBE7.dll\" (ByVal cObj As Object, ByVal sMethod As LongPtr, ByVal eCallType As VbCallType, ByRef pArgs() As Variant, ByVal lcid As Long) As Variant\nPrivate Const UniqueConst As String = \"3207af79-30df-4890-ade1-640f9f28f309\"\nClass stdLambda\nPrivate This As TThis\nEnd Class\n",
        );

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
    }

    #[test]
    fn parses_addressof_expression() {
        let parsed = parse_module(
            "Declare Function EnumWindows Lib \"user32\" (ByVal callback As Any, ByVal lParam As Any) As Long\nSub Main()\nEnumWindows AddressOf EnumProc, 0\nEnd Sub\nPrivate Function EnumProc(ByVal hwnd As Long, ByVal lParam As Long) As Long\nEnumProc = 0\nEnd Function\n",
        );

        let stmt = match &parsed.module.members[1] {
            ModuleMember::Procedure(proc) => proc.body.first().expect("statement"),
            _ => panic!("expected procedure"),
        };
        let Stmt::Call { args, .. } = stmt else {
            panic!("expected call statement");
        };
        match &args[0].value {
            Expr::AddressOf { procedure_name, .. } => assert_eq!(procedure_name, "EnumProc"),
            other => panic!("expected AddressOf expression, got {other:?}"),
        }
    }

    #[test]
    fn parses_fixed_length_string_declaration() {
        let parsed = parse_module("Sub Main()\nDim userName As String * 255\nEnd Sub\n");

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        let ModuleMember::Procedure(procedure) = &parsed.module.members[0] else {
            panic!("expected procedure");
        };
        let Stmt::VarDecl(decl) = &procedure.body[0] else {
            panic!("expected variable declaration");
        };
        let type_name = decl.type_name.as_ref().expect("expected type name");
        assert_eq!(type_name.name, "String");
        assert_eq!(type_name.fixed_length, Some(255));
    }

    #[test]
    fn defaults_parameters_to_byref() {
        let parsed = parse_module(
            "Declare Function GetUserNameA Lib \"advapi32.dll\" (ByVal lpBuffer As String, nSize As Long) As Long\n",
        );

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        let ModuleMember::Procedure(procedure) = &parsed.module.members[0] else {
            panic!("expected procedure");
        };
        assert_eq!(procedure.params[0].mode, ParamMode::ByVal);
        assert_eq!(procedure.params[1].mode, ParamMode::ByRef);
    }

    #[test]
    fn preprocesses_conditional_compilation_with_default_constants() {
        let parsed = parse_module(
            "#If VBA6 Then\nFunction Main() As Long\nMain = 1\nEnd Function\n#Else\nFunction Main() As Long\nMain = 2\nEnd Function\n#End If\n",
        );

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert_eq!(parsed.module.members.len(), 1);
        let ModuleMember::Procedure(procedure) = &parsed.module.members[0] else {
            panic!("expected procedure");
        };
        let Stmt::Assignment { value, .. } = &procedure.body[0] else {
            panic!("expected assignment");
        };
        let Expr::IntegerLiteral { value, .. } = value else {
            panic!("expected integer literal");
        };
        assert_eq!(*value, 1);
    }

    #[test]
    fn preprocesses_conditional_compilation_with_custom_constants() {
        let mut options = ConditionalCompileOptions {
            constants: HashMap::new(),
        };
        options
            .constants
            .insert("feature".to_string(), ConditionalValue::Boolean(false));

        let parsed = super::parse_module_with_options(
            "#Const LocalFeature = True\n#If LocalFeature And Not Feature Then\nFunction Main() As Long\nMain = 7\nEnd Function\n#Else\nFunction Main() As Long\nMain = 9\nEnd Function\n#End If\n",
            &options,
        );

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        let ModuleMember::Procedure(procedure) = &parsed.module.members[0] else {
            panic!("expected procedure");
        };
        let Stmt::Assignment { value, .. } = &procedure.body[0] else {
            panic!("expected assignment");
        };
        let Expr::IntegerLiteral { value, .. } = value else {
            panic!("expected integer literal");
        };
        assert_eq!(*value, 7);
    }

    #[test]
    fn parses_l1_control_flow_constructs() {
        let parsed = parse_module(
            "Sub Main()\nDim i As Long\nDo While i < 10\nIf i = 1 Then\ni = i + 1\nElseIf i = 2 Then\nExit Do\nElse\ni = i + 2\nEnd If\nLoop\nWhile i < 20\ni = i + 1\nWend\nExit Sub\nEnd Sub\n",
        );

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        let ModuleMember::Procedure(procedure) = &parsed.module.members[0] else {
            panic!("expected procedure");
        };
        assert!(matches!(procedure.body[1], Stmt::DoLoop { .. }));
        assert!(matches!(procedure.body[2], Stmt::While { .. }));
        assert!(matches!(
            procedure.body[3],
            Stmt::Exit {
                kind: ExitKind::Sub,
                ..
            }
        ));

        let Stmt::DoLoop { body, .. } = &procedure.body[1] else {
            panic!("expected do loop");
        };
        let Stmt::If { else_body, .. } = &body[0] else {
            panic!("expected if");
        };
        assert!(matches!(else_body[0], Stmt::If { .. }));
    }

    #[test]
    fn parses_l2_select_case_enum_and_const() {
        let parsed = parse_module(
            "Const BaseValue As Long = 2\nEnum Color\nColorRed = BaseValue\nColorBlue\nEnd Enum\nFunction Main() As Long\nSelect Case ColorBlue\nCase BaseValue, ColorRed + 1\nMain = 10\nCase Else\nMain = 20\nEnd Select\nEnd Function\n",
        );

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(matches!(parsed.module.members[0], ModuleMember::Const(_)));
        assert!(matches!(parsed.module.members[1], ModuleMember::Enum(_)));
        let ModuleMember::Procedure(procedure) = &parsed.module.members[2] else {
            panic!("expected procedure");
        };
        let Stmt::SelectCase {
            cases, else_body, ..
        } = &procedure.body[0]
        else {
            panic!("expected select case");
        };
        assert_eq!(cases.len(), 1);
        assert_eq!(cases[0].values.len(), 2);
        assert_eq!(else_body.len(), 1);
    }

    #[test]
    fn parses_l3_richer_declarations() {
        let parsed = parse_module(
            "Public counter As Long\nPrivate Static Function NextValue() As Long\nStatic current As Long\ncurrent = current + 1\nNextValue = current\nEnd Function\n",
        );

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        let ModuleMember::Var(var) = &parsed.module.members[0] else {
            panic!("expected module variable");
        };
        assert_eq!(
            var.access,
            Some(crate::frontend::ast::AccessModifier::Public)
        );

        let ModuleMember::Procedure(procedure) = &parsed.module.members[1] else {
            panic!("expected procedure");
        };
        assert_eq!(
            procedure.access,
            Some(crate::frontend::ast::AccessModifier::Private)
        );
        assert!(procedure.is_static);
        let Stmt::VarDecl(local) = &procedure.body[0] else {
            panic!("expected static local declaration");
        };
        assert_eq!(local.storage, crate::frontend::ast::VarStorage::Static);
    }

    #[test]
    fn parses_l4_type_and_with() {
        let parsed = parse_module(
            "Type Point\nX As Long\nY As Long\nEnd Type\nFunction Main() As Long\nDim p As Point\nWith p\n.X = 1\n.Y = .X + 2\nEnd With\nMain = p.Y\nEnd Function\n",
        );

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(matches!(parsed.module.members[0], ModuleMember::Type(_)));
        let ModuleMember::Procedure(procedure) = &parsed.module.members[1] else {
            panic!("expected procedure");
        };
        assert!(matches!(procedure.body[1], Stmt::With { .. }));
    }

    #[test]
    fn parses_for_each_loop() {
        let result = parse_module(
            "Function Main() As Long\nDim values() As Integer\nDim value As Integer\nFor Each value In values\nMain = Main + value\nNext\nEnd Function\n",
        );

        assert!(result.diagnostics.is_empty(), "{:#?}", result.diagnostics);
        let procedure = match &result.module.members[0] {
            ModuleMember::Procedure(procedure) => procedure,
            other => panic!("expected procedure, got {other:?}"),
        };
        assert!(matches!(procedure.body[2], Stmt::ForEach { .. }));
    }

    #[test]
    fn parses_l6_implements_events_and_withevents() {
        let result = parse_module(
            "Class Notifier\nEvent Changed(ByVal value As Long)\nSub Fire(ByVal value As Long)\nRaiseEvent Changed(value)\nEnd Sub\nEnd Class\nClass Counter\nImplements ICounter\nFunction ICounter_Value() As Long\nICounter_Value = 1\nEnd Function\nEnd Class\nDim WithEvents watcher As Notifier\nPrivate Sub watcher_Changed(ByVal value As Long)\nEnd Sub\n",
        );

        assert!(result.diagnostics.is_empty(), "{:#?}", result.diagnostics);
        let ModuleMember::Class(notifier) = &result.module.members[0] else {
            panic!("expected first class");
        };
        assert_eq!(notifier.events.len(), 1);
        let ClassMember::Procedure(fire) = &notifier.members[0] else {
            panic!("expected fire procedure");
        };
        assert!(matches!(fire.body[0], Stmt::RaiseEvent { .. }));
        let ModuleMember::Class(counter) = &result.module.members[1] else {
            panic!("expected second class");
        };
        assert_eq!(counter.implements, vec!["ICounter".to_string()]);
        let ModuleMember::Var(var) = &result.module.members[2] else {
            panic!("expected module variable");
        };
        assert!(var.with_events);
    }

    #[test]
    fn parses_gosub_and_return() {
        let result =
            parse_module("Sub Main()\nGoSub handler\nExit Sub\nhandler:\nReturn\nEnd Sub\n");

        assert!(result.diagnostics.is_empty(), "{:#?}", result.diagnostics);
        let procedure = match &result.module.members[0] {
            ModuleMember::Procedure(procedure) => procedure,
            other => panic!("expected procedure, got {other:?}"),
        };
        assert!(matches!(procedure.body[0], Stmt::GoSub { .. }));
        assert!(matches!(procedure.body[3], Stmt::Return { .. }));
    }
}
