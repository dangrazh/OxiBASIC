use std::collections::{HashMap, HashSet};

use crate::frontend::ast::{
    AccessModifier, ArrayBound, BinaryOp, CallArg, ClassDecl, ClassMember, ConstDecl, EnumDecl,
    EventDecl, ExitKind, Expr, LoopConditionKind, Module, ModuleMember, ModuleOption, ParamMode,
    ProcedureDecl, ProcedureKind, Stmt, TypeDecl, TypeName, UnaryOp, VarDecl, VarStorage,
};
use crate::frontend::diagnostic::Diagnostic;
use crate::frontend::source_text::SourceSpan;
use crate::semantic::bound::{
    BoundArgument, BoundArrayBound, BoundAssertCapture, BoundCall, BoundCallable, BoundCaseBlock,
    BoundExpr, BoundExprKind, BoundForEachSource, BoundModule, BoundProcedure, BoundStmt,
};
use crate::semantic::library::intrinsic_return_type;
use crate::semantic::scope::{ProcedureScope, normalize_name};
use crate::semantic::symbols::{
    AutomationGlobalInfo, ClassSymbol, ComMemberInfo, ComTypeInfo, ConstantSymbol,
    ConstantValueSymbol, EnumMemberSymbol, EnumSymbol, EventSymbol, ExternalProcedureSymbol,
    FieldSymbol, FunctionReturnSymbol, Intrinsic, LocalSymbol, ModuleSymbol, ModuleVariableSymbol,
    ParameterSymbol, ProcedureSymbol, StaticLocalSymbol, UserFieldSymbol, UserTypeSymbol,
    VariableSymbol, builtin_constant_symbols,
};
use crate::semantic::types::TypeSymbol;

#[derive(Debug, Clone, PartialEq)]
pub struct BindResult {
    pub module: BoundModule,
    pub diagnostics: Vec<Diagnostic>,
}

pub fn bind_module(module: &Module) -> BindResult {
    bind_module_with_com_context(module, HashMap::new(), HashMap::new())
}

pub fn bind_module_with_com_types(
    module: &Module,
    com_types: HashMap<String, ComTypeInfo>,
) -> BindResult {
    bind_module_with_com_context(module, com_types, HashMap::new())
}

pub fn bind_module_with_com_context(
    module: &Module,
    com_types: HashMap<String, ComTypeInfo>,
    automation_globals: HashMap<String, AutomationGlobalInfo>,
) -> BindResult {
    let mut binder = Binder::new(module, com_types, automation_globals);
    let bound_module = binder.bind_module();

    BindResult {
        module: bound_module,
        diagnostics: binder.diagnostics,
    }
}

struct Binder<'a> {
    module: &'a Module,
    option_explicit: bool,
    module_procedures: HashMap<String, ProcedureSymbol>,
    classes: HashMap<String, ClassSymbol>,
    user_types: HashMap<String, UserTypeSymbol>,
    module_consts: HashMap<String, ConstantSymbol>,
    builtin_consts: HashMap<String, ConstantSymbol>,
    module_enums: HashMap<String, EnumSymbol>,
    module_variables: HashMap<String, ModuleVariableSymbol>,
    com_types: HashMap<String, ComTypeInfo>,
    automation_globals: HashMap<String, AutomationGlobalInfo>,
    diagnostics: Vec<Diagnostic>,
}

impl<'a> Binder<'a> {
    fn new(
        module: &'a Module,
        com_types: HashMap<String, ComTypeInfo>,
        automation_globals: HashMap<String, AutomationGlobalInfo>,
    ) -> Self {
        let option_explicit = module
            .options
            .iter()
            .any(|option| matches!(option, ModuleOption::Explicit(_)));

        Self {
            module,
            option_explicit,
            module_procedures: HashMap::new(),
            classes: HashMap::new(),
            user_types: HashMap::new(),
            module_consts: HashMap::new(),
            builtin_consts: builtin_constant_symbols(),
            module_enums: HashMap::new(),
            module_variables: HashMap::new(),
            com_types,
            automation_globals,
            diagnostics: Vec::new(),
        }
    }

    fn bind_module(&mut self) -> BoundModule {
        let (module_procs, classes, user_types, consts, enums, variables) = self.collect_symbols();
        self.validate_implements();
        let symbol = ModuleSymbol {
            name: "<module>".to_string(),
            option_explicit: self.option_explicit,
            procedures: module_procs.clone(),
            classes: classes.clone(),
            consts: consts.clone(),
            enums: enums.clone(),
            user_types: user_types.clone(),
            variables: variables.clone(),
        };

        let mut procedures = Vec::new();
        for member in &self.module.members {
            match member {
                ModuleMember::Procedure(procedure) => {
                    procedures.push(self.bind_procedure(procedure, None, &[]))
                }
                ModuleMember::Class(class) => {
                    if let Some(class_symbol) =
                        self.classes.get(&normalize_name(&class.name)).cloned()
                    {
                        let fields = class_symbol
                            .fields
                            .iter()
                            .cloned()
                            .map(VariableSymbol::Field)
                            .collect::<Vec<_>>();
                        for class_member in &class.members {
                            if let ClassMember::Procedure(procedure) = class_member {
                                procedures.push(self.bind_procedure(
                                    procedure,
                                    Some(class_symbol.clone()),
                                    &fields,
                                ));
                            }
                        }
                    }
                }
                ModuleMember::Const(_)
                | ModuleMember::Enum(_)
                | ModuleMember::Type(_)
                | ModuleMember::Var(_) => {}
            }
        }

        BoundModule {
            symbol,
            procedures,
            classes,
            consts,
            enums,
            user_types,
            variables,
        }
    }

    fn collect_symbols(
        &mut self,
    ) -> (
        Vec<ProcedureSymbol>,
        Vec<ClassSymbol>,
        Vec<UserTypeSymbol>,
        Vec<ConstantSymbol>,
        Vec<EnumSymbol>,
        Vec<ModuleVariableSymbol>,
    ) {
        // Pass 1: Pre-register class, enum, and user-defined type names so that
        // forward references resolve during the full symbol-collection pass.
        for member in &self.module.members {
            match member {
                ModuleMember::Class(class) => {
                    let key = normalize_name(&class.name);
                    self.classes.entry(key).or_insert_with(|| ClassSymbol {
                        name: class.name.clone(),
                        implements: Vec::new(),
                        events: Vec::new(),
                        fields: Vec::new(),
                        members: Vec::new(),
                    });
                }
                ModuleMember::Enum(enum_decl) => {
                    let key = normalize_name(&enum_decl.name);
                    self.module_enums.entry(key).or_insert_with(|| EnumSymbol {
                        name: enum_decl.name.clone(),
                        members: Vec::new(),
                    });
                }
                ModuleMember::Type(type_decl) => {
                    let key = normalize_name(&type_decl.name);
                    self.user_types.entry(key).or_insert_with(|| UserTypeSymbol {
                        name: type_decl.name.clone(),
                        fields: Vec::new(),
                    });
                }
                _ => {}
            }
        }

        // Pass 2: Full symbol collection. All class/enum names are already
        // registered, so resolve_declared_type can find them.
        let mut procedures = Vec::new();
        let mut classes = Vec::new();
        let mut user_types = Vec::new();
        let mut consts = Vec::new();
        let mut enums = Vec::new();
        let mut variables = Vec::new();
        // Track per-enum access modifiers so we can detect true public duplicates.
        let mut enum_access: HashMap<String, bool> = HashMap::new();

        for member in &self.module.members {
            match member {
                ModuleMember::Procedure(procedure) => {
                    let symbol = self.declare_procedure_symbol(procedure, None);
                    let key = normalize_name(&symbol.name);
                    if let Some(_existing) = self.module_procedures.insert(key, symbol.clone()) {
                        // In VBA, private Declare/Sub/Function in different
                        // modules may share names.  Only flag true public
                        // collisions.
                        let is_private =
                            matches!(procedure.access, None | Some(AccessModifier::Private));
                        if !is_private {
                            self.diagnostics.push(Diagnostic::error(
                                format!("duplicate procedure `{}`", symbol.name),
                                procedure.span,
                            ));
                        }
                    }
                    procedures.push(symbol);
                }
                ModuleMember::Class(class) => {
                    let symbol = self.declare_class_symbol(class);
                    let key = normalize_name(&symbol.name);
                    // Overwrite the placeholder from pass 1 (or a prior class).
                    if let Some(existing) = self.classes.insert(key, symbol.clone()) {
                        // Only flag if the existing was a fully-built symbol
                        // (non-empty members/fields), meaning a true duplicate.
                        if !existing.members.is_empty() || !existing.fields.is_empty() {
                            self.diagnostics.push(Diagnostic::error(
                                format!("duplicate class `{}`", symbol.name),
                                class.span,
                            ));
                        }
                    }
                    classes.push(symbol);
                }
                ModuleMember::Type(type_decl) => {
                    let symbol = self.declare_user_type_symbol(type_decl);
                    let key = normalize_name(&symbol.name);
                    if let Some(existing) = self.user_types.insert(key, symbol.clone()) {
                        if !existing.fields.is_empty() {
                        self.diagnostics.push(Diagnostic::error(
                            format!("duplicate type `{}`", symbol.name),
                            type_decl.span,
                        ));
                        }
                    }
                    user_types.push(symbol);
                }
                ModuleMember::Const(const_decl) => {
                    if let Some(symbol) = self.declare_const_symbol(const_decl) {
                        let key = normalize_name(&symbol.name);
                        if self.module_consts.insert(key, symbol.clone()).is_some() {
                            let is_private =
                                matches!(const_decl.access, None | Some(AccessModifier::Private));
                            if !is_private {
                                self.diagnostics.push(Diagnostic::error(
                                    format!("duplicate constant `{}`", symbol.name),
                                    const_decl.span,
                                ));
                            }
                        }
                        consts.push(symbol);
                    }
                }
                ModuleMember::Enum(enum_decl) => {
                    if let Some(symbol) = self.declare_enum_symbol(enum_decl) {
                        let key = normalize_name(&symbol.name);
                        let new_is_private =
                            matches!(enum_decl.access, None | Some(AccessModifier::Private));
                        if let Some(existing) =
                            self.module_enums.insert(key.clone(), symbol.clone())
                        {
                            // Placeholders from pass 1 have empty members — never flag those.
                            // Also allow when either the existing or new enum is private,
                            // since private enums in different modules may share a name.
                            let existing_is_private = *enum_access.get(&key).unwrap_or(&true);
                            if !new_is_private
                                && !existing_is_private
                                && !existing.members.is_empty()
                            {
                                self.diagnostics.push(Diagnostic::error(
                                    format!("duplicate enum `{}`", symbol.name),
                                    enum_decl.span,
                                ));
                            }
                        }
                        enum_access.insert(key, new_is_private);
                        enums.push(symbol);
                    }
                }
                ModuleMember::Var(decl) => {
                    let symbol = self.declare_module_var_symbol(decl);
                    let key = normalize_name(&symbol.name);
                    if self.module_variables.insert(key, symbol.clone()).is_some() {
                        let is_private =
                            matches!(decl.access, None | Some(AccessModifier::Private));
                        if !is_private {
                            self.diagnostics.push(Diagnostic::error(
                                format!("duplicate module variable `{}`", symbol.name),
                                decl.span,
                            ));
                        }
                    }
                    variables.push(symbol);
                }
            }
        }

        if !self.classes.contains_key(&normalize_name("Collection")) {
            let collection = builtin_collection_class_symbol();
            self.classes
                .insert(normalize_name(&collection.name), collection.clone());
            classes.push(collection);
        }

        (procedures, classes, user_types, consts, enums, variables)
    }

    fn declare_class_symbol(&mut self, class: &ClassDecl) -> ClassSymbol {
        let fields = class
            .members
            .iter()
            .filter_map(|member| match member {
                ClassMember::Field(field) => Some(self.declare_field_symbol(field)),
                ClassMember::Procedure(_) => None,
            })
            .collect::<Vec<_>>();
        let events = class
            .events
            .iter()
            .map(|event| self.declare_event_symbol(event))
            .collect::<Vec<_>>();

        let members = class
            .members
            .iter()
            .filter_map(|member| match member {
                ClassMember::Procedure(procedure) => {
                    Some(self.declare_procedure_symbol(procedure, Some(class.name.clone())))
                }
                ClassMember::Field(_) => None,
            })
            .collect::<Vec<_>>();

        ClassSymbol {
            name: class.name.clone(),
            implements: class.implements.clone(),
            events,
            fields,
            members,
        }
    }

    fn declare_field_symbol(&mut self, decl: &VarDecl) -> FieldSymbol {
        let (ty, array_element_type, object_class, fixed_string_len) = self.resolve_declared_type(
            decl.type_name.as_ref(),
            decl.is_dynamic_array || decl.array_bounds.is_some(),
            decl.span,
        );
        if decl.with_events && (ty != TypeSymbol::Object || object_class.is_none()) {
            self.diagnostics.push(Diagnostic::error(
                "`WithEvents` fields must declare a concrete object class type",
                decl.span,
            ));
        }
        FieldSymbol {
            name: decl.name.clone(),
            with_events: decl.with_events,
            ty,
            array_element_type,
            object_class,
            fixed_string_len,
        }
    }

    fn declare_event_symbol(&mut self, decl: &EventDecl) -> EventSymbol {
        let params = decl
            .params
            .iter()
            .map(|param| {
                let (ty, array_element_type, object_class, fixed_string_len) = self
                    .resolve_declared_type(
                        param.type_name.as_ref(),
                        param.is_dynamic_array,
                        param.span,
                    );
                ParameterSymbol {
                    name: param.name.clone(),
                    ty,
                    mode: param.mode,
                    is_optional: false,
                    is_param_array: param.is_param_array,
                    default_value: None,
                    array_element_type,
                    object_class,
                    fixed_string_len,
                }
            })
            .collect();
        EventSymbol {
            name: decl.name.clone(),
            params,
        }
    }

    fn declare_user_type_symbol(&mut self, decl: &TypeDecl) -> UserTypeSymbol {
        let fields = decl
            .fields
            .iter()
            .map(|field| {
                let (ty, array_element_type, object_class, fixed_string_len) = self
                    .resolve_declared_type(
                        field.type_name.as_ref(),
                        field.is_dynamic_array || field.array_bounds.is_some(),
                        field.span,
                    );
                UserFieldSymbol {
                    name: field.name.clone(),
                    ty,
                    array_element_type,
                    object_class,
                    fixed_string_len,
                }
            })
            .collect();
        UserTypeSymbol {
            name: decl.name.clone(),
            fields,
        }
    }

    fn declare_module_var_symbol(&mut self, decl: &VarDecl) -> ModuleVariableSymbol {
        let (ty, array_element_type, object_class, fixed_string_len) = self.resolve_declared_type(
            decl.type_name.as_ref(),
            decl.is_dynamic_array || decl.array_bounds.is_some(),
            decl.span,
        );
        if decl.with_events && (ty != TypeSymbol::Object || object_class.is_none()) {
            self.diagnostics.push(Diagnostic::error(
                "`WithEvents` variables must declare a concrete object class type",
                decl.span,
            ));
        }
        ModuleVariableSymbol {
            access: decl.access,
            name: decl.name.clone(),
            with_events: decl.with_events,
            ty,
            array_element_type,
            object_class,
            fixed_string_len,
        }
    }

    fn validate_implements(&mut self) {
        let classes = self.classes.clone();
        for class in classes.values() {
            for interface_name in &class.implements {
                let Some(interface) = classes.get(&normalize_name(interface_name)) else {
                    self.diagnostics.push(Diagnostic::error(
                        format!("unknown interface `{interface_name}` in `Implements`"),
                        builtin_span(),
                    ));
                    continue;
                };

                for member in &interface.members {
                    let expected_name = format!("{}_{}", interface.name, member.name);
                    let implementation = class.members.iter().find(|candidate| {
                        candidate.kind == member.kind
                            && candidate.name.eq_ignore_ascii_case(&expected_name)
                    });
                    let Some(implementation) = implementation else {
                        self.diagnostics.push(Diagnostic::error(
                            format!(
                                "class `{}` does not implement `{}` member `{}`",
                                class.name, interface.name, member.name
                            ),
                            builtin_span(),
                        ));
                        continue;
                    };
                    if !procedure_signatures_match(implementation, member) {
                        self.diagnostics.push(Diagnostic::error(
                            format!(
                                "implementation `{}` does not match interface member `{}`",
                                implementation.name, member.name
                            ),
                            builtin_span(),
                        ));
                    }
                }
            }
        }
    }

    fn declare_const_symbol(&mut self, decl: &ConstDecl) -> Option<ConstantSymbol> {
        let value = self.eval_constant_expr(&decl.value)?;
        let declared_ty = decl
            .type_name
            .as_ref()
            .and_then(|type_name| TypeSymbol::from_name(&type_name.name))
            .unwrap_or_else(|| type_symbol_for_constant_value(&value));
        let value = coerce_constant_value(value, declared_ty, decl.span, &mut self.diagnostics)?;
        Some(ConstantSymbol {
            name: decl.name.clone(),
            ty: declared_ty,
            value,
        })
    }

    fn declare_enum_symbol(&mut self, decl: &EnumDecl) -> Option<EnumSymbol> {
        let mut members = Vec::new();
        let mut next_value = 0i64;

        for member in &decl.members {
            let value = match member.value.as_ref() {
                Some(expr) => match self.eval_constant_expr(expr)? {
                    ConstantValueSymbol::Integer(value) => value,
                    _ => {
                        self.diagnostics.push(Diagnostic::error(
                            "enum member value must be an integer constant expression",
                            member.span,
                        ));
                        return None;
                    }
                },
                None => next_value,
            };
            next_value = value.saturating_add(1);

            let full_name = format!("{}.{}", decl.name, member.name);
            let const_symbol = ConstantSymbol {
                name: full_name,
                ty: TypeSymbol::Long,
                value: ConstantValueSymbol::Integer(value),
            };
            self.module_consts
                .insert(normalize_name(&member.name), const_symbol.clone());
            self.module_consts
                .insert(normalize_name(&const_symbol.name), const_symbol);
            members.push(EnumMemberSymbol {
                name: member.name.clone(),
                value,
            });
        }

        Some(EnumSymbol {
            name: decl.name.clone(),
            members,
        })
    }

    fn declare_procedure_symbol(
        &mut self,
        procedure: &ProcedureDecl,
        owner_class: Option<String>,
    ) -> ProcedureSymbol {
        let params = procedure
            .params
            .iter()
            .map(|param| {
                let (ty, array_element_type, object_class, fixed_string_len) = self
                    .resolve_declared_type_with_options(
                        param.type_name.as_ref(),
                        param.is_dynamic_array,
                        param.span,
                        procedure.external.is_some(),
                    );
                let default_value = param.default_value.as_ref().and_then(|expr| {
                    let value = self.eval_constant_expr(expr)?;
                    coerce_constant_value(value, ty, expr.span(), &mut self.diagnostics)
                });
                ParameterSymbol {
                    name: param.name.clone(),
                    ty,
                    mode: param.mode,
                    is_optional: param.is_optional,
                    is_param_array: param.is_param_array,
                    default_value,
                    array_element_type,
                    object_class,
                    fixed_string_len,
                }
            })
            .collect();

        let (return_type, _, return_object_class, _) = if matches!(
            procedure.kind,
            ProcedureKind::Function | ProcedureKind::PropertyGet
        ) {
            self.resolve_declared_type_with_options(
                procedure.return_type.as_ref(),
                procedure.return_is_dynamic_array,
                procedure.span,
                procedure.external.is_some(),
            )
        } else {
            (TypeSymbol::Void, None, None, None)
        };

        ProcedureSymbol {
            access: procedure.access,
            is_static: procedure.is_static,
            name: procedure.name.clone(),
            kind: procedure.kind,
            params,
            return_type,
            return_object_class,
            owner_class,
            external: procedure
                .external
                .as_ref()
                .map(|external| ExternalProcedureSymbol {
                    lib_name: external.lib_name.clone(),
                    entry_name: external
                        .alias
                        .clone()
                        .unwrap_or_else(|| procedure.name.clone()),
                }),
        }
    }

    fn resolve_declared_type(
        &mut self,
        type_name: Option<&TypeName>,
        is_dynamic_array: bool,
        span: SourceSpan,
    ) -> (
        TypeSymbol,
        Option<TypeSymbol>,
        Option<String>,
        Option<usize>,
    ) {
        self.resolve_declared_type_with_options(type_name, is_dynamic_array, span, false)
    }

    fn resolve_declared_type_with_options(
        &mut self,
        type_name: Option<&TypeName>,
        is_dynamic_array: bool,
        span: SourceSpan,
        allow_external_any: bool,
    ) -> (
        TypeSymbol,
        Option<TypeSymbol>,
        Option<String>,
        Option<usize>,
    ) {
        let base_name = type_name.map(|ty| ty.name.as_str());
        let (base_type, object_class) = match base_name {
            Some(name) => {
                if allow_external_any && name.eq_ignore_ascii_case("Any") {
                    (TypeSymbol::Any, None)
                } else if name.eq_ignore_ascii_case("Any") {
                    self.diagnostics.push(Diagnostic::error(
                        "`Any` is only valid in external `Declare` signatures",
                        span,
                    ));
                    (TypeSymbol::Variant, None)
                } else if let Some(ty) = TypeSymbol::from_name(name) {
                    (ty, None)
                } else if matches!(
                    normalize_name(name).as_str(),
                    "iunknown"
                        | "ienumvariant"
                        | "iaccessible"
                        | "listobject"
                        | "stdole.ipicture"
                        | "excel.ipicture"
                        | "excel.shape"
                ) {
                    (TypeSymbol::Object, Some(name.to_string()))
                } else if name.eq_ignore_ascii_case("Collection") {
                    (TypeSymbol::Object, Some("Collection".to_string()))
                } else if matches!(
                    normalize_name(name).as_str(),
                    "iunknown"
                        | "ienumvariant"
                        | "iaccessible"
                        | "listobject"
                        | "stdole.ipicture"
                        | "excel.ipicture"
                        | "excel.shape"
                ) {
                    (TypeSymbol::Object, Some(name.to_string()))
                } else if self.classes.contains_key(&normalize_name(name)) {
                    (TypeSymbol::Object, Some(name.to_string()))
                } else if self.com_types.contains_key(&normalize_name(name)) {
                    (TypeSymbol::Object, Some(name.to_string()))
                } else if self.user_types.contains_key(&normalize_name(name)) {
                    (TypeSymbol::UserDefined, Some(name.to_string()))
                } else if self.module_enums.contains_key(&normalize_name(name)) {
                    (TypeSymbol::Long, None)
                } else if is_builtin_enum_type(name) {
                    (TypeSymbol::Long, None)
                } else {
                    self.diagnostics
                        .push(Diagnostic::error(format!("unknown type `{name}`"), span));
                    (TypeSymbol::Variant, None)
                }
            }
            None => (TypeSymbol::Variant, None),
        };
        let fixed_string_len = type_name.and_then(|ty| ty.fixed_length);

        if fixed_string_len.is_some() && base_type != TypeSymbol::String {
            self.diagnostics.push(Diagnostic::error(
                "fixed-length strings are only valid with `String` declarations",
                span,
            ));
        }

        if is_dynamic_array {
            (TypeSymbol::Array, Some(base_type), object_class, None)
        } else {
            (base_type, None, object_class, fixed_string_len)
        }
    }

    fn bind_procedure(
        &mut self,
        procedure: &ProcedureDecl,
        owner_class: Option<ClassSymbol>,
        fields: &[VariableSymbol],
    ) -> BoundProcedure {
        let symbol = owner_class
            .as_ref()
            .and_then(|class| {
                class.members.iter().find(|member| {
                    member.name.eq_ignore_ascii_case(&procedure.name)
                        && member.kind == procedure.kind
                })
            })
            .cloned()
            .or_else(|| {
                self.module_procedures
                    .get(&normalize_name(&procedure.name))
                    .cloned()
            })
            .expect("procedure symbols collected before binding");
        let mut context = ProcedureBinder::new(
            symbol.clone(),
            owner_class,
            self.option_explicit,
            &self.module_procedures,
            &self.classes,
            &self.module_enums,
            &self.user_types,
            &self.module_consts,
            &self.builtin_consts,
            &self.com_types,
            &self.automation_globals,
            self.module_variables.values().cloned().collect(),
            fields,
            &mut self.diagnostics,
        );
        let body = if procedure.external.is_some() {
            Vec::new()
        } else {
            procedure
                .body
                .iter()
                .filter_map(|statement| context.bind_stmt(statement))
                .collect::<Vec<_>>()
        };

        BoundProcedure {
            symbol,
            body,
            locals: context.locals,
            labels: context.labels.into_iter().collect(),
        }
    }
}

struct ProcedureBinder<'a> {
    current_class: Option<ClassSymbol>,
    current_kind: ProcedureKind,
    current_is_static: bool,
    option_explicit: bool,
    module_procedures: &'a HashMap<String, ProcedureSymbol>,
    classes: &'a HashMap<String, ClassSymbol>,
    module_enums: &'a HashMap<String, EnumSymbol>,
    user_types: &'a HashMap<String, UserTypeSymbol>,
    module_consts: &'a HashMap<String, ConstantSymbol>,
    builtin_consts: &'a HashMap<String, ConstantSymbol>,
    com_types: &'a HashMap<String, ComTypeInfo>,
    automation_globals: &'a HashMap<String, AutomationGlobalInfo>,
    scope: ProcedureScope,
    local_consts: HashMap<String, ConstantSymbol>,
    locals: Vec<VariableSymbol>,
    labels: HashSet<String>,
    loop_stack: Vec<ExitKind>,
    with_stack: Vec<BoundExpr>,
    diagnostics: &'a mut Vec<Diagnostic>,
}

impl<'a> ProcedureBinder<'a> {
    fn new(
        symbol: ProcedureSymbol,
        _current_class: Option<ClassSymbol>,
        option_explicit: bool,
        module_procedures: &'a HashMap<String, ProcedureSymbol>,
        classes: &'a HashMap<String, ClassSymbol>,
        module_enums: &'a HashMap<String, EnumSymbol>,
        user_types: &'a HashMap<String, UserTypeSymbol>,
        module_consts: &'a HashMap<String, ConstantSymbol>,
        builtin_consts: &'a HashMap<String, ConstantSymbol>,
        com_types: &'a HashMap<String, ComTypeInfo>,
        automation_globals: &'a HashMap<String, AutomationGlobalInfo>,
        module_variables: Vec<ModuleVariableSymbol>,
        fields: &[VariableSymbol],
        diagnostics: &'a mut Vec<Diagnostic>,
    ) -> Self {
        let mut scope = ProcedureScope::default();
        for param in &symbol.params {
            scope.insert(VariableSymbol::Parameter(param.clone()));
        }
        for variable in module_variables {
            scope.insert(VariableSymbol::ModuleVariable(variable));
        }
        for field in fields {
            scope.insert(field.clone());
        }
        if matches!(
            symbol.kind,
            ProcedureKind::Function | ProcedureKind::PropertyGet
        ) {
            scope.insert(VariableSymbol::FunctionReturn(FunctionReturnSymbol {
                name: symbol.name.clone(),
                ty: symbol.return_type,
                object_class: symbol.return_object_class.clone(),
            }));
        }

        Self {
            current_class: _current_class,
            current_kind: symbol.kind,
            current_is_static: symbol.is_static,
            option_explicit,
            module_procedures,
            classes,
            module_enums,
            user_types,
            module_consts,
            builtin_consts,
            com_types,
            automation_globals,
            scope,
            local_consts: HashMap::new(),
            locals: Vec::new(),
            labels: HashSet::new(),
            loop_stack: Vec::new(),
            with_stack: Vec::new(),
            diagnostics,
        }
    }

    fn bind_stmt(&mut self, stmt: &Stmt) -> Option<BoundStmt> {
        match stmt {
            Stmt::Label { name, span } => {
                self.labels.insert(normalize_name(name));
                Some(BoundStmt::Label {
                    name: name.clone(),
                    span: *span,
                })
            }
            Stmt::Const(decl) => {
                self.bind_local_const(decl);
                None
            }
            Stmt::VarDeclGroup { decls, span } => Some(BoundStmt::Block {
                statements: decls
                    .iter()
                    .filter_map(|decl| self.bind_var_decl(decl))
                    .collect(),
                span: *span,
            }),
            Stmt::VarDecl(decl) => self.bind_var_decl(decl),
            Stmt::ReDim {
                preserve,
                target,
                bounds,
                type_name,
                span,
            } => self.bind_redim_stmt(target, bounds, type_name.as_ref(), *preserve, *span),
            Stmt::Erase { target, span } => self.bind_erase_stmt(target, *span),
            Stmt::SetAssignment {
                target,
                value,
                span,
            } => self.bind_assignment_like(target, value, *span, true),
            Stmt::Assignment {
                target,
                value,
                span,
            } => self.bind_assignment_like(target, value, *span, false),
            Stmt::Call { callee, args, span } => self.bind_call_stmt(callee, args, *span),
            Stmt::If {
                condition,
                then_body,
                else_body,
                span,
            } => {
                let condition = self.bind_condition(condition)?;
                let then_body = then_body
                    .iter()
                    .filter_map(|stmt| self.bind_stmt(stmt))
                    .collect();
                let else_body = else_body
                    .iter()
                    .filter_map(|stmt| self.bind_stmt(stmt))
                    .collect();
                Some(BoundStmt::If {
                    condition,
                    then_body,
                    else_body,
                    span: *span,
                })
            }
            Stmt::SelectCase {
                selector,
                cases,
                else_body,
                span,
            } => self.bind_select_case_stmt(selector, cases, else_body, *span),
            Stmt::OnGoto {
                selector,
                labels,
                span,
            } => self.bind_on_goto_stmt(selector, labels, *span),
            Stmt::For {
                variable,
                start,
                end,
                step,
                body,
                span,
            } => self.bind_for_stmt(variable, start, end, step.as_ref(), body, *span),
            Stmt::ForEach {
                variable,
                collection,
                body,
                span,
            } => self.bind_for_each_stmt(variable, collection, body, *span),
            Stmt::While {
                condition,
                body,
                span,
            } => self.bind_while_stmt(condition, body, *span),
            Stmt::DoLoop {
                condition_kind,
                condition,
                test_at_top,
                body,
                span,
            } => self.bind_do_loop_stmt(
                *condition_kind,
                condition.as_ref(),
                *test_at_top,
                body,
                *span,
            ),
            Stmt::Exit { kind, span } => self.bind_exit_stmt(*kind, *span),
            Stmt::OnErrorResumeNext { span } => Some(BoundStmt::OnErrorResumeNext { span: *span }),
            Stmt::OnErrorGoto0 { span } => Some(BoundStmt::OnErrorGoto0 { span: *span }),
            Stmt::OnErrorGotoLabel { label, span } => Some(BoundStmt::OnErrorGotoLabel {
                label: label.clone(),
                span: *span,
            }),
            Stmt::GoTo { label, span } => Some(BoundStmt::GoTo {
                label: label.clone(),
                span: *span,
            }),
            Stmt::GoSub { label, span } => Some(BoundStmt::GoSub {
                label: label.clone(),
                span: *span,
            }),
            Stmt::Return { span } => Some(BoundStmt::Return { span: *span }),
            Stmt::Resume { span } => Some(BoundStmt::Resume { span: *span }),
            Stmt::ResumeNext { span } => Some(BoundStmt::ResumeNext { span: *span }),
            Stmt::ResumeLabel { label, span } => Some(BoundStmt::ResumeLabel {
                label: label.clone(),
                span: *span,
            }),
            Stmt::With { target, body, span } => self.bind_with_stmt(target, body, *span),
            Stmt::RaiseEvent { name, args, span } => self.bind_raise_event_stmt(name, args, *span),
        }
    }

    fn bind_var_decl(&mut self, decl: &VarDecl) -> Option<BoundStmt> {
        if decl.with_events {
            self.diagnostics.push(Diagnostic::error(
                "`WithEvents` declarations are only supported at module or class scope",
                decl.span,
            ));
            return None;
        }
        let (ty, array_element_type, object_class, fixed_string_len) = self.resolve_declared_type(
            decl.type_name.as_ref(),
            decl.is_dynamic_array || decl.array_bounds.is_some(),
            decl.span,
        );
        let local = if decl.storage == VarStorage::Static || self.current_is_static {
            VariableSymbol::StaticLocal(StaticLocalSymbol {
                name: decl.name.clone(),
                ty,
                array_element_type,
                object_class,
                fixed_string_len,
            })
        } else {
            VariableSymbol::Local(LocalSymbol {
                name: decl.name.clone(),
                ty,
                is_implicit: false,
                storage: decl.storage,
                array_element_type,
                object_class,
                fixed_string_len,
            })
        };

        if self.scope.insert(local.clone()).is_some() {
            self.diagnostics.push(Diagnostic::error(
                format!("duplicate local `{}`", decl.name),
                decl.span,
            ));
            return None;
        }

        self.locals.push(local.clone());
        Some(BoundStmt::VarDecl {
            symbol: local,
            span: decl.span,
        })
    }

    fn bind_local_const(&mut self, decl: &ConstDecl) {
        let normalized = normalize_name(&decl.name);
        if self.local_consts.contains_key(&normalized) || self.scope.lookup(&decl.name).is_some() {
            self.diagnostics.push(Diagnostic::error(
                format!("duplicate local `{}`", decl.name),
                decl.span,
            ));
            return;
        }

        let Some(value) = self.eval_constant_expr(&decl.value) else {
            return;
        };
        let declared_ty = decl
            .type_name
            .as_ref()
            .map(|type_name| {
                self.resolve_declared_type(Some(type_name), false, decl.span)
                    .0
            })
            .unwrap_or_else(|| type_symbol_for_constant_value(&value));
        let Some(value) =
            coerce_constant_value(value, declared_ty, decl.span, &mut self.diagnostics)
        else {
            return;
        };

        self.local_consts.insert(
            normalized,
            ConstantSymbol {
                name: decl.name.clone(),
                ty: declared_ty,
                value,
            },
        );
    }

    fn eval_constant_expr(&mut self, expr: &Expr) -> Option<ConstantValueSymbol> {
        match expr {
            Expr::Identifier { name, span } => self
                .module_consts
                .get(&normalize_name(name))
                .or_else(|| self.builtin_consts.get(&normalize_name(name)))
                .map(|symbol| symbol.value.clone())
                .or_else(|| {
                    self.diagnostics.push(Diagnostic::error(
                        format!("unknown constant `{name}`"),
                        *span,
                    ));
                    None
                }),
            Expr::IntegerLiteral { value, .. } => Some(ConstantValueSymbol::Integer(*value)),
            Expr::FloatLiteral { value, .. } => Some(ConstantValueSymbol::Double(value.clone())),
            Expr::StringLiteral { value, .. } => Some(ConstantValueSymbol::String(value.clone())),
            Expr::BooleanLiteral { value, .. } => Some(ConstantValueSymbol::Boolean(*value)),
            Expr::MemberAccess { target, member, span } => {
                if let Expr::Identifier { name, .. } = target.as_ref() {
                    let qualified = format!("{name}.{member}");
                    self.module_consts
                        .get(&normalize_name(&qualified))
                        .or_else(|| self.builtin_consts.get(&normalize_name(member)))
                        .map(|symbol| symbol.value.clone())
                        .or_else(|| {
                            self.diagnostics.push(Diagnostic::error(
                                format!("unknown constant `{qualified}`"),
                                *span,
                            ));
                            None
                        })
                } else {
                    self.diagnostics.push(Diagnostic::error(
                        "unsupported constant expression",
                        expr.span(),
                    ));
                    None
                }
            }
            Expr::Unary { op, expr, span } => {
                let value = self.eval_constant_expr(expr)?;
                match (op, value) {
                    (UnaryOp::Positive, ConstantValueSymbol::Integer(value)) => {
                        Some(ConstantValueSymbol::Integer(value))
                    }
                    (UnaryOp::Positive, ConstantValueSymbol::Double(value)) => {
                        Some(ConstantValueSymbol::Double(value))
                    }
                    (UnaryOp::Negate, ConstantValueSymbol::Integer(value)) => {
                        Some(ConstantValueSymbol::Integer(-value))
                    }
                    (UnaryOp::Negate, ConstantValueSymbol::Double(value)) => Some(
                        ConstantValueSymbol::Double(format!("-{}", value.trim_start_matches('-'))),
                    ),
                    (UnaryOp::Not, ConstantValueSymbol::Boolean(value)) => {
                        Some(ConstantValueSymbol::Boolean(!value))
                    }
                    (UnaryOp::Not, ConstantValueSymbol::Integer(value)) => {
                        Some(ConstantValueSymbol::Integer(!value))
                    }
                    _ => {
                        self.diagnostics
                            .push(Diagnostic::error("unsupported constant expression", *span));
                        None
                    }
                }
            }
            Expr::Binary {
                left,
                op,
                right,
                span,
            } => {
                let left = self.eval_constant_expr(left)?;
                let right = self.eval_constant_expr(right)?;
                eval_constant_binary(left, *op, right, *span, &mut self.diagnostics)
            }
            _ => {
                self.diagnostics.push(Diagnostic::error(
                    "unsupported constant expression",
                    expr.span(),
                ));
                None
            }
        }
    }

    fn bind_redim_stmt(
        &mut self,
        target: &Expr,
        bounds: &[ArrayBound],
        type_name: Option<&TypeName>,
        preserve: bool,
        span: SourceSpan,
    ) -> Option<BoundStmt> {
        let target = match target {
            Expr::Identifier {
                name,
                span: target_span,
            } if self.scope.lookup(name).is_none() && !preserve && type_name.is_some() => {
                let type_name = type_name.expect("checked above");
                let (ty, array_element_type, object_class, fixed_string_len) =
                    self.resolve_declared_type(Some(type_name), true, span);
                let local = if self.current_is_static {
                    VariableSymbol::StaticLocal(StaticLocalSymbol {
                        name: name.to_string(),
                        ty,
                        array_element_type,
                        object_class,
                        fixed_string_len,
                    })
                } else {
                    VariableSymbol::Local(LocalSymbol {
                        name: name.to_string(),
                        ty,
                        is_implicit: false,
                        storage: VarStorage::Normal,
                        array_element_type,
                        object_class,
                        fixed_string_len,
                    })
                };
                if self.scope.insert(local.clone()).is_some() {
                    self.diagnostics.push(Diagnostic::error(
                        format!("duplicate local `{name}`"),
                        span,
                    ));
                    return None;
                }
                self.locals.push(local.clone());
                BoundExpr {
                    kind: BoundExprKind::Variable(local.clone()),
                    ty: local.ty(),
                    object_class: local.object_class().map(str::to_string),
                    span: *target_span,
                }
            }
            Expr::Identifier { name, .. } if self.scope.lookup(name).is_none() && preserve => {
                self.diagnostics.push(Diagnostic::error(
                    format!("`ReDim Preserve` requires an existing array `{name}`"),
                    span,
                ));
                return None;
            }
            _ => self.bind_expr(target)?,
        };

        match &target.kind {
            BoundExprKind::Variable(symbol) => {
                if !symbol.is_array() && symbol.ty() != TypeSymbol::Variant {
                    self.diagnostics.push(Diagnostic::error(
                        format!("`{}` is not an array", symbol.name()),
                        span,
                    ));
                    return None;
                }
            }
            BoundExprKind::RecordField { field_name, field_type, .. } => {
                if *field_type != TypeSymbol::Array && *field_type != TypeSymbol::Variant {
                    self.diagnostics.push(Diagnostic::error(
                        format!("`{field_name}` is not an array"),
                        span,
                    ));
                    return None;
                }
            }
            _ => {
                self.diagnostics.push(Diagnostic::error(
                    "`ReDim` target must be a variable or field",
                    span,
                ));
                return None;
            }
        }

        let bounds = bounds
            .iter()
            .filter_map(|bound| self.bind_array_bound(bound))
            .collect();

        Some(BoundStmt::ReDim {
            target,
            bounds,
            preserve,
            span,
        })
    }

    fn bind_on_goto_stmt(
        &mut self,
        selector: &Expr,
        labels: &[String],
        span: SourceSpan,
    ) -> Option<BoundStmt> {
        let selector = self.bind_expr(selector)?;
        let selector_span = selector.span;
        let selector = self.convert_expr(selector, TypeSymbol::Long, selector_span);
        let cases = labels
            .iter()
            .enumerate()
            .map(|(index, label)| BoundCaseBlock {
                values: vec![BoundExpr {
                    kind: BoundExprKind::IntegerLiteral(index as i64 + 1),
                    ty: TypeSymbol::Long,
                    object_class: None,
                    span,
                }],
                body: vec![BoundStmt::GoTo {
                    label: label.clone(),
                    span,
                }],
                span,
            })
            .collect();
        Some(BoundStmt::SelectCase {
            selector,
            cases,
            else_body: Vec::new(),
            span,
        })
    }

    fn bind_erase_stmt(&mut self, target: &Expr, span: SourceSpan) -> Option<BoundStmt> {
        let expr = self.bind_expr(target)?;
        let BoundExprKind::Variable(symbol) = expr.kind else {
            self.diagnostics.push(Diagnostic::error(
                "`Erase` requires an array variable",
                span,
            ));
            return None;
        };
        if !symbol.is_array() {
            self.diagnostics.push(Diagnostic::error(
                format!("`{}` is not an array", symbol.name()),
                span,
            ));
            return None;
        }
        Some(BoundStmt::Erase {
            target: symbol,
            span,
        })
    }

    fn bind_array_bound(&mut self, bound: &ArrayBound) -> Option<BoundArrayBound> {
        let lower = match &bound.lower {
            Some(expr) => {
                let expr = self.bind_expr(expr)?;
                self.convert_expr(expr, TypeSymbol::Long, bound.span)
            }
            None => BoundExpr {
                kind: BoundExprKind::IntegerLiteral(0),
                ty: TypeSymbol::Integer,
                object_class: None,
                span: bound.span,
            },
        };
        let upper = self.bind_expr(&bound.upper)?;
        let upper = self.convert_expr(upper, TypeSymbol::Long, bound.span);
        Some(BoundArrayBound {
            lower,
            upper,
            span: bound.span,
        })
    }

    fn bind_assignment_like(
        &mut self,
        target: &Expr,
        value: &Expr,
        span: SourceSpan,
        set_semantics: bool,
    ) -> Option<BoundStmt> {
        if let Some(stmt) = self.try_bind_property_assignment(target, value, span, set_semantics)? {
            return Some(stmt);
        }

        let target = self.bind_assignable(target)?;
        let value = self.bind_expr(value)?;
        let value_span = value.span;
        let value = if set_semantics {
            self.convert_expr(value, TypeSymbol::Object, value_span)
        } else {
            self.convert_expr(value, target.ty, value_span)
        };

        Some(if set_semantics {
            BoundStmt::SetAssignment {
                target,
                value,
                span,
            }
        } else {
            BoundStmt::Assignment {
                target,
                value,
                span,
            }
        })
    }

    fn try_bind_property_assignment(
        &mut self,
        target: &Expr,
        value: &Expr,
        span: SourceSpan,
        set_semantics: bool,
    ) -> Option<Option<BoundStmt>> {
        if let Expr::Invocation {
            target: inner_target,
            args,
            ..
        } = target
        {
            if matches!(&**inner_target, Expr::MemberAccess { .. }) {
                let receiver = self.bind_expr(inner_target)?;
                if receiver.ty == TypeSymbol::Object || self.is_late_bound_receiver(&receiver) {
                    return Some(Some(self.bind_late_bound_assignment(
                        receiver,
                        None,
                        args,
                        value,
                        span,
                        set_semantics,
                    )?));
                }
            }
        }

        let (receiver_expr, member_name, extra_args, target_span) = match target {
            Expr::Identifier { name, span } => {
                if let Some(stmt) =
                    self.bind_implicit_class_property_assignment(name, value, *span, set_semantics)?
                {
                    return Some(Some(stmt));
                }
                return Some(None);
            }
            Expr::MemberAccess {
                target,
                member,
                span,
            } => (&**target, Some(member.as_str()), Vec::new(), *span),
            Expr::Invocation { target, args, span } => {
                if let Expr::MemberAccess { target, member, .. } = &**target {
                    (&**target, Some(member.as_str()), args.clone(), *span)
                } else {
                    (&**target, None, args.clone(), *span)
                }
            }
            _ => return Some(None),
        };

        let receiver = self.bind_expr(receiver_expr)?;
        if self.is_late_bound_receiver(&receiver) {
            return Some(Some(self.bind_late_bound_assignment(
                receiver,
                member_name,
                &extra_args,
                value,
                span,
                set_semantics,
            )?));
        }
        let Some(member_name) = member_name else {
            if let Some(com_type) = receiver
                .object_class
                .as_ref()
                .and_then(|class_name| self.com_types.get(&normalize_name(class_name)))
                .cloned()
            {
                let desired_kind = if set_semantics {
                    ProcedureKind::PropertySet
                } else {
                    ProcedureKind::PropertyLet
                };
                let Some(property) = self.default_com_member(&com_type, &[desired_kind]) else {
                    return Some(None);
                };
                let mut call_args = extra_args.clone();
                call_args.push(CallArg {
                    name: None,
                    value: value.clone(),
                    span,
                });
                let _ = self.bind_args_against_params(&property.params, &call_args, span, false)?;
                return Some(Some(self.bind_late_bound_assignment(
                    receiver,
                    None,
                    &extra_args,
                    value,
                    span,
                    set_semantics,
                )?));
            }
            return Some(None);
        };
        if let Some(com_type) = receiver
            .object_class
            .as_ref()
            .and_then(|class_name| self.com_types.get(&normalize_name(class_name)))
            .cloned()
        {
            let desired_kind = if set_semantics {
                ProcedureKind::PropertySet
            } else {
                ProcedureKind::PropertyLet
            };
            let Some(property) = self.find_com_member(&com_type, member_name, &[desired_kind])
            else {
                self.diagnostics.push(Diagnostic::error(
                    format!("property `{member_name}` does not have a matching setter"),
                    target_span,
                ));
                return Some(None);
            };

            let mut call_args = extra_args.clone();
            call_args.push(CallArg {
                name: None,
                value: value.clone(),
                span,
            });
            let _ = self.bind_args_against_params(&property.params, &call_args, span, false)?;
            return Some(Some(self.bind_late_bound_assignment(
                receiver,
                Some(member_name),
                &extra_args,
                value,
                span,
                set_semantics,
            )?));
        }
        let Some(class_name) = receiver.object_class.clone() else {
            return Some(None);
        };
        let Some(class) = self.classes.get(&normalize_name(&class_name)) else {
            return Some(None);
        };
        let desired_kind = if set_semantics {
            ProcedureKind::PropertySet
        } else {
            ProcedureKind::PropertyLet
        };
        let property = class
            .members
            .iter()
            .find(|member| {
                member.kind == desired_kind && member.name.eq_ignore_ascii_case(member_name)
            })
            .cloned();
        if let Some(property) = property {
            let value_param_name = property.params.last().map(|p| p.name.clone());
            let mut args = extra_args;
            args.push(CallArg {
                name: value_param_name,
                value: value.clone(),
                span,
            });
            let call = self.bind_method_call(receiver, property, &args, span)?;
            return Some(Some(BoundStmt::Call { call, span }));
        }

        if class
            .fields
            .iter()
            .any(|f| f.name.eq_ignore_ascii_case(member_name))
        {
            return Some(Some(self.bind_late_bound_assignment(
                receiver,
                Some(member_name),
                &extra_args,
                value,
                span,
                set_semantics,
            )?));
        }

        self.diagnostics.push(Diagnostic::error(
            format!("property `{member_name}` does not have a matching setter"),
            target_span,
        ));
        Some(None)
    }

    fn bind_call_stmt(
        &mut self,
        callee: &Expr,
        args: &[CallArg],
        span: SourceSpan,
    ) -> Option<BoundStmt> {
        if let Some(stmt) = self.bind_debug_assert_stmt(callee, args, span)? {
            return Some(stmt);
        }
        let call = self.bind_call(callee, args, span)?;
        Some(BoundStmt::Call { call, span })
    }

    fn bind_debug_assert_stmt(
        &mut self,
        callee: &Expr,
        args: &[CallArg],
        span: SourceSpan,
    ) -> Option<Option<BoundStmt>> {
        let Expr::MemberAccess { target, member, .. } = callee else {
            return Some(None);
        };
        if !member.eq_ignore_ascii_case("assert") {
            return Some(None);
        }
        let receiver = self.bind_expr(target)?;
        if !receiver
            .object_class
            .as_deref()
            .is_some_and(|class_name| class_name.eq_ignore_ascii_case("Debug"))
        {
            return Some(None);
        }
        if args.len() != 1 {
            self.diagnostics.push(Diagnostic::error(
                "Debug.Assert expects exactly one argument",
                span,
            ));
            return Some(None);
        }
        if args[0].name.is_some() {
            self.diagnostics.push(Diagnostic::error(
                "Debug.Assert does not support named arguments",
                args[0].span,
            ));
            return Some(None);
        }
        let condition = self.bind_expr(&args[0].value)?;
        let condition_text = format_assert_expr(&args[0].value);
        let captures = self.collect_assert_captures(&args[0].value)?;
        Some(Some(BoundStmt::DebugAssert {
            condition,
            condition_text,
            captures,
            span,
        }))
    }

    fn bind_call(
        &mut self,
        callee: &Expr,
        args: &[CallArg],
        span: SourceSpan,
    ) -> Option<BoundCall> {
        if args.is_empty() {
            if let Expr::Invocation { .. } = callee {
                let bound = self.bind_expr(callee)?;
                if let BoundExprKind::Call(call) = bound.kind {
                    return Some(call);
                }
            }
        }

        self.try_bind_call(callee, args, span)?.or_else(|| {
            self.diagnostics.push(Diagnostic::error(
                "only direct procedure, method, property, and intrinsic calls are supported",
                span,
            ));
            None
        })
    }

    fn bind_for_stmt(
        &mut self,
        variable: &str,
        start: &Expr,
        end: &Expr,
        step: Option<&Expr>,
        body: &[Stmt],
        span: SourceSpan,
    ) -> Option<BoundStmt> {
        let variable = self.lookup_or_implicit_local(variable, span)?;
        if !variable.ty().is_numeric() && variable.ty() != TypeSymbol::Variant {
            self.diagnostics.push(Diagnostic::error(
                format!(
                    "`For` loop variable `{}` must be numeric or Variant",
                    variable.name()
                ),
                span,
            ));
        }

        let start_expr = self.bind_expr(start)?;
        let start = self.convert_expr(start_expr, variable.ty(), span);
        let end_expr = self.bind_expr(end)?;
        let end = self.convert_expr(end_expr, variable.ty(), span);
        let step = match step {
            Some(step_expr) => {
                let expr = self.bind_expr(step_expr)?;
                Some(self.convert_expr(expr, variable.ty(), span))
            }
            None => None,
        };
        self.loop_stack.push(ExitKind::For);
        let body = body
            .iter()
            .filter_map(|stmt| self.bind_stmt(stmt))
            .collect();
        let _ = self.loop_stack.pop();

        Some(BoundStmt::For {
            variable,
            start,
            end,
            step,
            body,
            span,
        })
    }

    fn bind_for_each_stmt(
        &mut self,
        variable: &str,
        collection: &Expr,
        body: &[Stmt],
        span: SourceSpan,
    ) -> Option<BoundStmt> {
        let variable = self.lookup_or_implicit_local(variable, span)?;
        let collection = self.bind_expr(collection)?;
        let source = match collection.ty {
            TypeSymbol::Array => BoundForEachSource::Array {
                element_type: self.infer_array_element_type(&collection),
            },
            TypeSymbol::Object | TypeSymbol::Variant => {
                self.bind_for_each_object_source(&collection, span)?
            }
            _ => {
                self.diagnostics.push(Diagnostic::error(
                    "`For Each` requires an array or object collection",
                    span,
                ));
                return None;
            }
        };

        let element_type = match &source {
            BoundForEachSource::Array { element_type } => *element_type,
            BoundForEachSource::Collection { element_type } => *element_type,
            BoundForEachSource::Object { element_type, .. } => *element_type,
        };
        if !variable.ty().is_assignable_from(element_type) {
            self.diagnostics.push(Diagnostic::error(
                format!(
                    "`For Each` loop variable `{}` cannot accept {} values",
                    variable.name(),
                    element_type
                ),
                span,
            ));
            return None;
        }

        self.loop_stack.push(ExitKind::For);
        let body = body
            .iter()
            .filter_map(|stmt| self.bind_stmt(stmt))
            .collect::<Vec<_>>();
        let _ = self.loop_stack.pop();

        Some(BoundStmt::ForEach {
            variable,
            collection,
            source,
            body,
            span,
        })
    }

    fn bind_while_stmt(
        &mut self,
        condition: &Expr,
        body: &[Stmt],
        span: SourceSpan,
    ) -> Option<BoundStmt> {
        let condition = self.bind_condition(condition)?;
        let body = body
            .iter()
            .filter_map(|stmt| self.bind_stmt(stmt))
            .collect();
        Some(BoundStmt::While {
            condition,
            body,
            span,
        })
    }

    fn bind_do_loop_stmt(
        &mut self,
        condition_kind: Option<LoopConditionKind>,
        condition: Option<&Expr>,
        test_at_top: bool,
        body: &[Stmt],
        span: SourceSpan,
    ) -> Option<BoundStmt> {
        let condition = match condition {
            Some(expr) => Some(self.bind_condition(expr)?),
            None => None,
        };
        self.loop_stack.push(ExitKind::Do);
        let body = body
            .iter()
            .filter_map(|stmt| self.bind_stmt(stmt))
            .collect();
        let _ = self.loop_stack.pop();

        Some(BoundStmt::DoLoop {
            condition_kind,
            condition,
            test_at_top,
            body,
            span,
        })
    }

    fn bind_exit_stmt(&mut self, kind: ExitKind, span: SourceSpan) -> Option<BoundStmt> {
        match kind {
            ExitKind::Sub => {
                if self.current_kind != ProcedureKind::Sub {
                    self.diagnostics.push(Diagnostic::error(
                        "`Exit Sub` is only valid inside Sub procedures",
                        span,
                    ));
                    return None;
                }
            }
            ExitKind::Function => {
                if self.current_kind != ProcedureKind::Function {
                    self.diagnostics.push(Diagnostic::error(
                        "`Exit Function` is only valid inside Function procedures",
                        span,
                    ));
                    return None;
                }
            }
            ExitKind::Property => {
                if !matches!(
                    self.current_kind,
                    ProcedureKind::PropertyGet
                        | ProcedureKind::PropertyLet
                        | ProcedureKind::PropertySet
                ) {
                    self.diagnostics.push(Diagnostic::error(
                        "`Exit Property` is only valid inside Property procedures",
                        span,
                    ));
                    return None;
                }
            }
            ExitKind::For | ExitKind::Do => {
                if !self
                    .loop_stack
                    .iter()
                    .rev()
                    .any(|loop_kind| *loop_kind == kind)
                {
                    self.diagnostics.push(Diagnostic::error(
                        format!("`Exit {kind:?}` is not valid outside the corresponding block"),
                        span,
                    ));
                    return None;
                }
            }
        }

        Some(BoundStmt::Exit { kind, span })
    }

    fn bind_select_case_stmt(
        &mut self,
        selector: &Expr,
        cases: &[crate::frontend::ast::CaseBlock],
        else_body: &[Stmt],
        span: SourceSpan,
    ) -> Option<BoundStmt> {
        let selector = self.bind_expr(selector)?;
        let selector_ty = selector.ty;
        let cases = cases
            .iter()
            .map(|case| {
                let values = case
                    .values
                    .iter()
                    .map(|value| {
                        let value = self.bind_expr(value)?;
                        let value_span = value.span;
                        Some(self.convert_expr(value, selector_ty, value_span))
                    })
                    .collect::<Option<Vec<_>>>()?;
                let body = case
                    .body
                    .iter()
                    .filter_map(|stmt| self.bind_stmt(stmt))
                    .collect::<Vec<_>>();
                Some(BoundCaseBlock {
                    values,
                    body,
                    span: case.span,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        let else_body = else_body
            .iter()
            .filter_map(|stmt| self.bind_stmt(stmt))
            .collect();

        Some(BoundStmt::SelectCase {
            selector,
            cases,
            else_body,
            span,
        })
    }

    fn bind_with_stmt(
        &mut self,
        target: &Expr,
        body: &[Stmt],
        span: SourceSpan,
    ) -> Option<BoundStmt> {
        let target = self.bind_expr(target)?;
        self.with_stack.push(target.clone());
        let body = body
            .iter()
            .filter_map(|stmt| self.bind_stmt(stmt))
            .collect::<Vec<_>>();
        let _ = self.with_stack.pop();
        Some(BoundStmt::With { target, body, span })
    }

    fn bind_raise_event_stmt(
        &mut self,
        name: &str,
        args: &[CallArg],
        span: SourceSpan,
    ) -> Option<BoundStmt> {
        let Some(class) = self.current_class.as_ref() else {
            self.diagnostics.push(Diagnostic::error(
                "`RaiseEvent` is only valid inside class procedures",
                span,
            ));
            return None;
        };
        let Some(event) = class
            .events
            .iter()
            .find(|event| event.name.eq_ignore_ascii_case(name))
            .cloned()
        else {
            self.diagnostics
                .push(Diagnostic::error(format!("unknown event `{name}`"), span));
            return None;
        };
        let args = self.bind_args_against_params(&event.params, args, span, false)?;
        Some(BoundStmt::RaiseEvent { event, args, span })
    }

    fn infer_array_element_type(&self, expr: &BoundExpr) -> TypeSymbol {
        match &expr.kind {
            BoundExprKind::Variable(symbol) => {
                symbol
                    .array_element_type()
                    .unwrap_or_else(|| self.infer_array_element_type_from_object_class(expr))
            }
            BoundExprKind::ArrayElement { element_type, .. } => *element_type,
            BoundExprKind::RecordField { field_type, .. } if *field_type == TypeSymbol::Array => {
                self.infer_array_element_type_from_object_class(expr)
            }
            BoundExprKind::Call(_) | BoundExprKind::Conversion { .. } if expr.ty == TypeSymbol::Array => {
                self.infer_array_element_type_from_object_class(expr)
            }
            _ => TypeSymbol::Variant,
        }
    }

    fn infer_array_element_type_from_object_class(&self, expr: &BoundExpr) -> TypeSymbol {
        let Some(class_name) = expr.object_class.as_deref() else {
            return TypeSymbol::Variant;
        };
        if self.user_types.contains_key(&normalize_name(class_name)) {
            TypeSymbol::UserDefined
        } else if self.classes.contains_key(&normalize_name(class_name))
            || self.com_types.contains_key(&normalize_name(class_name))
        {
            TypeSymbol::Object
        } else {
            TypeSymbol::Variant
        }
    }

    fn bind_for_each_object_source(
        &mut self,
        collection: &BoundExpr,
        span: SourceSpan,
    ) -> Option<BoundForEachSource> {
        let Some(class_name) = collection.object_class.as_ref() else {
            return Some(BoundForEachSource::Collection {
                element_type: TypeSymbol::Variant,
            });
        };
        if class_name.eq_ignore_ascii_case("Collection") {
            return Some(BoundForEachSource::Collection {
                element_type: TypeSymbol::Variant,
            });
        }
        if class_name.eq_ignore_ascii_case("IEnumVARIANT") {
            return Some(BoundForEachSource::Collection {
                element_type: TypeSymbol::Variant,
            });
        }
        let Some(class) = self.classes.get(&normalize_name(class_name)) else {
            self.diagnostics.push(Diagnostic::error(
                format!("unknown class `{class_name}`"),
                span,
            ));
            return None;
        };

        let count_member = class
            .members
            .iter()
            .find(|member| {
                member.name.eq_ignore_ascii_case("Count")
                    && matches!(
                        member.kind,
                        ProcedureKind::Function | ProcedureKind::PropertyGet
                    )
                    && member.params.is_empty()
            })
            .cloned();
        let Some(count_member) = count_member else {
            return Some(BoundForEachSource::Collection {
                element_type: TypeSymbol::Variant,
            });
        };

        let item_member = class
            .members
            .iter()
            .find(|member| {
                member.name.eq_ignore_ascii_case("Item")
                    && matches!(member.kind, ProcedureKind::Function | ProcedureKind::PropertyGet)
                    && member.params.len() == 1
            })
            .cloned()
            .ok_or_else(|| {
                self.diagnostics.push(Diagnostic::error(
                    format!(
                        "`For Each` over `{class_name}` requires an `Item(index)` property or function"
                    ),
                    span,
                ));
            })
            .ok()?;

        let index_param = &item_member.params[0];
        if !matches!(
            index_param.ty,
            TypeSymbol::Integer
                | TypeSymbol::Long
                | TypeSymbol::Single
                | TypeSymbol::Double
                | TypeSymbol::Variant
        ) {
            self.diagnostics.push(Diagnostic::error(
                format!(
                    "`{}.Item` must take a numeric or Variant index parameter for `For Each`",
                    class_name
                ),
                span,
            ));
            return None;
        }

        Some(BoundForEachSource::Object {
            count_member,
            item_member: item_member.clone(),
            element_type: item_member.return_type,
            element_object_class: None,
        })
    }

    fn bind_condition(&mut self, expr: &Expr) -> Option<BoundExpr> {
        let bound = self.bind_expr(expr)?;
        Some(self.convert_expr(bound, TypeSymbol::Boolean, expr.span()))
    }

    fn bind_assignable(&mut self, expr: &Expr) -> Option<BoundExpr> {
        match expr {
            Expr::Identifier { name, span } => {
                let symbol = self.lookup_or_implicit_local(name, *span)?;
                Some(BoundExpr {
                    ty: symbol.ty(),
                    object_class: symbol.object_class().map(str::to_string),
                    span: *span,
                    kind: BoundExprKind::Variable(symbol),
                })
            }
            Expr::MemberAccess { .. } => {
                let bound = self.bind_expr(expr)?;
                match bound.kind {
                    BoundExprKind::RecordField { .. } => Some(bound),
                    _ => {
                        self.diagnostics.push(Diagnostic::error(
                            "assignment target must be a variable or array element",
                            expr.span(),
                        ));
                        None
                    }
                }
            }
            Expr::Invocation { .. } => {
                let bound = self.bind_expr(expr)?;
                match bound.kind {
                    BoundExprKind::ArrayElement { .. }
                    | BoundExprKind::Variable(_)
                    | BoundExprKind::RecordField { .. } => Some(bound),
                    _ => {
                        self.diagnostics.push(Diagnostic::error(
                            "assignment target must be a variable or array element",
                            expr.span(),
                        ));
                        None
                    }
                }
            }
            _ => {
                self.diagnostics.push(Diagnostic::error(
                    "assignment target must be a variable or array element",
                    expr.span(),
                ));
                None
            }
        }
    }

    fn bind_expr(&mut self, expr: &Expr) -> Option<BoundExpr> {
        match expr {
            Expr::Identifier { name, span } => {
                if name == "$with" {
                    if let Some(target) = self.with_stack.last() {
                        return Some(target.clone());
                    }
                    self.diagnostics.push(Diagnostic::error(
                        "`.` member access is only valid inside a `With` block",
                        *span,
                    ));
                    return None;
                }

                if let Some(expr) = self.bind_special_builtin_value(name, *span) {
                    return Some(expr);
                }

                if name.eq_ignore_ascii_case("err") {
                    return Some(BoundExpr {
                        kind: BoundExprKind::LateBoundGet {
                            receiver: Box::new(BoundExpr {
                                kind: BoundExprKind::EmptyLiteral,
                                ty: TypeSymbol::Variant,
                                object_class: None,
                                span: *span,
                            }),
                            member: Some("Err".to_string()),
                        },
                        ty: TypeSymbol::Object,
                        object_class: None,
                        span: *span,
                    });
                }

                if name.eq_ignore_ascii_case("me") {
                    let Some(class) = self.current_class.as_ref() else {
                        self.diagnostics.push(Diagnostic::error(
                            "`Me` is only valid inside class procedures",
                            *span,
                        ));
                        return None;
                    };
                    return Some(BoundExpr {
                        kind: BoundExprKind::CurrentObject {
                            class_name: class.name.clone(),
                        },
                        ty: TypeSymbol::Object,
                        object_class: Some(class.name.clone()),
                        span: *span,
                    });
                }

                if let Some(symbol) = self.scope.lookup(name).cloned() {
                    return Some(BoundExpr {
                        kind: BoundExprKind::Variable(symbol.clone()),
                        ty: symbol.ty(),
                        object_class: symbol.object_class().map(str::to_string),
                        span: *span,
                    });
                }

                if let Some(constant) = self.local_consts.get(&normalize_name(name)).cloned() {
                    return Some(bound_expr_from_constant(&constant, *span));
                }

                if let Some(constant) = self.module_consts.get(&normalize_name(name)).cloned() {
                    return Some(bound_expr_from_constant(&constant, *span));
                }

                if let Some(constant) = self.builtin_consts.get(&normalize_name(name)).cloned() {
                    return Some(bound_expr_from_constant(&constant, *span));
                }

                if let Some(procedure) = self.module_procedures.get(&normalize_name(name)).cloned()
                {
                    if procedure.params.is_empty() {
                        let call = self.bind_procedure_call(procedure, &[], *span)?;
                        let ty = call.ty;
                        let object_class = if ty == TypeSymbol::Object {
                            call.result_object_class()
                        } else {
                            None
                        };
                        return Some(BoundExpr {
                            kind: BoundExprKind::Call(call),
                            ty,
                            object_class,
                            span: *span,
                        });
                    }
                }

                if let Some(expr) = self.bind_implicit_class_member_expr(name, *span)? {
                    return Some(expr);
                }

                if let Some(intrinsic) = intrinsic_from_name(name) {
                    let call = self.bind_intrinsic_call(intrinsic, &[], *span)?;
                    let ty = call.ty;
                    return Some(BoundExpr {
                        kind: BoundExprKind::Call(call),
                        ty,
                        object_class: None,
                        span: *span,
                    });
                }

                if name.eq_ignore_ascii_case("debug") {
                    return Some(BoundExpr {
                        kind: BoundExprKind::BuiltinObject {
                            name: "Debug".to_string(),
                        },
                        ty: TypeSymbol::Object,
                        object_class: Some("Debug".to_string()),
                        span: *span,
                    });
                }

                if let Some(global) = self.automation_globals.get(&normalize_name(name)) {
                    return Some(BoundExpr {
                        kind: BoundExprKind::HostGlobalObject {
                            name: global.name.clone(),
                        },
                        ty: TypeSymbol::Object,
                        object_class: (!global.object_class.trim().is_empty())
                            .then(|| global.object_class.clone()),
                        span: *span,
                    });
                }

                if self.classes.contains_key(&normalize_name(name)) {
                    return Some(BoundExpr {
                        kind: BoundExprKind::ClassObject {
                            class_name: name.clone(),
                        },
                        ty: TypeSymbol::Object,
                        object_class: Some(name.clone()),
                        span: *span,
                    });
                }

                let symbol = self.lookup_variable(name, *span)?;
                Some(BoundExpr {
                    kind: BoundExprKind::Variable(symbol.clone()),
                    ty: symbol.ty(),
                    object_class: symbol.object_class().map(str::to_string),
                    span: *span,
                })
            }
            Expr::IntegerLiteral { value, span } => Some(BoundExpr {
                kind: BoundExprKind::IntegerLiteral(*value),
                ty: TypeSymbol::Integer,
                object_class: None,
                span: *span,
            }),
            Expr::FloatLiteral { value, span } => Some(BoundExpr {
                kind: BoundExprKind::DoubleLiteral(value.parse::<f64>().unwrap_or(0.0)),
                ty: TypeSymbol::Double,
                object_class: None,
                span: *span,
            }),
            Expr::StringLiteral { value, span } => Some(BoundExpr {
                kind: BoundExprKind::StringLiteral(value.clone()),
                ty: TypeSymbol::String,
                object_class: None,
                span: *span,
            }),
            Expr::BooleanLiteral { value, span } => Some(BoundExpr {
                kind: BoundExprKind::BooleanLiteral(*value),
                ty: TypeSymbol::Boolean,
                object_class: None,
                span: *span,
            }),
            Expr::NewObject { class_name, span } => {
                let normalized = normalize_name(class_name);
                if !self.classes.contains_key(&normalized)
                    && !self.com_types.contains_key(&normalized)
                {
                    self.diagnostics.push(Diagnostic::error(
                        format!("unknown class `{class_name}`"),
                        *span,
                    ));
                }
                Some(BoundExpr {
                    kind: BoundExprKind::NewObject {
                        class_name: class_name.clone(),
                    },
                    ty: TypeSymbol::Object,
                    object_class: Some(class_name.clone()),
                    span: *span,
                })
            }
            Expr::AddressOf {
                procedure_name,
                span,
            } => self.bind_callback_address(procedure_name, *span),
            Expr::TypeOfIs {
                expr,
                type_name,
                span,
            } => {
                let expr = self.bind_expr(expr)?;
                Some(BoundExpr {
                    kind: BoundExprKind::TypeOfIs {
                        expr: Box::new(expr),
                        type_name: type_name.clone(),
                    },
                    ty: TypeSymbol::Boolean,
                    object_class: None,
                    span: *span,
                })
            }
            Expr::Unary { op, expr, span } => self.bind_unary(*op, expr, *span),
            Expr::Binary {
                left,
                op,
                right,
                span,
            } => self.bind_binary(left, *op, right, *span),
            Expr::MemberAccess {
                target,
                member,
                span,
            } => {
                if let Some(bound) = self.bind_special_member(target, member, *span)? {
                    return Some(bound);
                }
                let receiver = self.bind_expr(target)?;
                if let Some(bound) =
                    self.bind_collection_property_access(receiver.clone(), member, *span)?
                {
                    return Some(bound);
                }
                if let Some(com_type) = receiver
                    .object_class
                    .as_ref()
                    .and_then(|class_name| self.com_types.get(&normalize_name(class_name)))
                    .cloned()
                {
                    return self.bind_com_member_access(receiver, &com_type, member, *span);
                }
                if self.is_late_bound_receiver(&receiver) {
                    return Some(BoundExpr {
                        kind: BoundExprKind::LateBoundGet {
                            receiver: Box::new(receiver),
                            member: Some(member.clone()),
                        },
                        ty: TypeSymbol::Variant,
                        object_class: None,
                        span: *span,
                    });
                }
                let Some(class_name) = receiver.object_class.clone() else {
                    self.diagnostics.push(Diagnostic::error(
                        format!("`{member}` is not a supported member on this value"),
                        *span,
                    ));
                    return None;
                };
                if receiver.ty == TypeSymbol::UserDefined {
                    return self.bind_user_type_field_access(receiver, &class_name, member, *span);
                }
                let class = self.classes.get(&normalize_name(&class_name))?;
                let getter = class
                    .members
                    .iter()
                    .find(|proc| {
                        matches!(
                            proc.kind,
                            ProcedureKind::PropertyGet
                                | ProcedureKind::Function
                                | ProcedureKind::Sub
                        ) && proc.name.eq_ignore_ascii_case(member)
                            && proc
                                .params
                                .iter()
                                .all(|p| p.is_optional || p.is_param_array)
                    })
                    .cloned();
                if let Some(property) = getter {
                    let call = self.bind_method_call(receiver, property, &[], *span)?;
                    let ty = call.ty;
                    let object_class = if ty == TypeSymbol::Object {
                        call.result_object_class()
                    } else {
                        None
                    };
                    return Some(BoundExpr {
                        kind: BoundExprKind::Call(call),
                        ty,
                        object_class,
                        span: *span,
                    });
                }

                if let Some(field) = class
                    .fields
                    .iter()
                    .find(|f| f.name.eq_ignore_ascii_case(member))
                {
                    return Some(BoundExpr {
                        kind: BoundExprKind::LateBoundGet {
                            receiver: Box::new(receiver),
                            member: Some(field.name.clone()),
                        },
                        ty: field.ty,
                        object_class: field.object_class.clone(),
                        span: *span,
                    });
                }

                if class
                    .members
                    .iter()
                    .any(|proc| proc.name.eq_ignore_ascii_case(member))
                {
                    return Some(BoundExpr {
                        kind: BoundExprKind::LateBoundGet {
                            receiver: Box::new(receiver),
                            member: Some(member.clone()),
                        },
                        ty: TypeSymbol::Variant,
                        object_class: None,
                        span: *span,
                    });
                }

                self.diagnostics.push(Diagnostic::error(
                    format!("unknown property `{member}` on class `{class_name}`"),
                    *span,
                ));
                None
            }
            Expr::Invocation { target, args, span } => self.bind_invocation(target, args, *span),
        }
    }

    fn bind_special_member(
        &mut self,
        target: &Expr,
        member: &str,
        span: SourceSpan,
    ) -> Option<Option<BoundExpr>> {
        if let Expr::Identifier { name, .. } = target {
            let qualified = format!("{name}.{member}");
            if let Some(constant) = self
                .local_consts
                .get(&normalize_name(&qualified))
                .or_else(|| self.module_consts.get(&normalize_name(&qualified)))
                .or_else(|| self.builtin_consts.get(&normalize_name(&qualified)))
                .cloned()
            {
                return Some(Some(bound_expr_from_constant(&constant, span)));
            }
            if name.eq_ignore_ascii_case("vba") {
                if matches!(
                    normalize_name(member).as_str(),
                    "math" | "conversion" | "datetime"
                ) {
                    return Some(Some(BoundExpr {
                        kind: BoundExprKind::EmptyLiteral,
                        ty: TypeSymbol::Object,
                        object_class: Some(format!("VBA.{member}")),
                        span,
                    }));
                }
                return Some(self.bind_vba_qualified_member(member, span));
            }
            if name.eq_ignore_ascii_case("err") {
                let (intrinsic, ty) = match normalize_name(member).as_str() {
                    "number" => (Intrinsic::ErrNumber, TypeSymbol::Long),
                    "description" => (Intrinsic::ErrDescription, TypeSymbol::String),
                    "source" | "helpfile" | "helpcontext" | "lastdllerror" => {
                        return Some(Some(BoundExpr {
                            kind: BoundExprKind::LateBoundGet {
                                receiver: Box::new(BoundExpr {
                                    kind: BoundExprKind::EmptyLiteral,
                                    ty: TypeSymbol::Variant,
                                    object_class: None,
                                    span,
                                }),
                                member: Some(format!("Err.{member}")),
                            },
                            ty: TypeSymbol::Variant,
                            object_class: None,
                            span,
                        }));
                    }
                    _ => return Some(None),
                };
                return Some(Some(BoundExpr {
                    kind: BoundExprKind::Call(BoundCall {
                        target: BoundCallable::Intrinsic(intrinsic),
                        receiver: None,
                        args: Vec::new(),
                        ty,
                        result_object_class: None,
                    }),
                    ty,
                    object_class: None,
                    span,
                }));
            }
        }
        Some(None)
    }

    fn bind_callback_address(
        &mut self,
        procedure_name: &str,
        span: SourceSpan,
    ) -> Option<BoundExpr> {
        let Some(procedure) = self
            .module_procedures
            .get(&normalize_name(procedure_name))
            .cloned()
        else {
            self.diagnostics.push(Diagnostic::error(
                format!("unknown callback procedure `{procedure_name}`"),
                span,
            ));
            return None;
        };

        if procedure.owner_class.is_some() {
            self.diagnostics.push(Diagnostic::error(
                format!(
                    "`AddressOf {procedure_name}` only supports module procedures in the current callback bridge"
                ),
                span,
            ));
            return None;
        }
        if procedure.external.is_some() {
            self.diagnostics.push(Diagnostic::error(
                format!("external procedure `{procedure_name}` cannot be used with `AddressOf`"),
                span,
            ));
            return None;
        }
        if !matches!(procedure.kind, ProcedureKind::Sub | ProcedureKind::Function) {
            self.diagnostics.push(Diagnostic::error(
                format!(
                    "`AddressOf {procedure_name}` only supports `Sub` and `Function` procedures"
                ),
                span,
            ));
            return None;
        }
        if procedure.params.len() > 4 {
            self.diagnostics.push(Diagnostic::error(
                format!(
                    "`AddressOf {procedure_name}` supports at most 4 callback parameters in the current bridge"
                ),
                span,
            ));
            return None;
        }
        for param in &procedure.params {
            if param.mode != ParamMode::ByVal {
                self.diagnostics.push(Diagnostic::error(
                    format!(
                        "callback procedure `{procedure_name}` parameter `{}` must be `ByVal`",
                        param.name
                    ),
                    span,
                ));
                return None;
            }
            if param.is_optional || param.is_param_array {
                self.diagnostics.push(Diagnostic::error(
                    format!(
                        "callback procedure `{procedure_name}` parameter `{}` cannot be optional or ParamArray",
                        param.name
                    ),
                    span,
                ));
                return None;
            }
            if param.array_element_type.is_some()
                || param.object_class.is_some()
                || param.fixed_string_len.is_some()
            {
                self.diagnostics.push(Diagnostic::error(
                    format!(
                        "callback procedure `{procedure_name}` parameter `{}` has an unsupported callback type",
                        param.name
                    ),
                    span,
                ));
                return None;
            }
            if !matches!(
                param.ty,
                TypeSymbol::Integer | TypeSymbol::Long | TypeSymbol::Boolean
            ) {
                self.diagnostics.push(Diagnostic::error(
                    format!(
                        "callback procedure `{procedure_name}` parameter `{}` has unsupported type `{}`",
                        param.name, param.ty
                    ),
                    span,
                ));
                return None;
            }
        }
        if !matches!(
            procedure.return_type,
            TypeSymbol::Void | TypeSymbol::Integer | TypeSymbol::Long | TypeSymbol::Boolean
        ) {
            self.diagnostics.push(Diagnostic::error(
                format!(
                    "callback procedure `{procedure_name}` has unsupported return type `{}`",
                    procedure.return_type
                ),
                span,
            ));
            return None;
        }

        Some(BoundExpr {
            kind: BoundExprKind::CallbackAddress { procedure },
            ty: TypeSymbol::Long,
            object_class: None,
            span,
        })
    }

    fn bind_collection_property_access(
        &mut self,
        receiver: BoundExpr,
        member: &str,
        span: SourceSpan,
    ) -> Option<Option<BoundExpr>> {
        if !receiver
            .object_class
            .as_deref()
            .is_some_and(|class_name| class_name.eq_ignore_ascii_case("Collection"))
        {
            return Some(None);
        }

        let intrinsic = match normalize_name(member).as_str() {
            "count" => Intrinsic::CollectionCount,
            "_newenum" => {
                return Some(Some(BoundExpr {
                    kind: BoundExprKind::LateBoundGet {
                        receiver: Box::new(receiver),
                        member: Some("_NewEnum".to_string()),
                    },
                    ty: TypeSymbol::Object,
                    object_class: Some("IEnumVARIANT".to_string()),
                    span,
                }))
            }
            _ => return Some(None),
        };
        let ty = intrinsic_return_type(intrinsic, Some(TypeSymbol::Object));
        Some(Some(BoundExpr {
            kind: BoundExprKind::Call(BoundCall {
                target: BoundCallable::Intrinsic(intrinsic),
                receiver: None,
                args: vec![BoundArgument {
                    expr: receiver,
                    by_ref: false,
                    span,
                }],
                ty,
                result_object_class: None,
            }),
            ty,
            object_class: None,
            span,
        }))
    }

    fn bind_com_member_access(
        &mut self,
        receiver: BoundExpr,
        com_type: &ComTypeInfo,
        member: &str,
        span: SourceSpan,
    ) -> Option<BoundExpr> {
        let Some(metadata) = self.find_com_member(
            com_type,
            member,
            &[
                ProcedureKind::PropertyGet,
                ProcedureKind::Function,
                ProcedureKind::Sub,
            ],
        ) else {
            self.diagnostics.push(Diagnostic::error(
                format!("unknown member `{member}` on COM type `{}`", com_type.name),
                span,
            ));
            return None;
        };
        if !metadata.params.is_empty() {
            self.diagnostics.push(Diagnostic::error(
                format!(
                    "member `{member}` on COM type `{}` requires arguments",
                    com_type.name
                ),
                span,
            ));
            return None;
        }
        let object_class = metadata.return_object_class.clone();
        self.bind_com_member_call(receiver, metadata, &[], span)
            .map(|call| BoundExpr {
                ty: call.ty,
                object_class,
                kind: BoundExprKind::Call(call),
                span,
            })
    }

    fn bind_com_member_call(
        &mut self,
        receiver: BoundExpr,
        metadata: ComMemberInfo,
        args: &[CallArg],
        span: SourceSpan,
    ) -> Option<BoundCall> {
        if metadata
            .params
            .iter()
            .any(|param| param.mode == ParamMode::ByRef)
        {
            self.diagnostics.push(Diagnostic::error(
                format!(
                    "COM member `{}` on `{}` uses ByRef parameters, which are not supported yet",
                    metadata.name,
                    receiver.object_class.as_deref().unwrap_or("this COM type")
                ),
                span,
            ));
            return None;
        }
        let args = self.bind_args_against_params(&metadata.params, args, span, false)?;
        Some(BoundCall {
            target: BoundCallable::LateBound(Some(metadata.dispatch_name.clone())),
            receiver: Some(Box::new(receiver)),
            args,
            ty: metadata.return_type,
            result_object_class: metadata.return_object_class.clone(),
        })
    }

    fn bind_com_property_default_call(
        &mut self,
        receiver: BoundExpr,
        property_metadata: ComMemberInfo,
        args: &[CallArg],
        span: SourceSpan,
    ) -> Option<BoundCall> {
        if property_metadata.kind != ProcedureKind::PropertyGet
            || !property_metadata.params.is_empty()
        {
            return None;
        }
        let returned_class = property_metadata.return_object_class.clone()?;
        let property_call = self.bind_com_member_call(receiver, property_metadata, &[], span)?;
        let property_expr = BoundExpr {
            ty: property_call.ty,
            object_class: Some(returned_class.clone()),
            kind: BoundExprKind::Call(property_call),
            span,
        };
        let returned_type = self.com_types.get(&normalize_name(&returned_class))?;
        let default_member = self.default_com_member(
            returned_type,
            &[ProcedureKind::Function, ProcedureKind::PropertyGet],
        )?;
        self.bind_com_member_call(property_expr, default_member, args, span)
    }

    fn find_com_member(
        &self,
        com_type: &ComTypeInfo,
        member: &str,
        allowed_kinds: &[ProcedureKind],
    ) -> Option<ComMemberInfo> {
        com_type
            .members
            .iter()
            .find(|candidate| {
                candidate.name.eq_ignore_ascii_case(member)
                    && allowed_kinds.contains(&candidate.kind)
            })
            .cloned()
    }

    fn default_com_member(
        &self,
        com_type: &ComTypeInfo,
        allowed_kinds: &[ProcedureKind],
    ) -> Option<ComMemberInfo> {
        com_type
            .members
            .iter()
            .find(|candidate| candidate.is_default && allowed_kinds.contains(&candidate.kind))
            .cloned()
    }

    fn bind_user_type_field_access(
        &mut self,
        receiver: BoundExpr,
        type_name: &str,
        member: &str,
        span: SourceSpan,
    ) -> Option<BoundExpr> {
        let user_type = self.user_types.get(&normalize_name(type_name))?;
        let (field_index, field) = user_type
            .fields
            .iter()
            .enumerate()
            .find(|(_, field)| field.name.eq_ignore_ascii_case(member))
            .ok_or_else(|| {
                self.diagnostics.push(Diagnostic::error(
                    format!("unknown field `{member}` on type `{type_name}`"),
                    span,
                ));
            })
            .ok()?;

        Some(BoundExpr {
            kind: BoundExprKind::RecordField {
                target: Box::new(receiver),
                field_index,
                field_name: field.name.clone(),
                field_type: field.ty,
            },
            ty: field.ty,
            object_class: field.object_class.clone(),
            span,
        })
    }

    fn bind_invocation(
        &mut self,
        target: &Expr,
        args: &[CallArg],
        span: SourceSpan,
    ) -> Option<BoundExpr> {
        if let Some(call) = self.try_bind_call(target, args, span)? {
            let ty = call.ty;
            let object_class = if ty == TypeSymbol::Object {
                call.result_object_class()
            } else {
                None
            };
            return Some(BoundExpr {
                kind: BoundExprKind::Call(call),
                ty,
                object_class,
                span,
            });
        }

        if let Some(call) = self.try_bind_late_bound_call(target, args, span)? {
            let ty = call.ty;
            return Some(BoundExpr {
                kind: BoundExprKind::Call(call),
                ty,
                object_class: None,
                span,
            });
        }

        let array = self.bind_expr(target)?;
        if let Expr::Identifier { name, .. } = target {
            if let Some(call) = self.bind_host_global_alias_call(array.clone(), name, args, span) {
                let ty = call.ty;
                let object_class = if ty == TypeSymbol::Object {
                    call.result_object_class()
                } else {
                    None
                };
                return Some(BoundExpr {
                    kind: BoundExprKind::Call(call),
                    ty,
                    object_class,
                    span,
                });
            }
        }
        if !matches!(array.ty, TypeSymbol::Array | TypeSymbol::Variant) {
            match target {
                Expr::Identifier { name, .. } => {
                    self.diagnostics.push(Diagnostic::error(
                        format!("`{name}` is not callable and is not an array"),
                        span,
                    ));
                }
                _ => self.diagnostics.push(Diagnostic::error(
                    "only direct calls and array element access are supported",
                    span,
                )),
            }
            return None;
        }

        if args.is_empty() {
            return Some(array);
        }

        if args.iter().any(|arg| arg.name.is_some()) {
            self.diagnostics.push(Diagnostic::error(
                "array indices cannot be named arguments",
                span,
            ));
            return None;
        }

        let indices = args
            .iter()
            .filter_map(|arg| {
                let expr = self.bind_expr(&arg.value)?;
                Some(self.convert_expr(expr, TypeSymbol::Long, arg.span))
            })
            .collect::<Vec<_>>();
        let element_type = if array.ty == TypeSymbol::Variant {
            TypeSymbol::Variant
        } else {
            self.infer_array_element_type(&array)
        };

        Some(BoundExpr {
            ty: element_type,
            object_class: array.object_class.clone(),
            span,
            kind: BoundExprKind::ArrayElement {
                array: Box::new(array),
                indices,
                element_type,
            },
        })
    }

    fn bind_host_global_alias_call(
        &mut self,
        receiver: BoundExpr,
        name: &str,
        args: &[CallArg],
        span: SourceSpan,
    ) -> Option<BoundCall> {
        let BoundExprKind::HostGlobalObject { .. } = &receiver.kind else {
            return None;
        };
        let com_type_name = receiver.object_class.as_ref()?;
        let com_type = self.com_types.get(&normalize_name(com_type_name))?.clone();
        let metadata = self.find_com_member(
            &com_type,
            name,
            &[
                ProcedureKind::Sub,
                ProcedureKind::Function,
                ProcedureKind::PropertyGet,
            ],
        )?;
        self.bind_com_member_call(receiver, metadata, args, span)
    }

    fn try_bind_call(
        &mut self,
        target: &Expr,
        args: &[CallArg],
        span: SourceSpan,
    ) -> Option<Option<BoundCall>> {
        match target {
            Expr::Identifier { name, .. } => {
                if self.identifier_prefers_value_binding(name) {
                    return Some(None);
                }
                if let Some(procedure) = self.module_procedures.get(&normalize_name(name)).cloned()
                {
                    return Some(self.bind_procedure_call(procedure, args, span));
                }
                if let Some(call) = self.bind_implicit_class_member_call(name, args, span)? {
                    return Some(Some(call));
                }
                if let Some(intrinsic) = intrinsic_from_name(name) {
                    return Some(self.bind_intrinsic_call(intrinsic, args, span));
                }
                Some(None)
            }
            Expr::MemberAccess { target, member, .. } => {
                if let Expr::Identifier { name, .. } = &**target {
                    if name.eq_ignore_ascii_case("vba") {
                        return Some(self.bind_vba_qualified_call(member, args, span));
                    }
                    if name.eq_ignore_ascii_case("debug") && member.eq_ignore_ascii_case("print") {
                        return Some(self.bind_intrinsic_call(Intrinsic::DebugPrint, args, span));
                    }
                    if name.eq_ignore_ascii_case("err") {
                        if member.eq_ignore_ascii_case("clear") {
                            return Some(self.bind_intrinsic_call(Intrinsic::ErrClear, args, span));
                        }
                        if member.eq_ignore_ascii_case("raise") {
                            return Some(self.bind_intrinsic_call(Intrinsic::ErrRaise, args, span));
                        }
                    }
                }
                if let Expr::MemberAccess {
                    target: namespace_target,
                    member: namespace_member,
                    ..
                } = &**target
                {
                    if let Expr::Identifier { name, .. } = &**namespace_target {
                        if name.eq_ignore_ascii_case("vba") {
                            return Some(self.bind_vba_namespace_call(
                                namespace_member,
                                member,
                                args,
                                span,
                            ));
                        }
                    }
                }

                let receiver = self.bind_expr(target)?;
                if receiver
                    .object_class
                    .as_deref()
                    .is_some_and(|class_name| class_name.eq_ignore_ascii_case("Collection"))
                {
                    return Some(self.bind_collection_call(receiver, member, args, span));
                }
                if receiver
                    .object_class
                    .as_deref()
                    .is_some_and(|class_name| class_name.eq_ignore_ascii_case("Debug"))
                {
                    return Some(self.bind_debug_call(receiver, member, args, span));
                }
                if let Some(com_type) = receiver
                    .object_class
                    .as_ref()
                    .and_then(|class_name| self.com_types.get(&normalize_name(class_name)))
                    .cloned()
                {
                    let metadata = self.find_com_member(
                        &com_type,
                        member,
                        &[
                            ProcedureKind::Sub,
                            ProcedureKind::Function,
                            ProcedureKind::PropertyGet,
                        ],
                    );
                    if let Some(property_metadata) = metadata.as_ref() {
                        if !args.is_empty()
                            && property_metadata.kind == ProcedureKind::PropertyGet
                            && property_metadata.params.is_empty()
                            && property_metadata.return_object_class.is_some()
                        {
                            if let Some(call) = self.bind_com_property_default_call(
                                receiver.clone(),
                                property_metadata.clone(),
                                args,
                                span,
                            ) {
                                return Some(Some(call));
                            }
                        }
                    }
                    return Some(metadata.and_then(|metadata| {
                        self.bind_com_member_call(receiver, metadata, args, span)
                    }));
                }
                if self.is_late_bound_receiver(&receiver) {
                    return Some(self.bind_late_bound_call(
                        receiver,
                        Some(member.as_str()),
                        args,
                        span,
                    ));
                }
                let Some(class_name) = receiver.object_class.clone() else {
                    return Some(None);
                };
                let Some(class) = self.classes.get(&normalize_name(&class_name)) else {
                    if matches!(receiver.ty, TypeSymbol::Object | TypeSymbol::Variant) {
                        return Some(self.bind_late_bound_call(
                            receiver,
                            Some(member.as_str()),
                            args,
                            span,
                        ));
                    }
                    return Some(None);
                };
                let member_proc = class
                    .members
                    .iter()
                    .find(|proc| {
                        proc.name.eq_ignore_ascii_case(member)
                            && matches!(
                                proc.kind,
                                ProcedureKind::Sub
                                    | ProcedureKind::Function
                                    | ProcedureKind::PropertyGet
                            )
                    })
                    .cloned();
                if let Some(proc) = member_proc {
                    return Some(self.bind_method_call(receiver, proc, args, span));
                }
                if matches!(receiver.ty, TypeSymbol::Object | TypeSymbol::Variant) {
                    return Some(self.bind_late_bound_call(
                        receiver,
                        Some(member.as_str()),
                        args,
                        span,
                    ));
                }
                Some(None)
            }
            _ => Some(None),
        }
    }

    fn identifier_prefers_value_binding(&self, name: &str) -> bool {
        let normalized = normalize_name(name);
        if self.local_consts.contains_key(&normalized)
            || self.automation_globals.contains_key(&normalized)
        {
            return true;
        }
        match self.scope.lookup(name) {
            Some(VariableSymbol::FunctionReturn(_)) => false,
            Some(_) => true,
            None => false,
        }
    }

    fn try_bind_late_bound_call(
        &mut self,
        target: &Expr,
        args: &[CallArg],
        span: SourceSpan,
    ) -> Option<Option<BoundCall>> {
        let receiver = self.bind_expr(target)?;
        if receiver
            .object_class
            .as_deref()
            .is_some_and(|class_name| class_name.eq_ignore_ascii_case("Collection"))
        {
            return Some(self.bind_collection_call(receiver, "Item", args, span));
        }
        if let Some(class_name) = receiver.object_class.as_ref() {
            if let Some(class) = self.classes.get(&normalize_name(class_name)) {
                if let Some(member) = class
                    .members
                    .iter()
                    .find(|member| {
                        member.name.eq_ignore_ascii_case("Item")
                            && matches!(
                                member.kind,
                                ProcedureKind::Function | ProcedureKind::PropertyGet
                            )
                    })
                    .cloned()
                {
                    return Some(self.bind_method_call(receiver, member, args, span));
                }
            }
        }
        if let Some(com_type) = receiver
            .object_class
            .as_ref()
            .and_then(|class_name| self.com_types.get(&normalize_name(class_name)))
            .cloned()
        {
            let metadata = self.default_com_member(
                &com_type,
                &[ProcedureKind::Function, ProcedureKind::PropertyGet],
            );
            return Some(
                metadata
                    .and_then(|metadata| self.bind_com_member_call(receiver, metadata, args, span)),
            );
        }
        if !self.is_late_bound_receiver(&receiver) {
            return Some(None);
        }
        Some(self.bind_late_bound_call(receiver, None, args, span))
    }

    fn bind_method_call(
        &mut self,
        receiver: BoundExpr,
        procedure: ProcedureSymbol,
        args: &[CallArg],
        span: SourceSpan,
    ) -> Option<BoundCall> {
        let args = self.bind_args_against_params(
            &procedure.params,
            args,
            span,
            procedure.external.is_some(),
        )?;
        Some(BoundCall {
            target: BoundCallable::Method(procedure.clone()),
            receiver: Some(Box::new(receiver)),
            args,
            ty: procedure.return_type,
            result_object_class: procedure.return_object_class.clone(),
        })
    }

    fn bind_late_bound_call(
        &mut self,
        receiver: BoundExpr,
        member: Option<&str>,
        args: &[CallArg],
        _span: SourceSpan,
    ) -> Option<BoundCall> {
        let args = self.bind_late_bound_args(args)?;
        Some(BoundCall {
            target: BoundCallable::LateBound(member.map(str::to_string)),
            receiver: Some(Box::new(receiver)),
            args,
            ty: TypeSymbol::Variant,
            result_object_class: None,
        })
    }

    fn bind_late_bound_assignment(
        &mut self,
        receiver: BoundExpr,
        member: Option<&str>,
        args: &[CallArg],
        value: &Expr,
        span: SourceSpan,
        set_semantics: bool,
    ) -> Option<BoundStmt> {
        let args = self.bind_late_bound_args(args)?;
        let value = self.bind_expr(value)?;
        let value = if set_semantics {
            self.convert_expr(value, TypeSymbol::Object, span)
        } else {
            value
        };
        Some(BoundStmt::LateBoundAssignment {
            receiver,
            member: member.map(str::to_string),
            args,
            value,
            span,
        })
    }

    fn bind_late_bound_args(&mut self, args: &[CallArg]) -> Option<Vec<BoundArgument>> {
        let mut bound_args = Vec::with_capacity(args.len());
        for arg in args {
            if let Some(name) = &arg.name {
                self.diagnostics.push(Diagnostic::error(
                    format!("named argument `{name}` is not supported for late-bound member calls"),
                    arg.span,
                ));
                return None;
            }
            bound_args.push(BoundArgument {
                expr: self.bind_expr(&arg.value)?,
                by_ref: false,
                span: arg.span,
            });
        }
        Some(bound_args)
    }

    fn bind_collection_call(
        &mut self,
        receiver: BoundExpr,
        member: &str,
        args: &[CallArg],
        span: SourceSpan,
    ) -> Option<BoundCall> {
        let intrinsic = match normalize_name(member).as_str() {
            "add" => Intrinsic::CollectionAdd,
            "remove" => Intrinsic::CollectionRemove,
            "item" => Intrinsic::CollectionItem,
            "count" => Intrinsic::CollectionCount,
            _ => {
                self.diagnostics.push(Diagnostic::error(
                    format!("unknown member `{member}` on built-in Collection"),
                    span,
                ));
                return None;
            }
        };
        let user_args = match intrinsic {
            Intrinsic::CollectionAdd => self.bind_collection_add_args(args, span)?,
            Intrinsic::CollectionRemove | Intrinsic::CollectionItem => {
                self.bind_collection_simple_args(intrinsic, args, 1, span)?
            }
            Intrinsic::CollectionCount => {
                self.bind_collection_simple_args(intrinsic, args, 0, span)?
            }
            _ => unreachable!(),
        };
        let mut bound_args = Vec::with_capacity(user_args.len() + 1);
        bound_args.push(BoundArgument {
            expr: receiver,
            by_ref: false,
            span,
        });
        bound_args.extend(user_args);
        Some(BoundCall {
            target: BoundCallable::Intrinsic(intrinsic),
            receiver: None,
            ty: intrinsic_return_type(intrinsic, Some(TypeSymbol::Object)),
            args: bound_args,
            result_object_class: None,
        })
    }

    fn bind_debug_call(
        &mut self,
        receiver: BoundExpr,
        member: &str,
        args: &[CallArg],
        span: SourceSpan,
    ) -> Option<BoundCall> {
        match normalize_name(member).as_str() {
            "print" => Some(BoundCall {
                target: BoundCallable::LateBound(Some("Print".to_string())),
                receiver: Some(Box::new(receiver)),
                args: self.bind_late_bound_args(args)?,
                ty: TypeSymbol::Variant,
                result_object_class: None,
            }),
            "assert" => {
                self.diagnostics.push(Diagnostic::error(
                    "Debug.Assert can only be used as a statement",
                    span,
                ));
                None
            }
            _ => {
                self.diagnostics.push(Diagnostic::error(
                    format!("unknown member `{member}` on built-in Debug"),
                    span,
                ));
                None
            }
        }
    }

    fn collect_assert_captures(&mut self, expr: &Expr) -> Option<Vec<BoundAssertCapture>> {
        let mut captures = Vec::new();
        let mut seen = HashSet::new();
        self.collect_assert_captures_into(expr, &mut captures, &mut seen)?;
        Some(captures)
    }

    fn collect_assert_captures_into(
        &mut self,
        expr: &Expr,
        captures: &mut Vec<BoundAssertCapture>,
        seen: &mut HashSet<String>,
    ) -> Option<()> {
        match expr {
            Expr::Identifier { .. } | Expr::MemberAccess { .. } => {
                let name = format_assert_expr(expr);
                let key = normalize_name(&name);
                if seen.insert(key) {
                    captures.push(BoundAssertCapture {
                        name,
                        expr: self.bind_expr(expr)?,
                    });
                }
                Some(())
            }
            Expr::Invocation { args, .. } => {
                for arg in args {
                    self.collect_assert_captures_into(&arg.value, captures, seen)?;
                }
                Some(())
            }
            Expr::TypeOfIs { expr, .. } => self.collect_assert_captures_into(expr, captures, seen),
            Expr::Unary { expr, .. } => self.collect_assert_captures_into(expr, captures, seen),
            Expr::Binary { left, right, .. } => {
                self.collect_assert_captures_into(left, captures, seen)?;
                self.collect_assert_captures_into(right, captures, seen)?;
                Some(())
            }
            Expr::IntegerLiteral { .. }
            | Expr::FloatLiteral { .. }
            | Expr::StringLiteral { .. }
            | Expr::BooleanLiteral { .. }
            | Expr::NewObject { .. }
            | Expr::AddressOf { .. } => Some(()),
        }
    }

    fn bind_collection_simple_args(
        &mut self,
        intrinsic: Intrinsic,
        args: &[CallArg],
        expected: usize,
        span: SourceSpan,
    ) -> Option<Vec<BoundArgument>> {
        if args.len() != expected {
            self.diagnostics.push(Diagnostic::error(
                format!("{intrinsic:?} expects {expected} argument(s) on Collection calls"),
                span,
            ));
            return None;
        }
        if args.iter().any(|arg| arg.name.is_some()) {
            self.diagnostics.push(Diagnostic::error(
                "named arguments are not supported for this Collection member",
                span,
            ));
        }
        args.iter()
            .map(|arg| {
                Some(BoundArgument {
                    expr: self.bind_expr(&arg.value)?,
                    by_ref: false,
                    span: arg.span,
                })
            })
            .collect()
    }

    fn bind_collection_add_args(
        &mut self,
        args: &[CallArg],
        span: SourceSpan,
    ) -> Option<Vec<BoundArgument>> {
        let mut item = None;
        let mut key = None;
        let mut before = None;
        let mut after = None;
        let mut positional = 0usize;

        for arg in args {
            match arg.name.as_deref().map(normalize_name) {
                Some(name) if name == "item" => {
                    if item.is_some() {
                        self.diagnostics.push(Diagnostic::error(
                            "duplicate `Item` argument in Collection.Add",
                            arg.span,
                        ));
                    } else {
                        item = Some(arg);
                    }
                }
                Some(name) if name == "key" => {
                    if key.is_some() {
                        self.diagnostics.push(Diagnostic::error(
                            "duplicate `Key` argument in Collection.Add",
                            arg.span,
                        ));
                    } else {
                        key = Some(arg);
                    }
                }
                Some(name) if name == "before" => {
                    if before.is_some() {
                        self.diagnostics.push(Diagnostic::error(
                            "duplicate `Before` argument in Collection.Add",
                            arg.span,
                        ));
                    } else {
                        before = Some(arg);
                    }
                }
                Some(name) if name == "after" => {
                    if after.is_some() {
                        self.diagnostics.push(Diagnostic::error(
                            "duplicate `After` argument in Collection.Add",
                            arg.span,
                        ));
                    } else {
                        after = Some(arg);
                    }
                }
                Some(other) => {
                    self.diagnostics.push(Diagnostic::error(
                        format!("unknown named argument `{other}` in Collection.Add"),
                        arg.span,
                    ));
                }
                None => {
                    match positional {
                        0 => item = Some(arg),
                        1 => key = Some(arg),
                        2 => before = Some(arg),
                        3 => after = Some(arg),
                        _ => self.diagnostics.push(Diagnostic::error(
                            "Collection.Add accepts at most four arguments",
                            arg.span,
                        )),
                    }
                    positional += 1;
                }
            }
        }

        let Some(item_arg) = item else {
            self.diagnostics.push(Diagnostic::error(
                "Collection.Add requires an `Item` argument",
                span,
            ));
            return None;
        };

        if before.is_some() && after.is_some() {
            self.diagnostics.push(Diagnostic::error(
                "Collection.Add cannot use both `Before` and `After`",
                span,
            ));
            return None;
        }

        let mut bound = Vec::new();
        bound.push(BoundArgument {
            expr: self.bind_expr(&item_arg.value)?,
            by_ref: false,
            span: item_arg.span,
        });
        let key_bound = if let Some(key) = key {
            bound.push(BoundArgument {
                expr: self.bind_expr(&key.value)?,
                by_ref: false,
                span: key.span,
            });
            true
        } else {
            false
        };
        let before_bound = if let Some(before) = before {
            if !key_bound {
                bound.push(BoundArgument {
                    expr: empty_bound_expr(before.span),
                    by_ref: false,
                    span: before.span,
                });
            }
            bound.push(BoundArgument {
                expr: self.bind_expr(&before.value)?,
                by_ref: false,
                span: before.span,
            });
            true
        } else {
            false
        };
        if let Some(after) = after {
            if !key_bound {
                bound.push(BoundArgument {
                    expr: empty_bound_expr(after.span),
                    by_ref: false,
                    span: after.span,
                });
            }
            if !before_bound {
                bound.push(BoundArgument {
                    expr: empty_bound_expr(after.span),
                    by_ref: false,
                    span: after.span,
                });
            }
            bound.push(BoundArgument {
                expr: self.bind_expr(&after.value)?,
                by_ref: false,
                span: after.span,
            });
        }
        Some(bound)
    }

    fn bind_procedure_call(
        &mut self,
        procedure: ProcedureSymbol,
        args: &[CallArg],
        span: SourceSpan,
    ) -> Option<BoundCall> {
        let args = self.bind_args_against_params(
            &procedure.params,
            args,
            span,
            procedure.external.is_some(),
        )?;
        Some(BoundCall {
            target: BoundCallable::Procedure(procedure.clone()),
            receiver: None,
            args,
            ty: procedure.return_type,
            result_object_class: procedure.return_object_class.clone(),
        })
    }

    fn bind_args_against_params(
        &mut self,
        params: &[ParameterSymbol],
        args: &[CallArg],
        span: SourceSpan,
        allow_external_byref_temp: bool,
    ) -> Option<Vec<BoundArgument>> {
        let mut ordered_args = Vec::new();
        let mut used_named = HashSet::new();
        let mut positional_index = 0usize;

        for (param_index, param) in params.iter().enumerate() {
            if param.is_param_array {
                let remaining = &args[positional_index..];
                if remaining.iter().any(|arg| arg.name.is_some()) {
                    self.diagnostics.push(Diagnostic::error(
                        "named arguments are not supported for ParamArray parameters",
                        span,
                    ));
                    return None;
                }
                ordered_args.push(self.bind_param_array_argument(param, remaining, span)?);
                if param_index + 1 != params.len() {
                    self.diagnostics.push(Diagnostic::error(
                        "ParamArray must be the last parameter",
                        span,
                    ));
                    return None;
                }
                break;
            }

            let provided = if let Some(index) = args.iter().position(|arg| {
                arg.name
                    .as_ref()
                    .is_some_and(|name| name.eq_ignore_ascii_case(&param.name))
            }) {
                used_named.insert(index);
                args.get(index)
            } else if positional_index < args.len() && args[positional_index].name.is_none() {
                let arg = args.get(positional_index);
                positional_index += 1;
                arg
            } else {
                None
            };

            let bound = match provided {
                Some(arg) => self.bind_argument_for_param(param, arg, allow_external_byref_temp)?,
                None if param.is_optional => self.bind_default_argument(param, span)?,
                None => {
                    self.diagnostics.push(Diagnostic::error(
                        format!("missing required argument `{}`", param.name),
                        span,
                    ));
                    return None;
                }
            };
            ordered_args.push(bound);
        }

        for (index, arg) in args.iter().enumerate() {
            if arg.name.is_some() && !used_named.contains(&index) {
                self.diagnostics.push(Diagnostic::error(
                    format!(
                        "named argument `{}` does not match any parameter",
                        arg.name.as_deref().unwrap_or_default()
                    ),
                    arg.span,
                ));
            }
        }

        Some(ordered_args)
    }

    fn bind_param_array_argument(
        &mut self,
        param: &ParameterSymbol,
        args: &[CallArg],
        span: SourceSpan,
    ) -> Option<BoundArgument> {
        let mut packed_args = Vec::with_capacity(args.len());
        for arg in args {
            packed_args.push(BoundArgument {
                expr: self.bind_expr(&arg.value)?,
                by_ref: false,
                span: arg.span,
            });
        }

        let expr = BoundExpr {
            ty: TypeSymbol::Array,
            object_class: None,
            span,
            kind: BoundExprKind::Call(BoundCall {
                target: BoundCallable::Intrinsic(Intrinsic::Array),
                receiver: None,
                args: packed_args,
                ty: TypeSymbol::Array,
                result_object_class: None,
            }),
        };

        Some(BoundArgument {
            expr: self.convert_expr(expr, param.ty, span),
            by_ref: false,
            span,
        })
    }

    fn bind_default_argument(
        &mut self,
        param: &ParameterSymbol,
        span: SourceSpan,
    ) -> Option<BoundArgument> {
        if param.is_param_array {
            return self.bind_param_array_argument(param, &[], span);
        }
        let expr = if let Some(constant) = param.default_value.clone() {
            constant_value_to_bound_expr(constant, span)
        } else {
            default_value_expr_for_type(param.ty, span)
        };
        Some(BoundArgument {
            expr: self.convert_expr(expr, param.ty, span),
            by_ref: false,
            span,
        })
    }

    fn bind_argument_for_param(
        &mut self,
        param: &ParameterSymbol,
        arg: &CallArg,
        _allow_external_byref_temp: bool,
    ) -> Option<BoundArgument> {
        let expr = self.bind_expr(&arg.value)?;
        let by_ref = param.mode == ParamMode::ByRef;
        if by_ref {
            if !matches!(
                expr.kind,
                BoundExprKind::Variable(_)
                    | BoundExprKind::ArrayElement { .. }
                    | BoundExprKind::RecordField { .. }
            ) {
                let expr = self.convert_expr(expr, param.ty, arg.span);
                return Some(BoundArgument {
                    expr,
                    by_ref: false,
                    span: arg.span,
                });
            }
            if param.ty != TypeSymbol::Variant
                && param.ty != TypeSymbol::Any
                && expr.ty != TypeSymbol::Variant
                && param.ty != expr.ty
            {
                self.diagnostics.push(Diagnostic::error(
                    format!(
                        "ByRef argument `{}` must match parameter type {}",
                        param.name, param.ty
                    ),
                    arg.span,
                ));
                return None;
            }
            return Some(BoundArgument {
                expr,
                by_ref: true,
                span: arg.span,
            });
        }

        let expr = self.convert_expr(expr, param.ty, arg.span);
        Some(BoundArgument {
            expr,
            by_ref: false,
            span: arg.span,
        })
    }

    fn is_late_bound_receiver(&self, expr: &BoundExpr) -> bool {
        expr.object_class.is_none() && matches!(expr.ty, TypeSymbol::Object | TypeSymbol::Variant)
    }

    fn bind_intrinsic_call(
        &mut self,
        intrinsic: Intrinsic,
        args: &[CallArg],
        span: SourceSpan,
    ) -> Option<BoundCall> {
        if args.iter().any(|arg| arg.name.is_some()) {
            self.diagnostics.push(Diagnostic::error(
                "named arguments are not supported for intrinsics in this milestone",
                span,
            ));
        }

        let mut bound_args = Vec::new();
        for (index, arg) in args.iter().enumerate() {
            let expr = self.bind_expr(&arg.value)?;
            let is_last = index + 1 == args.len();
            let assignable = matches!(
                expr.kind,
                BoundExprKind::Variable(_)
                    | BoundExprKind::ArrayElement { .. }
                    | BoundExprKind::RecordField { .. }
            );
            let by_ref = (matches!(intrinsic, Intrinsic::Get) && is_last)
                || (matches!(intrinsic, Intrinsic::VarPtr | Intrinsic::StrPtr) && assignable);
            if by_ref && !assignable {
                self.diagnostics.push(Diagnostic::error(
                    if matches!(intrinsic, Intrinsic::Get) {
                        "Get requires an assignable target variable"
                    } else {
                        "pointer helper requires an assignable target variable"
                    },
                    arg.span,
                ));
                return None;
            }
            bound_args.push(BoundArgument {
                expr,
                by_ref: by_ref || (matches!(intrinsic, Intrinsic::Put) && is_last && assignable),
                span: arg.span,
            });
        }

        let ty = intrinsic_return_type(intrinsic, bound_args.first().map(|arg| arg.expr.ty));
        Some(BoundCall {
            target: BoundCallable::Intrinsic(intrinsic),
            receiver: None,
            args: bound_args,
            ty,
            result_object_class: None,
        })
    }

    fn bind_unary(&mut self, op: UnaryOp, expr: &Expr, span: SourceSpan) -> Option<BoundExpr> {
        let operand = self.bind_expr(expr)?;
        let is_supported = match op {
            UnaryOp::Positive | UnaryOp::Negate => {
                operand.ty.is_numeric()
                    || operand.ty == TypeSymbol::Variant
                    || operand.ty == TypeSymbol::String
                    || operand.ty == TypeSymbol::Boolean
            }
            UnaryOp::Not => {
                operand.ty.is_numeric()
                    || operand.ty == TypeSymbol::Variant
                    || operand.ty == TypeSymbol::String
                    || operand.ty == TypeSymbol::Boolean
                    || operand.ty == TypeSymbol::Object
                    || operand.ty == TypeSymbol::Array
            }
        };
        if is_supported {
            return Some(BoundExpr {
                ty: match op {
                    UnaryOp::Not if operand.ty == TypeSymbol::Boolean => TypeSymbol::Boolean,
                    UnaryOp::Not if operand.ty.is_numeric() => operand.ty,
                    UnaryOp::Positive | UnaryOp::Negate if operand.ty.is_numeric() => operand.ty,
                    _ => TypeSymbol::Variant,
                },
                object_class: operand.object_class.clone(),
                span,
                kind: BoundExprKind::Unary {
                    op,
                    expr: Box::new(operand),
                },
            });
        }

        self.diagnostics.push(Diagnostic::error(
            format!("unary operator `{op:?}` is not defined for {}", operand.ty),
            span,
        ));
        None
    }

    fn bind_binary(
        &mut self,
        left: &Expr,
        op: BinaryOp,
        right: &Expr,
        span: SourceSpan,
    ) -> Option<BoundExpr> {
        let left = self.bind_expr(left)?;
        let right = self.bind_expr(right)?;
        let has_variant_operand = left.ty == TypeSymbol::Variant || right.ty == TypeSymbol::Variant;

        let (result_type, coerced_left, coerced_right) = match op {
            BinaryOp::Concat => (
                if has_variant_operand {
                    TypeSymbol::Variant
                } else {
                    TypeSymbol::String
                },
                if has_variant_operand {
                    self.convert_expr(left, TypeSymbol::Variant, span)
                } else {
                    self.convert_expr(left, TypeSymbol::String, span)
                },
                if has_variant_operand {
                    self.convert_expr(right, TypeSymbol::Variant, span)
                } else {
                    self.convert_expr(right, TypeSymbol::String, span)
                },
            ),
            BinaryOp::Add
            | BinaryOp::Subtract
            | BinaryOp::Multiply
            | BinaryOp::Power
            | BinaryOp::Divide
            | BinaryOp::IntegerDivide
            | BinaryOp::Modulo => {
                let common = self.numeric_common_type(left.ty, right.ty, span)?;
                (
                    common,
                    self.convert_expr(left, common, span),
                    self.convert_expr(right, common, span),
                )
            }
            BinaryOp::Like => (
                if has_variant_operand {
                    TypeSymbol::Variant
                } else {
                    TypeSymbol::Boolean
                },
                if has_variant_operand {
                    self.convert_expr(left, TypeSymbol::Variant, span)
                } else {
                    self.convert_expr(left, TypeSymbol::String, span)
                },
                if has_variant_operand {
                    self.convert_expr(right, TypeSymbol::Variant, span)
                } else {
                    self.convert_expr(right, TypeSymbol::String, span)
                },
            ),
            BinaryOp::Equal
            | BinaryOp::NotEqual
            | BinaryOp::Less
            | BinaryOp::LessEqual
            | BinaryOp::Greater
            | BinaryOp::GreaterEqual
            | BinaryOp::Is => {
                let common = self.comparison_common_type(left.ty, right.ty, span)?;
                (
                    if common == TypeSymbol::Variant
                        && !matches!(op, BinaryOp::Is | BinaryOp::Like)
                    {
                        TypeSymbol::Variant
                    } else {
                        TypeSymbol::Boolean
                    },
                    self.convert_expr(left, common, span),
                    self.convert_expr(right, common, span),
                )
            }
            BinaryOp::And | BinaryOp::Or | BinaryOp::Xor => {
                if left.ty == TypeSymbol::Boolean && right.ty == TypeSymbol::Boolean {
                    (
                        TypeSymbol::Boolean,
                        self.convert_expr(left, TypeSymbol::Boolean, span),
                        self.convert_expr(right, TypeSymbol::Boolean, span),
                    )
                } else {
                    let common = self.numeric_common_type(left.ty, right.ty, span)?;
                    (
                        if common == TypeSymbol::Variant {
                            TypeSymbol::Variant
                        } else {
                            common
                        },
                        self.convert_expr(left, common, span),
                        self.convert_expr(right, common, span),
                    )
                }
            }
        };

        Some(BoundExpr {
            kind: BoundExprKind::Binary {
                left: Box::new(coerced_left),
                op,
                right: Box::new(coerced_right),
            },
            ty: result_type,
            object_class: None,
            span,
        })
    }

    fn lookup_variable(&mut self, name: &str, span: SourceSpan) -> Option<VariableSymbol> {
        self.scope.lookup(name).cloned().or_else(|| {
            if self.option_explicit {
                self.diagnostics.push(Diagnostic::error(
                    format!("undeclared identifier `{name}`"),
                    span,
                ));
                None
            } else {
                Some(self.declare_implicit_local(name.to_string()))
            }
        })
    }

    fn lookup_or_implicit_local(&mut self, name: &str, span: SourceSpan) -> Option<VariableSymbol> {
        self.lookup_variable(name, span)
    }

    fn declare_implicit_local(&mut self, name: String) -> VariableSymbol {
        let symbol = if self.current_is_static {
            VariableSymbol::StaticLocal(StaticLocalSymbol {
                name,
                ty: TypeSymbol::Variant,
                array_element_type: None,
                object_class: None,
                fixed_string_len: None,
            })
        } else {
            VariableSymbol::Local(LocalSymbol {
                name,
                ty: TypeSymbol::Variant,
                is_implicit: true,
                storage: VarStorage::Normal,
                array_element_type: None,
                object_class: None,
                fixed_string_len: None,
            })
        };
        self.scope.insert(symbol.clone());
        self.locals.push(symbol.clone());
        symbol
    }

    fn resolve_declared_type(
        &mut self,
        type_name: Option<&TypeName>,
        is_dynamic_array: bool,
        span: SourceSpan,
    ) -> (
        TypeSymbol,
        Option<TypeSymbol>,
        Option<String>,
        Option<usize>,
    ) {
        let base_name = type_name.map(|ty| ty.name.as_str());
        let (base_type, object_class) = match base_name {
            Some(name) => {
                if name.eq_ignore_ascii_case("Any") {
                    self.diagnostics.push(Diagnostic::error(
                        "`Any` is only valid in external `Declare` signatures",
                        span,
                    ));
                    (TypeSymbol::Variant, None)
                } else if let Some(ty) = TypeSymbol::from_name(name) {
                    (ty, None)
                } else if matches!(
                    normalize_name(name).as_str(),
                    "iunknown"
                        | "ienumvariant"
                        | "iaccessible"
                        | "listobject"
                        | "stdole.ipicture"
                        | "excel.ipicture"
                        | "excel.shape"
                ) {
                    (TypeSymbol::Object, Some(name.to_string()))
                } else if self.classes.contains_key(&normalize_name(name)) {
                    (TypeSymbol::Object, Some(name.to_string()))
                } else if self.com_types.contains_key(&normalize_name(name)) {
                    (TypeSymbol::Object, Some(name.to_string()))
                } else if self.user_types.contains_key(&normalize_name(name)) {
                    (TypeSymbol::UserDefined, Some(name.to_string()))
                } else if self.module_enums.contains_key(&normalize_name(name)) {
                    (TypeSymbol::Long, None)
                } else if is_builtin_enum_type(name) {
                    (TypeSymbol::Long, None)
                } else {
                    self.diagnostics
                        .push(Diagnostic::error(format!("unknown type `{name}`"), span));
                    (TypeSymbol::Variant, None)
                }
            }
            None => (TypeSymbol::Variant, None),
        };
        let fixed_string_len = type_name.and_then(|ty| ty.fixed_length);
        if fixed_string_len.is_some() && base_type != TypeSymbol::String {
            self.diagnostics.push(Diagnostic::error(
                "fixed-length strings are only valid with `String` declarations",
                span,
            ));
        }
        if is_dynamic_array {
            (TypeSymbol::Array, Some(base_type), object_class, None)
        } else {
            (base_type, None, object_class, fixed_string_len)
        }
    }

    fn convert_expr(&mut self, expr: BoundExpr, target: TypeSymbol, span: SourceSpan) -> BoundExpr {
        if expr.ty == target {
            return expr;
        }

        if target.is_assignable_from(expr.ty) {
            return BoundExpr {
                ty: target,
                object_class: if target == TypeSymbol::Object {
                    expr.object_class.clone()
                } else {
                    None
                },
                span,
                kind: BoundExprKind::Conversion {
                    expr: Box::new(expr),
                    target,
                },
            };
        }

        self.diagnostics.push(Diagnostic::error(
            format!("cannot convert {} to {}", expr.ty, target),
            span,
        ));
        expr
    }

    fn numeric_common_type(
        &mut self,
        left: TypeSymbol,
        right: TypeSymbol,
        span: SourceSpan,
    ) -> Option<TypeSymbol> {
        if left == TypeSymbol::Variant || right == TypeSymbol::Variant {
            return Some(TypeSymbol::Variant);
        }

        if let Some(common) = TypeSymbol::common_numeric(left, right) {
            return Some(common);
        }

        if left.is_scalar_coercible() && right.is_scalar_coercible() {
            return Some(TypeSymbol::Variant);
        }

        self.diagnostics.push(Diagnostic::error(
            format!("numeric operator requires numeric operands, got {left} and {right}"),
            span,
        ));
        None
    }

    fn comparison_common_type(
        &mut self,
        left: TypeSymbol,
        right: TypeSymbol,
        span: SourceSpan,
    ) -> Option<TypeSymbol> {
        if left == right {
            return Some(left);
        }

        if left == TypeSymbol::Variant || right == TypeSymbol::Variant {
            return Some(TypeSymbol::Variant);
        }

        if left == TypeSymbol::Object && right == TypeSymbol::Object {
            return Some(TypeSymbol::Object);
        }

        if let Some(common) = TypeSymbol::common_numeric(left, right) {
            return Some(common);
        }

        if left == TypeSymbol::String && right == TypeSymbol::String {
            return Some(TypeSymbol::String);
        }

        if left.is_scalar_coercible() && right.is_scalar_coercible() {
            return Some(TypeSymbol::Variant);
        }

        self.diagnostics.push(Diagnostic::error(
            format!("cannot compare values of type {left} and {right}"),
            span,
        ));
        None
    }

    fn bind_special_builtin_value(&self, name: &str, span: SourceSpan) -> Option<BoundExpr> {
        let (kind, ty) = if name.eq_ignore_ascii_case("empty") {
            (BoundExprKind::EmptyLiteral, TypeSymbol::Variant)
        } else if name.eq_ignore_ascii_case("null") {
            (BoundExprKind::NullLiteral, TypeSymbol::Variant)
        } else if name.eq_ignore_ascii_case("nothing") {
            (BoundExprKind::NothingLiteral, TypeSymbol::Object)
        } else {
            return None;
        };

        Some(BoundExpr {
            kind,
            ty,
            object_class: None,
            span,
        })
    }

    fn current_object_expr(&self, span: SourceSpan) -> Option<BoundExpr> {
        let class = self.current_class.as_ref()?;
        Some(BoundExpr {
            kind: BoundExprKind::CurrentObject {
                class_name: class.name.clone(),
            },
            ty: TypeSymbol::Object,
            object_class: Some(class.name.clone()),
            span,
        })
    }

    fn bind_implicit_class_member_expr(
        &mut self,
        name: &str,
        span: SourceSpan,
    ) -> Option<Option<BoundExpr>> {
        let Some(class) = self.current_class.as_ref() else {
            return Some(None);
        };
        let Some(member) = class
            .members
            .iter()
            .find(|proc| {
                proc.name.eq_ignore_ascii_case(name)
                    && matches!(
                        proc.kind,
                        ProcedureKind::Function | ProcedureKind::PropertyGet
                    )
                    && proc
                        .params
                        .iter()
                        .all(|p| p.is_optional || p.is_param_array)
            })
            .cloned()
        else {
            return Some(None);
        };
        let receiver = self.current_object_expr(span)?;
        let call = self.bind_method_call(receiver, member, &[], span)?;
        let ty = call.ty;
        let object_class = if ty == TypeSymbol::Object {
            call.result_object_class()
        } else {
            None
        };
        Some(Some(BoundExpr {
            kind: BoundExprKind::Call(call),
            ty,
            object_class,
            span,
        }))
    }

    fn bind_implicit_class_member_call(
        &mut self,
        name: &str,
        args: &[CallArg],
        span: SourceSpan,
    ) -> Option<Option<BoundCall>> {
        let Some(class) = self.current_class.as_ref() else {
            return Some(None);
        };
        let Some(member) = class
            .members
            .iter()
            .find(|proc| {
                proc.name.eq_ignore_ascii_case(name)
                    && matches!(
                        proc.kind,
                        ProcedureKind::Sub | ProcedureKind::Function | ProcedureKind::PropertyGet
                    )
            })
            .cloned()
        else {
            return Some(None);
        };
        let receiver = self.current_object_expr(span)?;
        Some(Some(self.bind_method_call(receiver, member, args, span)?))
    }

    fn bind_implicit_class_property_assignment(
        &mut self,
        name: &str,
        value: &Expr,
        span: SourceSpan,
        set_semantics: bool,
    ) -> Option<Option<BoundStmt>> {
        if self.scope.lookup(name).is_some() {
            return Some(None);
        }
        let Some(class) = self.current_class.as_ref() else {
            return Some(None);
        };
        let desired_kind = if set_semantics {
            ProcedureKind::PropertySet
        } else {
            ProcedureKind::PropertyLet
        };
        let Some(member) = class
            .members
            .iter()
            .find(|proc| proc.name.eq_ignore_ascii_case(name) && proc.kind == desired_kind)
            .cloned()
        else {
            return Some(None);
        };
        let receiver = self.current_object_expr(span)?;
        let value_expr = self.bind_expr(value)?;
        let bound_value = if set_semantics {
            self.convert_expr(value_expr, TypeSymbol::Object, span)
        } else {
            let target_ty = member
                .params
                .last()
                .map(|param| param.ty)
                .unwrap_or(TypeSymbol::Variant);
            self.convert_expr(value_expr, target_ty, span)
        };
        Some(Some(BoundStmt::Call {
            call: BoundCall {
                target: BoundCallable::Method(member.clone()),
                receiver: Some(Box::new(receiver)),
                args: vec![BoundArgument {
                    expr: bound_value,
                    by_ref: false,
                    span,
                }],
                ty: member.return_type,
                result_object_class: None,
            },
            span,
        }))
    }

    fn bind_vba_qualified_member(&mut self, member: &str, span: SourceSpan) -> Option<BoundExpr> {
        if let Some(expr) = self.bind_special_builtin_value(member, span) {
            return Some(expr);
        }
        if let Some(constant) = self.builtin_consts.get(&normalize_name(member)).cloned() {
            return Some(bound_expr_from_constant(&constant, span));
        }
        if let Some(intrinsic) = intrinsic_from_name(member) {
            let call = self.bind_intrinsic_call(intrinsic, &[], span)?;
            let ty = call.ty;
            return Some(BoundExpr {
                kind: BoundExprKind::Call(call),
                ty,
                object_class: None,
                span,
            });
        }
        self.diagnostics.push(Diagnostic::error(
            format!("unknown member `{member}` on `VBA`"),
            span,
        ));
        None
    }

    fn bind_vba_qualified_call(
        &mut self,
        member: &str,
        args: &[CallArg],
        span: SourceSpan,
    ) -> Option<BoundCall> {
        if let Some(intrinsic) = intrinsic_from_name(member) {
            return self.bind_intrinsic_call(intrinsic, args, span);
        }
        self.diagnostics.push(Diagnostic::error(
            format!("unknown callable member `{member}` on `VBA`"),
            span,
        ));
        None
    }

    fn bind_vba_namespace_call(
        &mut self,
        namespace: &str,
        member: &str,
        args: &[CallArg],
        span: SourceSpan,
    ) -> Option<BoundCall> {
        match normalize_name(namespace).as_str() {
            "math" | "conversion" | "datetime" => self.bind_vba_qualified_call(member, args, span),
            _ => {
                self.diagnostics.push(Diagnostic::error(
                    format!("unknown member `{namespace}` on `VBA`"),
                    span,
                ));
                None
            }
        }
    }
}

impl BoundCall {
    fn result_object_class(&self) -> Option<String> {
        self.result_object_class
            .clone()
            .or_else(|| match &self.target {
                BoundCallable::Method(proc) | BoundCallable::Procedure(proc) => {
                    proc.owner_class.clone()
                }
                BoundCallable::Intrinsic(_) | BoundCallable::LateBound(_) => None,
            })
    }
}

impl Binder<'_> {
    fn eval_constant_expr(&mut self, expr: &Expr) -> Option<ConstantValueSymbol> {
        match expr {
            Expr::Identifier { name, span } => self
                .module_consts
                .get(&normalize_name(name))
                .or_else(|| self.builtin_consts.get(&normalize_name(name)))
                .map(|symbol| symbol.value.clone())
                .or_else(|| {
                    self.diagnostics.push(Diagnostic::error(
                        format!("unknown constant `{name}`"),
                        *span,
                    ));
                    None
                }),
            Expr::IntegerLiteral { value, .. } => Some(ConstantValueSymbol::Integer(*value)),
            Expr::FloatLiteral { value, .. } => Some(ConstantValueSymbol::Double(value.clone())),
            Expr::StringLiteral { value, .. } => Some(ConstantValueSymbol::String(value.clone())),
            Expr::BooleanLiteral { value, .. } => Some(ConstantValueSymbol::Boolean(*value)),
            Expr::MemberAccess { target, member, span } => {
                if let Expr::Identifier { name, .. } = target.as_ref() {
                    let qualified = format!("{name}.{member}");
                    self.module_consts
                        .get(&normalize_name(&qualified))
                        .or_else(|| self.builtin_consts.get(&normalize_name(member)))
                        .map(|symbol| symbol.value.clone())
                        .or_else(|| {
                            self.diagnostics.push(Diagnostic::error(
                                format!("unknown constant `{qualified}`"),
                                *span,
                            ));
                            None
                        })
                } else {
                    self.diagnostics.push(Diagnostic::error(
                        "unsupported constant expression",
                        expr.span(),
                    ));
                    None
                }
            }
            Expr::Unary { op, expr, span } => {
                let value = self.eval_constant_expr(expr)?;
                match (op, value) {
                    (UnaryOp::Positive, ConstantValueSymbol::Integer(value)) => {
                        Some(ConstantValueSymbol::Integer(value))
                    }
                    (UnaryOp::Positive, ConstantValueSymbol::Double(value)) => {
                        Some(ConstantValueSymbol::Double(value))
                    }
                    (UnaryOp::Negate, ConstantValueSymbol::Integer(value)) => {
                        Some(ConstantValueSymbol::Integer(-value))
                    }
                    (UnaryOp::Negate, ConstantValueSymbol::Double(value)) => Some(
                        ConstantValueSymbol::Double(format!("-{}", value.trim_start_matches('-'))),
                    ),
                    _ => {
                        self.diagnostics
                            .push(Diagnostic::error("unsupported constant expression", *span));
                        None
                    }
                }
            }
            Expr::Binary {
                left,
                op,
                right,
                span,
            } => {
                let left = self.eval_constant_expr(left)?;
                let right = self.eval_constant_expr(right)?;
                eval_constant_binary(left, *op, right, *span, &mut self.diagnostics)
            }
            _ => {
                self.diagnostics.push(Diagnostic::error(
                    "unsupported constant expression",
                    expr.span(),
                ));
                None
            }
        }
    }
}

fn intrinsic_from_name(name: &str) -> Option<Intrinsic> {
    match normalize_name(name).as_str() {
        "abs" => Some(Intrinsic::Abs),
        "array" => Some(Intrinsic::Array),
        "asc" => Some(Intrinsic::Asc),
        "ascb" => Some(Intrinsic::AscB),
        "ascw" => Some(Intrinsic::AscW),
        "atn" => Some(Intrinsic::Atn),
        "cbool" => Some(Intrinsic::CBool),
        "cbyte" => Some(Intrinsic::CByte),
        "ccur" => Some(Intrinsic::CCur),
        "cdate" => Some(Intrinsic::CDate),
        "cdec" => Some(Intrinsic::CDec),
        "cdbl" => Some(Intrinsic::CDbl),
        "chr" | "chr$" => Some(Intrinsic::Chr),
        "chrb" | "chrb$" => Some(Intrinsic::ChrB),
        "chrw" | "chrw$" => Some(Intrinsic::ChrW),
        "choose" => Some(Intrinsic::Choose),
        "cint" => Some(Intrinsic::CInt),
        "clng" => Some(Intrinsic::CLng),
        "close" => Some(Intrinsic::Close),
        "kill" => Some(Intrinsic::Kill),
        "command" => Some(Intrinsic::Command),
        "cos" => Some(Intrinsic::Cos),
        "createobject" => Some(Intrinsic::CreateObject),
        "csng" => Some(Intrinsic::CSng),
        "cverr" => Some(Intrinsic::CVErr),
        "date" => Some(Intrinsic::Date),
        "dateadd" => Some(Intrinsic::DateAdd),
        "datediff" => Some(Intrinsic::DateDiff),
        "datepart" => Some(Intrinsic::DatePart),
        "dateserial" => Some(Intrinsic::DateSerial),
        "datevalue" => Some(Intrinsic::DateValue),
        "day" => Some(Intrinsic::Day),
        "ddb" => Some(Intrinsic::DDB),
        "dir" | "dir$" => Some(Intrinsic::Dir),
        "doevents" => Some(Intrinsic::DoEvents),
        "environ" => Some(Intrinsic::Environ),
        "eof" => Some(Intrinsic::EOF),
        "len" => Some(Intrinsic::Len),
        "lenb" => Some(Intrinsic::LenB),
        "fileattr" => Some(Intrinsic::FileAttr),
        "filedatetime" => Some(Intrinsic::FileDateTime),
        "filelen" => Some(Intrinsic::FileLen),
        "format" | "format$" => Some(Intrinsic::Format),
        "formatcurrency" => Some(Intrinsic::FormatCurrency),
        "formatdatetime" => Some(Intrinsic::FormatDateTime),
        "formatnumber" => Some(Intrinsic::FormatNumber),
        "formatpercent" => Some(Intrinsic::FormatPercent),
        "freefile" => Some(Intrinsic::FreeFile),
        "fv" => Some(Intrinsic::FV),
        "get" => Some(Intrinsic::Get),
        "getattr" => Some(Intrinsic::GetAttr),
        "getobject" => Some(Intrinsic::GetObject),
        "hour" => Some(Intrinsic::Hour),
        "iif" => Some(Intrinsic::IIf),
        "input" => Some(Intrinsic::Input),
        "inputb" => Some(Intrinsic::InputB),
        "inputbox" => Some(Intrinsic::InputBox),
        "ipmt" => Some(Intrinsic::IPmt),
        "irr" => Some(Intrinsic::IRR),
        "isarray" => Some(Intrinsic::IsArray),
        "isdate" => Some(Intrinsic::IsDate),
        "isempty" => Some(Intrinsic::IsEmpty),
        "iserror" => Some(Intrinsic::IsError),
        "ismissing" => Some(Intrinsic::IsMissing),
        "isnull" => Some(Intrinsic::IsNull),
        "isnumeric" => Some(Intrinsic::IsNumeric),
        "isobject" => Some(Intrinsic::IsObject),
        "lineinput" => Some(Intrinsic::LineInput),
        "left" | "left$" => Some(Intrinsic::Left),
        "leftb" | "leftb$" => Some(Intrinsic::LeftB),
        "lcase" | "lcase$" => Some(Intrinsic::LCase),
        "ltrim" | "ltrim$" => Some(Intrinsic::LTrim),
        "space" | "space$" => Some(Intrinsic::Space),
        "string" | "string$" => Some(Intrinsic::StringFn),
        "str" | "str$" => Some(Intrinsic::Str),
        "strcomp" => Some(Intrinsic::StrComp),
        "strconv" => Some(Intrinsic::StrConv),
        "strreverse" => Some(Intrinsic::StrReverse),
        "split" => Some(Intrinsic::Split),
        "join" => Some(Intrinsic::Join),
        "replace" => Some(Intrinsic::Replace),
        "instr" => Some(Intrinsic::InStr),
        "instrb" => Some(Intrinsic::InStrB),
        "instrrev" => Some(Intrinsic::InStrRev),
        "hex" | "hex$" => Some(Intrinsic::Hex),
        "oct" | "oct$" => Some(Intrinsic::Oct),
        "loc" => Some(Intrinsic::Loc),
        "lof" => Some(Intrinsic::LOF),
        "minute" => Some(Intrinsic::Minute),
        "mirr" => Some(Intrinsic::MIRR),
        "right" | "right$" => Some(Intrinsic::Right),
        "rightb" | "rightb$" => Some(Intrinsic::RightB),
        "rtrim" | "rtrim$" => Some(Intrinsic::RTrim),
        "mid$" | "mid" => Some(Intrinsic::Mid),
        "midb" | "midb$" => Some(Intrinsic::MidB),
        "month" => Some(Intrinsic::Month),
        "monthname" => Some(Intrinsic::MonthName),
        "msgbox" => Some(Intrinsic::MsgBox),
        "now" => Some(Intrinsic::Now),
        "nper" => Some(Intrinsic::NPer),
        "npv" => Some(Intrinsic::NPV),
        "open" => Some(Intrinsic::Open),
        "pmt" => Some(Intrinsic::Pmt),
        "ppmt" => Some(Intrinsic::PPmt),
        "print" => Some(Intrinsic::Print),
        "put" => Some(Intrinsic::Put),
        "pv" => Some(Intrinsic::PV),
        "qbcolor" => Some(Intrinsic::QBColor),
        "rate" => Some(Intrinsic::Rate),
        "reset" => Some(Intrinsic::Reset),
        "rgb" => Some(Intrinsic::RGB),
        "trim" | "trim$" => Some(Intrinsic::Trim),
        "ucase" | "ucase$" => Some(Intrinsic::UCase),
        "cstr" => Some(Intrinsic::CStr),
        "cvar" => Some(Intrinsic::CVar),
        "exp" => Some(Intrinsic::Exp),
        "filter" => Some(Intrinsic::Filter),
        "fix" => Some(Intrinsic::Fix),
        "int" => Some(Intrinsic::Int),
        "lbound" => Some(Intrinsic::LBound),
        "log" => Some(Intrinsic::Log),
        "rnd" => Some(Intrinsic::Rnd),
        "second" => Some(Intrinsic::Second),
        "seek" => Some(Intrinsic::Seek),
        "setattr" => Some(Intrinsic::SetAttr),
        "shell" => Some(Intrinsic::Shell),
        "sgn" => Some(Intrinsic::Sgn),
        "sin" => Some(Intrinsic::Sin),
        "sln" => Some(Intrinsic::SLN),
        "sqr" => Some(Intrinsic::Sqr),
        "switch" => Some(Intrinsic::Switch),
        "syd" => Some(Intrinsic::SYD),
        "tan" => Some(Intrinsic::Tan),
        "time" => Some(Intrinsic::Time),
        "timer" => Some(Intrinsic::Timer),
        "timeserial" => Some(Intrinsic::TimeSerial),
        "timevalue" => Some(Intrinsic::TimeValue),
        "varptr" => Some(Intrinsic::VarPtr),
        "strptr" => Some(Intrinsic::StrPtr),
        "objptr" => Some(Intrinsic::ObjPtr),
        "typename" => Some(Intrinsic::TypeName),
        "ubound" => Some(Intrinsic::UBound),
        "val" => Some(Intrinsic::Val),
        "vartype" => Some(Intrinsic::VarType),
        "weekday" => Some(Intrinsic::Weekday),
        "weekdayname" => Some(Intrinsic::WeekdayName),
        "write" => Some(Intrinsic::Write),
        "year" => Some(Intrinsic::Year),
        _ => None,
    }
}

fn builtin_collection_class_symbol() -> ClassSymbol {
    ClassSymbol {
        name: "Collection".to_string(),
        implements: vec![],
        events: vec![],
        fields: vec![],
        members: vec![],
    }
}

fn empty_bound_expr(span: SourceSpan) -> BoundExpr {
    BoundExpr {
        kind: BoundExprKind::EmptyLiteral,
        ty: TypeSymbol::Variant,
        object_class: None,
        span,
    }
}

fn is_builtin_enum_type(name: &str) -> bool {
    matches!(
        normalize_name(name).as_str(),
        "vbcomparemethod"
            | "vbcalltype"
            | "vbdatetimedformat"
            | "vbdayofweek"
            | "vbfirstweekofyear"
            | "vbfileatribute"
            | "vbmsgboxresult"
            | "vbmsgboxstyle"
            | "vbvartype"
            | "vbcalendar"
            | "vbstrconv"
            | "vbtristate"
            | "vbappwinestyle"
            | "xlpictureappearance"
            | "xlcopypictureformat"
    )
}

fn default_value_expr_for_type(ty: TypeSymbol, span: SourceSpan) -> BoundExpr {
    match ty {
        TypeSymbol::String => BoundExpr {
            kind: BoundExprKind::StringLiteral(String::new()),
            ty: TypeSymbol::String,
            object_class: None,
            span,
        },
        TypeSymbol::Boolean => BoundExpr {
            kind: BoundExprKind::BooleanLiteral(false),
            ty: TypeSymbol::Boolean,
            object_class: None,
            span,
        },
        TypeSymbol::Double | TypeSymbol::Single | TypeSymbol::Currency | TypeSymbol::Decimal => {
            BoundExpr {
                kind: BoundExprKind::DoubleLiteral(0.0),
                ty,
                object_class: None,
                span,
            }
        }
        _ => BoundExpr {
            kind: BoundExprKind::IntegerLiteral(0),
            ty: TypeSymbol::Long,
            object_class: None,
            span,
        },
    }
}

fn constant_value_to_bound_expr(value: ConstantValueSymbol, span: SourceSpan) -> BoundExpr {
    match value {
        ConstantValueSymbol::Integer(value) => BoundExpr {
            kind: BoundExprKind::IntegerLiteral(value),
            ty: TypeSymbol::Integer,
            object_class: None,
            span,
        },
        ConstantValueSymbol::Double(value) => BoundExpr {
            kind: BoundExprKind::DoubleLiteral(value.parse::<f64>().unwrap_or(0.0)),
            ty: TypeSymbol::Double,
            object_class: None,
            span,
        },
        ConstantValueSymbol::String(value) => BoundExpr {
            kind: BoundExprKind::StringLiteral(value),
            ty: TypeSymbol::String,
            object_class: None,
            span,
        },
        ConstantValueSymbol::Boolean(value) => BoundExpr {
            kind: BoundExprKind::BooleanLiteral(value),
            ty: TypeSymbol::Boolean,
            object_class: None,
            span,
        },
        ConstantValueSymbol::Empty => BoundExpr {
            kind: BoundExprKind::EmptyLiteral,
            ty: TypeSymbol::Variant,
            object_class: None,
            span,
        },
        ConstantValueSymbol::Null => BoundExpr {
            kind: BoundExprKind::NullLiteral,
            ty: TypeSymbol::Variant,
            object_class: None,
            span,
        },
        ConstantValueSymbol::Nothing => BoundExpr {
            kind: BoundExprKind::NothingLiteral,
            ty: TypeSymbol::Object,
            object_class: None,
            span,
        },
    }
}

fn bound_expr_from_constant(symbol: &ConstantSymbol, span: SourceSpan) -> BoundExpr {
    let expr = constant_value_to_bound_expr(symbol.value.clone(), span);

    if expr.ty == symbol.ty {
        expr
    } else {
        BoundExpr {
            kind: BoundExprKind::Conversion {
                expr: Box::new(expr),
                target: symbol.ty,
            },
            ty: symbol.ty,
            object_class: None,
            span,
        }
    }
}

fn type_symbol_for_constant_value(value: &ConstantValueSymbol) -> TypeSymbol {
    match value {
        ConstantValueSymbol::Integer(_) => TypeSymbol::Integer,
        ConstantValueSymbol::Double(_) => TypeSymbol::Double,
        ConstantValueSymbol::String(_) => TypeSymbol::String,
        ConstantValueSymbol::Boolean(_) => TypeSymbol::Boolean,
        ConstantValueSymbol::Empty | ConstantValueSymbol::Null => TypeSymbol::Variant,
        ConstantValueSymbol::Nothing => TypeSymbol::Object,
    }
}

fn coerce_constant_value(
    value: ConstantValueSymbol,
    target: TypeSymbol,
    span: SourceSpan,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<ConstantValueSymbol> {
    match (value, target) {
        (value, TypeSymbol::Variant) => Some(value),
        (ConstantValueSymbol::Integer(value), TypeSymbol::Integer | TypeSymbol::Long) => {
            Some(ConstantValueSymbol::Integer(value))
        }
        (ConstantValueSymbol::Double(value), TypeSymbol::Double) => {
            Some(ConstantValueSymbol::Double(value))
        }
        (ConstantValueSymbol::String(value), TypeSymbol::String) => {
            Some(ConstantValueSymbol::String(value))
        }
        (ConstantValueSymbol::Boolean(value), TypeSymbol::Boolean) => {
            Some(ConstantValueSymbol::Boolean(value))
        }
        (ConstantValueSymbol::Empty, TypeSymbol::Object) => {
            Some(ConstantValueSymbol::Empty)
        }
        (ConstantValueSymbol::Null, TypeSymbol::Object) => Some(ConstantValueSymbol::Null),
        (ConstantValueSymbol::Nothing, TypeSymbol::Object) => {
            Some(ConstantValueSymbol::Nothing)
        }
        (value, inferred) if type_symbol_for_constant_value(&value) == inferred => Some(value),
        _ => {
            diagnostics.push(Diagnostic::error(
                format!("constant value is not assignable to {target}"),
                span,
            ));
            None
        }
    }
}

fn eval_constant_binary(
    left: ConstantValueSymbol,
    op: BinaryOp,
    right: ConstantValueSymbol,
    span: SourceSpan,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<ConstantValueSymbol> {
    match op {
        BinaryOp::Is => {
            diagnostics.push(Diagnostic::error(
                "`Is` is not supported in constant expressions",
                span,
            ));
            None
        }
        BinaryOp::Like => {
            diagnostics.push(Diagnostic::error(
                "`Like` is not supported in constant expressions",
                span,
            ));
            None
        }
        BinaryOp::Concat => Some(ConstantValueSymbol::String(format!(
            "{}{}",
            constant_value_to_string(&left),
            constant_value_to_string(&right)
        ))),
        BinaryOp::Add
        | BinaryOp::Subtract
        | BinaryOp::Multiply
        | BinaryOp::Power
        | BinaryOp::Divide
        | BinaryOp::IntegerDivide
        | BinaryOp::Modulo => {
            let (left, right) = match (left, right) {
                (ConstantValueSymbol::Integer(left), ConstantValueSymbol::Integer(right)) => {
                    (left, right)
                }
                _ => {
                    diagnostics.push(Diagnostic::error(
                        "arithmetic constant expressions require integer operands",
                        span,
                    ));
                    return None;
                }
            };

            let value = match op {
                BinaryOp::Add => left.saturating_add(right),
                BinaryOp::Subtract => left.saturating_sub(right),
                BinaryOp::Multiply => left.saturating_mul(right),
                BinaryOp::Power => left.saturating_pow(right.max(0) as u32),
                BinaryOp::Divide | BinaryOp::IntegerDivide | BinaryOp::Modulo => {
                    if right == 0 {
                        diagnostics.push(Diagnostic::error(
                            "division by zero in constant expression",
                            span,
                        ));
                        return None;
                    }
                    if op == BinaryOp::Modulo {
                        left % right
                    } else {
                        left / right
                    }
                }
                _ => unreachable!(),
            };
            Some(ConstantValueSymbol::Integer(value))
        }
        BinaryOp::Equal
        | BinaryOp::NotEqual
        | BinaryOp::Less
        | BinaryOp::LessEqual
        | BinaryOp::Greater
        | BinaryOp::GreaterEqual => {
            let result = match (&left, &right) {
                (ConstantValueSymbol::Integer(left), ConstantValueSymbol::Integer(right)) => {
                    compare_ord(*left, *right, op)
                }
                (ConstantValueSymbol::String(left), ConstantValueSymbol::String(right)) => {
                    compare_ord(left, right, op)
                }
                (ConstantValueSymbol::Boolean(left), ConstantValueSymbol::Boolean(right)) => {
                    compare_ord(*left, *right, op)
                }
                _ => {
                    diagnostics.push(Diagnostic::error(
                        "comparison constant expressions require matching operand types",
                        span,
                    ));
                    return None;
                }
            };
            Some(ConstantValueSymbol::Boolean(result))
        }
        BinaryOp::And | BinaryOp::Or | BinaryOp::Xor => match (&left, &right) {
            (ConstantValueSymbol::Boolean(left), ConstantValueSymbol::Boolean(right)) => {
                let result = match op {
                    BinaryOp::And => *left && *right,
                    BinaryOp::Or => *left || *right,
                    BinaryOp::Xor => *left ^ *right,
                    _ => unreachable!(),
                };
                Some(ConstantValueSymbol::Boolean(result))
            }
            (ConstantValueSymbol::Integer(left), ConstantValueSymbol::Integer(right)) => {
                let result = match op {
                    BinaryOp::And => *left & *right,
                    BinaryOp::Or => *left | *right,
                    BinaryOp::Xor => *left ^ *right,
                    _ => unreachable!(),
                };
                Some(ConstantValueSymbol::Integer(result))
            }
            _ => {
                diagnostics.push(Diagnostic::error(
                    "logical constant expressions require matching boolean or integer operands",
                    span,
                ));
                None
            }
        },
    }
}

fn constant_value_to_string(value: &ConstantValueSymbol) -> String {
    match value {
        ConstantValueSymbol::Integer(value) => value.to_string(),
        ConstantValueSymbol::Double(value) => value.clone(),
        ConstantValueSymbol::String(value) => value.clone(),
        ConstantValueSymbol::Boolean(value) => value.to_string(),
        ConstantValueSymbol::Empty => "Empty".to_string(),
        ConstantValueSymbol::Null => "Null".to_string(),
        ConstantValueSymbol::Nothing => "Nothing".to_string(),
    }
}

fn compare_ord<T: PartialOrd + PartialEq>(left: T, right: T, op: BinaryOp) -> bool {
    match op {
        BinaryOp::Equal => left == right,
        BinaryOp::NotEqual => left != right,
        BinaryOp::Less => left < right,
        BinaryOp::LessEqual => left <= right,
        BinaryOp::Greater => left > right,
        BinaryOp::GreaterEqual => left >= right,
        _ => unreachable!(),
    }
}

fn format_assert_expr(expr: &Expr) -> String {
    match expr {
        Expr::Identifier { name, .. } => name.clone(),
        Expr::IntegerLiteral { value, .. } => value.to_string(),
        Expr::FloatLiteral { value, .. } => value.clone(),
        Expr::StringLiteral { value, .. } => format!("{value:?}"),
        Expr::BooleanLiteral { value, .. } => {
            if *value {
                "True".to_string()
            } else {
                "False".to_string()
            }
        }
        Expr::NewObject { class_name, .. } => format!("New {class_name}"),
        Expr::AddressOf { procedure_name, .. } => format!("AddressOf {procedure_name}"),
        Expr::TypeOfIs {
            expr, type_name, ..
        } => format!("TypeOf {} Is {type_name}", format_assert_expr(expr)),
        Expr::MemberAccess { target, member, .. } => {
            format!("{}.{}", format_assert_expr(target), member)
        }
        Expr::Invocation { target, args, .. } => {
            let args = args
                .iter()
                .map(|arg| match &arg.name {
                    Some(name) => format!("{name}:={}", format_assert_expr(&arg.value)),
                    None => format_assert_expr(&arg.value),
                })
                .collect::<Vec<_>>()
                .join(", ");
            format!("{}({args})", format_assert_expr(target))
        }
        Expr::Unary { op, expr, .. } => match op {
            UnaryOp::Negate => format!("-{}", format_assert_expr(expr)),
            UnaryOp::Positive => format!("+{}", format_assert_expr(expr)),
            UnaryOp::Not => format!("Not {}", format_assert_expr(expr)),
        },
        Expr::Binary {
            left, op, right, ..
        } => format!(
            "{} {} {}",
            format_assert_expr(left),
            format_assert_binary_op(*op),
            format_assert_expr(right)
        ),
    }
}

fn format_assert_binary_op(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::Is => "Is",
        BinaryOp::Concat => "&",
        BinaryOp::Add => "+",
        BinaryOp::Subtract => "-",
        BinaryOp::Multiply => "*",
        BinaryOp::Power => "^",
        BinaryOp::Divide => "/",
        BinaryOp::IntegerDivide => "\\",
        BinaryOp::Modulo => "Mod",
        BinaryOp::And => "And",
        BinaryOp::Or => "Or",
        BinaryOp::Xor => "Xor",
        BinaryOp::Equal => "=",
        BinaryOp::NotEqual => "<>",
        BinaryOp::Like => "Like",
        BinaryOp::Less => "<",
        BinaryOp::LessEqual => "<=",
        BinaryOp::Greater => ">",
        BinaryOp::GreaterEqual => ">=",
    }
}

fn builtin_span() -> SourceSpan {
    SourceSpan {
        start: crate::frontend::source_text::SourceLocation {
            offset: 0,
            line: 1,
            column: 1,
        },
        end: crate::frontend::source_text::SourceLocation {
            offset: 0,
            line: 1,
            column: 1,
        },
    }
}

fn procedure_signatures_match(left: &ProcedureSymbol, right: &ProcedureSymbol) -> bool {
    left.kind == right.kind
        && left.return_type == right.return_type
        && left.params.len() == right.params.len()
        && left.params.iter().zip(&right.params).all(|(left, right)| {
            left.ty == right.ty
                && left.mode == right.mode
                && left.array_element_type == right.array_element_type
                && left.object_class == right.object_class
        })
}

#[cfg(test)]
mod tests {
    use crate::frontend::ast::{BinaryOp, ParamMode, ProcedureKind};
    use crate::semantic::bound::{BoundCallable, BoundExprKind, BoundStmt};
    use crate::semantic::symbols::Intrinsic;
    use crate::semantic::types::TypeSymbol;
    use crate::{bind_module, parse_module};

    #[test]
    fn binds_error_handling_and_labels() {
        let parsed = parse_module(
            "Function Main() As Long\nOn Error GoTo handler\nMain = 1\nhandler:\nResume Next\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        let proc = &bound.module.procedures[0];
        assert!(matches!(proc.body[0], BoundStmt::OnErrorGotoLabel { .. }));
        assert!(matches!(proc.body[2], BoundStmt::Label { .. }));
        assert!(matches!(proc.body[3], BoundStmt::ResumeNext { .. }));
    }

    #[test]
    fn binds_resume_forms() {
        let parsed = parse_module(
            "Function Main() As Long\nOn Error GoTo handler\nResume\nhandler:\nResume retry\nretry:\nResume Next\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        let proc = &bound.module.procedures[0];
        assert!(matches!(proc.body[1], BoundStmt::Resume { .. }));
        assert!(matches!(proc.body[3], BoundStmt::ResumeLabel { .. }));
        assert!(matches!(proc.body[5], BoundStmt::ResumeNext { .. }));
    }

    #[test]
    fn binds_class_property_and_new_object() {
        let parsed = parse_module(
            "Class Counter\nDim currentValue As Integer\nProperty Get Value() As Integer\nValue = currentValue\nEnd Property\nProperty Let Value(ByVal nextValue As Integer)\ncurrentValue = nextValue\nEnd Property\nEnd Class\nFunction Main() As Long\nDim c As Counter\nSet c = New Counter\nc.Value = 3\nMain = c.Value\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert!(
            bound
                .module
                .classes
                .iter()
                .any(|class| class.name.eq_ignore_ascii_case("Counter"))
        );
        let main = bound
            .module
            .procedures
            .iter()
            .find(|proc| proc.symbol.name == "Main")
            .unwrap();
        assert!(matches!(main.body[1], BoundStmt::SetAssignment { .. }));
        assert!(matches!(main.body[2], BoundStmt::Call { .. }));
        let BoundStmt::Assignment { value, .. } = &main.body[3] else {
            panic!("expected assignment");
        };
        let call = match &value.kind {
            BoundExprKind::Call(call) => call,
            BoundExprKind::Conversion { expr, .. } => {
                let BoundExprKind::Call(call) = &expr.kind else {
                    panic!("expected property get call inside conversion");
                };
                call
            }
            _ => panic!("expected property get call"),
        };
        assert!(matches!(call.target, BoundCallable::Method(_)));
    }

    #[test]
    fn binds_intrinsic_and_call_expression() {
        let parsed = parse_module(
            "Function Main() As Long\nDim text As String\ntext = CStr(1)\nMain = Len(text)\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);

        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        let procedure = &bound.module.procedures[0];
        let BoundStmt::Assignment { value, .. } = &procedure.body[1] else {
            panic!("expected assignment");
        };
        let BoundExprKind::Call(call) = &value.kind else {
            panic!("expected intrinsic call expr");
        };
        assert!(matches!(
            call.target,
            BoundCallable::Intrinsic(Intrinsic::CStr)
        ));

        let BoundStmt::Assignment { value, .. } = &procedure.body[2] else {
            panic!("expected second assignment");
        };
        let BoundExprKind::Call(call) = &value.kind else {
            panic!("expected len call");
        };
        assert!(matches!(
            call.target,
            BoundCallable::Intrinsic(Intrinsic::Len)
        ));
        assert_eq!(value.ty, TypeSymbol::Long);
    }

    #[test]
    fn binds_zero_arg_intrinsic_without_parentheses() {
        let parsed = parse_module(
            "Option Explicit\nFunction Main() As Long\nMain = FreeFile\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);

        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        let procedure = &bound.module.procedures[0];
        let BoundStmt::Assignment { value, .. } = &procedure.body[0] else {
            panic!("expected assignment");
        };
        let BoundExprKind::Call(call) = &value.kind else {
            panic!("expected intrinsic call");
        };
        assert!(matches!(
            call.target,
            BoundCallable::Intrinsic(Intrinsic::FreeFile)
        ));
        assert_eq!(value.ty, TypeSymbol::Long);
    }

    #[test]
    fn still_binds_binary_conditions() {
        let parsed = parse_module(
            "Option Explicit\nSub Main()\nDim count As Integer\nIf count + 1 > 2 Then\ncount = count + 1\nEnd If\nEnd Sub\n",
        );
        let bound = bind_module(&parsed.module);

        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        let procedure = &bound.module.procedures[0];
        let BoundStmt::If { condition, .. } = &procedure.body[1] else {
            panic!("expected if");
        };
        assert_eq!(condition.ty, TypeSymbol::Boolean);
        let BoundExprKind::Binary { op, .. } = &condition.kind else {
            panic!("expected binary comparison");
        };
        assert_eq!(*op, BinaryOp::Greater);
    }

    #[test]
    fn binds_redim_declared_local_array_and_whole_array_result() {
        let parsed = parse_module(
            "Function Main() As Variant()\nReDim values(0 To 2) As Variant\nMain = values()\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);

        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        let procedure = &bound.module.procedures[0];
        assert!(matches!(procedure.body[0], BoundStmt::ReDim { .. }));
        let BoundStmt::Assignment { value, .. } = &procedure.body[1] else {
            panic!("expected assignment");
        };
        let symbol = match &value.kind {
            BoundExprKind::Variable(symbol) => symbol,
            BoundExprKind::Conversion { expr, .. } => {
                let BoundExprKind::Variable(symbol) = &expr.kind else {
                    panic!("expected whole-array variable inside conversion");
                };
                symbol
            }
            _ => panic!("expected whole-array variable result"),
        };
        assert!(symbol.is_array());
    }

    #[test]
    fn binds_concat_as_string_expression() {
        let parsed =
            parse_module("Function Main() As String\nMain = \"a\" & CStr(2)\nEnd Function\n");
        let bound = bind_module(&parsed.module);

        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        let procedure = &bound.module.procedures[0];
        let BoundStmt::Assignment { value, .. } = &procedure.body[0] else {
            panic!("expected assignment");
        };
        let BoundExprKind::Binary { op, left, right } = &value.kind else {
            panic!("expected binary expression");
        };
        assert_eq!(*op, BinaryOp::Concat);
        assert_eq!(value.ty, TypeSymbol::String);
        assert_eq!(left.ty, TypeSymbol::String);
        assert_eq!(right.ty, TypeSymbol::String);
    }

    #[test]
    fn procedure_symbol_keeps_parameter_modes() {
        let parsed = parse_module(
            "Sub Main(ByRef value As Integer, Optional ByVal amount As Integer = 1)\nEnd Sub\n",
        );
        let bound = bind_module(&parsed.module);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert_eq!(
            bound.module.procedures[0].symbol.params[0].mode,
            ParamMode::ByRef
        );
    }

    #[test]
    fn class_member_symbol_has_owner() {
        let parsed = parse_module(
            "Class Counter\nSub Increment()\nEnd Sub\nEnd Class\nSub Main()\nEnd Sub\n",
        );
        let bound = bind_module(&parsed.module);
        let member = bound
            .module
            .procedures
            .iter()
            .find(|proc| proc.symbol.kind == ProcedureKind::Sub && proc.symbol.name == "Increment")
            .unwrap();
        assert_eq!(member.symbol.owner_class.as_deref(), Some("Counter"));
    }

    #[test]
    fn binds_external_procedure_metadata() {
        let parsed = parse_module(
            "Declare Function lstrlenA Lib \"kernel32\" Alias \"lstrlenA\" (ByVal lpString As String) As Long\n",
        );
        let bound = bind_module(&parsed.module);

        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        let procedure = &bound.module.procedures[0].symbol;
        let external = procedure.external.as_ref().expect("expected external");
        assert_eq!(external.lib_name, "kernel32");
        assert_eq!(external.entry_name, "lstrlenA");
        assert_eq!(procedure.return_type, TypeSymbol::Long);
    }

    #[test]
    fn binds_external_any_signature_without_unknown_type_errors() {
        let parsed = parse_module(
            "Declare Function GetProcAddress Lib \"kernel32\" (ByVal hModule As Any, ByVal lpProcName As Any) As Any\n",
        );
        let bound = bind_module(&parsed.module);

        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        let procedure = &bound.module.procedures[0].symbol;
        assert_eq!(procedure.params[0].ty, TypeSymbol::Any);
        assert_eq!(procedure.params[1].ty, TypeSymbol::Any);
        assert_eq!(procedure.return_type, TypeSymbol::Any);
    }

    #[test]
    fn rejects_any_outside_external_declarations() {
        let parsed = parse_module("Sub Main()\nDim handle As Any\nEnd Sub\n");
        let bound = bind_module(&parsed.module);
        assert!(bound.diagnostics.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("`Any` is only valid in external `Declare` signatures")
        }));
    }

    #[test]
    fn binds_addressof_module_callback() {
        let parsed = parse_module(
            "Declare Function EnumWindows Lib \"user32\" (ByVal callback As Any, ByVal lParam As Any) As Long\nSub Main()\nEnumWindows AddressOf EnumProc, 0\nEnd Sub\nPrivate Function EnumProc(ByVal hwnd As Long, ByVal lParam As Long) As Long\nEnumProc = 0\nEnd Function\n",
        );
        let module = bind_module(&parsed.module);
        assert!(module.diagnostics.is_empty(), "{:#?}", module.diagnostics);

        let procedure = module
            .module
            .procedures
            .iter()
            .find(|procedure| procedure.symbol.name.eq_ignore_ascii_case("Main"))
            .expect("Main procedure");
        let BoundStmt::Call { call, .. } = &procedure.body[0] else {
            panic!("expected call");
        };
        match &call.args[0].expr.kind {
            BoundExprKind::CallbackAddress { procedure } => assert_eq!(procedure.name, "EnumProc"),
            BoundExprKind::Conversion { expr, .. } => match &expr.kind {
                BoundExprKind::CallbackAddress { procedure } => {
                    assert_eq!(procedure.name, "EnumProc")
                }
                other => panic!("expected callback address inside conversion, got {other:?}"),
            },
            other => panic!("expected callback address, got {other:?}"),
        }
    }

    #[test]
    fn binds_implicit_class_members_and_me() {
        let parsed = parse_module(
            "Class Counter\nDim currentValue As Long\nProperty Get Value() As Long\nValue = currentValue\nEnd Property\nProperty Let Value(ByVal nextValue As Long)\ncurrentValue = nextValue\nEnd Property\nFunction ReadValue() As Long\nReadValue = Value + Me.Value\nEnd Function\nSub WriteValue(ByVal nextValue As Long)\nValue = nextValue\nEnd Sub\nEnd Class\n",
        );
        let bound = bind_module(&parsed.module);

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        let read_value = bound
            .module
            .procedures
            .iter()
            .find(|proc| proc.symbol.name == "ReadValue")
            .unwrap();
        let BoundStmt::Assignment { value, .. } = &read_value.body[0] else {
            panic!("expected assignment");
        };
        let BoundExprKind::Binary { left, right, .. } = &value.kind else {
            panic!("expected binary expression");
        };
        assert!(matches!(left.kind, BoundExprKind::Call(_)));
        assert!(matches!(right.kind, BoundExprKind::Call(_)));

        let write_value = bound
            .module
            .procedures
            .iter()
            .find(|proc| proc.symbol.name == "WriteValue")
            .unwrap();
        assert!(matches!(write_value.body[0], BoundStmt::Call { .. }));
    }

    #[test]
    fn binds_vba_qualified_intrinsic_and_collection_type() {
        let parsed = parse_module(
            "Function Main() As Long\nDim items As Collection\nMain = VBA.FreeFile\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        let procedure = &bound.module.procedures[0];
        let BoundStmt::VarDecl { .. } = &procedure.body[0] else {
            panic!("expected collection declaration");
        };
        let BoundStmt::Assignment { value, .. } = &procedure.body[1] else {
            panic!("expected assignment");
        };
        let BoundExprKind::Call(call) = &value.kind else {
            panic!("expected intrinsic call");
        };
        assert!(matches!(
            call.target,
            BoundCallable::Intrinsic(Intrinsic::FreeFile)
        ));
    }

    #[test]
    fn binds_method_call_with_array_field_element_argument() {
        let parsed = parse_module(
            "Private Type TThis\nBaseArray() As Variant\nEnd Type\nClass C\nPrivate This As TThis\nPublic Function Push(ByVal el As Variant) As C\nEnd Function\nPublic Sub Test(ret As C, i As Long)\nCall ret.Push(This.BaseArray(i))\nEnd Sub\nEnd Class\n",
        );
        let bound = bind_module(&parsed.module);

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
    }

    #[test]
    fn binds_implicit_class_method_call_with_args() {
        let parsed = parse_module(
            "Class C\nFriend Sub ProtInit(ByVal pattern As String, ByVal flags As String)\nEnd Sub\nPublic Property Let Pattern(val As String)\nCall ProtInit(val, \"x\")\nEnd Property\nEnd Class\n",
        );
        let bound = bind_module(&parsed.module);

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
    }

    #[test]
    fn binds_interface_member_call_with_array_field_argument() {
        let parsed = parse_module(
            "Class stdICallable\nPublic Function Run(ParamArray params() As Variant) As Variant\nEnd Function\nEnd Class\nPrivate Type TThis\nBaseArray() As Variant\nEnd Type\nClass C\nPrivate This As TThis\nPublic Sub Test(cb As stdICallable, i As Long)\nIf cb.Run(This.BaseArray(i)) Then\nEnd If\nEnd Sub\nEnd Class\n",
        );
        let bound = bind_module(&parsed.module);

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
    }

    #[test]
    fn binds_chained_late_bound_member_call_after_default_member_invocation() {
        let parsed = parse_module(
            "Class C\nPublic Sub Test(result As Object, key As Variant, value As Variant)\nresult(key).Push value\nEnd Sub\nEnd Class\n",
        );
        let bound = bind_module(&parsed.module);

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
    }

    #[test]
    fn binds_function_return_assignments_in_class_functions() {
        let parsed = parse_module(
            "Class C\nPublic Function Match() As Object\nDim oRet As Object\nSet Match = oRet\nEnd Function\nPrivate Function Serialize(data As Variant) As String\nSerialize = ObjPtr(data)\nEnd Function\nPublic Function ListArr() As Variant\nDim v As Variant\nListArr = v\nEnd Function\nEnd Class\n",
        );
        let bound = bind_module(&parsed.module);

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
    }

    #[test]
    fn binds_default_member_assignment_on_object_field_result() {
        let parsed = parse_module(
            "Private Type TThis\nPerformanceCache As Object\nEnd Type\nClass C\nPrivate This As TThis\nPublic Sub Test(ByVal key As String, ByVal v1 As Variant)\nSet This.PerformanceCache(key) = v1\nLet This.PerformanceCache(key) = v1\nEnd Sub\nEnd Class\n",
        );
        let bound = bind_module(&parsed.module);

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
    }

    #[test]
    fn binds_default_collection_item_invocation() {
        let parsed = parse_module(
            "Class C\nPublic Function Test(cRet As Collection, iObj As Long) As Variant\nSet Test = cRet(iObj)\nEnd Function\nEnd Class\n",
        );
        let bound = bind_module(&parsed.module);

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
    }

    #[test]
    fn binds_external_function_call_with_object_and_array_args() {
        let parsed = parse_module(
            "Private Declare Function rtcCallByName Lib \"msvbvm60\" (ByVal cObj As Object, ByVal sMethod As Long, ByVal eCallType As VbCallType, ByRef pArgs() As Variant, ByVal lcid As Long) As Variant\nClass C\nPublic Function Test(obj As Object, funcName As String, callerType As VbCallType, args() As Variant) As Variant\nTest = rtcCallByName(obj, StrPtr(funcName), callerType, args, &H409)\nEnd Function\nEnd Class\n",
        );
        let bound = bind_module(&parsed.module);

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
    }

    #[test]
    fn binds_ptrsafe_external_function_call_with_longptr_argument() {
        let parsed = parse_module(
            "Private Declare PtrSafe Function rtcCallByName Lib \"VBE7.dll\" (ByVal cObj As Object, ByVal sMethod As LongPtr, ByVal eCallType As VbCallType, ByRef pArgs() As Variant, ByVal lcid As Long) As Variant\nClass C\nPublic Function Test(obj As Object, funcName As String, callerType As VbCallType, args() As Variant) As Variant\nTest = rtcCallByName(obj, StrPtr(funcName), callerType, args, &H409)\nEnd Function\nEnd Class\n",
        );
        let bound = bind_module(&parsed.module);

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
    }

    #[test]
    fn binds_array_field_element_expression() {
        let parsed = parse_module(
            "Private Type TThis\nBaseArray() As Variant\nEnd Type\nClass C\nPrivate This As TThis\nPublic Function Test(i As Long) As Variant\nTest = This.BaseArray(i)\nEnd Function\nEnd Class\n",
        );
        let bound = bind_module(&parsed.module);

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
    }

    #[test]
    fn binds_call_statement_on_member_invocation() {
        let parsed = parse_module(
            "Class C\nPublic Function Push(ByVal el As Variant) As C\nEnd Function\nPublic Sub Test(ret As C)\nCall ret.Push(1)\nEnd Sub\nEnd Class\n",
        );
        let bound = bind_module(&parsed.module);

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
    }

    #[test]
    fn binds_module_constants_and_select_case() {
        let parsed = parse_module(
            "Const BaseValue As Long = 2\nEnum Color\nColorRed = BaseValue\nColorBlue\nEnd Enum\nFunction Main() As Long\nSelect Case ColorBlue\nCase BaseValue, ColorRed + 1\nMain = 10\nCase Else\nMain = 20\nEnd Select\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        assert_eq!(bound.module.consts.len(), 1);
        assert_eq!(bound.module.enums.len(), 1);
        let procedure = &bound.module.procedures[0];
        let BoundStmt::SelectCase {
            selector,
            cases,
            else_body,
            ..
        } = &procedure.body[0]
        else {
            panic!("expected select case");
        };
        assert_eq!(selector.ty, TypeSymbol::Long);
        assert_eq!(cases.len(), 1);
        assert_eq!(cases[0].values.len(), 2);
        assert_eq!(else_body.len(), 1);
    }

    #[test]
    fn binds_builtin_vba_constants() {
        let parsed = parse_module(
            "Function Main() As Long\nMain = vbTextCompare + vbMonday + vbOK + vbString + vbReadOnly + vbUpperCase + vbObjectError\nEnd Function\n",
        );
        let bound = bind_module(&parsed.module);

        assert!(parsed.diagnostics.is_empty(), "{:#?}", parsed.diagnostics);
        assert!(bound.diagnostics.is_empty(), "{:#?}", bound.diagnostics);
        let procedure = &bound.module.procedures[0];
        let BoundStmt::Assignment { value, .. } = &procedure.body[0] else {
            panic!("expected assignment");
        };
        assert_eq!(value.ty, TypeSymbol::Long);
    }
}
