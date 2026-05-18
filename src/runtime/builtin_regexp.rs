use std::cell::RefCell;
use std::rc::Rc;

use fancy_regex::{Captures, Regex};

use crate::frontend::ast::{ParamMode, ProcedureKind};
use crate::runtime::automation::AutomationRegistry;
use crate::runtime::com_adapter_contract::{
    AutomationValue, ComAdapterContract, ComDispatchMember, ComInvocationKind,
};
use crate::runtime::object::ObjectInstance;
use crate::semantic::symbols::{ComMemberInfo, ComTypeInfo, ParameterSymbol};
use crate::semantic::types::TypeSymbol;
use crate::vm::{VmError, VmResult};

pub fn register_builtin_regexp(registry: &mut AutomationRegistry) {
    registry.register_creatable_adapter("VBScript.RegExp", || Ok(RegExpAdapter::rc()));
    registry.register_creatable_adapter("VBScript.Regexp", || Ok(RegExpAdapter::rc()));
    for info in regexp_type_infos() {
        registry.register_type_info(info);
    }
}

#[derive(Debug, Clone, Default)]
struct RegExpState {
    pattern: String,
    ignore_case: bool,
    global: bool,
    multi_line: bool,
}

#[derive(Debug, Clone, Default)]
pub struct RegExpAdapter {
    state: Rc<RefCell<RegExpState>>,
}

#[derive(Debug, Clone)]
struct RegexMatchData {
    value: String,
    start: usize,
    end: usize,
    submatches: Vec<Option<String>>,
}

#[derive(Debug, Clone)]
struct MatchCollectionAdapter {
    matches: Rc<Vec<RegexMatchData>>,
}

#[derive(Debug, Clone)]
struct MatchAdapter {
    data: RegexMatchData,
}

#[derive(Debug, Clone)]
struct SubMatchesAdapter {
    values: Rc<Vec<Option<String>>>,
}

impl RegExpAdapter {
    pub fn rc() -> Rc<dyn ComAdapterContract> {
        Rc::new(Self::default())
    }

    fn build_regex(&self) -> VmResult<Regex> {
        let state = self.state.borrow();
        let mut pattern = String::new();
        if state.ignore_case || state.multi_line {
            pattern.push_str("(?");
            if state.ignore_case {
                pattern.push('i');
            }
            if state.multi_line {
                pattern.push('m');
            }
            pattern.push(')');
        }
        pattern.push_str(&normalize_vbscript_pattern(&state.pattern));
        Regex::new(&pattern)
            .map_err(|error| VmError::runtime(format!("VBScript.RegExp pattern error: {error}")))
    }

    fn execute_matches(&self, haystack: &str) -> VmResult<Vec<RegexMatchData>> {
        let regex = self.build_regex()?;
        let is_global = self.state.borrow().global;
        let mut matches = Vec::new();
        for captures in regex.captures_iter(haystack) {
            let captures = captures.map_err(|error| {
                VmError::runtime(format!("VBScript.RegExp execution failed: {error}"))
            })?;
            let Some(data) = capture_to_match(captures) else {
                continue;
            };
            matches.push(data);
            if !is_global {
                break;
            }
        }
        Ok(matches)
    }
}

impl ComAdapterContract for RegExpAdapter {
    fn type_name(&self) -> &str {
        "RegExp"
    }

    fn resolve_member(&self, dispatch_name: &str) -> VmResult<ComDispatchMember> {
        let dispatch_id = match dispatch_name.to_ascii_lowercase().as_str() {
            "pattern" => 1,
            "ignorecase" => 2,
            "global" => 3,
            "multiline" => 4,
            "test" => 5,
            "execute" => 6,
            "replace" => 7,
            _ => {
                return Err(VmError::runtime(format!(
                    "member `{dispatch_name}` not found on RegExp"
                )))
            }
        };
        Ok(ComDispatchMember {
            dispatch_id,
            canonical_name: dispatch_name.to_string(),
        })
    }

    fn invoke(
        &self,
        member: &ComDispatchMember,
        kind: ComInvocationKind,
        args: Vec<AutomationValue>,
    ) -> VmResult<Option<AutomationValue>> {
        match (member.dispatch_id, kind) {
            (1, ComInvocationKind::PropertyGet) | (1, ComInvocationKind::MethodInvoke) => {
                Ok(Some(AutomationValue::String(
                    self.state.borrow().pattern.clone(),
                )))
            }
            (1, ComInvocationKind::PropertyLet) => {
                let [value] = args.as_slice() else {
                    return Err(VmError::runtime("RegExp.Pattern expects one value"));
                };
                self.state.borrow_mut().pattern = expect_string(value, "RegExp.Pattern")?;
                Ok(None)
            }
            (2, ComInvocationKind::PropertyGet) | (2, ComInvocationKind::MethodInvoke) => {
                Ok(Some(AutomationValue::Boolean(
                    self.state.borrow().ignore_case,
                )))
            }
            (2, ComInvocationKind::PropertyLet) => {
                let [value] = args.as_slice() else {
                    return Err(VmError::runtime("RegExp.IgnoreCase expects one value"));
                };
                self.state.borrow_mut().ignore_case = expect_bool(value, "RegExp.IgnoreCase")?;
                Ok(None)
            }
            (3, ComInvocationKind::PropertyGet) | (3, ComInvocationKind::MethodInvoke) => {
                Ok(Some(AutomationValue::Boolean(self.state.borrow().global)))
            }
            (3, ComInvocationKind::PropertyLet) => {
                let [value] = args.as_slice() else {
                    return Err(VmError::runtime("RegExp.Global expects one value"));
                };
                self.state.borrow_mut().global = expect_bool(value, "RegExp.Global")?;
                Ok(None)
            }
            (4, ComInvocationKind::PropertyGet) | (4, ComInvocationKind::MethodInvoke) => {
                Ok(Some(AutomationValue::Boolean(
                    self.state.borrow().multi_line,
                )))
            }
            (4, ComInvocationKind::PropertyLet) => {
                let [value] = args.as_slice() else {
                    return Err(VmError::runtime("RegExp.MultiLine expects one value"));
                };
                self.state.borrow_mut().multi_line = expect_bool(value, "RegExp.MultiLine")?;
                Ok(None)
            }
            (5, ComInvocationKind::MethodInvoke) => {
                let [value] = args.as_slice() else {
                    return Err(VmError::runtime("RegExp.Test expects one input string"));
                };
                let haystack = expect_string(value, "RegExp.Test")?;
                let regex = self.build_regex()?;
                let matched = regex.is_match(&haystack).map_err(|error| {
                    VmError::runtime(format!("VBScript.RegExp execution failed: {error}"))
                })?;
                Ok(Some(AutomationValue::Boolean(matched)))
            }
            (6, ComInvocationKind::MethodInvoke) => {
                let [value] = args.as_slice() else {
                    return Err(VmError::runtime(
                        "RegExp.Execute expects one input string",
                    ));
                };
                let haystack = expect_string(value, "RegExp.Execute")?;
                let matches = self.execute_matches(&haystack)?;
                Ok(Some(AutomationValue::Object(Some(com_object(
                    MatchCollectionAdapter::rc(matches),
                )))))
            }
            (7, ComInvocationKind::MethodInvoke) => {
                let [input, replacement] = args.as_slice() else {
                    return Err(VmError::runtime(
                        "RegExp.Replace expects input and replacement strings",
                    ));
                };
                let haystack = expect_string(input, "RegExp.Replace")?;
                let replacement = expect_string(replacement, "RegExp.Replace")?;
                let result = replace_matches(&self.execute_matches(&haystack)?, &haystack, &replacement);
                Ok(Some(AutomationValue::String(result)))
            }
            _ => Err(VmError::runtime(format!(
                "unsupported invocation on RegExp member `{}`",
                member.canonical_name
            ))),
        }
    }
}

impl MatchCollectionAdapter {
    fn rc(matches: Vec<RegexMatchData>) -> Rc<dyn ComAdapterContract> {
        Rc::new(Self {
            matches: Rc::new(matches),
        })
    }
}

impl ComAdapterContract for MatchCollectionAdapter {
    fn type_name(&self) -> &str {
        "MatchCollection"
    }

    fn resolve_member(&self, dispatch_name: &str) -> VmResult<ComDispatchMember> {
        let dispatch_id = match dispatch_name.to_ascii_lowercase().as_str() {
            "count" => 1,
            "item" => 2,
            _ => {
                return Err(VmError::runtime(format!(
                    "member `{dispatch_name}` not found on MatchCollection"
                )))
            }
        };
        Ok(ComDispatchMember {
            dispatch_id,
            canonical_name: dispatch_name.to_string(),
        })
    }

    fn invoke(
        &self,
        member: &ComDispatchMember,
        kind: ComInvocationKind,
        args: Vec<AutomationValue>,
    ) -> VmResult<Option<AutomationValue>> {
        match (member.dispatch_id, kind) {
            (1, ComInvocationKind::PropertyGet) | (1, ComInvocationKind::MethodInvoke) => {
                Ok(Some(AutomationValue::Long(self.matches.len() as i64)))
            }
            (2, ComInvocationKind::PropertyGet) | (2, ComInvocationKind::MethodInvoke) => {
                let [index] = args.as_slice() else {
                    return Err(VmError::runtime(
                        "MatchCollection.Item expects one index argument",
                    ));
                };
                let index = expect_index(index, "MatchCollection.Item")?;
                let data = self.matches.get(index).cloned().ok_or_else(|| {
                    VmError::runtime("MatchCollection.Item index was out of range")
                })?;
                Ok(Some(AutomationValue::Object(Some(com_object(MatchAdapter::rc(
                    data,
                ))))))
            }
            _ => Err(VmError::runtime(format!(
                "unsupported invocation on MatchCollection member `{}`",
                member.canonical_name
            ))),
        }
    }

    fn default_member_name(&self) -> Option<&str> {
        Some("Item")
    }
}

impl MatchAdapter {
    fn rc(data: RegexMatchData) -> Rc<dyn ComAdapterContract> {
        Rc::new(Self { data })
    }
}

impl ComAdapterContract for MatchAdapter {
    fn type_name(&self) -> &str {
        "Match"
    }

    fn resolve_member(&self, dispatch_name: &str) -> VmResult<ComDispatchMember> {
        let dispatch_id = match dispatch_name.to_ascii_lowercase().as_str() {
            "value" => 1,
            "firstindex" => 2,
            "length" => 3,
            "submatches" => 4,
            _ => {
                return Err(VmError::runtime(format!(
                    "member `{dispatch_name}` not found on Match"
                )))
            }
        };
        Ok(ComDispatchMember {
            dispatch_id,
            canonical_name: dispatch_name.to_string(),
        })
    }

    fn invoke(
        &self,
        member: &ComDispatchMember,
        kind: ComInvocationKind,
        args: Vec<AutomationValue>,
    ) -> VmResult<Option<AutomationValue>> {
        if !args.is_empty() {
            return Err(VmError::runtime(format!(
                "Match.{} does not accept arguments",
                member.canonical_name
            )));
        }
        match (member.dispatch_id, kind) {
            (1, ComInvocationKind::PropertyGet) | (1, ComInvocationKind::MethodInvoke) => {
                Ok(Some(AutomationValue::String(self.data.value.clone())))
            }
            (2, ComInvocationKind::PropertyGet) | (2, ComInvocationKind::MethodInvoke) => {
                Ok(Some(AutomationValue::Long(self.data.start as i64)))
            }
            (3, ComInvocationKind::PropertyGet) | (3, ComInvocationKind::MethodInvoke) => Ok(
                Some(AutomationValue::Long(
                    (self.data.end.saturating_sub(self.data.start)) as i64,
                )),
            ),
            (4, ComInvocationKind::PropertyGet) | (4, ComInvocationKind::MethodInvoke) => Ok(
                Some(AutomationValue::Object(Some(com_object(SubMatchesAdapter::rc(
                    self.data.submatches.clone(),
                ))))),
            ),
            _ => Err(VmError::runtime(format!(
                "unsupported invocation on Match member `{}`",
                member.canonical_name
            ))),
        }
    }

    fn default_member_name(&self) -> Option<&str> {
        Some("Value")
    }
}

impl SubMatchesAdapter {
    fn rc(values: Vec<Option<String>>) -> Rc<dyn ComAdapterContract> {
        Rc::new(Self {
            values: Rc::new(values),
        })
    }
}

impl ComAdapterContract for SubMatchesAdapter {
    fn type_name(&self) -> &str {
        "SubMatches"
    }

    fn resolve_member(&self, dispatch_name: &str) -> VmResult<ComDispatchMember> {
        let dispatch_id = match dispatch_name.to_ascii_lowercase().as_str() {
            "count" => 1,
            "item" => 2,
            _ => {
                return Err(VmError::runtime(format!(
                    "member `{dispatch_name}` not found on SubMatches"
                )))
            }
        };
        Ok(ComDispatchMember {
            dispatch_id,
            canonical_name: dispatch_name.to_string(),
        })
    }

    fn invoke(
        &self,
        member: &ComDispatchMember,
        kind: ComInvocationKind,
        args: Vec<AutomationValue>,
    ) -> VmResult<Option<AutomationValue>> {
        match (member.dispatch_id, kind) {
            (1, ComInvocationKind::PropertyGet) | (1, ComInvocationKind::MethodInvoke) => {
                Ok(Some(AutomationValue::Long(self.values.len() as i64)))
            }
            (2, ComInvocationKind::PropertyGet) | (2, ComInvocationKind::MethodInvoke) => {
                let [index] = args.as_slice() else {
                    return Err(VmError::runtime(
                        "SubMatches.Item expects one index argument",
                    ));
                };
                let index = expect_index(index, "SubMatches.Item")?;
                let value = self.values.get(index).cloned().ok_or_else(|| {
                    VmError::runtime("SubMatches.Item index was out of range")
                })?;
                Ok(Some(match value {
                    Some(value) => AutomationValue::String(value),
                    None => AutomationValue::Empty,
                }))
            }
            _ => Err(VmError::runtime(format!(
                "unsupported invocation on SubMatches member `{}`",
                member.canonical_name
            ))),
        }
    }

    fn default_member_name(&self) -> Option<&str> {
        Some("Item")
    }
}

fn capture_to_match(captures: Captures<'_>) -> Option<RegexMatchData> {
    let whole = captures.get(0)?;
    let mut submatches = Vec::new();
    for index in 1..captures.len() {
        submatches.push(captures.get(index).map(|value| value.as_str().to_string()));
    }
    Some(RegexMatchData {
        value: whole.as_str().to_string(),
        start: whole.start(),
        end: whole.end(),
        submatches,
    })
}

fn replace_matches(matches: &[RegexMatchData], haystack: &str, replacement: &str) -> String {
    if matches.is_empty() {
        return haystack.to_string();
    }

    let mut result = String::new();
    let mut last_index = 0usize;
    for data in matches {
        if data.start > haystack.len() || data.end > haystack.len() || data.start < last_index {
            continue;
        }
        result.push_str(&haystack[last_index..data.start]);
        result.push_str(&expand_replacement(data, replacement));
        last_index = data.end;
    }
    result.push_str(&haystack[last_index..]);
    result
}

fn expand_replacement(data: &RegexMatchData, replacement: &str) -> String {
    let mut result = String::new();
    let chars: Vec<char> = replacement.chars().collect();
    let mut index = 0usize;
    while index < chars.len() {
        if chars[index] != '$' {
            result.push(chars[index]);
            index += 1;
            continue;
        }

        if index + 1 >= chars.len() {
            result.push('$');
            index += 1;
            continue;
        }

        match chars[index + 1] {
            '&' => {
                result.push_str(&data.value);
                index += 2;
            }
            '$' => {
                result.push('$');
                index += 2;
            }
            digit if digit.is_ascii_digit() => {
                let mut end = index + 1;
                while end < chars.len() && chars[end].is_ascii_digit() {
                    end += 1;
                }
                let capture_index = chars[index + 1..end]
                    .iter()
                    .collect::<String>()
                    .parse::<usize>()
                    .unwrap_or(usize::MAX);
                if capture_index == 0 {
                    result.push_str(&data.value);
                } else if let Some(Some(value)) = data.submatches.get(capture_index - 1) {
                    result.push_str(value);
                }
                index = end;
            }
            _ => {
                result.push('$');
                index += 1;
            }
        }
    }
    result
}

fn normalize_vbscript_pattern(pattern: &str) -> String {
    let mut normalized = String::with_capacity(pattern.len());
    let mut chars = pattern.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\'
            && let Some(&next) = chars.peek()
            && next.is_ascii_punctuation()
            && !matches!(
                next,
                '.' | '+' | '*' | '?' | '(' | ')' | '[' | ']' | '{' | '}' | '|' | '^' | '$'
                    | '\\'
            )
        {
            normalized.push(next);
            chars.next();
            continue;
        }
        normalized.push(ch);
    }
    normalized
}

fn expect_string(value: &AutomationValue, context: &str) -> VmResult<String> {
    match value {
        AutomationValue::String(value) => Ok(value.clone()),
        _ => Err(VmError::runtime(format!("{context} expects a string value"))),
    }
}

fn expect_bool(value: &AutomationValue, context: &str) -> VmResult<bool> {
    match value {
        AutomationValue::Boolean(value) => Ok(*value),
        _ => Err(VmError::runtime(format!(
            "{context} expects a Boolean value"
        ))),
    }
}

fn expect_index(value: &AutomationValue, context: &str) -> VmResult<usize> {
    match value {
        AutomationValue::Integer(value) if *value >= 0 => Ok(*value as usize),
        AutomationValue::Long(value) if *value >= 0 => Ok(*value as usize),
        _ => Err(VmError::runtime(format!(
            "{context} expects a non-negative index"
        ))),
    }
}

fn com_object(adapter: Rc<dyn ComAdapterContract>) -> crate::runtime::object::ObjectRef {
    Rc::new(RefCell::new(ObjectInstance::new_com(adapter)))
}

fn regexp_type_infos() -> Vec<ComTypeInfo> {
    vec![
        ComTypeInfo {
            name: "RegExp".to_string(),
            members: vec![
                property_get("Pattern", TypeSymbol::String, None, false),
                property_let("Pattern", vec![param("rhs", TypeSymbol::String)], false),
                property_get("IgnoreCase", TypeSymbol::Boolean, None, false),
                property_let("IgnoreCase", vec![param("rhs", TypeSymbol::Boolean)], false),
                property_get("Global", TypeSymbol::Boolean, None, false),
                property_let("Global", vec![param("rhs", TypeSymbol::Boolean)], false),
                property_get("MultiLine", TypeSymbol::Boolean, None, false),
                property_let("MultiLine", vec![param("rhs", TypeSymbol::Boolean)], false),
                function(
                    "Test",
                    vec![param("SourceString", TypeSymbol::String)],
                    TypeSymbol::Boolean,
                    None,
                    false,
                ),
                function(
                    "Execute",
                    vec![param("SourceString", TypeSymbol::String)],
                    TypeSymbol::Object,
                    Some("MatchCollection"),
                    false,
                ),
                function(
                    "Replace",
                    vec![
                        param("SourceString", TypeSymbol::String),
                        param("ReplaceString", TypeSymbol::String),
                    ],
                    TypeSymbol::String,
                    None,
                    false,
                ),
            ],
        },
        ComTypeInfo {
            name: "MatchCollection".to_string(),
            members: vec![
                property_get("Count", TypeSymbol::Long, None, false),
                property_get("Item", TypeSymbol::Object, Some("Match"), true)
                    .with_params(vec![param("Index", TypeSymbol::Long)]),
            ],
        },
        ComTypeInfo {
            name: "Match".to_string(),
            members: vec![
                property_get("Value", TypeSymbol::String, None, true),
                property_get("FirstIndex", TypeSymbol::Long, None, false),
                property_get("Length", TypeSymbol::Long, None, false),
                property_get("SubMatches", TypeSymbol::Object, Some("SubMatches"), false),
            ],
        },
        ComTypeInfo {
            name: "SubMatches".to_string(),
            members: vec![
                property_get("Count", TypeSymbol::Long, None, false),
                property_get("Item", TypeSymbol::Variant, None, true)
                    .with_params(vec![param("Index", TypeSymbol::Long)]),
            ],
        },
    ]
}

trait MemberBuilder {
    fn with_params(self, params: Vec<ParameterSymbol>) -> Self;
}

impl MemberBuilder for ComMemberInfo {
    fn with_params(mut self, params: Vec<ParameterSymbol>) -> Self {
        self.params = params;
        self
    }
}

fn property_get(
    name: &str,
    return_type: TypeSymbol,
    return_object_class: Option<&str>,
    is_default: bool,
) -> ComMemberInfo {
    ComMemberInfo {
        name: name.to_string(),
        dispatch_name: name.to_string(),
        kind: ProcedureKind::PropertyGet,
        params: Vec::new(),
        return_type,
        return_object_class: return_object_class.map(str::to_string),
        is_default,
    }
}

fn property_let(name: &str, params: Vec<ParameterSymbol>, is_default: bool) -> ComMemberInfo {
    ComMemberInfo {
        name: name.to_string(),
        dispatch_name: name.to_string(),
        kind: ProcedureKind::PropertyLet,
        params,
        return_type: TypeSymbol::Void,
        return_object_class: None,
        is_default,
    }
}

fn function(
    name: &str,
    params: Vec<ParameterSymbol>,
    return_type: TypeSymbol,
    return_object_class: Option<&str>,
    is_default: bool,
) -> ComMemberInfo {
    ComMemberInfo {
        name: name.to_string(),
        dispatch_name: name.to_string(),
        kind: ProcedureKind::Function,
        params,
        return_type,
        return_object_class: return_object_class.map(str::to_string),
        is_default,
    }
}

fn param(name: &str, ty: TypeSymbol) -> ParameterSymbol {
    ParameterSymbol {
        name: name.to_string(),
        ty,
        mode: ParamMode::ByVal,
        is_optional: false,
        is_param_array: false,
        default_value: None,
        array_element_type: None,
        object_class: None,
        fixed_string_len: None,
    }
}

#[cfg(test)]
mod tests {
    use crate::runtime::builtin_regexp::RegExpAdapter;
    use crate::runtime::com_adapter_contract::{
        AutomationValue, ComAdapterContract, ComInvocationKind,
    };

    #[test]
    fn regexp_supports_test_execute_and_replace() {
        let adapter = RegExpAdapter::default();
        let pattern = adapter.resolve_member("Pattern").unwrap();
        adapter
            .invoke(
                &pattern,
                ComInvocationKind::PropertyLet,
                vec![AutomationValue::String("(\\d+)-(\\w+)".to_string())],
            )
            .unwrap();
        let global = adapter.resolve_member("Global").unwrap();
        adapter
            .invoke(
                &global,
                ComInvocationKind::PropertyLet,
                vec![AutomationValue::Boolean(true)],
            )
            .unwrap();

        let test = adapter.resolve_member("Test").unwrap();
        assert_eq!(
            adapter
                .invoke(
                    &test,
                    ComInvocationKind::MethodInvoke,
                    vec![AutomationValue::String("123-AB".to_string())],
                )
                .unwrap(),
            Some(AutomationValue::Boolean(true))
        );

        let execute = adapter.resolve_member("Execute").unwrap();
        let Some(AutomationValue::Object(Some(matches))) = adapter
            .invoke(
                &execute,
                ComInvocationKind::MethodInvoke,
                vec![AutomationValue::String("123-AB 456-CD".to_string())],
            )
            .unwrap()
        else {
            panic!("expected match collection");
        };
        let count = matches
            .borrow()
            .com()
            .unwrap()
            .adapter
            .resolve_member("Count")
            .unwrap();
        assert_eq!(
            matches
                .borrow()
                .com()
                .unwrap()
                .adapter
                .invoke(&count, ComInvocationKind::PropertyGet, Vec::new())
                .unwrap(),
            Some(AutomationValue::Long(2))
        );

        let replace = adapter.resolve_member("Replace").unwrap();
        assert_eq!(
            adapter
                .invoke(
                    &replace,
                    ComInvocationKind::MethodInvoke,
                    vec![
                        AutomationValue::String("123-AB 456-CD".to_string()),
                        AutomationValue::String("<$2:$1>".to_string()),
                    ],
                )
                .unwrap(),
            Some(AutomationValue::String("<AB:123> <CD:456>".to_string()))
        );
    }

    #[test]
    fn regexp_normalizes_vbscript_escaped_literal_punctuation() {
        let adapter = RegExpAdapter::default();
        let pattern = adapter.resolve_member("Pattern").unwrap();
        adapter
            .invoke(
                &pattern,
                ComInvocationKind::PropertyLet,
                vec![AutomationValue::String("\\>\\=|\\<\\=|\\<\\>|\\#|\\-".to_string())],
            )
            .unwrap();
        let test = adapter.resolve_member("Test").unwrap();
        for sample in [">=", "<=", "<>", "#", "-"] {
            assert_eq!(
                adapter
                    .invoke(
                        &test,
                        ComInvocationKind::MethodInvoke,
                        vec![AutomationValue::String(sample.to_string())],
                    )
                    .unwrap(),
                Some(AutomationValue::Boolean(true)),
                "pattern should match {sample}"
            );
        }
    }
}
