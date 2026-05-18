# Oxi BASIC — A VB6/VBA Interpreter in Rust

An **experimental** Visual Basic 6 / VBA interpreter written in Rust — built using using AI coding harnesses [Codex](https://openai.com/index/codex/) and [Claude Code](https://claude.ai/code). It lexes, parses, binds, compiles to bytecode, and executes VB6/VBA source files on a custom stack-based virtual machine. An LSP server and VS Code extension provide basic editor support. This project is under active development. APIs, bytecode format, and runtime behavior may change without notice.

## Quick Start

```bash
cargo build                              # Build everything
cargo run -- path/to/module.bas          # Run a .bas module
cargo run -- path/to/project.vbp         # Run a .vbp project
cargo run --bin vba_lsp                   # Start the LSP server (stdio)
cargo test                               # Run all tests
```

## Current Features

### Language Support

- **Procedures** — `Sub`, `Function`, `Property Get/Let/Set` with `ByVal`/`ByRef` parameters, `Optional`, `ParamArray`
- **Control flow** — `If/ElseIf/Else`, `Select Case`, `For/Next`, `For Each`, `Do/Loop` (While/Until, pre- and post-test), `While/Wend`, `GoTo`, `GoSub/Return`
- **Declarations** — `Dim`, `ReDim`/`ReDim Preserve`, `Const`, `Enum`, `Type` (UDTs), `Static`, `Erase`
- **Access modifiers** — `Public`, `Private`, `Friend`
- **Classes** — Class modules with fields, methods, properties, `Event`/`RaiseEvent`, `WithEvents`, `Implements` (interface dispatch)
- **Object model** — `New`, `Set`, `Me`, `TypeOf...Is`, `Is` comparison, `Nothing`, default members
- **Operators** — Arithmetic (`+`, `-`, `*`, `/`, `\`, `Mod`), comparison, logical (`And`, `Or`, `Not`, `Xor`, `Eqv`, `Imp`), string concatenation (`&`), `Like` pattern matching
- **Error handling** — `On Error Resume Next`, `On Error GoTo`, `Resume`/`Resume Next`/`Resume <label>`, `Err` object
- **With blocks** — `With...End With` for UDT and object targets, including nesting
- **Conditional compilation** — `#If`, `#ElseIf`, `#Else`, `#End If`, `#Const`
- **AddressOf** — Function pointer extraction for callback scenarios

### Runtime & Standard Library

- **Numeric types** — `Integer`, `Long`, `Single`, `Double`, `Currency`, `Date`, `Decimal`, `Boolean` with VB6-compatible widening, overflow, and banker's rounding
- **Strings** — `Mid`, `Left`, `Right`, `InStr`, `InStrRev`, `Replace`, `Split`, `Join`, `Len`, `LCase`, `UCase`, `Trim`, `Format`, `Asc`/`Chr`, `StrComp`, `StrReverse`, `StrConv`, `Space`, `String`, `Hex`, `Oct`, and more
- **Math** — `Abs`, `Sqr`, `Int`, `Fix`, `Sgn`, `Log`, `Exp`, `Sin`, `Cos`, `Tan`, `Atn`, `Rnd`
- **Conversion** — `CInt`, `CLng`, `CDbl`, `CSng`, `CStr`, `CBool`, `CDate`, `CCur`, `CDec`, `CVar`, `Val`
- **Type inspection** — `TypeName`, `VarType`, `IsNumeric`, `IsDate`, `IsEmpty`, `IsNull`, `IsObject`, `IsArray`, `IsMissing`, `IsError`
- **Date/time** — `Now`, `Date`, `Time`, `DateAdd`, `DateDiff`, `DatePart`, `DateSerial`, `TimeSerial`, `Year`, `Month`, `Day`, `Hour`, `Minute`, `Second`, `Weekday`, `Timer`, `MonthName`, `WeekdayName`, `FormatDateTime`
- **Financial** — `DDB`, `FV`, `IPmt`, `IRR`, `MIRR`, `NPer`, `NPV`, `Pmt`, `PPmt`, `PV`, `Rate`, `SLN`, `SYD`
- **Arrays** — Multi-dimensional, `LBound`/`UBound`, `Array()`, `Filter`, `ReDim Preserve`
- **Collections** — Built-in `Collection` with `Add`, `Remove`, `Item`, `Count`
- **File I/O** — `Open` (Input/Output/Append/Binary/Random), `Close`, `Print`, `Write`, `Input`, `Line Input`, `Get`, `Put`, `Seek`, `EOF`, `FreeFile`, `FileLen`, `FileDateTime`, `GetAttr`/`SetAttr`
- **Interaction** — `MsgBox`, `InputBox`, `Shell`, `Environ`, `Command`, `Debug.Print`, `Debug.Assert`, `DoEvents`
- **Pointers** — `VarPtr`, `StrPtr`, `ObjPtr`

### External DLL Calls (Declare / FFI)

- `Declare Sub`/`Function` with `Lib` and `Alias` clauses
- Scalar parameter marshalling (`ByVal`/`ByRef`), ANSI and UTF-16 string marshalling
- `AddressOf` callbacks (up to 4 scalar parameters)
- Windows x64 only

### Project & Host Support

- `.vbp` project file loading with module/class resolution
- `.frm` form file parsing (designer metadata, control hierarchy, code-behind extraction)
- `.frx` binary resource loading
- Startup lifecycle — `Sub Main` and form-based startup
- Event routing for form and control handlers, including control arrays
- Very basic Excel Host support: `Workbooks` , `Worksheets`, `Range` and `Cells`, no formulas

### LSP Server & Editor

- **Diagnostics** — Parse and binding errors reported in-editor
- **Document symbols** — Procedures, classes, constants, enums, types
- **Hover** — Type signatures and intrinsic documentation
- **Go-to-definition** — Identifiers and member access
- **Completion** — Module declarations, class members, type-directed lookups
- VS Code extension in `editors/vscode/` (build with `npm run build`)

## Limitations & Missing Features

### Not Yet Implemented

- **Real COM / IDispatch** — The COM adapter infrastructure is in place, but actual Windows COM invocation (type libraries, `CreateObject` on external servers, `IDispatch` calls) is not wired up. Internal class objects and host-provided automation objects work through the adapter pattern.
- **GUI rendering** — Forms are parsed and their control hierarchy is modeled as data structures, but no visual rendering occurs. The runtime is host-driven, not message-pump-driven.
- **Full Variant coercion matrix** — Core variant semantics work, but edge cases around `Null` propagation, `Empty` in all contexts, and mixed-type comparisons have known gaps.
- **Fixed-length strings** — Partially supported; some edge cases and WinAPI buffer scenarios are incomplete.
- **Some intrinsics** — `CByte`, `Dir`, and some `StrConv` modes (wide/narrow, kana) are registered but not yet functional.
- **Advanced FFI** — Callbacks with more than 4 parameters, floating-point or struct callback returns, `Variant`/`Decimal` returns from DLLs, UDT `ByVal` arguments, and array arguments are unsupported.
- **Cross-platform** — External DLL support is Windows x64 only. The core interpreter (parsing, binding, bytecode, VM) is cross-platform.
- **LSP refactoring** — Rename, formatting, and cross-file symbol resolution are not implemented.

### Currently out of scope

- **No p-code or native-code ingestion** — This is a source-level interpreter only. It does not read compiled VB6 `.exe` or `.dll` artifacts.
- **No ActiveX controls** — Designer-era ActiveX control support is explicitly unimplemented.
- **No Full Office host** — There is no full Excel/Word/Access macro host integration.
- **Asynchronous runtime** — The VM and LSP server are fully synchronous with no async runtime.

### Known Gaps in Larger Projects

- Class-context member resolution (`Me`, implicit instance members) works but may have edge cases in complex class hierarchies
- Project-scale symbol isolation across merged `.vbp` class/module boundaries needs tightening
- Qualified `VBA.*` namespace resolution covers intrinsics and constants but not the full VBA runtime type model

## Building Blocks

```
Source (.bas/.cls/.frm/.vbp)
  -> frontend   (lex -> parse -> AST)
  -> semantic   (bind / type resolution -> BoundModule)
  -> lowering   (BoundModule -> BytecodeModule)
  -> vm         (stack-based interpreter)
```

## Planned Features

Future plans include improving the execution speed of the VM, adding a compiler backend to produce native executables, add support for real GUIs and broaden the functional coverage - potentially adding emulators for further host applications such as Microsoft Word (TM) or Microsoft PowerPoint (TM). 

## License

This project is published under MIT License
