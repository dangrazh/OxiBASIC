# VB6 Interpreter Roadmap

## Objective

Build a source-based Visual Basic 6 interpreter that compiles VB6 source code into its own bytecode and executes that bytecode on a custom virtual machine.

The initial target is code-only VB6 projects:

- standard modules (`.bas`)
- class modules (`.cls`)
- a console-like host for `Sub Main`

The initial target explicitly excludes:

- forms (`.frm`)
- ActiveX controls
- native-code or p-code ingestion
- full COM automation compatibility

## Architecture

The implementation should be split into six layers:

1. Frontend
2. Semantic analysis
3. Lowering
4. Bytecode
5. VM and runtime
6. VB6 host layer

The execution pipeline is:

```text
VB6 source
  -> tokens
  -> AST
  -> bound AST
  -> bytecode module
  -> VM execution
```

Each stage has one job:

- the lexer and parser preserve source structure
- the binder resolves names, scopes, and types
- the lowerer removes high-level syntax and emits executable operations
- the VM executes only normalized semantics

## Core Principles

### Separate syntax from semantics

Do not execute directly from the parser AST. The parser should describe the program as written, while the binder and lowerer should describe the program as it means.

### Centralize VB semantics

VB6 compatibility depends on:

- `Variant` coercion
- `ByRef` behavior
- string and numeric conversions
- object/default member access
- `On Error` flow

These rules must live in explicit runtime and binding code, not in ad hoc checks spread throughout the VM.

### Keep host emulation out of the core VM

The core VM should not know about forms, controls, or project designers. It should only know how to execute bytecode against runtime objects and modules.

## Initial Deliverable

The first meaningful deliverable is:

- load a `.bas` module
- compile it into bytecode
- execute `Sub Main`
- support locals, arithmetic, branches, loops, arrays, `Variant`, and core built-ins
- route `Debug.Print` to a console sink

That proves the architecture before UI and COM are introduced.

## Compatibility Tiers

### Tier 1

- standard modules
- procedures and locals
- expressions and control flow
- arrays
- `Variant`
- core intrinsics

### Tier 2

- classes
- properties
- default members
- error handling
- named and optional arguments

Status:

- mostly in place for the internal VM
- classes, properties, named/optional arguments, and core `On Error` semantics are implemented for the supported subset
- default members are still only partially represented and need broader coverage beyond the current early-bound path

### Tier 3

- late binding
- COM automation
- project loading from `.vbp`
- forms and controls
- event wiring

## Repository Layout

Suggested structure:

```text
/docs
  roadmap.md
  bytecode.md
  runtime.md
  backlog.md
/src
  /frontend
  /semantic
  /lowering
  /bytecode
  /vm
  /runtime
  /host
  /tests
/samples
  hello_world
  arrays
  classes
  error_handling
```

## Implementation Order

1. Lexer
2. Parser
3. Symbols and type system
4. Binder
5. Bytecode format and disassembler
6. VM core
7. `Variant` and conversion semantics
8. Arrays
9. Procedure calls with `ByRef`
10. Error handling
11. Classes and properties
12. Host and project loading

Current state:

- milestones 1 through 16 are implemented for the current subset as currently scoped in code
- code-only `.vbp` project loading is in place, and the runtime now has an object-adapter boundary for future late-binding and COM work
- module-level `Declare Sub` / `Declare Function` support is now in place for a first external-DLL / WinAPI execution path
- the next main line of work is broader VB6 surface area: more project semantics, more intrinsics, and eventually real COM-backed late binding

## Key Risks

- underestimating the coercion matrix for `Variant`
- getting `ByRef` aliasing wrong
- mixing COM assumptions into the runtime too early
- implementing error handling too late to fit cleanly into the VM
- lacking a compatibility test corpus from the start

## Definition of Success for the First Build

The first build is successful when this works:

```vb
Option Explicit

Sub Main()
    Dim values() As Integer
    Dim i As Integer
    ReDim values(1 To 3)

    For i = 1 To 3
        values(i) = i * 10
    Next

    Debug.Print values(2)
End Sub
```

Expected result:

- source parses
- binding succeeds
- bytecode is produced
- VM executes correctly
- output sink receives `20`
