# Implementation Backlog

## Working Model

This backlog is organized by milestone. Each milestone has:

- objective
- concrete deliverables
- source modules to create
- exit criteria

The idea is to let implementation proceed incrementally without redesigning the system every step.

## Milestone 1: Frontend Skeleton

### Objective

Create the initial source tree, diagnostics primitives, and basic token model.

### Deliverables

- source tree and build skeleton
- shared diagnostic type
- token enum and token object
- source text abstraction

### Modules

- `src/frontend/source_text.*`
- `src/frontend/token.*`
- `src/frontend/diagnostic.*`

### Exit Criteria

- source file can be loaded
- token objects can represent line/column spans

## Milestone 2: Lexer

### Objective

Tokenize VB6 syntax accurately enough for module parsing.

### Deliverables

- lexer implementation
- keyword table
- line continuation handling
- comment handling

### Modules

- `src/frontend/lexer.*`
- `src/tests/lexer_tests.*`

### Exit Criteria

- tokens produced correctly for literals, comments, and statement boundaries

## Milestone 3: Parser

### Objective

Parse standard modules and procedure bodies into AST nodes.

### Deliverables

- AST node hierarchy
- parser for modules, declarations, statements, and expressions
- AST printer for debugging

### Modules

- `src/frontend/ast/*`
- `src/frontend/parser.*`
- `src/frontend/ast_printer.*`
- `src/tests/parser_tests.*`

### Exit Criteria

- nontrivial `.bas` files parse into stable ASTs

## Milestone 4: Symbols and Types

### Objective

Define the static model of VB6 names and types.

### Deliverables

- symbol base types
- procedure, local, parameter, module, and class symbols
- type symbols and built-in type registry

### Modules

- `src/semantic/symbols/*`
- `src/semantic/types/*`
- `src/tests/symbol_tests.*`

### Exit Criteria

- built-in types and declared identifiers can be represented consistently

## Milestone 5: Binder

### Objective

Resolve names and types, build scopes, and produce a bound tree.

### Deliverables

- binder
- scope model
- bound node hierarchy
- explicit conversion insertion

### Modules

- `src/semantic/scope.*`
- `src/semantic/binder.*`
- `src/semantic/bound/*`
- `src/tests/binder_tests.*`

### Exit Criteria

- procedures bind correctly with resolved locals, parameters, and coercions

## Milestone 6: Bytecode Format and Disassembler

### Objective

Define the executable format before implementing execution.

### Deliverables

- opcode enum
- instruction representation
- constant table model
- procedure metadata model
- disassembler

### Modules

- `src/bytecode/opcode.*`
- `src/bytecode/instruction.*`
- `src/bytecode/module.*`
- `src/bytecode/disassembler.*`
- `src/tests/bytecode_tests.*`

### Exit Criteria

- a small bound procedure can be emitted and disassembled

## Milestone 7: Lowering

### Objective

Translate bound trees into executable bytecode.

### Deliverables

- lowerer
- label management
- branch patching
- local slot allocator

### Modules

- `src/lowering/lowerer.*`
- `src/lowering/emitter.*`
- `src/tests/lowering_tests.*`

### Exit Criteria

- arithmetic, assignments, branches, and calls lower correctly

## Milestone 8: VM Core

### Objective

Execute bytecode for simple procedures.

### Deliverables

- VM loop
- call frame model
- stack operations
- procedure invocation

### Modules

- `src/vm/vm.*`
- `src/vm/frame.*`
- `src/vm/thread_context.*`
- `src/tests/vm_core_tests.*`

### Exit Criteria

- can execute straight-line code, locals, and nested calls

## Milestone 9: Runtime Values and Conversions

### Objective

Introduce VB-aware values and conversion semantics.

### Deliverables

- `Value` representation
- `Variant` support
- conversion helpers
- arithmetic and comparison helpers

### Modules

- `src/runtime/value.*`
- `src/runtime/variant.*`
- `src/runtime/conversion.*`
- `src/runtime/operators.*`
- `src/tests/runtime_value_tests.*`

### Exit Criteria

- core scalar operations behave per defined semantics

## Milestone 10: Arrays

### Objective

Support fixed and dynamic arrays with VB bounds semantics.

### Deliverables

- array descriptor
- indexing helpers
- `ReDim` and `ReDim Preserve`
- `LBound` and `UBound`

### Modules

- `src/runtime/array_descriptor.*`
- `src/runtime/array_ops.*`
- `src/tests/array_tests.*`

### Exit Criteria

- multidimensional arrays and nonzero lower bounds work

## Milestone 11: Procedure Calling Semantics

### Objective

Implement `ByVal`, `ByRef`, optional arguments, and named argument binding.

### Deliverables

- `ReferenceCell`
- argument binder
- callsite metadata
- runtime invocation helpers

### Modules

- `src/runtime/reference_cell.*`
- `src/semantic/call_binder.*`
- `src/vm/invocation.*`
- `src/tests/call_semantics_tests.*`

### Exit Criteria

- caller state mutates correctly through `ByRef`

## Milestone 12: Intrinsics

### Objective

Add core built-in functions needed for realistic sample code.

### Deliverables

- intrinsic registry
- conversion intrinsics
- math intrinsics
- string intrinsics
- debug output intrinsic

### Modules

- `src/runtime/intrinsics/*`
- `src/tests/intrinsic_tests.*`

### Exit Criteria

- `Debug.Print`, `Len`, `Mid$`, `CStr`, `CLng`, `Abs`, `LBound`, `UBound` work

## Milestone 13: Error Handling

### Objective

Implement the `Err` state and `On Error` control flow.

### Deliverables

- error state model
- lowering support for error handlers
- VM handler transfer logic
- runtime error codes

### Modules

- `src/runtime/error_state.*`
- `src/lowering/error_lowering.*`
- `src/vm/error_dispatch.*`
- `src/tests/error_tests.*`

### Exit Criteria

- `On Error Resume Next` and `On Error GoTo` work in core scenarios

### Status

- implemented in the current Rust VM
- parser and binder support labels, `On Error Resume Next`, `On Error GoTo 0`, `On Error GoTo <label>`, `Resume Next`, and `Err` member access
- lowering emits handler instructions and statement markers so `Resume Next` can skip the remainder of a failed statement
- runtime exposes `Err.Number`, `Err.Description`, and `Err.Clear`

## Milestone 14: Classes and Properties

### Objective

Support internal VB6 class modules and property access.

### Deliverables

- class metadata
- instance model
- property get/let/set handling
- default member metadata

### Modules

- `src/runtime/object_ref.*`
- `src/runtime/class_instance.*`
- `src/semantic/member_binding.*`
- `src/tests/class_tests.*`

### Exit Criteria

- class instances, fields, methods, and properties execute correctly

### Status

- implemented for internal class modules
- parser and binder support `Class`, fields, `Property Get/Let/Set`, `Set`, `New`, and early-bound member calls
- bytecode and VM support object allocation, field loads/stores, and method/property dispatch on internal objects
- validated with end-to-end tests for property assignment, method calls, and object-backed state

## Milestone 15: Project Host

### Objective

Load a code-only VB6 project and run `Sub Main`.

### Deliverables

- `.vbp` parser
- module loader
- project metadata
- startup selection

### Modules

- `src/host/project_loader.*`
- `src/host/vbp_parser.*`
- `src/host/module_resolver.*`
- `src/tests/host_tests.*`

### Exit Criteria

- code-only project loads and executes through the host

### Status

- implemented for code-only `.vbp` projects
- host parses `Module=...` and `Class=...` entries, loads `.bas` and `.cls` files, strips common VB metadata lines, merges modules, and executes the configured startup procedure
- CLI now accepts either a single `.bas` file or a `.vbp` project file

## Adapter Boundary

To support future late binding and COM automation work without changing the VM core:

- runtime now exposes an `ObjectAdapter` trait
- `InternalObjectAdapter` provides adapter-backed access to internal class instances
- `ComAdapterContract` defines the placeholder boundary for a future COM bridge

## Milestone 17: implement all VB6 standard functions

### Objective

implement the functionality of all VB6 standard funcions

### Status

- implemented for the current runtime-compatible subset: numeric, string, array, conversion, type-inspection, text-oriented file I/O, `egui`-backed shell/dialog helpers, and existing `Err`/`Debug.Print` intrinsics
- registered but still explicitly unsupported at runtime: date/time, currency/decimal/error-type conversion, financial, and other host-dependent functions
- full milestone completion still depends on adding richer runtime types and host services beyond the current VM

### Deliverables

implementations for the following functions:

Math Functions

Abs – Absolute value
Atn – Arctangent
Cos – Cosine
Exp – e raised to a power
Fix – Truncates to integer (towards zero)
Int – Floor integer
Log – Natural logarithm
Rnd – Random number
Sgn – Sign of a number (-1, 0, or 1)
Sin – Sine
Sqr – Square root
Tan – Tangent


String Functions

Asc – ASCII code of first character
AscB – Byte ASCII code
AscW – Unicode code point
Chr – Character from ASCII code
ChrB – Byte character
ChrW – Unicode character
Filter – Filters a string array
Format – Formats a value as a string
FormatCurrency – Formats as currency
FormatDateTime – Formats as date/time
FormatNumber – Formats as number
FormatPercent – Formats as percentage
Hex – Converts to hexadecimal string
InStr – Finds substring position
InStrB – Byte version of InStr
InStrRev – Finds substring position from the right
Join – Joins array elements into a string
LCase – Converts to lowercase
Left – Left portion of string
LeftB – Byte version of Left
Len – Length of string
LenB – Byte length of string
LTrim – Removes leading spaces
Mid – Extracts substring
MidB – Byte version of Mid
Oct – Converts to octal string
Replace – Replaces occurrences in a string
Right – Right portion of string
RightB – Byte version of Right
RTrim – Removes trailing spaces
Space – Returns string of spaces
Split – Splits string into array
Str – Converts number to string
StrComp – Compares two strings
StrConv – Converts string (case, Unicode, etc.)
String – Returns a repeated character string
StrReverse – Reverses a string
Trim – Removes leading and trailing spaces
UCase – Converts to uppercase


Date & Time Functions

Date – Current system date
DateAdd – Adds an interval to a date
DateDiff – Difference between two dates
DatePart – Returns a part of a date
DateSerial – Creates a date from year/month/day
DateValue – Converts string to date
Day – Day portion of a date
Hour – Hour portion of a time
Minute – Minute portion of a time
Month – Month portion of a date
MonthName – Name of a month
Now – Current date and time
Second – Second portion of a time
Time – Current system time
Timer – Seconds elapsed since midnight
TimeSerial – Creates a time from hour/min/sec
TimeValue – Converts string to time
Weekday – Day of the week (number)
WeekdayName – Name of a weekday
Year – Year portion of a date


Conversion Functions

CBool – Convert to Boolean
CByte – Convert to Byte
CCur – Convert to Currency
CDate – Convert to Date
CDbl – Convert to Double
CDec – Convert to Decimal
CInt – Convert to Integer
CLng – Convert to Long
CSng – Convert to Single
CStr – Convert to String
CVar – Convert to Variant
CVErr – Convert to Error type
Val – Converts string to number


Array Functions

Array – Creates a Variant array
Filter – Filters an array of strings
Join – Joins array into string
LBound – Lower bound of an array
Split – Splits string into array
UBound – Upper bound of an array


Type-Checking / Inspection Functions

IsArray – Tests if variable is an array
IsDate – Tests if expression is a date
IsEmpty – Tests if variable is uninitialized
IsError – Tests if expression is an error
IsMissing – Tests if optional arg was passed
IsNull – Tests if expression is Null
IsNumeric – Tests if expression is numeric
IsObject – Tests if expression is an object
TypeName – Returns the type name of a variable
VarType – Returns the type code of a variable


I/O & File Functions

Close – Closes an open file
EOF – Tests for end of file
FileAttr – Returns file mode attributes
FileDateTime – Date/time a file was last modified
FileLen – Length of a file in bytes
FreeFile – Returns next available file number
Get – Reads from a binary/random file
GetAttr – Returns file/directory attributes
Input – Reads data from a sequential file
InputB – Byte version of Input
Line Input – Reads a line from a file
Loc – Current read/write position in a file
LOF – Length of an open file
Open – Opens a file
Print – Writes to a file
Put – Writes to a binary/random file
Reset – Closes all open files
Seek – Sets/returns position in a file
SetAttr – Sets file attributes
Write – Writes data to a sequential file


Financial Functions

DDB – Double-declining balance depreciation
FV – Future value of an annuity
IPmt – Interest payment for a period
IRR – Internal rate of return
MIRR – Modified internal rate of return
NPer – Number of periods for an annuity
NPV – Net present value
Pmt – Payment for an annuity
PPmt – Principal payment for a period
PV – Present value of an annuity
Rate – Interest rate per period
SLN – Straight-line depreciation
SYD – Sum-of-years digits depreciation


Interaction / Shell Functions

Command – Returns the command-line argument string
Environ – Returns an OS environment variable
InputBox – Displays an input dialog
MsgBox – Displays a message dialog


Miscellaneous / Flow Functions

DoEvents – Yields execution to the OS
IIf – Inline If (ternary-style)
QBColor – Returns a color from QB color index
RGB – Returns a color from R, G, B values
Switch – Evaluates a list of expressions




## Milestone 16: Late Binding and COM Boundary

### Objective

Introduce a clean adapter boundary for future COM automation.

### Deliverables

- object adapter interface
- internal object adapter
- placeholder COM adapter contract

### Modules

- `src/runtime/object_adapter.*`
- `src/runtime/internal_object_adapter.*`
- `src/runtime/com_adapter_contract.*`

### Exit Criteria

- late-bound dispatch path exists without contaminating core VM design

## Milestone 18: External DLL and WinAPI Calls

### Objective

Support VB6-style external procedure declarations and execute a useful first subset of DLL and
Windows API calls from the VM.

### Status

- implemented for module-level `Declare Sub` / `Declare Function`
- declarations are parsed, bound into procedure metadata, lowered as ordinary procedure calls, and
  dispatched through a dedicated runtime FFI bridge
- validated end to end with a real `kernel32!lstrlenA` call
- current runtime scope is intentionally narrow:
  x86_64 Windows only, `extern "system"` ABI, up to 8 arguments, integer/long/boolean returns,
  ANSI or UTF-16 string arguments, and limited `ByRef` support for integer/long/boolean cells
- unsupported interop cases currently fail explicitly at runtime rather than silently coercing:
  floating-point returns, string returns, arrays, objects, variants, callbacks, and struct-style
  marshalling

### Deliverables

- frontend support for `Declare Sub ... Lib "..." [Alias "..."] (...)`
- frontend support for `Declare Function ... Lib "..." [Alias "..."] (...) As <Type>`
- semantic metadata for external procedures
- VM dispatch path for external procedures
- runtime DLL loading and entry-point invocation
- regression coverage for parsing, binding, and a real WinAPI smoke test

### Modules

- `src/frontend/token.rs`
- `src/frontend/ast.rs`
- `src/frontend/parser.rs`
- `src/semantic/symbols.rs`
- `src/semantic/binder.rs`
- `src/runtime/external.rs`
- `src/vm/mod.rs`

### Exit Criteria

- a simple source module can declare and execute a WinAPI function through `Declare Function`
- external procedures participate in normal call lowering and execution without a separate bytecode
  opcode
- unsupported marshalling shapes report clear runtime errors

## Cross-Cutting Work

These should happen continuously:

- golden parser tests
- bytecode disassembly snapshots
- compatibility corpus from real VB6 snippets
- performance tracing around hot VM/runtime paths
- design notes kept current in `/docs`

## First Coding Target

The first coding sprint should cover:

1. milestone 1
2. milestone 2
3. milestone 3

That gives you a working frontend and a stable shape for the rest of the interpreter.

## Suggested First Sample Corpus

Add these sample programs early:

- `samples/hello_world`
- `samples/locals_and_loops`
- `samples/variants`
- `samples/arrays`
- `samples/byref`
- `samples/error_resume_next`

Each sample should define:

- source files
- entry point
- expected output or expected runtime error
