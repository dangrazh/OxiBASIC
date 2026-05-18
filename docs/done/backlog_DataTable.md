# DataTable Compatibility Backlog

This file tracks the remaining work to get `DataTable\DataTable.vbp` compiling and, eventually, running cleanly on the current interpreter.

## Current Status

The project gets materially farther than it did at the start of the compatibility pass, but it still fails in three main areas:

1. non-literal optional parameter defaults, heavily used in `cDataTable.cls`
2. a larger class-member parsing break in the middle of `cDataTable.cls`

There is also one preserved host-level limitation:

- `.vbp` reference loading is still not implemented for `stdole2.tlb`

## DT1: Expression And Call Syntax Cleanup

Status: implemented for the current `DataTable.vbp` compatibility pass

### Objective

Finish the remaining parser gaps that still surface as `expected expression` or related syntax failures in `cHashTable.cls`, plus the same expression family when it appears elsewhere in the DataTable project.

### Current Symptoms

Representative failures still show up in:

- `DataTable/cHashTable.cls`
- `DataTable/cAdaptiveRadixTree.cls`
- parts of `DataTable/cDataTable.cls`

Typical diagnostics are:

- `expected expression`
- `expected ')' after expression`

### Open Fixes

1. Numeric literal suffixes
   - Support VB literal suffix forms that appear in the project, especially `0&` and similar type-suffixed integer literals.
   - Check whether `!`, `#`, `@`, and `%` suffixes are needed by the current codebase, even if only `&` is blocking now.

2. Remaining call-expression shapes
   - Verify statement-style calls and invocation expressions with empty argument slots, `ByVal`, and `ByRef` prefixes in all parser paths.
   - Confirm external-call expressions such as `CopyMemory(ByVal ..., 0&, ...)` parse consistently in both statement and expression contexts.

3. Bare truthy numeric conditions
   - Audit `If m_Count Then`, `Do While ndx`, `If LastNdx Then`, and similar classic VB truthiness patterns.
   - Confirm the parser and binder do not reject these because of over-strict boolean expectations in special-case paths.

4. Array-return and empty-index expression shapes
   - Validate constructs like `res()` on assignment and return paths.
   - Confirm they lower through the same invocation/default-member path as the rest of the language.

5. `PtrSafe` and conditional-declaration cleanup
   - `Declare PtrSafe` and `#Const` support already exists, but this milestone should explicitly verify that the current implementation covers all `cHashTable.cls` declaration forms without line-mapping regressions.

### Suggested Code Areas

- `src/frontend/lexer.rs`
- `src/frontend/token.rs`
- `src/frontend/parser.rs`
- `src/semantic/binder.rs`

### Exit Criteria

- `cHashTable.cls` no longer produces expression-parser errors.
- `cAdaptiveRadixTree.cls` no longer produces expression-parser errors caused by external-call or literal syntax.
- The remaining failures move decisively out of the general expression parser and into the known larger items below.

## DT2: Optional Parameter Default Expressions

Status: implemented for the current `DataTable.vbp` compatibility pass

### Objective

Replace the current literal-only optional default handling with VB-compatible constant-expression support, because `cDataTable.cls` uses non-literal optional defaults extensively.

### Current Symptoms

Current diagnostics include:

- `optional parameter default must be a literal`

These appear repeatedly in `DataTable/cDataTable.cls`.

### Open Fixes

1. Expand parser acceptance
   - Stop rejecting any default expression that is not a raw literal.
   - Preserve the parsed expression in the AST instead of collapsing immediately to `Literal`.

2. Define supported default-expression subset
   - Start with VB constant-expression-compatible defaults:
     - literals
     - unary `+` / `-` / `Not`
     - enum members
     - module constants
     - built-in VBA constants such as `vbTextCompare`
     - constant-foldable arithmetic and string concatenation
   - Explicitly decide whether intrinsic calls are excluded unless known constant-safe.

3. Binder-time constant evaluation
   - Reuse or extend the existing constant-folding path so parameter defaults are bound once and stored in symbol metadata.
   - Emit precise diagnostics for expressions that are syntactically valid but not legal as optional defaults.

4. Runtime/symbol plumbing
   - Keep the existing runtime behavior of applying optional defaults at call binding time, but source them from the folded constant-expression result instead of a raw literal-only field.

### Suggested Code Areas

- `src/frontend/ast.rs`
- `src/frontend/parser.rs`
- `src/semantic/binder.rs`
- `src/semantic/symbols.rs`

### Exit Criteria

- No remaining `optional parameter default must be a literal` diagnostics in `cDataTable.cls`.
- Optional parameters with constant-expression defaults bind and execute through the normal call path.

## DT3: Mid-File Class Member Parse Break In `cDataTable.cls`

### Objective

Fix the larger parsing breakdown that causes the parser to lose class-member structure partway through `cDataTable.cls`, producing long cascades of `expected a class member`.

### Current Symptoms

Representative diagnostics include:

- `expected ')' after parameter list`
- `expected a class member`
- `expected newline after Then`
- `expected newline after Else`

These begin around the mid-file procedures in `DataTable/cDataTable.cls` and then cascade heavily.

### Likely Root Causes To Check

1. Single-line `If` coverage is still incomplete
   - The current parser supports `If ... Then stmt` and a simple one-line `Else`, but `cDataTable.cls` likely uses richer inline forms.
   - Check for:
     - nested one-line `If`
     - multiple statements after `Then` or `Else`
     - colon-separated inline statement lists
     - one-line `If` combined with call syntax or labels

2. Colon-separated statement chains
   - VB6 code often uses `stmt : stmt : stmt` on one line.
   - Confirm the parser can consume statement separators correctly inside procedures, especially after control-flow headers.

3. Procedure signatures with richer parameter syntax
   - Audit the exact signatures around the first failure point near lines `1730+`, `1880+`, `2890+`, and `3050+`.
   - Check for:
     - array parameters with explicit bounds or suffixes
     - object-typed optional params
     - `ParamArray`
     - `As New` in parameter-adjacent contexts
     - line-continuation edge cases in long signatures

4. Dotted/member syntax under `With` or host-qualified names
   - Investigate the `expected member name after '.'` failures in `cDataTable.cls` and `cIndex.cls`.
   - Confirm the parser handles:
     - leading-dot access inside `With`
     - chained members across continued lines
     - dotted global names such as `VBA.FreeFile`
     - dotted names adjacent to conditional compilation or comments

5. Procedure-body recovery quality
   - Some current failures may be secondary cascades from one earlier bad parse.
   - Improve statement recovery around procedure bodies so one unsupported line does not collapse the rest of the class.

### Suggested Debugging Approach

1. Identify the first real failing procedure in `cDataTable.cls`.
2. Reduce that procedure into a small parser regression test.
3. Fix the minimal grammar gap.
4. Repeat until the mid-file cascade disappears.

### Suggested Code Areas

- `src/frontend/parser.rs`
- `src/frontend/token.rs`
- `src/frontend/conditional.rs`

### Exit Criteria

- `cDataTable.cls` no longer falls into a cascading `expected a class member` state.
- The parser can recover full class-member structure through the later half of the file.
- Remaining errors, if any, are isolated semantic/runtime issues rather than wholesale parse collapse.

## DT4: Host Reference Loading

### Objective

Move the `.vbp` loader from preserved-only reference diagnostics toward actual reference handling for the dependency shape used by this project.

### Current Symptoms

Current diagnostic:

- `project reference ... stdole2.tlb ... is preserved, but reference loading is not supported yet`

### Open Fixes

1. Decide target scope
   - Minimal option: special-case `stdole2.tlb` as a known automation reference and suppress the hard failure.
   - Better option: add real `.tlb` / reference metadata ingestion for the subset needed by VB6 projects.

2. Integrate with COM metadata layer
   - Hook reference loading into the section 4 COM/type-info infrastructure already present in the runtime and host model.
   - Map referenced types into the existing host-supplied `ComTypeInfo` path.

3. Host diagnostics policy
   - Differentiate:
     - preserved but ignorable references
     - missing but required references
     - references that are loaded and exposed to binding

### Suggested Code Areas

- `src/host/vbp.rs`
- `src/host/mod.rs`
- `src/runtime/automation.rs`

### Exit Criteria

- `DataTable.vbp` no longer hard-fails solely because of the `stdole2.tlb` reference.

## Recommended Execution Order

1. `DT3` class-member parse break in `cDataTable.cls`
2. `DT2` optional parameter default expressions
3. `DT4` host reference loading

The order is intentional:

- `DT3` removes the remaining parser cascade first.
- `DT2` is easier to validate once procedure parsing is stable.
- `DT4` should come after source parsing is no longer the dominant blocker.
