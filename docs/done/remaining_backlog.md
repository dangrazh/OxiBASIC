# Remaining Backlog

This document captures the major gaps between the current interpreter and full VB6 functionality.

The project already has:

- parser, binder, lowering, and bytecode VM
- a useful subset of procedures, classes, arrays, error handling, file I/O, dialogs, and intrinsics
- code-only `.vbp` loading
- a first external DLL / WinAPI execution path

It does not yet implement full VB6 compatibility.

## Priority Order

The most important remaining work is:

1. full language and parser surface
2. runtime type fidelity and coercion rules
3. COM automation and late binding
4. forms, controls, and event-driven host behavior
5. remaining intrinsic/runtime library coverage
6. broader FFI compatibility

## 1. Language Surface

The current parser and binder only cover a subset of VB6.

Missing or incomplete areas include:

- `Select Case`
- `Do ... Loop`
- `While ... Wend`
- `For Each`
- `Exit Sub`, `Exit Function`, `Exit For`, `Exit Do`
- `With`
- `Enum`
- `Type`
- `Const`
- `Static`
- access modifiers such as `Public`, `Private`, `Friend`
- module-level variable declarations
- richer procedure and property declaration syntax
- statement-form call binding and invocation semantics are still incomplete in real projects
- implicit instance-member lookup and the `Me` object are still incomplete in class bodies
- qualified runtime/library namespaces such as `VBA.FreeFile` are only partially supported
- built-in declarable object/library types such as `Collection` are not consistently exposed through
  the type binder
- `ElseIf`
- legacy control-flow features such as `GoSub`

Class and module features still missing or incomplete include:

- `Implements`
- `WithEvents`
- designer-generated members and metadata
- control arrays
- fuller property/member semantics
- per-class implicit member resolution for fields, properties, methods, and events
- project-scale symbol lookup across merged `.vbp` class/module boundaries

### Language Milestones

The next implementation stream should split the language surface into narrow milestones with
clear parser, binder, lowering, and VM tasks.

#### Language Milestone L1: Block Control Flow

Objective:

- close the biggest statement-level gaps needed by ordinary code modules

Status:

- implemented
- current support includes `ElseIf`, `Do ... Loop` with `While` / `Until` pre- and post-tests,
  `While ... Wend`, and `Exit Sub`, `Exit Function`, `Exit For`, `Exit Do`

Deliverables:

- `ElseIf`
- `Do ... Loop`
- `While ... Wend`
- `Exit Sub`, `Exit Function`, `Exit For`, `Exit Do`

Code tasks:

- extend the AST for `ElseIf`, `Do` loop forms, `While`, and `Exit`
- extend the parser to recognize those forms
- bind conditions and validate legal `Exit` targets
- lower each construct to structured branch patterns
- add VM tests for nested loops and early exits

Suggested modules:

- `src/frontend/ast.rs`
- `src/frontend/parser.rs`
- `src/semantic/bound.rs`
- `src/semantic/binder.rs`
- `src/lowering/mod.rs`
- `src/vm/mod.rs`

Exit criteria:

- real-world loop-heavy standard modules parse and execute without being rewritten into the
  currently supported subset

#### Language Milestone L2: Case And Enumeration Syntax

Objective:

- support the next tier of common VB6 control and declaration syntax

Status:

- implemented
- current support includes `Select Case`, `Case`, `Case Else`, module-level `Const`,
  module-level `Enum`, enum member auto-numbering, explicit enum values, and constant references
  from expressions and case arms

Deliverables:

- `Select Case`
- `Enum`
- `Const`

Code tasks:

- add AST nodes for case arms, enum declarations, and constants
- support `Case`, `Case Else`, and constant-expression matching
- extend symbol collection with enum symbols and constant values
- lower `Select Case` to comparison and branch sequences
- support constants in expressions and declarations

Suggested modules:

- `src/frontend/ast.rs`
- `src/frontend/parser.rs`
- `src/semantic/symbols.rs`
- `src/semantic/binder.rs`
- `src/lowering/mod.rs`

Exit criteria:

- common `Select Case` business logic and enum-backed constants run without source translation

#### Language Milestone L3: Richer Declarations

Objective:

- make module and procedure declarations look much more like real VB6

Status:

- implemented
- current support includes `Public`, `Private`, `Friend` parsing for declarations,
  `Static` local declarations, `Static Sub` / `Static Function`, module-level variable
  declarations, and persistent runtime state for module variables and static locals

Deliverables:

- `Public`, `Private`, `Friend`
- `Static`
- module-level variable declarations
- richer procedure/property declaration forms

Code tasks:

- add declaration modifiers to the AST
- parse module-level `Dim` and access-modified declarations
- extend symbols with visibility and storage-duration metadata
- add runtime support for module state and static locals where needed
- keep code-only `.vbp` loading aligned with the new declaration model

Suggested modules:

- `src/frontend/ast.rs`
- `src/frontend/parser.rs`
- `src/semantic/symbols.rs`
- `src/semantic/binder.rs`
- `src/vm/frame.rs`
- `src/vm/thread_context.rs`

Exit criteria:

- standard VB6 module layout and storage patterns compile without collapsing declarations into
  locals

#### Language Milestone L4: Structured Data And Scoped Access

Objective:

- add the declaration forms that unlock more serious VB6 codebases

Status:

- implemented
- current support includes module-level `Type` declarations, UDT variables and nested UDT fields,
  `With ... End With`, implicit dotted member access inside `With`, and nested `With` blocks over
  UDT values

Deliverables:

- `Type`
- `With`

Code tasks:

- add AST and symbols for user-defined types
- define runtime storage representation for UDT values
- add binder rules for `With` target scoping
- lower `With` to explicit receiver/member access
- add tests for nested field access and scoped member resolution

Suggested modules:

- `src/frontend/ast.rs`
- `src/frontend/parser.rs`
- `src/semantic/symbols.rs`
- `src/semantic/binder.rs`
- `src/runtime/value.rs`
- `src/lowering/mod.rs`

Exit criteria:

- VB6 code that uses UDTs and `With` blocks can be represented without semantic hacks

#### Language Milestone L5: Collection And Object Patterns

Objective:

- support object-model-heavy source patterns that appear in real VB6 and VBA projects

Status:

- implemented
- current support includes `For Each` over arrays and over internal objects that expose the
  interpreter's `Count` plus `Item(index)` collection protocol
- the milestone also extends property/member execution through that indexed object iteration path

Deliverables:

- `For Each`
- fuller property/member usage

Code tasks:

- add AST and bound forms for `For Each`
- define enumeration protocol expectations for arrays and objects
- extend object/member binding to cover more property call and assignment patterns
- lower `For Each` to a runtime enumerator protocol

Suggested modules:

- `src/frontend/ast.rs`
- `src/frontend/parser.rs`
- `src/semantic/bound.rs`
- `src/semantic/binder.rs`
- `src/runtime/object.rs`
- `src/lowering/mod.rs`
- `src/vm/mod.rs`

Exit criteria:

- array and object iteration work in source without manual index loops

#### Language Milestone L6: Class Model Expansion

Objective:

- move from basic classes toward real VB6 class semantics

Status:

- implemented
- current support includes `Implements` conformance checks, interface-based method/property
  dispatch, `WithEvents` declarations at module and class scope, and internal class `Event` /
  `RaiseEvent` execution with automatic handler hookup by VB naming convention
- remaining gap: class-context lookup is still incomplete in real projects, especially for the
  implicit `Me` object and unqualified instance-member resolution inside class procedures

Deliverables:

- `Implements`
- `WithEvents`
- fuller property/member semantics

Code tasks:

- extend class metadata to include implemented interfaces and event-bound members
- define binder rules for interface conformance
- define runtime/event plumbing for `WithEvents`
- add method/property dispatch rules needed by VB6 classes

Suggested modules:

- `src/frontend/ast.rs`
- `src/frontend/parser.rs`
- `src/semantic/symbols.rs`
- `src/semantic/binder.rs`
- `src/runtime/object.rs`
- `src/runtime/object_adapter.rs`
- `src/vm/mod.rs`

Exit criteria:

- nontrivial class modules no longer need to be simplified to fit the current object model

#### Language Milestone L7: Legacy And Compatibility Surface

Objective:

- mop up legacy syntax that matters for compatibility but should not block the core roadmap

Status:

- implemented
- current support includes executable `GoSub` / `Return`
- legacy VB6 designer-era inputs such as `.frm` / `Form=` now fail with explicit host diagnostics
  instead of generic unsupported-file behavior
- control-array-era designer support remains intentionally unimplemented until the form/control host
  model exists, but it now fails through those specific diagnostics rather than ambiguous parsing

Deliverables:

- `GoSub`
- control arrays
- designer-generated member shapes and metadata hooks

Code tasks:

- decide which legacy constructs deserve first-class execution support and which should remain
  unsupported with explicit diagnostics
- add parser coverage first, then binder/lowering support where worthwhile
- keep these features isolated so they do not distort the cleaner core runtime model

Exit criteria:

- common legacy patterns either execute correctly or fail with specific, intentional diagnostics

#### Language Milestone L8: Class Context, Qualified Names, And Call Surface

Objective:

- close the binder/parser gaps that mainly appear once larger real-world class projects are compiled

Status:

- implemented in the current class-context and qualified-runtime scope
- `Me` now binds as the current class instance, unqualified class `Function`/`Property Get` members
  participate in expression and statement-call binding, unresolved unqualified property
  assignments can bind to implicit `Property Let` / `Property Set`, `VBA.*` resolves through the
  intrinsic/constant surface, and built-in declarable object types such as `Collection` resolve in
  declaration binding
- remaining gap: this does not yet imply a full multi-namespace VBA runtime model or broad
  type-library-style qualified naming beyond the current `VBA.*` and built-in-object surface

Deliverables:

- explicit `Me` support in class procedures
- implicit instance-member lookup for fields, properties, methods, and events
- qualified namespace/member lookup for library-style names such as `VBA.*`
- broader statement-style direct call binding for procedures, properties, intrinsics, and methods
- binder-visible built-in object types such as `Collection`

Code tasks:

- add `Me` as a first-class class-context value instead of treating it as an undeclared identifier
- extend unqualified lookup so class fields/properties/methods participate in the same resolution
  path as locals and module members where VB6 expects that behavior
- decide how qualified library roots such as `VBA` are represented in the AST and binder
- broaden statement-call binding so direct procedure/property/intrinsic calls do not require the
  current narrower expression shapes in larger projects
- expose built-in declarable object types and runtime objects through the same type-resolution path
  used by project and COM types

Suggested modules:

- `src/frontend/token.rs`
- `src/frontend/parser.rs`
- `src/semantic/binder.rs`
- `src/semantic/symbols.rs`
- `src/runtime/intrinsics.rs`
- `src/runtime/object.rs`

Exit criteria:

- larger class-heavy VB6/VBA projects no longer fail on `Me`, qualified library names, built-in
  object types, or ordinary statement-style member/procedure calls

### Recommended Execution Order

Implement the language stream in this order:

1. L1: block control flow
2. L2: case and enumeration syntax
3. L3: richer declarations
4. L5: collection and object patterns
5. L4: structured data and scoped access
6. L6: class model expansion
7. L8: class context, qualified names, and call surface
8. L7: legacy and compatibility surface

This order maximizes useful source coverage early while deferring the most invasive class and host
semantics until the core statement/declaration surface is stronger.

## 2. Runtime Type Fidelity

The VM runtime works for a useful subset, but it does not yet model all VB6 types and coercions accurately.

Major missing or partial areas:

- `Date`
- `Currency`
- `Decimal`
- VB error values as real runtime values
- full `Variant` coercion matrix
- full null/empty/nothing semantics in all operators and conversions
- full fixed-length string semantics
- broader array edge-case behavior

Important compatibility work still needed:

- exact numeric widening and narrowing rules
- overflow behavior
- string/date/numeric conversion edge cases
- comparison semantics across mixed types
- full `Resume` and legacy error/control-flow interactions

### Runtime Milestones

The runtime stream should be split into narrow milestones that progressively harden the
interpreter's value model without destabilizing the bytecode VM.

#### Runtime Milestone R1: Numeric Fidelity Core

Objective:

- make primitive numeric behavior match VB6 before adding more complex runtime types

Status:

- implemented for the current scalar subset
- current support includes VB-width overflow checks for `Integer` and `Long`, centralized numeric
  promotion across arithmetic operators, and banker's rounding for integer/long conversions from
  floating-point and numeric strings

Deliverables:

- exact `Integer` / `Long` / `Single` / `Double` widening rules
- VB6-style narrowing and overflow checks
- consistent arithmetic promotion rules
- exact integer division, floating-point division, and remainder behavior

Code tasks:

- centralize numeric promotion logic instead of spreading it across operators and conversions
- define explicit overflow behavior for arithmetic, casts, and intrinsic conversions
- align unary and binary numeric operators with VB6 precedence and result-type rules
- add coverage for edge values, sign handling, and mixed-width numeric expressions

Suggested modules:

- `src/runtime/value.rs`
- `src/runtime/conversion.rs`
- `src/runtime/operators.rs`
- `src/semantic/binder.rs`
- `src/vm/mod.rs`

Exit criteria:

- numeric expressions and conversions produce the same result type and overflow behavior as VB6
  across a coercion-focused compatibility suite

#### Runtime Milestone R2: Full Variant Semantics

Objective:

- turn `Variant` from a useful subset into the central VB6 compatibility type it needs to be

Status:

- implemented for the current non-null/non-date subset
- current support includes centralized `Variant` boxing and unboxing, arithmetic and concatenation
  that preserve `Variant` results, and `Empty` conversions that behave like zero / false / `""`
  in the currently supported numeric, boolean, and string paths

Deliverables:

- fuller `Variant` subtype coverage
- complete operator dispatch across `Variant` values
- correct `Variant` boxing and unboxing rules
- consistent propagation of `Empty`, `Null`, object, array, and error-backed variants

Code tasks:

- extend the runtime tag model for all required VB6-backed variant cases
- move `Variant` coercion and operator dispatch into a single compatibility-focused layer
- ensure binder-inserted conversions and VM-side conversions agree on `Variant` behavior
- add tests for nested `Variant` expression trees, parameter passing, return values, and
  intrinsic calls

Suggested modules:

- `src/runtime/value.rs`
- `src/runtime/conversion.rs`
- `src/runtime/operators.rs`
- `src/runtime/intrinsics.rs`
- `src/semantic/binder.rs`

Exit criteria:

- real-world VB6 code that relies on implicit `Variant` behavior runs without being rewritten into
  explicit casts

#### Runtime Milestone R3: Null, Empty, Nothing, And Error Values

Objective:

- model the non-ordinary VB6 value states that drive much of its compatibility complexity

Status:

- implemented for the current runtime subset
- current support includes source-level `Empty`, `Null`, and `Nothing` builtin values, first-class
  VB error values via `CVErr`, `IsNull` / `IsError` / `IsEmpty` support, `Null` propagation
  through the current binary operators, and tighter `Nothing` inspection and comparison behavior

Deliverables:

- full `Empty` semantics in operators and conversions
- full `Null` propagation behavior
- runtime error values as first-class values
- tighter `Nothing` behavior for object comparisons, assignment, and inspection

Code tasks:

- separate object-nullability semantics from general variant-null semantics
- define exact comparison behavior for `Null`, `Empty`, and `Nothing`
- add runtime support for VB error values so `CVErr`-style and inspection paths can be modeled
- align `Is*` intrinsics, `TypeName`, and `VarType` with the richer runtime states

Suggested modules:

- `src/runtime/value.rs`
- `src/runtime/conversion.rs`
- `src/runtime/operators.rs`
- `src/runtime/intrinsics.rs`
- `src/runtime/error_state.rs`

Exit criteria:

- the interpreter handles `Null`, `Empty`, `Nothing`, and VB error values with VB6-compatible
  propagation and inspection behavior instead of ad hoc special cases

#### Runtime Milestone R4: Date, Currency, And Decimal Types

Objective:

- add the missing core VB6 scalar types that affect both business logic and API compatibility

Status:

- implemented for the current runtime subset
- current support includes runtime `Date`, `Currency`, and `Decimal` values, core `CDate` /
  `CCur` / `CDec` conversions, date/time-producing intrinsics (`Date`, `Now`, `Time`,
  `DateValue`, `TimeValue`), basic date arithmetic, and currency/decimal math across the
  supported scalar and `Variant` paths

Deliverables:

- `Date`
- `Currency`
- `Decimal`
- conversions to and from those types

Code tasks:

- choose internal runtime representations that preserve VB6 range and precision expectations
- implement parsing, formatting, and arithmetic hooks for each type
- extend `Variant` support to carry each type accurately
- add binder and intrinsic support for literal-adjacent conversions and type-directed coercions

Suggested modules:

- `src/runtime/value.rs`
- `src/runtime/conversion.rs`
- `src/runtime/operators.rs`
- `src/runtime/intrinsics.rs`
- `src/semantic/types.rs`

Exit criteria:

- ordinary date arithmetic, currency math, decimal conversions, and variant-backed mixed-type code
  execute with credible VB6-compatible results

#### Runtime Milestone R5: String Storage Fidelity

Objective:

- close the remaining gap between today's usable string support and full VB6 string behavior

Status:

- implemented for the current runtime subset
- current support includes ordinary `String` values, fixed-length string storage with padding and
  truncation semantics, embedded-NUL-safe in-memory handling, WinAPI buffer round-tripping, and
  `&` concatenation

Deliverables:

- full fixed-length string semantics
- better embedded-NUL handling across operators, intrinsics, and interop
- correct padding and truncation rules on assignment
- clearer separation between logical string content and buffer-oriented storage cases

Code tasks:

- define one runtime path for normal BSTR-like strings and one compatibility path for fixed-length
  storage
- enforce VB6 assignment semantics for `String * N`
- audit string intrinsics against fixed-length, NUL-containing, and empty-string cases
- keep WinAPI string-buffer interop aligned with the richer storage model

Suggested modules:

- `src/runtime/value.rs`
- `src/runtime/conversion.rs`
- `src/runtime/operators.rs`
- `src/runtime/intrinsics.rs`
- `src/runtime/external.rs`

Exit criteria:

- fixed-length strings behave like VB6 variables rather than only serving as a narrow external-call
  buffer workaround

#### Runtime Milestone R6: Array Fidelity And Bound Semantics

Objective:

- make arrays behave like VB6 in edge cases, not just in ordinary indexed code

Status:

- implemented for the current runtime subset
- current support includes explicit unallocated versus allocated array state, tighter
  `LBound`/`UBound` validation, multidimensional `ReDim Preserve` overlap copying with VB6-style
  last-dimension restrictions, zero-length allocated arrays from intrinsic pipelines, and the
  existing `ReDim`, `LBound`, `UBound`, and `For Each` surface

Deliverables:

- tighter lower-bound and upper-bound semantics
- fuller multidimensional `ReDim Preserve` compatibility
- correct default initialization and element coercion behavior
- better distinction between uninitialized, erased, and allocated array states

Code tasks:

- revisit array descriptors so state transitions match VB6 more closely
- tighten bounds checks and error behavior
- align `Array`, `IsArray`, `LBound`, `UBound`, `Filter`, `Split`, and related intrinsics with the
  richer array state model
- add compatibility tests for edge-case indexing, preservation, and variant-backed arrays

Suggested modules:

- `src/runtime/array.rs`
- `src/runtime/value.rs`
- `src/runtime/intrinsics.rs`
- `src/vm/mod.rs`

Exit criteria:

- array-heavy VB6 code that relies on nontrivial bounds and state transitions no longer needs
  source-level workarounds

#### Runtime Milestone R7: Comparison And Coercion Matrix

Objective:

- codify the full cross-type behavior that determines whether mixed-type VB6 code behaves
  correctly

Status:

- implemented for the current scalar/runtime subset
- current support includes broader binder-time coercion for scalar assignments and mixed-type
  expressions, runtime mixed string/numeric/boolean arithmetic and comparison behavior, and
  `Variant` comparison results that stay aligned with the current runtime value model

Deliverables:

- complete mixed-type comparison semantics
- consistent coercion rules for arithmetic, concatenation, conditionals, and assignments
- explicit compatibility matrix for primitive, string, date, variant, object, and error-backed
  values

Code tasks:

- document the coercion matrix in code and tests instead of leaving it implicit
- unify binder-time and runtime-time coercion decisions where the same source behavior is involved
- add broad matrix tests covering equality, ordering, truthiness, and implicit casts
- use those tests to drive cleanup of ad hoc conversion cases in operators and intrinsics

Suggested modules:

- `src/runtime/conversion.rs`
- `src/runtime/operators.rs`
- `src/semantic/binder.rs`
- `src/runtime/intrinsics.rs`

Exit criteria:

- mixed-type comparisons and assignments stop being a major source of compatibility surprises

#### Runtime Milestone R8: Error-Control Interaction Fidelity

Objective:

- complete the remaining runtime semantics where error handling and control flow interact

Status:

- implemented for the current runtime subset
- current support includes `On Error` handling, `Err` state, `Resume`, `Resume Next`, `Resume
  <label>`, statement-level resume tracking, and cleaner `Err` clearing across resumed and
  internally handled failures

Deliverables:

- full `Resume`
- tighter `Err` lifecycle behavior across nested calls
- correct interaction between runtime errors, labels, and legacy flow constructs

Code tasks:

- extend lowering and VM state to model the remaining `Resume` forms accurately
- audit when `Err` is preserved, cleared, or overwritten
- add regression tests that combine `On Error`, labels, `Resume`, `GoSub`, and external failures
- keep error-state behavior aligned between intrinsic errors, VM errors, and external-call errors

Suggested modules:

- `src/frontend/parser.rs`
- `src/semantic/binder.rs`
- `src/lowering/mod.rs`
- `src/runtime/error_state.rs`
- `src/vm/frame.rs`
- `src/vm/mod.rs`

Exit criteria:

- legacy error-driven control-flow code behaves predictably enough to run without manual
  restructuring

### Recommended Execution Order

Implement the runtime stream in this order:

1. R1: numeric fidelity core
2. R2: full variant semantics
3. R3: null, empty, nothing, and error values
4. R7: comparison and coercion matrix
5. R4: date, currency, and decimal types
6. R5: string storage fidelity
7. R6: array fidelity and bound semantics
8. R8: error-control interaction fidelity

This order hardens the shared coercion core first, then layers the missing scalar types and storage
models on top, and only finishes with the most cross-cutting error/control interactions once the
value model is more trustworthy.

## 3. Standard Library And Intrinsics

Many intrinsic functions are implemented, but coverage is incomplete.

Still missing or partial areas line up closely with the library surface listed in
`docs/vba_library_backlock.md`, especially:

- `Collection`
- constants and enum-backed runtime values
- richer `DateTime`, `Information`, `Interaction`, `Math`, and `Strings` coverage
- `ColorConstants`, `SystemColorConstants`, `KeyCodeConstants`
- `VbCompareMethod`, `VbDateTimeFormat`, `VbDayOfWeek`, `VbFileAttribute`,
  `VbMsgBoxStyle`, `VbMsgBoxResult`, `VbStrConv`, `VbTriState`, and `VbVarType`
- fuller `FileSystem` coverage, especially binary and random-access semantics

Current file I/O is still primarily text-oriented, the enum/constant surface is only partially
modeled, and several library families are present only through a narrow subset of intrinsics.

### Library Milestones

The library stream should be split into focused milestones so intrinsic coverage expands in coherent
 groups rather than as one-off helpers.

#### Library Milestone S1: Core Runtime Constants And Enums

Objective:

- formalize the VB/VBA constant surface so source code can depend on named runtime values instead of
  hard-coded literals

Status:

- implemented
- the VBA constant surface is now registered as a first-class semantic library registry rather than
  a binder-local special case
- current support includes named constants across the planned families: core constants, colors,
  system colors, key codes, compare/date/day/file/message-box/string-conversion/tri-state/variant
  type enums, and runtime-facing values such as `vbObjectError`

Deliverables:

- `Constants`
- `ColorConstants`
- `SystemColorConstants`
- `KeyCodeConstants`
- `VbCompareMethod`
- `VbDateTimeFormat`
- `VbDayOfWeek`
- `VbFileAttribute`
- `VbMsgBoxStyle`
- `VbMsgBoxResult`
- `VbStrConv`
- `VbTriState`
- `VbVarType`

Code tasks:

- choose whether each library constant family is modeled as intrinsic enum symbols, synthetic
  module-level constants, or both
- add symbol registration for the constant sets so binder resolution does not depend on special
  ad hoc name checks
- align numeric values with VB6/VBA semantics and host behavior where they drive runtime logic
- hook the constants into existing intrinsics like `MsgBox`, `StrConv`, `Weekday`, and file
  attribute APIs
- add regression tests that use named constants in ordinary code instead of literal substitutes

Suggested modules:

- `src/semantic/symbols.rs`
- `src/semantic/binder.rs`
- `src/runtime/intrinsics.rs`
- `src/runtime/file_system.rs`

Exit criteria:

- common VBA code that refers to built-in constant names binds and executes without having to
  rewrite them into integer literals

#### Library Milestone S2: DateTime Library Completion

Objective:

- finish the large date/time function family on top of the now-hardened `Date` runtime model

Status:

- implemented for the current runtime subset
- current support includes `Date`, `Now`, `Time`, `DateValue`, `TimeValue`, `DateAdd`,
  `DateDiff`, `DatePart`, `DateSerial`, `TimeSerial`, `Day`, `Month`, `Year`, `Hour`,
  `Minute`, `Second`, `Weekday`, `WeekdayName`, `MonthName`, `Timer`, and `FormatDateTime`

Deliverables:

- `DateAdd`
- `DateDiff`
- `DatePart`
- `DateSerial`
- `TimeSerial`
- `Day`
- `Month`
- `Year`
- `Hour`
- `Minute`
- `Second`
- `Weekday`
- `WeekdayName`
- `MonthName`
- `Timer`
- `FormatDateTime`

Code tasks:

- define interval parsing and rounding rules for date arithmetic functions
- implement calendar component extraction and name-formatting rules with VBA-compatible defaults
- align optional-argument behavior with the existing binder/intrinsic calling conventions
- decide and document pragmatic scope boundaries such as locale-sensitive naming and calendar mode
- add matrix tests for date math, component extraction, and formatting interactions with `Variant`

Suggested modules:

- `src/runtime/date.rs`
- `src/runtime/intrinsics.rs`
- `src/runtime/conversion.rs`
- `src/semantic/binder.rs`

Exit criteria:

- ordinary VBA date-manipulation code runs against the native date helpers instead of requiring
  custom wrappers or source rewrites

#### Library Milestone S3: String And Formatting Library Completion

Objective:

- close the remaining gap in string-processing and user-visible formatting behavior

Status:

- implemented for the current runtime subset
- current support now includes `Format`, `FormatNumber`, `FormatPercent`, `FormatCurrency`,
  `StrConv`, and compare-mode handling through the current string intrinsic surface, alongside the
  existing fixed-length storage and `&` concatenation support

Deliverables:

- `Format`
- `FormatNumber`
- `FormatPercent`
- `FormatCurrency`
- `StrConv`
- fuller `Strings` compatibility across edge cases and option flags

Code tasks:

- implement format-string parsing for the most common numeric/date/string patterns first
- extend `StrConv` beyond the current unsupported stub, including `VbStrConv` flag handling
- audit string intrinsics for option-driven behaviors such as compare mode and locale-neutral
  case-conversion expectations
- keep the new formatting surface aligned with fixed-length strings, embedded NUL handling, and
  `Variant` inputs
- add regression tests for formatting output, compare modes, and `StrConv` flag combinations

Suggested modules:

- `src/runtime/intrinsics.rs`
- `src/runtime/conversion.rs`
- `src/runtime/date.rs`
- `src/runtime/reference_cell.rs`

Exit criteria:

- string-heavy VBA code that depends on formatting helpers and conversion flags behaves credibly
  without helper shims outside the interpreter

#### Library Milestone S4: Information And Interaction Surface

Objective:

- complete the host-facing introspection and user-interaction functions that VBA code expects

Status:

- implemented for the current runtime subset
- current support includes `TypeName`, `VarType`, `Is*` helpers, `Choose`, `Switch`, `IIf`,
  `MsgBox`, `InputBox`, `Shell`, `Command`, and `Environ`, with common `MsgBox` button/result
  semantics aligned to the built-in VB enum surface

Deliverables:

- fuller `Information` behavior where intrinsic results still diverge from VBA expectations
- `Interaction` helpers such as `Choose`, `Switch`, and other control-oriented runtime functions
- tighter `MsgBox` and `InputBox` option/result semantics using the VB enum surface

Code tasks:

- group the existing ad hoc information helpers into a clearer runtime family and audit edge cases
- implement `Choose`, `Switch`, and related control intrinsics with VB6 argument-evaluation rules
- align dialog options and return values with the planned `VbMsgBoxStyle` and `VbMsgBoxResult`
  constants
- define deterministic test behavior for host-interactive calls while preserving the real GUI path
- add end-to-end tests for mixed host/runtime interaction patterns

Suggested modules:

- `src/runtime/intrinsics.rs`
- `src/runtime/dialog.rs`
- `src/semantic/symbols.rs`
- `src/vm/mod.rs`

Exit criteria:

- ordinary VBA macros that rely on common information and interaction helpers run without being
  rewritten around missing runtime pieces

#### Library Milestone S5: Collection Class And Container Semantics

Objective:

- provide the canonical built-in `Collection` object instead of expecting users to emulate it with
  custom classes

Status:

- implemented for the current runtime subset
- current support includes a built-in `Collection` object with `Add`, `Remove`, `Item`, `Count`,
  key-based and index-based lookup, insertion ordering, and `For Each` compatibility
- remaining gap: the runtime object exists, but declarable/binder-visible `Collection` type support
  in larger projects is still incomplete and is tracked with `L8`

Deliverables:

- built-in `Collection` class
- key-based and index-based item access
- add/remove/count semantics
- `For Each` compatibility over the built-in collection

Code tasks:

- decide whether `Collection` is represented as a native runtime object or as a synthetic class
  backed by a special adapter
- implement `Add`, `Remove`, `Item`, and `Count` with VBA-compatible argument patterns
- support optional keys, insertion ordering, and duplicate-key/error behavior
- make the object interoperate with the current `For Each` pipeline and late-bound future work
- add behavioral tests for indexing, keyed lookup, mutation, and iteration

Suggested modules:

- `src/runtime/object.rs`
- `src/runtime/internal_object_adapter.rs`
- `src/runtime/intrinsics.rs`
- `src/vm/mod.rs`

Exit criteria:

- VBA code that depends on `Collection` can execute directly without replacing it with
  project-defined container classes

#### Library Milestone S6: Math And Financial Function Completion

Objective:

- finish the remaining computational helpers expected by business-oriented VB6/VBA code

Status:

- implemented for the current runtime subset
- current support now includes the remaining planned finance functions plus common color/math
  helpers such as `RGB` and `QBColor`

Deliverables:

- remaining `Math` helpers not yet modeled precisely
- `DDB`
- `FV`
- `PV`
- `Pmt`
- `PPmt`
- `IPmt`
- `Rate`
- `NPer`
- `NPV`
- `IRR`
- `MIRR`
- `SLN`
- `SYD`

Code tasks:

- implement the financial functions with documented numeric tolerances and convergence behavior
- align return types with the runtime numeric model, especially `Double`, `Currency`, and `Variant`
- reuse the hardened coercion rules so argument preparation is consistent with the scalar runtime
- add targeted tests for representative amortization and depreciation scenarios
- explicitly document any pragmatic deviations if exact VB6 numeric behavior is still out of scope

Suggested modules:

- `src/runtime/intrinsics.rs`
- `src/runtime/operators.rs`
- `src/runtime/conversion.rs`

Exit criteria:

- common spreadsheet-style finance calculations can execute in the interpreter without offloading
  the missing functions to host-side wrappers

#### Library Milestone S7: Full VB FileSystem Runtime Model

Objective:

- move from the current text-oriented file support to a fuller VB6/VBA file runtime

Status:

- implemented for the current runtime subset
- current support now includes binary and random `Open` modes, native `Get` / `Put` statement
  syntax, mode-aware `Seek` / `Loc` / `EOF`, `FileAttr`, `FileDateTime`, `GetAttr`, and
  `SetAttr`, alongside the earlier text-mode file helpers
- current host limitation: `SetAttr` is intentionally narrow and only guarantees `vbNormal` /
  `vbReadOnly` transitions in the portable runtime path

Deliverables:

- richer `FileSystem` compatibility
- binary-mode and random-mode semantics
- `Get` / `Put`
- `FileAttr`
- `FileDateTime`
- `GetAttr`
- `SetAttr`
- stronger `VbFileAttribute` integration

Code tasks:

- model VB file modes explicitly instead of treating open handles as mostly text streams
- implement record-oriented `Get` / `Put` semantics for primitives, fixed-length strings, arrays,
  and UDT-backed payloads where feasible
- align `Seek`, `Loc`, and `EOF` behavior to the specific file mode
- add attribute and metadata helpers with clear host limitations where Windows-only behavior is
  assumed
- add round-trip tests for text, binary, and random-access scenarios

Suggested modules:

- `src/runtime/file_system.rs`
- `src/runtime/intrinsics.rs`
- `src/runtime/reference_cell.rs`
- `src/runtime/record.rs`

Exit criteria:

- file-heavy VB6/VBA code no longer has to be restricted to text-mode examples to run correctly

#### Library Milestone S8: Library Surface Consolidation And Compatibility Harness

Objective:

- prevent the library surface from turning into a growing set of disconnected intrinsic patches

Status:

- implemented for the current runtime subset
- intrinsic family metadata and shared return-type classification now live in one place instead of
  being duplicated across binder and VM tables
- the library backlog document now includes an explicit implemented / partial / unsupported status
  table, and the VM test suite includes family smoke tests aligned to sections `S1` through `S7`
- remaining gap: library exposure is still not fully unified with language/project binding for
  qualified runtime namespaces such as `VBA.*`, universal `Err`/helper visibility, and declarable
  built-in object types

Deliverables:

- grouped library registration by family
- explicit status table for implemented vs partial vs unsupported library calls
- compatibility tests aligned to the library chapters above

Code tasks:

- refactor intrinsic registration and return-type tables so library families are easier to audit
- add library-family smoke tests instead of only isolated intrinsic regressions
- link unsupported functions to deliberate runtime diagnostics rather than silent stubs
- keep `docs/vba_library_backlock.md` and this backlog section synchronized as implementation moves

Suggested modules:

- `src/semantic/symbols.rs`
- `src/semantic/binder.rs`
- `src/runtime/intrinsics.rs`
- `docs/vba_library_backlock.md`

Exit criteria:

- library coverage can be measured and expanded systematically instead of relying on memory and
  scattered tests

## 4. COM Automation And Late Binding

The codebase has an adapter boundary for future COM work, but not a complete COM implementation.

Still missing:

- real `IDispatch` late binding
- COM object creation and invocation
- default members through COM automation
- typelib-style interop behavior
- Office/VBA-style automation compatibility
- event sinks and callback wiring for COM objects

This is one of the largest remaining compatibility gaps.

### COM Milestones

The COM stream should be split into explicit runtime and host milestones so the interpreter does
not blur together:

- internal object dispatch
- COM automation dispatch
- host object-model conveniences
- event sink wiring

The existing adapter boundary in `src/runtime/object_adapter.rs`,
`src/runtime/internal_object_adapter.rs`, and `src/runtime/com_adapter_contract.rs` is the right
starting point, but it is still too narrow for real automation compatibility.

#### COM Milestone C1: Unified Object Adapter Surface

Objective:

- turn the current internal-object adapter boundary into a runtime-wide dispatch contract that can
  serve both internal classes and external COM objects

Status:

- implemented for the current internal-object scope
- the runtime now has one shared adapter surface for get / set / invoke resolution, default-member
  naming, and builtin-object member dispatch for internal objects such as `Collection`
- COM-backed objects are still pending, but the adapter boundary is now wide enough that future COM
  work can target the same dispatch concepts instead of separate field-only and invoke-only paths

Deliverables:

- one shared object-dispatch abstraction
- support for get / set / invoke through the same runtime path
- default-member lookup through the adapter surface
- explicit distinction between early-bound internal dispatch and late-bound adapter dispatch

Code tasks:

- expand the adapter contract beyond simple property get/set to include invocation, indexed access,
  and default-member resolution
- align the internal object adapter to the richer contract so COM and internal objects share the
  same VM entry points where possible
- define a runtime-owned representation for dispatch failures, missing members, and unsupported
  automation shapes
- keep the contract narrow enough that COM specifics do not leak into the core VM instruction set

Suggested modules:

- `src/runtime/object_adapter.rs`
- `src/runtime/internal_object_adapter.rs`
- `src/runtime/com_adapter_contract.rs`
- `src/runtime/object.rs`
- `src/vm/mod.rs`

Exit criteria:

- internal and external object-like values can be dispatched through one coherent runtime boundary
  instead of bespoke call paths

#### COM Milestone C2: COM Object References And Lifetime Model

Objective:

- introduce a first-class runtime representation for COM-backed object references that can coexist
  with internal objects and `Nothing`

Status:

- implemented for the current runtime storage scope
- the runtime can now carry COM-backed object references as first-class `Object` values alongside
  interpreter-owned objects, with preserved `Nothing` semantics, `Variant(Object)` integration,
  identity-based comparison behavior, and explicit rejection from the internal-object adapter path

Deliverables:

- COM-backed object reference type
- lifetime and ownership rules for automation objects
- integration with `Value::Object` / `Variant(Object)`
- consistent `Nothing` / COM object comparison and inspection behavior

Code tasks:

- define the runtime wrapper for COM automation objects and decide where reference counting lives
- separate internal-object storage from COM-object storage while preserving the existing `Object`
  surface for most consumers
- define object identity semantics for comparison, assignment, and `IsObject` / `TypeName`
- ensure COM-backed values integrate with `Variant`, error handling, and assignment coercions

Suggested modules:

- `src/runtime/value.rs`
- `src/runtime/object.rs`
- `src/runtime/com_adapter_contract.rs`
- `src/runtime/conversion.rs`
- `src/runtime/operators.rs`

Exit criteria:

- the runtime can safely store, pass, and compare COM-backed object references without pretending
  they are internal class instances

#### COM Milestone C3: `IDispatch` Invocation Core

Objective:

- implement the minimum automation engine needed to invoke COM objects dynamically through
  `IDispatch`

Status:

- implemented for the current adapter/runtime-dispatch scope
- the runtime now has a COM-style member resolution and invocation contract with explicit
  property-get / property-let / property-set / method-invoke distinctions, VM routing through
  COM-backed object adapters, argument packaging as runtime `Value` vectors, result extraction,
  and default-member invocation through the same dispatch path

Deliverables:

- `GetIDsOfNames`-style member resolution
- `IDispatch::Invoke` support for property get / property put / method calls
- argument packaging and result extraction
- VB-compatible default-member invocation path

Code tasks:

- implement the Windows-side dispatch bridge for dynamic member access
- map current runtime values to and from COM automation value representations
- define how named arguments, optional arguments, and missing arguments are translated for COM
  calls
- model the distinction between property get, property let/set, and method invoke in the adapter
  layer
- add deliberate runtime diagnostics for unsupported automation types or invocation flags

Suggested modules:

- `src/runtime/com_adapter_contract.rs`
- `src/runtime/object_adapter.rs`
- `src/runtime/value.rs`
- `src/runtime/conversion.rs`
- `src/vm/mod.rs`

Exit criteria:

- late-bound automation calls on ordinary `IDispatch` objects execute through the runtime instead
  of failing as unsupported members

#### COM Milestone C4: Late-Bound Language Surface

Objective:

- teach the binder, lowering, and VM to route object expressions that cannot be resolved early into
  the COM/adapter late-binding path

Status:

- implemented in the current adapter/runtime scope

Deliverables:

- late-bound member access
- late-bound method calls
- late-bound assignment/property set
- better handling for default members and indexer-style calls on automation objects

Code tasks:

- extend binding so unresolved object members can be intentionally lowered as late-bound
  operations instead of being rejected immediately
- add bound-node and lowering support for “invoke by name” operations
- ensure assignment, call, and expression contexts preserve enough information for the runtime to
  choose get/set/invoke correctly
- align late-bound error behavior with `On Error` and the `Err` object surface

Suggested modules:

- `src/semantic/bound.rs`
- `src/semantic/binder.rs`
- `src/lowering/mod.rs`
- `src/bytecode/instruction.rs`
- `src/vm/mod.rs`

Exit criteria:

- object-heavy VBA code that depends on automation-style late binding can compile and execute
  without being rewritten into early-bound wrappers

#### COM Milestone C5: COM Creation And Host Integration

Objective:

- support creation and acquisition of COM automation objects in the same places real VBA/VB6 code
  expects them

Status:

- implemented in the current host-injected automation scope

Deliverables:

- object creation path for automation servers
- host acquisition path for common built-in automation objects
- runtime hook points for project/host-specific COM exposure

Code tasks:

- decide whether COM object creation is exposed first through `CreateObject`, `GetObject`, host
  globals, or some combination
- add runtime APIs for host-provided object factories so Office-style hosts can inject
  `Application`-like roots later
- define security and failure behavior for out-of-process object creation
- keep host-global automation access separate from the pure language/runtime core

Suggested modules:

- `src/runtime/intrinsics.rs`
- `src/runtime/com_adapter_contract.rs`
- `src/host/mod.rs`
- `src/host/project.rs`

Exit criteria:

- the interpreter can create or receive external COM automation objects through deliberate runtime
  APIs instead of only manipulating internal classes

#### COM Milestone C6: Automation Value Marshaling Fidelity

Objective:

- close the largest gaps in converting between VB runtime values and COM automation values

Status:

- implemented in the current automation value scope

Deliverables:

- VARIANT-like marshaling coverage for the supported automation subset
- better string, numeric, date, boolean, and missing/null value translation
- object and by-reference marshaling paths where they are practical

Code tasks:

- define the supported automation type matrix and explicit unsupported cases
- align `Variant`, `Null`, `Empty`, `Nothing`, date, currency, and string behavior with COM
  marshaling expectations
- decide how far to go on by-reference marshaling for scalar values before arrays and complex
  structs are attempted
- add targeted tests for round-tripping common automation arguments and return values

Suggested modules:

- `src/runtime/value.rs`
- `src/runtime/conversion.rs`
- `src/runtime/operators.rs`
- `src/runtime/com_adapter_contract.rs`

Exit criteria:

- common automation calls can pass arguments and consume return values without ad hoc wrappers or
  widespread type mismatches

#### COM Milestone C7: Type Information And Early-Bound COM Paths

Objective:

- move beyond pure late binding by using COM type information where available

Status:

- implemented in the current host-supplied metadata scope
- remaining gap: real project-driven type-library/reference ingestion is still not in place, so
  declarable Office/reference types such as `Range`, `Worksheet`, `VbCompareMethod`, and similar
  typelib-backed names still depend on later host/reference work

Deliverables:

- type-information lookup
- optional early-bound dispatch metadata
- better signatures for COM methods, properties, enums, and optional parameters

Code tasks:

- investigate whether to consume typelibs directly, cache extracted metadata, or expose a narrower
  host-supplied metadata layer first
- use discovered signatures to improve binder-time argument checking and lowering
- align default members, enum values, and property kinds with typelib metadata where available
- keep this optional so raw `IDispatch` late binding still works without full typelib support

Suggested modules:

- `src/semantic/binder.rs`
- `src/semantic/symbols.rs`
- `src/runtime/com_adapter_contract.rs`
- `src/host/mod.rs`

Exit criteria:

- automation objects with available type information can be bound and invoked more accurately than
  through stringly late binding alone

#### COM Milestone C8: Event Sinks And Callback Wiring

Objective:

- support COM-originated events so automation-heavy applications can react to external object
  callbacks

Status:

- implemented in the current queued-event COM adapter scope

Deliverables:

- COM event sink registration
- callback routing into VB procedure handlers
- lifecycle rules for subscribing and unsubscribing

Code tasks:

- model COM event subscriptions separately from the current internal `WithEvents` mechanism while
  reusing as much runtime event plumbing as possible
- route incoming COM callbacks to VB handlers using the existing procedure/event infrastructure
- define cleanup behavior so event subscriptions do not outlive interpreter objects
- add host/runtime diagnostics for unsupported event interface shapes

Suggested modules:

- `src/runtime/com_adapter_contract.rs`
- `src/vm/thread_context.rs`
- `src/vm/mod.rs`
- `src/runtime/object.rs`

Exit criteria:

- COM objects that expose event callbacks can drive VB handlers through a deliberate event-sink
  pipeline rather than being read-only automation roots

#### COM Milestone C9: Office/VBA Automation Compatibility Layer

Objective:

- make the raw COM engine useful for real VBA-style automation scenarios such as Office object
  models

Status:

- implemented in the current host-global Office-style automation scope

Deliverables:

- host conventions for `Application`-style roots
- better handling for default members and collection semantics common in Office automation
- compatibility tests against representative Office/VBA interaction patterns

Code tasks:

- identify the recurring object-model assumptions in Office-style automation code and codify them
  as runtime or host-layer conventions
- align collection access, default properties, and optional-argument behavior with common Office
  automation usage
- keep host-specific conveniences outside the core dispatch engine where possible
- add compatibility samples that exercise automation-heavy macro patterns

Suggested modules:

- `src/host/mod.rs`
- `src/runtime/com_adapter_contract.rs`
- `src/runtime/intrinsics.rs`
- `src/vm/mod.rs`

Exit criteria:

- representative automation-oriented macro code can execute against host-provided COM object
  models without being reduced to narrow smoke tests

### Recommended COM Execution Order

The most practical order for section 4 is:

1. `C1` unified object adapter surface
2. `C2` COM object references and lifetime model
3. `C3` `IDispatch` invocation core
4. `C4` late-bound language surface
5. `C6` automation value marshaling fidelity
6. `C5` COM creation and host integration
7. `C7` type information and early-bound COM paths
8. `C8` event sinks and callback wiring
9. `C9` Office/VBA automation compatibility layer

## 5. VB6 Host And Application Model

The current host supports code-only `.vbp` projects.

Full VB6 compatibility still needs:

- `.frm` parsing
- `.frx` resource handling
- forms and controls
- startup forms
- event wiring
- menus
- designer property loading
- component/reference loading
- project-level runtime behavior closer to the VB6 IDE/runtime host

This is another major missing subsystem.

### Host Milestones

The host stream should stay separate from:

- the core language/parser pipeline
- the value/runtime fidelity work
- COM automation itself

The goal here is to add the VB6 application shell around the existing interpreter without
smearing designer, form, and lifecycle semantics into the core VM.

The current host code in `src/host/mod.rs`, `src/host/project.rs`, and `src/host/vbp.rs`
already provides the first code-only project loader and is the right base to extend.

#### Host Milestone H1: Richer `.vbp` Project Model

Objective:

- move from a code-only `.vbp` loader to a real VB6 project-definition model

Status:

- implemented in the current parsed-but-not-runnable project-model scope
- current support includes `Module=`, `Class=`, `Form=`, `Reference=`, `Object=`,
  resource entries such as `ResFile32=`, startup-mode modeling for `Sub Main`,
  startup forms, and other preserved startup objects, project-level setting capture,
  and specific host diagnostics for parsed project features that are not yet executable
- remaining gap: merged compilation still flattens some project/class namespaces too aggressively in
  larger projects, which can surface as duplicate constants/procedures and missed cross-class type
  names

Deliverables:

- fuller `.vbp` parsing
- project metadata capture
- references/components/resource entries preserved in the host model
- startup-object handling that can represent `Sub Main` and startup forms

Code tasks:

- extend `ProjectDefinition` so it can represent forms, references, components, resources,
  startup mode, and project-level settings without immediately executing them
- parse additional `.vbp` keys such as `Form=`, `Reference=`, `Object=`, `ResFile32=`,
  compatibility/version fields, and compilation-affecting project options
- normalize project paths and logical names consistently across module, class, form, and resource
  entries
- keep unsupported entries in the model even before execution support exists, so diagnostics can
  be precise instead of lossy
- define deliberate host diagnostics for project features that are parsed but not yet runnable
- preserve logical class/module identity strongly enough that later compile stages can resolve
  project-local type names without flattening unrelated members into one namespace

Suggested modules:

- `src/host/vbp.rs`
- `src/host/project.rs`
- `src/host/mod.rs`

Exit criteria:

- the host can load and describe real VB6 project files without collapsing everything outside
  `.bas` and `.cls` into generic unsupported-file errors

#### Host Milestone H2: `.frm` Text Parsing

Objective:

- parse VB6 form files as structured designer documents instead of rejecting them outright

Status:

- implemented in the current parse-and-merge host scope
- `.frm` files now load as structured designer documents with nested control/property metadata,
  separate attribute/code-behind capture, and code-behind integration into the existing class
  compile path
- remaining gap: forms are parsed and compiled as host documents, but they are not yet executable as
  runtime UI objects until later host milestones

Deliverables:

- `.frm` parser
- structured form metadata model
- extraction of code-behind versus designer sections
- stable diagnostics for malformed or unsupported form syntax

Code tasks:

- define AST/data structures for form-level metadata, control declarations, nested controls,
  menus, and code-behind sections
- parse the designer portion of `.frm` files separately from the embedded VB code module
- preserve control names, types, indices, geometry, property blocks, and event-relevant metadata
- integrate form code-behind into the existing module/class compile path without losing designer
  context
- support explicit unsupported diagnostics for control/property syntaxes that are parsed but not
  yet executable

Suggested modules:

- `src/host/mod.rs`
- `src/host/project.rs`
- new `src/host/frm.rs`
- existing frontend parse entrypoints for code-behind integration

Exit criteria:

- `.frm` files can be loaded into a structured host model with separate designer and code-behind
  data, even before full control execution exists

#### Host Milestone H3: `.frx` Resource Loading

Objective:

- support the binary resource sidecar files that real VB6 forms depend on for persisted assets

Status:

- implemented in the current sidecar-load host scope
- `.frm` resource references such as `"form1.frx":0000` now parse into typed designer metadata, the
  host loads referenced `.frx` files, and referenced offsets decode through a reusable resource
  container for common length-prefixed payload shapes
- remaining gap: resources are loaded and addressable, but later form/control milestones still need
  to consume those payloads for actual UI/control initialization semantics

Deliverables:

- `.frx` loader
- addressable resource lookup API
- decoding path for common persisted control payloads used by forms

Code tasks:

- define a resource container model keyed by `.frm` references into `.frx`
- load and expose binary blobs used for images, icons, list data, and persisted control state
- keep resource access lazy where practical so opening a project does not eagerly decode
  everything
- define diagnostics for missing or corrupt `.frx` entries that can be surfaced at compile or host
  initialization time
- keep the resource layer reusable by future form, control, and menu initialization work

Suggested modules:

- `src/host/project.rs`
- new `src/host/frx.rs`
- later host/runtime control-initialization modules

Exit criteria:

- form/resource pairs can be loaded without losing the persisted binary data required to construct
  controls faithfully

#### Host Milestone H4: Form And Control Runtime Model

Objective:

- introduce the runtime representation for forms and controls that will sit above the VM/object
  system

Status:

- implemented in the current host-object scope

Deliverables:

- runtime form instance model
- runtime control instance model
- base property/state surface for common VB6 controls
- form/control object exposure into VB code

Code tasks:

- decide whether forms and controls are native runtime objects, synthetic class-backed objects, or
  adapter-backed host objects
- define common host/runtime metadata for `Name`, parent/child relationships, lifetime, and
  window/control visibility
- implement the minimum common control surface for forms, command buttons, text boxes, labels,
  frames, check boxes, option buttons, timers, list controls, and image-bearing controls
- expose form and control objects through the existing object/value system without entangling them
  with COM automation internals
- define a runtime storage model for control arrays to support future event and indexing behavior

Suggested modules:

- `src/runtime/object.rs`
- `src/runtime/object_adapter.rs`
- `src/host/mod.rs`
- new host/runtime UI modules for forms and controls

Exit criteria:

- the host can create runtime form/control objects from parsed designer metadata and expose them to
  VB code as stable object instances

#### Host Milestone H5: Startup Forms And Application Lifecycle

Objective:

- model VB6 application startup and shutdown behavior instead of only executing an entry-point
  procedure

Status:

- implemented in the current startup-form lifecycle scope

Deliverables:

- startup-form execution path
- application lifecycle model
- load/show/unload/terminate sequencing
- distinction between `Sub Main` startup and form startup projects

Code tasks:

- extend project startup handling beyond the current `entry_point` string so it can represent
  startup forms and lifecycle decisions
- define host initialization order for module state, form predeclared instances, and startup
  object creation
- add lifecycle hooks for load/show/activate/unload/terminate behavior in the host runtime
- ensure shutdown semantics work when forms close, code calls `Unload`, or the startup routine
  exits
- keep CLI/code-only execution working as a narrow host mode rather than forcing all projects
  through GUI startup

Suggested modules:

- `src/host/mod.rs`
- `src/host/project.rs`
- `src/vm/thread_context.rs`
- new host lifecycle modules

Exit criteria:

- both `Sub Main` projects and startup-form projects can boot and shut down through a deliberate
  VB6-style host lifecycle

#### Host Milestone H6: Designer Property Loading And Menus

Objective:

- turn parsed designer metadata into initialized form, control, and menu state

Status:

- implemented in the current designer-property and menu scope

Deliverables:

- designer property application layer
- menu model and runtime exposure
- property coercion/validation for common VB6 designer values

Code tasks:

- map `.frm` property names and persisted values onto runtime form/control state
- reuse existing runtime coercion rules where possible so designer property application behaves
  like VB assignment instead of a separate ad hoc system
- define menu structures, parent/child hierarchy, captions, shortcuts, checked/enabled/visible
  state, and click-event identity
- support persisted binary-backed properties that depend on `.frx` lookups
- add diagnostics for unsupported controls and unsupported designer properties with file/location
  context

Suggested modules:

- `src/host/frm.rs`
- `src/host/frx.rs`
- new menu/control initialization modules
- `src/runtime/conversion.rs`

Exit criteria:

- forms created from `.frm` data carry their designed properties and menus instead of only their
  code-behind

#### Host Milestone H7: Event Wiring And Control Arrays

Objective:

- connect the host-side UI object model to VB6's event-driven programming surface

Status:

- implemented in the current host-session and control-array scope
- current support includes synthesized control-array host objects for duplicate designer control
  names, deduplicated code-behind control fields, host-triggered event dispatch into
  `Form_*`, `control_Click`, `control_Change`, and menu handlers, and indexed control-array
  routing through `cmdItem_Click(Index)`
- remaining gap: this is a deliberate host event surface, not a real interactive window/message
  pump yet, so event generation is still driven through the host session/runtime API instead of a
  native GUI loop

Deliverables:

- host-side event registration
- dispatch from form/control actions into VB handlers
- control array runtime model
- indexed event routing for control arrays

Code tasks:

- reuse and extend the current internal event pipeline so host-generated UI events can call VB
  procedures consistently
- map VB6 naming conventions and generated members onto form/control handler resolution
- implement control-array identity, index storage, and per-index event dispatch
- support menu events, form lifecycle events, and common control interaction events
- align event error behavior with `On Error`, modal dialogs, and host shutdown rules

Suggested modules:

- `src/runtime/object.rs`
- `src/vm/mod.rs`
- `src/vm/thread_context.rs`
- new host event-routing modules

Exit criteria:

- representative VB6 form code with click/load/unload/change events and control arrays can
  execute through the host instead of being limited to code-only samples

#### Host Milestone H8: Project References, Components, And Compatibility Host Layer

Objective:

- close the remaining gap between “forms can run” and “a real VB6 project host exists”

Status:

- implemented in the current compatibility-host scope
- current support includes resolved project reference/component/resource modeling without
  unconditional compile failure, explicit diagnostics for missing component/resource paths, host
  globals such as `Forms`, `App`, and `Screen`, representative multi-form compatibility tests, and
  a reusable `HostSession` harness for startup plus host-driven event execution
- remaining gap: project/class/module namespace isolation is improved at the host layer, but the
  merged compilation model can still flatten some large-project symbol spaces more aggressively than
  a true per-class/per-project VB6 compiler would

Deliverables:

- project reference/component loading model
- host support for common VB6 runtime conventions and predeclared instances
- compatibility diagnostics for unsupported external controls/components
- representative end-to-end host compatibility harness
- project-scale namespace isolation across modules, classes, references, and host-provided types

Code tasks:

- model project references and components distinctly from COM automation objects so the host can
  report missing dependencies and expose available ones intentionally
- define predeclared-instance behavior for forms and selected designer objects
- decide how built-in VB6 runtime globals such as `App`, `Forms`, `Screen`, and printer-like host
  surfaces should be modeled
- add compatibility fixtures for multi-form projects, menus, resources, startup forms, and common
  intrinsic host interactions
- keep unsupported ActiveX/custom-control scenarios explicit instead of silently degrading them
- preserve project/class/module namespaces through compilation so duplicate names in different class
  files do not collapse into one global symbol scope

Suggested modules:

- `src/host/project.rs`
- `src/host/mod.rs`
- `src/runtime/intrinsics.rs`
- future host-global/runtime-surface modules

Exit criteria:

- the host can load and execute representative multi-form VB6 projects with explicit diagnostics
  for the remaining unsupported dependency classes

### Recommended Host Execution Order

The most practical order for section 5 is:

1. `H1` richer `.vbp` project model
2. `H2` `.frm` text parsing
3. `H3` `.frx` resource loading
4. `H4` form and control runtime model
5. `H6` designer property loading and menus
6. `H5` startup forms and application lifecycle
7. `H7` event wiring and control arrays
8. `H8` project references, components, and compatibility host layer

## 6. External DLL / FFI Coverage

External declarations now work for a useful subset of WinAPI calls.

The current runtime supports:

- source-level `Declare Function` / `Declare Sub`
- `Lib` and optional `Alias`
- x86_64 Windows execution through the current external-call bridge
- integer/long/boolean returns
- ANSI and UTF-16 string arguments
- fixed-length string buffer write-back for common WinAPI patterns
- limited `ByRef` support for scalar cells and temporary scalar arguments on external calls

The current external-call runtime is intentionally narrow and should not yet be treated as complete
VB6 interop.

### FFI Milestones

The FFI stream should stay separate from:

- the core parser/binder pipeline
- the VB runtime type-fidelity work
- COM automation proper

The goal here is to broaden `Declare` compatibility and native-call marshalling without smearing
platform ABI details into the rest of the interpreter.

The current implementation in `src/runtime/external.rs`, plus the related parser/binder handling in
`src/frontend/parser.rs` and `src/semantic/binder.rs`, is the right base to extend.

#### FFI Milestone F1: `Declare` Signature Surface Completion

Objective:

- close the missing source-level declaration forms so more Win32/VBA declarations parse and bind
  faithfully

Status:

- implemented in the current `Any` and declaration-typing scope
- current support includes `Declare`, `Lib`, `Alias`, `PtrSafe`, standard parameter lists,
  explicit `Any` handling in external signatures, and deliberate diagnostics when `Any` is used
  outside `Declare`
- remaining gap: fuller pointer-shaped declaration forms and richer Windows/VBA-specific alias
  fidelity still need later FFI milestones

Deliverables:

- `Any` in parameter and return positions where VB6 permits it
- fuller pointer-oriented declaration forms
- clearer modeling of external ABI-affecting type aliases and modifiers

Code tasks:

- extend the parser and AST where necessary so remaining `Declare` syntax variants do not collapse
  into generic type names
- model `Any` explicitly in symbol/type metadata instead of pretending it is an ordinary VB value
  type
- decide how pointer-sized aliases and platform-dependent declaration shapes are represented in the
  binder and runtime bridge
- keep unsupported declaration shapes explicit and diagnostic-driven instead of silently binding them
  as the wrong scalar type

Suggested modules:

- `src/frontend/parser.rs`
- `src/frontend/ast.rs`
- `src/semantic/symbols.rs`
- `src/semantic/binder.rs`
- `src/semantic/types.rs`

Exit criteria:

- representative Win32/VBA declarations parse and bind without being rewritten into the current
  narrower scalar subset

#### FFI Milestone F2: Scalar And Floating-Point ABI Completion

Objective:

- make the native-call ABI bridge support the remaining primitive argument and return classes that
  ordinary APIs use

Status:

- implemented in the current Windows x64 scalar ABI scope
- current support includes integer/long/boolean/single/double/date/currency scalar lanes for the
  direct external-call bridge
- explicit remaining constraint: `Decimal` still does not map to a native scalar ABI lane in the
  current runtime, so it remains unsupported here

Deliverables:

- floating-point arguments
- floating-point returns
- broader scalar return coverage aligned with VB declaration types

Code tasks:

- extend argument marshalling and return decoding beyond the current integer-only call surface
- align external ABI coercion with the runtime conversion rules already used by normal VB execution
- add tests for mixed scalar signatures, sign handling, width handling, and return coercion
- keep architecture constraints explicit where ABI calling convention details differ

Suggested modules:

- `src/runtime/external.rs`
- `src/runtime/conversion.rs`
- `src/runtime/value.rs`
- `src/vm/mod.rs`

Exit criteria:

- native scalar APIs that use integer, boolean, and floating-point shapes execute through the bridge
  without ad hoc wrapper code

#### FFI Milestone F3: String, Buffer, And Pointer Interop

Objective:

- support the richer pointer-and-buffer call patterns that dominate Windows API usage

Status:

- implemented in the current Windows x64 pointer-helper scope
- current support includes ANSI/UTF-16 string arguments, fixed-length string buffers, string-return
  decoding where practical, and runtime pointer helpers for `VarPtr`, `StrPtr`, and `ObjPtr`
- explicit remaining gap: pointer arithmetic, descriptor-level string/object internals, and
  first-class pointer types are still outside the current runtime model

Deliverables:

- string-return support where practical
- `VarPtr`, `StrPtr`, `ObjPtr`
- broader `ByVal` pointer-expression forms
- richer pointer and opaque-handle scenarios

Code tasks:

- define a deliberate runtime representation for raw native pointers so they do not masquerade as
  ordinary VB numerics without context
- add intrinsic or builtin support for pointer-extraction helpers such as `VarPtr`, `StrPtr`, and
  `ObjPtr`
- extend external marshalling so pointer-valued arguments can be passed safely by declaration mode
  and value category
- decide how much pointer arithmetic or opaque-handle manipulation should be permitted directly in
  the VB runtime model

Suggested modules:

- `src/runtime/external.rs`
- `src/runtime/intrinsics.rs`
- `src/runtime/value.rs`
- `src/semantic/binder.rs`
- `src/vm/mod.rs`

Exit criteria:

- common WinAPI buffer and pointer-based declarations can execute without relying only on fixed
  string special cases

#### FFI Milestone F4: Arrays, Variants, Objects, And Record Marshalling

Objective:

- expand the bridge beyond primitive/scalar calls so structured VB values can participate in native
  interop deliberately

Status:

- implemented in the current structured-ByRef marshalling scope

Deliverables:

- array argument/return support where VB6 conventions make sense
- `Variant` marshalling
- object/interface marshalling where compatible with the runtime object model
- UDT/record marshalling

Current implemented scope:

- `ByRef Variant` marshalling for the current scalar-compatible subset
- `ByRef` UDT/record marshalling for deterministic scalar and nested-UDT layouts
- `ByRef` one-dimensional scalar array marshalling with writeback
- object/interface pointer marshalling for `Nothing` and COM-backed object references

Current deliberate limits:

- structured return values remain unsupported
- `ByVal` UDT and array marshalling remain unsupported
- internal/host objects do not marshal directly as native interface pointers
- string-bearing variants and UDT string fields remain unsupported in the native bridge

Code tasks:

- decide which structured VB values should marshal by copy versus by address versus remain
  unsupported
- define layout rules for UDT/record marshalling so the runtime record representation can be turned
  into ABI memory safely
- align object and COM-backed values with the broader automation/host object model instead of
  inventing a parallel object ABI
- add deliberate diagnostics for structured-call shapes that remain unsafe or unsupported

Suggested modules:

- `src/runtime/external.rs`
- `src/runtime/record.rs`
- `src/runtime/array.rs`
- `src/runtime/value.rs`
- `src/runtime/object.rs`

Exit criteria:

- structured VB values either marshal correctly or fail through specific FFI diagnostics rather than
  generic unsupported-type errors

#### FFI Milestone F5: Callback And Function-Pointer Support

Objective:

- support native APIs that call back into VB-managed procedures

Status:

- implemented in the current callback-thunk scope

Deliverables:

- callback registration model
- function-pointer exports for eligible VB procedures
- callback lifetime and cleanup rules

Current implemented scope:

- `AddressOf <module procedure>` support for eligible `Sub` and `Function` callbacks
- callback handle registration in the VM execution context
- Windows x64 fixed-slot thunk bridge that re-enters the VM with scalar callback arguments
- callback activation tied to the current execution context and explicit cleanup after use

Current deliberate limits:

- callbacks are currently limited to module procedures with up to 4 `ByVal` scalar parameters
- callback returns are currently limited to `Sub`, `Integer`, `Long`, and `Boolean`
- callback lifetime is scoped to the active interpreter context; storing the function pointer after that context ends is unsupported
- broader host/API callback compatibility still belongs to the later compatibility/tooling stream

Code tasks:

- decide which VB procedures can safely be exposed as native callbacks
- define a thunk or trampoline model that can route native callbacks back into the VM
- align callback execution with existing error handling and host shutdown semantics
- define lifetime cleanup so callbacks cannot outlive unloaded modules, forms, or interpreter state

Suggested modules:

- `src/runtime/external.rs`
- `src/vm/mod.rs`
- `src/vm/thread_context.rs`
- future native callback/thunk modules

Exit criteria:

- representative callback-driven WinAPI scenarios can execute through a deliberate callback bridge

#### FFI Milestone F6: COM-Adjacent Native Interop Fidelity

Objective:

- close the gap between raw DLL calls and the broader COM/Win32 host environment where declarations
  and pointer marshalling intersect

Status:

- implemented in the current COM-pointer and host-handle boundary scope

Deliverables:

- broader COM-related marshalling where external declarations and automation meet
- cleaner handling of opaque interface pointers and host-owned native objects
- compatibility rules for declarations that bridge COM and non-COM ABI surfaces

Current implemented scope:

- non-null external `Object` and `VT_DISPATCH` returns now reconstruct as opaque COM-backed
  runtime objects that preserve the native interface pointer without pretending they are
  fully dispatchable automation objects
- raw `Any` marshalling now accepts both COM-backed objects with native interface pointers and
  host-backed objects that deliberately expose native opaque handles
- `Object`-typed and `Variant(Object)` external marshalling now share a single typed
  native-interop boundary instead of duplicating COM pointer probing in the FFI layer

Current deliberate limits:

- opaque COM pointers reconstructed from raw native returns do not yet support member dispatch
  unless the host created them with a richer COM adapter
- host-backed objects are still not valid for `Object`-typed external declarations or
  `Variant(Object)` automation marshalling; they only participate through raw-handle paths such as
  `Any`, `Long`, or `ObjPtr`
- internal VM objects without a native interop surface remain intentionally non-marshallable

Code tasks:

- identify where the native `Declare` bridge should hand off to the COM/automation system instead
  of duplicating interface marshalling logic
- keep raw-pointer/native-handle interop distinct from real automation object dispatch
- define diagnostics for declaration shapes that look COM-related but are still unsupported in the
  current bridge

Suggested modules:

- `src/runtime/external.rs`
- `src/runtime/com_adapter_contract.rs`
- `src/runtime/object.rs`
- `src/host/mod.rs`

Exit criteria:

- the boundary between raw DLL calls and COM-related native interop is explicit, typed, and testable

#### FFI Milestone F7: Platform And Compatibility Harness

Objective:

- turn the current narrow Windows-only bridge into a deliberately tested compatibility layer instead
  of an opportunistic feature

Status:

- implemented in the current Windows-x64 compatibility-harness scope

Deliverables:

- representative WinAPI declaration corpus
- stable regression fixtures for external-call behavior
- explicit platform/architecture diagnostics and documentation

Current implemented scope:

- the supported external-call envelope is documented explicitly in
  `docs/ffi_support.md`
- the VM suite now carries a representative declaration corpus across the current supported
  execution families, including strings, pointers, floating-point ABI calls, structured `ByRef`
  marshalling, and callbacks
- unsupported targets now fail with an explicit runtime diagnostic that includes the current OS
  and architecture instead of only a generic Windows-only message

Current deliberate limits:

- the compatibility harness is still centered on the current Windows x64 bridge rather than a
  multi-platform native backend
- the declaration corpus is still test-fixture-driven inside the Rust suite, not yet a standalone
  external-project fixture pack
- the harness documents and tests the supported envelope, but does not broaden that envelope beyond
  the existing Windows-only implementation

Code tasks:

- add compatibility fixtures for the WinAPI declaration families the interpreter already claims to
  support
- surface clearer diagnostics when declarations are compiled or executed on unsupported platforms
- document the supported architecture/runtime envelope alongside the implementation
- keep test coverage aligned with real-world declaration patterns rather than only synthetic smoke
  tests

Suggested modules:

- `src/runtime/external.rs`
- `src/vm/mod.rs`
- `docs/linux_support.md`
- future FFI compatibility docs/tests

Exit criteria:

- external-call support is described and regression-tested as an intentional compatibility surface,
  not just as a handful of passing sample declarations

### Recommended FFI Execution Order

The most practical order for section 6 is:

1. `F1` `Declare` signature surface completion
2. `F2` scalar and floating-point ABI completion
3. `F3` string, buffer, and pointer interop
4. `F4` arrays, variants, objects, and record marshalling
5. `F5` callback and function-pointer support
6. `F6` COM-adjacent native interop fidelity
7. `F7` platform and compatibility harness

## 7. Compatibility And Tooling

Beyond implementation, full VB6 coverage also depends on broader validation, fixture management,
tooling feedback loops, and a deliberate definition of what compatibility means in practice.

The implementation now has meaningful coverage across language, runtime, host, FFI, COM, LSP, and
editor integration, but the remaining gap is that much of the claimed behavior is still validated by
focused unit/integration tests rather than by a sustained real-project compatibility program.

The work below turns compatibility from an ad hoc validation practice into an explicit engineering
stream.

#### Tooling Milestone T1: Real-Project Compatibility Corpus

Objective:

- build and maintain a representative source corpus of real VB6/VBA projects that exercises the
  interpreter outside synthetic tests

Status:

- partially implemented
- the repository already uses `DataTable.vbp` as a live compatibility target
- remaining gap: the corpus is still small, loosely organized, and not yet formalized as a first-
  class regression asset

Deliverables:

- curated real-project sample set
- project metadata describing expected compile/run status
- corpus classification by language/runtime/host/interop features

Code tasks:

- create a stable directory structure for compatibility projects and fixture metadata
- define per-project expectations such as parse-only, compile-only, run-success, or known-blocked
- track which backlog milestone blocks each project instead of leaving failures as free-form notes
- keep source snapshots stable so future fixes can be measured against known baselines

Suggested modules:

- `samples/`
- `docs/backlog_DataTable.md`
- future compatibility fixture manifests
- `docs/remaining_backlog.md`

Exit criteria:

- at least a small curated set of real VB6/VBA projects exists with explicit expected outcomes and
  stable source snapshots

#### Tooling Milestone T2: Stable Regression Harness For Real Projects

Objective:

- make real-project compatibility checks runnable and repeatable as part of normal development

Status:

- partially implemented
- individual projects can be run manually through the CLI and host layer
- remaining gap: there is no unified regression harness for project-level compile/run expectations

Deliverables:

- project-fixture test harness
- regression runner for `.bas`, `.cls`, `.frm`, and `.vbp` fixtures
- golden diagnostics/output capture where exact behavior matters

Code tasks:

- add a compatibility test runner that can execute project fixtures from metadata
- support expectations for diagnostics, successful compilation, and successful execution
- keep project-level failures readable by surfacing source file, stage, and mismatch details
- integrate representative fixtures like `DataTable.vbp` so backlog-driven fixes stay locked in

Suggested modules:

- `src/host/mod.rs`
- `src/main.rs`
- `tests/` or future compatibility harness modules
- future fixture manifest files

Exit criteria:

- representative real projects can be checked automatically with stable expected results instead of
  requiring manual CLI reruns

#### Tooling Milestone T3: Runtime And Coercion Edge-Case Matrix

Objective:

- harden the runtime by encoding VB6 coercion and comparison edge cases as a dedicated compatibility
  matrix

Status:

- partially implemented
- the runtime already has focused tests for many scalar and `Variant` scenarios
- remaining gap: the current coverage is distributed across local unit tests and does not yet form a
  deliberate compatibility matrix

Deliverables:

- coercion matrix fixture suite
- comparison matrix for scalar, `Variant`, `Null`, `Empty`, object, and string cases
- overflow and conversion-boundary compatibility cases

Code tasks:

- turn the existing runtime/coercion coverage into an explicit matrix-driven suite
- add missing combinations that real VB6 code frequently depends on
- cover error-prone areas like `Option Compare`, string/numeric ambiguity, and `Nothing`/`Null`
  interactions
- keep the matrix aligned with documented runtime milestones rather than isolated bug fixes

Suggested modules:

- `src/runtime/conversion.rs`
- `src/runtime/operators.rs`
- `src/vm/mod.rs`
- future compatibility matrix fixtures

Exit criteria:

- coercion and comparison behavior is covered by a visible, systematic compatibility matrix rather
  than only by scattered local tests

#### Tooling Milestone T4: Host, Forms, And Event Compatibility Harness

Objective:

- validate the VB6 host/application model through realistic form, menu, control-array, and event
  fixtures

Status:

- partially implemented
- host tests now cover startup forms, menus, control arrays, and event routing in focused scenarios
- remaining gap: broader multi-form and designer-driven regression fixtures are still missing

Deliverables:

- host compatibility fixture set for `.frm`/`.frx`/`.vbp` projects
- regression coverage for startup forms, menus, control arrays, and form lifetime hooks
- negative fixtures for unsupported designer constructs and malformed resources

Code tasks:

- add representative multi-form fixtures instead of relying only on inline test sources
- exercise form startup, unload, menu events, and control-array indexing from real project files
- keep `.frx` and designer property behavior under regression coverage
- add fixtures for host diagnostics so unsupported constructs fail consistently

Suggested modules:

- `src/host/mod.rs`
- `src/host/frm.rs`
- `src/host/frx.rs`
- future host compatibility fixtures

Exit criteria:

- host/model behavior is validated by reusable project fixtures, not only by synthetic inline test
  strings

#### Tooling Milestone T5: LSP And Editor Compatibility Tooling

Objective:

- ensure the LSP and editor integrations track the interpreter’s compatibility surface instead of
  drifting from it

Status:

- partially implemented
- the project already has a working stdio LSP server and a VS Code client
- remaining gap: there is no dedicated compatibility harness ensuring diagnostics, hover,
  definitions, and project behavior stay aligned with compiler/host changes

Deliverables:

- LSP regression coverage for diagnostics, hover, symbol indexing, and definitions
- project-aware editor fixture cases for `.bas`, `.cls`, `.frm`, and `.vbp`
- packaging and smoke-test workflow for the VS Code extension

Code tasks:

- add compatibility fixtures that compare parser/binder diagnostics against LSP diagnostics
- keep hover/documentation behavior stable for real-world code patterns
- exercise editor integration against class modules, forms, and conditional-compilation constants
- maintain packaging/release checks so the extension remains installable as the server evolves

Suggested modules:

- `src/lsp/mod.rs`
- `src/bin/vba_lsp.rs`
- `editors/vscode/`
- `scripts/release-vscode.ps1`

Exit criteria:

- editor-facing behavior is regression-tested against the compiler/host pipeline rather than treated
  as a separate best-effort feature

#### Tooling Milestone T6: Diagnostics, Unsupported-Feature Reporting, And User Guidance

Objective:

- make unsupported or partially supported VB6/VBA constructs fail with intentional, actionable
  diagnostics instead of generic parser/runtime errors

Status:

- partially implemented
- several host/FFI/runtime areas already emit deliberate diagnostics
- remaining gap: unsupported-surface reporting is still uneven across the broader compatibility
  envelope

Deliverables:

- compatibility-oriented diagnostic conventions
- stage-aware unsupported-feature errors
- documentation cross-links for known platform or feature limitations

Code tasks:

- normalize diagnostics for unsupported parser/runtime/host/FFI/COM shapes
- ensure real-project regression fixtures assert on the intended diagnostic text/category
- add documentation links for platform-limited features such as Windows-only interop
- reduce generic `expected expression` / `unsupported type` style failures where a compatibility-
  aware message is possible

Suggested modules:

- `src/frontend/parser.rs`
- `src/semantic/binder.rs`
- `src/runtime/external.rs`
- `src/host/mod.rs`
- `docs/linux_support.md`

Exit criteria:

- unsupported features fail in a way that is intentional, source-local, and useful for compatibility
  triage

#### Tooling Milestone T7: Compiled VB6 Compatibility Research

Objective:

- decide deliberately whether compatibility stops at source-level VB6/VBA projects or expands to
  compiled VB6 artifacts such as p-code/native executables

Status:

- not implemented

Deliverables:

- scoped research note on p-code/native compatibility
- decision on whether compiled-project compatibility is a roadmap item or an explicit non-goal
- architectural implications if compiled compatibility is pursued

Code tasks:

- investigate what would be required to ingest or analyze VB6 p-code/native binaries
- separate source-compatibility goals from compiled-artifact goals in the roadmap
- document the cost/risk tradeoff so backlog planning stays honest

Suggested modules:

- `docs/roadmap.md`
- `docs/AOT_BACKEND.md`
- future compatibility research docs

Exit criteria:

- the project has an explicit documented stance on p-code/native VB6 compatibility instead of an
  open-ended implicit ambition

### Recommended Compatibility And Tooling Execution Order

The most practical order for section 7 is:

1. `T1` real-project compatibility corpus
2. `T2` stable regression harness for real projects
3. `T3` runtime and coercion edge-case matrix
4. `T4` host, forms, and event compatibility harness
5. `T5` LSP and editor compatibility tooling
6. `T6` diagnostics, unsupported-feature reporting, and user guidance
7. `T7` compiled VB6 compatibility research

## Suggested Implementation Sequence

The most practical order for the next phases is:

1. expand parser/binder coverage for missing core language constructs
2. deepen runtime type fidelity, especially `Variant`, `Date`, `Currency`, and coercions
3. finish more of the standard library and file/runtime behavior
4. implement real COM late binding
5. implement forms, controls, and the VB6 host model
6. broaden external FFI support and polish compatibility

## Practical Definition Of "Full VB6"

A credible full-compatibility target means all of the following work together:

- ordinary code modules
- classes and properties
- accurate runtime types and coercions
- standard VB6 intrinsics
- COM automation
- forms and controls
- event-driven host execution
- real project loading with VB6 designer/runtime semantics

Until those are in place, the interpreter should still be considered a partial VB6 implementation.
