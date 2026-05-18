# Runtime Model

## Runtime Goals

The runtime is responsible for implementing VB6 behavior, not merely holding values.

The central rule is:

- the VM executes instructions
- the runtime defines the meaning of values, conversions, calls, arrays, objects, and errors

## Core Runtime Types

The first implementation should define these conceptual types:

- `Value`
- `VariantValue`
- `ReferenceCell`
- `ArrayDescriptor`
- `ObjectRef`
- `ClassInstance`
- `ModuleInstance`
- `CallFrame`
- `ThreadContext`
- `ErrorState`

## Value

`Value` is the universal runtime carrier.

Suggested initial representation:

```text
Value
  Tag
  Payload
```

`Tag` should distinguish:

- `Empty`
- `Null`
- `Integer`
- `Long`
- `Single`
- `Double`
- `Currency`
- `Date`
- `String`
- `Boolean`
- `Object`
- `Array`
- `Variant`
- `Reference`

Do not collapse `Empty`, `Null`, and `Nothing`.

They mean different things:

- `Empty`: uninitialized variant state
- `Null`: database-style null / unknown
- `Nothing`: object reference with no object

## VariantValue

`Variant` should be modeled as a tagged union whose payload can hold:

- scalar primitives
- strings
- dates
- booleans
- object refs
- arrays
- nested error/null/empty states

All conversion and arithmetic helpers should accept `Value` and route into specialized `Variant` logic when needed.

Important rule:

- do not use the host language's dynamic object system as your `Variant`

That will fail to reproduce VB6 coercion rules.

## ReferenceCell

`ByRef` requires addressable storage.

`ReferenceCell` should provide:

- `Get() -> Value`
- `Set(Value)`
- metadata about the referenced location

Kinds of references:

- local slot reference
- argument reference
- global reference
- field reference
- array element reference

Calls with `ByRef` parameters should consume a `ReferenceCell`, not a copied `Value`.

## ArrayDescriptor

Arrays in VB6 are not just vectors. They need descriptors.

Fields:

- element type
- rank
- bounds per dimension
- storage buffer

Each dimension needs:

- lower bound
- upper bound

The descriptor should support:

- bounds validation
- multidimensional index linearization
- `ReDim`
- `ReDim Preserve`

Nonzero lower bounds are mandatory.

## ObjectRef and ClassInstance

The first object model should support only internal VB classes.

`ObjectRef`:

- nullable handle to an object instance
- compatible with `Nothing`

`ClassInstance`:

- pointer to class metadata
- field storage
- optional interface/member map

Properties should compile to methods:

- `Property Get`
- `Property Let`
- `Property Set`

Default members should be explicit metadata, not magic runtime lookup.

Current implementation notes:

- internal class instances are heap objects with field storage backed by `ReferenceCell`
- object locals default to `Nothing`
- `New <ClassName>` allocates an internal object instance from class metadata stored in the bytecode module
- property get/let/set are dispatched as ordinary early-bound methods

## ModuleInstance

A module instance stores module-level state:

- global variables declared in the module
- static locals, if represented outside frames
- module initialization state

Standard modules should behave as singleton instances within a loaded project.

## CallFrame

Each call frame needs:

- current procedure
- instruction pointer
- local slots
- argument slots or parameter bindings
- evaluation stack slice
- active error handler state
- return target metadata

Function procedures should have an addressable return slot.

## ThreadContext

The VM can begin single-threaded, but a distinct thread context still helps.

It should own:

- call stack
- loaded modules/classes
- global runtime services
- host hooks
- current `Err` state

This makes future embedding and testing cleaner.

## ErrorState

Error handling in VB6 is procedural and stateful.

Track at least:

- error number
- description
- source
- active handler target
- resume target
- whether `Resume Next` is enabled

Avoid modeling VB errors as raw host exceptions except for fatal VM faults.

Recommended approach:

- runtime helpers can raise structured VM errors
- the VM transfers control according to active `On Error` state

Current implementation notes:

- `ThreadContext` owns the active `Err` state
- each `CallFrame` tracks its active handler mode and last resume target
- `ThreadContext` also owns open-file state for text-oriented intrinsic file I/O
- supported file intrinsics currently use the intrinsic-call surface:
  `FreeFile`, `Open(path, mode, number)`, `Print`, `Write`, `Input`, `InputB`, `LineInput`, `EOF`, `LOF`, `Loc`, `Seek`, `Close`, `Reset`, and `FileLen`
- supported external procedures currently use module-level `Declare Sub` / `Declare Function`
  declarations and execute through a dedicated runtime FFI bridge
- current external-call scope is intentionally narrow:
  x86_64 Windows only, `extern "system"` ABI, up to 8 arguments, with the currently supported
  scalar, pointer, callback, and structured-`ByRef` shapes documented in
  [ffi_support.md](/abs/path/C:/codex/vba/docs/ffi_support.md)
- the supported/native-limited declaration surface is documented explicitly in
  [ffi_support.md](/abs/path/C:/codex/vba/docs/ffi_support.md)
- unsupported external-call cases currently fail with explicit runtime errors:
  unsupported platform/architecture execution, unsupported structured return shapes, unsupported
  by-value structured marshalling, unsupported native string/BSTR variant marshalling, and object
  shapes that do not expose a deliberate native interop surface
- supported dialog/host intrinsics currently use an `egui` host backend:
  `MsgBox` opens a native `egui` window with an OK button and returns `1`, `InputBox` opens a native `egui` window with editable text plus OK/Cancel, and `Shell` launches a process through the host shell and returns its process id
- unit tests keep dialog behavior deterministic through a test-only backend so the suite does not block on interactive windows
- `Err.Number`, `Err.Description`, and `Err.Clear` are implemented as intrinsics

## Conversions

Create one dedicated conversion subsystem.

It should define:

- numeric widening and narrowing
- string to numeric conversion
- string to date conversion
- boolean conversions
- object assignment compatibility
- `Variant` wrapping/unwrapping

If conversion logic spreads across instructions, compatibility will drift.

## Arithmetic and Comparison Semantics

Arithmetic helpers should be runtime functions, for example:

- `Add(Value, Value) -> Value`
- `Sub(Value, Value) -> Value`
- `Compare(Value, Value, ComparisonKind) -> Value`

These helpers must handle:

- primitive arithmetic
- string concatenation where required
- `Null` propagation
- `Variant` coercion
- overflow and type mismatch errors

## Intrinsics

Model built-ins as runtime-callable intrinsics with stable identifiers.

Initial groups:

- conversions
- math
- string
- array metadata
- type inspection
- diagnostics/output

Examples:

- `CInt`
- `CLng`
- `CDbl`
- `CStr`
- `Abs`
- `Len`
- `Mid$`
- `LBound`
- `UBound`
- `TypeName`
- `Debug.Print`

## Host Services

The runtime should consume host services through interfaces.

Examples:

- output sink for `Debug.Print`
- file system access later
- clock/date later
- COM bridge later

This keeps the VM testable without real VB6 host infrastructure.

Current implementation notes:

- the host layer can now load a code-only `.vbp` project and merge `.bas` and `.cls` sources into one executable unit
- `.cls` preprocessing strips common VB metadata lines such as `Attribute ...` and wrapper metadata before the parser sees the class body
- the CLI uses the host layer for both single-file and project execution

## Object Adapter Boundary

To keep future COM work separate from the VM core, the runtime now exposes:

- `ObjectAdapter` for runtime member access against interpreter-owned objects
- `InternalObjectAdapter` for current internal class instances
- `ComAdapterContract` as the placeholder interface for a future COM bridge

The current VM still executes early-bound method/property calls directly. The adapter layer exists so later late-bound dispatch can be added without rewriting object storage or call-frame internals.

## Recommended Bring-Up Order

1. Primitive `Value` tags
2. Basic conversions
3. Arithmetic/comparison helpers
4. Locals/globals via slots
5. `ReferenceCell`
6. Arrays
7. Internal objects/classes
8. Error state and `On Error`
9. Host hooks

## Non-Negotiable Tests

The runtime test suite should cover:

- `Empty` vs `Null` vs `Nothing`
- numeric coercions
- string to numeric conversions
- by-reference mutation
- nonzero array bounds
- `ReDim Preserve`
- object assignment rules
- function return slot assignment
- runtime error state transitions
