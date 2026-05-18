# VB6 VM Bytecode Draft

## Goals

The bytecode format should:

- be easy to generate from a bound tree
- preserve enough metadata for diagnostics and debugging
- encode VB6 semantics explicitly rather than relying on host-language behavior
- remain stable as higher-level language support grows

The first VM should use a stack-based execution model.

## Module Structure

A compiled bytecode module should contain:

- module header
- constant table
- type table
- procedure table
- global symbol table
- instruction stream per procedure
- source line map

Suggested conceptual layout:

```text
BytecodeModule
  Header
  Constants[]
  Types[]
  Globals[]
  Procedures[]
  SourceMap[]
```

## Procedure Metadata

Each procedure needs:

- name
- declaring module/class
- parameter descriptors
- return type
- local slot count
- evaluation stack max depth
- flags
- entry instruction offset

Procedure flags may include:

- `Function`
- `Sub`
- `PropertyGet`
- `PropertyLet`
- `PropertySet`
- `StaticLocals`
- `HasErrorHandler`

## Value Model Assumptions

The VM operates on runtime `Value` instances. Instructions must not assume native machine types.

Important categories:

- primitive scalar values
- `Variant`
- object references
- array references
- references for `ByRef` operations

## Instruction Set

### Load and store

- `LdConst <constIndex>`
- `LdLocal <slot>`
- `StLocal <slot>`
- `LdGlobal <slot>`
- `StGlobal <slot>`
- `LdArg <slot>`
- `StArg <slot>`
- `LdRefLocal <slot>`
- `LdRefArg <slot>`

These instructions either push a value or store the top-of-stack into a target slot.

### Arithmetic and logical

- `Add`
- `Sub`
- `Mul`
- `Div`
- `IntDiv`
- `Mod`
- `Pow`
- `Neg`
- `And`
- `Or`
- `Xor`
- `Not`
- `Eq`
- `Ne`
- `Lt`
- `Le`
- `Gt`
- `Ge`
- `Concat`

These all dispatch through runtime semantic helpers rather than using host operators directly.

### Conversions

- `ConvI2`
- `ConvI4`
- `ConvR4`
- `ConvR8`
- `ConvBool`
- `ConvStr`
- `ConvDate`
- `ConvCurrency`
- `ConvVariant`
- `UnboxVariant`

The lowerer should emit conversions explicitly after binding.

### Control flow

- `Br <target>`
- `BrTrue <target>`
- `BrFalse <target>`
- `Ret`
- `RetVal`
- `Pop`
- `Dup`

All structured source flow becomes branches at this stage.

### Calls

- `Call <procIndex>`
- `CallMethod <procIndex>`
- `CallVirt <memberToken>`
- `CallIntrinsic <intrinsicId> <argCount>`
- `CallLate <dispatchToken> <argCount>`

Early-bound and late-bound calls should be distinct in bytecode even if the runtime dispatch path later converges.

### Member and indexed access

- `LdMember <memberToken>`
- `StMember <memberToken>`
- `LdMemberRef <memberToken>`
- `LdField <fieldIndex>`
- `StField <fieldIndex>`
- `LdFieldRef <fieldIndex>`
- `LdElem <rank>`
- `StElem <rank>`
- `LdElemRef <rank>`

This enables both value loading and addressable storage for `ByRef`.

### Object and allocation

- `NewClass <typeId>`
- `NewObject <className>`
- `NewArray <elementTypeId> <rank>`
- `SetObj`
- `LdNothing`
- `IsObject`

### Arrays

- `ReDim <rank>`
- `ReDimPreserve <rank>`
- `LBound <dimension>`
- `UBound <dimension>`

### Errors

- `SetErrResumeNext`
- `SetErrHandler <target>`
- `ClearErrHandler`
- `Raise <errorCode>`
- `ResumeNext`
- `ResumeLabel <target>`

Current implementation note:

- the VM also uses `Nop` as a statement marker so `On Error Resume Next` can continue at the next statement boundary

### Debug and diagnostics

- `Nop`
- `Line <sourceLineId>`

`Line` is useful both for stack traces and for VB-style error reporting.

## Stack Behavior

Examples:

```text
LdLocal 0
LdConst 1
Add
StLocal 0
```

Semantics:

- push local 0
- push constant 1
- pop two operands, add via runtime helper, push result
- pop result into local 0

## Reference Semantics

`ByRef` cannot be bolted on later. The bytecode must support addressable storage.

Storage locations that may be passed by reference:

- locals
- arguments
- globals
- fields
- array elements
- property-backed references where allowed

Recommended runtime abstraction:

- instructions like `LdRefLocal`, `LdMemberRef`, `LdElemRef` push a `ReferenceCell`
- `Call` consumes either `Value` or `ReferenceCell` based on the parameter descriptor

## Example Lowering

Source:

```vb
Function AddOne(x As Integer) As Integer
    AddOne = x + 1
End Function
```

Possible bytecode:

```text
LdArg 0
LdConst 0        ; 1
Add
StLocal 0        ; function return slot
LdLocal 0
RetVal
```

## Diagnostics Metadata

Each instruction offset should be mappable to:

- source file
- line number
- procedure
- optional span/column later

This is required for:

- runtime error messages
- debugging
- compatibility testing

## Disassembler

Build a disassembler early. It should print:

- procedure signature
- local slots
- constants
- instruction offsets
- branch targets

This will be one of the highest-value debugging tools during bring-up.

## Versioning

Include a bytecode version in the module header from day one. The format will change during development.
