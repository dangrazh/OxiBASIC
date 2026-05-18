# AOT Native Backend Plan

## Objective

Add an ahead-of-time native backend that compiles supported VB6 source projects into a Windows
native executable instead of executing only through the bytecode VM.

The native backend should reuse as much of the existing frontend, semantic analysis, and runtime
semantics as possible. It should be introduced as a second backend, not as a replacement for the
current bytecode VM.

The intended pipeline becomes:

```text
VB6 source
  -> tokens
  -> AST
  -> bound AST
  -> backend-neutral lower IR
    -> bytecode module -> VM execution
    -> native IR -> object/executable generation
```

## Non-Goals For The First AOT Build

The first native backend should explicitly exclude:

- `.frm` and designer-driven projects
- COM automation and late binding
- p-code ingestion
- VB6 IDE/runtime host emulation
- binary compatibility with produced VB6 native executables
- broad cross-platform support

The first target should be:

- code-only `.bas` / `.cls` projects
- `Sub Main` entry point
- ordinary procedures, locals, branches, loops, arrays, strings, and core intrinsics
- Windows x64 output

## Why AOT Is A Separate Project

The current interpreter already has:

- parser
- binder
- typed bound tree
- lowering concepts
- runtime value model
- project loader for code-only `.vbp`

What it does not have yet is:

- a native-code IR/backend
- a runtime ABI for compiled code
- object/executable generation
- startup and linking

The hard parts are not only machine-code emission. The expensive work is:

- `Variant` fidelity
- coercion semantics
- strings
- arrays
- error handling
- object layout and dispatch
- host/runtime packaging

## Recommended Backend Strategy

### Recommendation

Use a backend-neutral middle layer plus a native code generator based on `Cranelift`.

Recommended stack:

- keep existing frontend and binder
- introduce a backend-neutral lower IR
- keep bytecode lowering as one backend
- add a Cranelift-based native backend as the second backend
- link against a Rust runtime support library

### Why Cranelift First

Cranelift is the best fit for the first native backend because:

- it is easier to integrate than raw LLVM
- it has a smaller surface area for codegen bring-up
- it is well suited to function-at-a-time compilation
- it makes it practical to emit object files and link them into an `.exe`

### Alternatives

#### LLVM

Pros:

- richer optimization pipeline
- broader ecosystem familiarity
- more flexibility for later advanced work

Cons:

- heavier integration cost
- larger debugging surface
- more work to bring up quickly in a Rust project

#### Custom x64 emitter

Pros:

- full control
- no large external backend dependency

Cons:

- too much low-level work for the current stage
- higher correctness risk
- slower time to first native executable

## Core Design Principle

Do not compile directly from AST or current bytecode.

The native backend should compile from the bound tree through a backend-neutral lower IR that
captures:

- resolved names
- explicit conversions
- typed temporaries
- structured or semi-structured control flow
- explicit runtime service calls
- explicit storage and reference operations

That IR should be shared by:

- the existing bytecode lowerer
- the new AOT backend

This keeps semantics centralized and prevents the bytecode format from becoming an accidental
compiler IR.

## Proposed Architecture

Add these layers:

```text
/src
  /mid
    ir.rs
    builder.rs
    verifier.rs
  /backend
    mod.rs
    bytecode_backend.rs
    native
      mod.rs
      cranelift_backend.rs
      abi.rs
      linker.rs
  /runtime
    abi.rs
    support.rs
```

### Layer Responsibilities

#### Mid-level IR

Purpose:

- act as the common executable representation between binding and backend-specific emission

Responsibilities:

- typed locals and temporaries
- explicit control-flow blocks
- calls to procedures, intrinsics, and runtime helpers
- loads/stores for locals, globals, fields, array elements, and references
- explicit error/control operations

#### Bytecode backend

Purpose:

- lower the mid-level IR to the existing stack-based bytecode

Responsibilities:

- preserve current VM path
- act as a correctness reference while AOT is being introduced

#### Native backend

Purpose:

- lower the same mid-level IR to native code plus metadata tables

Responsibilities:

- function emission
- static data emission
- object generation
- linking
- executable packaging

#### Runtime support library

Purpose:

- centralize all complex VB semantics so compiled code does not inline them ad hoc

Responsibilities:

- value helpers
- coercions
- strings
- arrays
- object runtime
- error state
- intrinsics
- external call helpers

## Native Runtime ABI

The compiled backend needs a stable ABI between emitted native code and the runtime library.

That ABI should be documented before serious code generation begins.

### ABI Principles

- compiled code should use direct native scalars for simple cases where possible
- complex VB semantics should be delegated to runtime helpers
- `ByRef` must be explicit in the ABI
- runtime state must be passed through an execution context pointer
- the ABI must be stable across all emitted functions in one build

### Required Runtime Context

Every compiled procedure should have access to a runtime context struct such as:

```text
ExecutionContext
  module_state_table
  static_local_table
  err_state
  output_sink
  file_system
  dialog_backend
  host_services
```

This can be passed as a hidden first parameter to compiled procedures.

### Value Categories

The ABI should support these categories explicitly:

- native scalar integers and booleans
- floating-point scalars
- runtime-managed string handles
- runtime-managed array handles
- object handles
- `Variant`
- `ByRef` cells

### Recommended First ABI Shape

For the first AOT build:

- `Integer`, `Long`, `Boolean`, `Single`, `Double` can be passed as native scalars
- `String` should be passed as a runtime-managed handle
- arrays should be passed as runtime-managed handles
- objects should be opaque runtime handles
- `Variant` should be boxed and passed by pointer or compact handle
- `ByRef` should be represented as typed addressable storage or a runtime reference descriptor

This is less optimized than a mature compiler ABI, but far easier to stabilize.

### ByRef Strategy

`ByRef` cannot be rebuilt later without churn.

The native ABI needs a `ByRef` story from day one:

- locals, globals, fields, and array elements must all have addressable representations
- temporaries passed to `ByRef` positions must go through the same legality rules used today by
  the binder/runtime
- runtime helper calls that mutate caller state must take explicit reference descriptors

A good model is:

- native simple locals can live in machine registers or stack slots
- when a `ByRef` is needed, the backend materializes an addressable stack slot or runtime cell
- complex storage locations use runtime helper functions that return a typed reference descriptor

## Mid-Level IR Requirements

The new IR should be strongly typed and block-based.

### Core Operations

The IR needs operations for:

- constants
- local/global/static loads and stores
- argument loads and stores
- binary and unary operations
- explicit conversions
- structured and unstructured branching
- procedure and intrinsic calls
- runtime helper calls
- object and field access
- array access
- allocation and initialization
- error handler state changes
- late/virtual dispatch placeholders

### Control Flow

The IR should support:

- basic blocks
- typed phi-like merging or explicit temporary assignment patterns
- named branch targets
- explicit return points
- explicit exceptional/error edges where required

### Source Mapping

Carry source metadata through the IR so both backends can report:

- file
- procedure
- line
- statement marker

This is necessary for runtime diagnostics and debugger-style tooling later.

## Runtime Support Library Refactor

The current runtime is VM-oriented. The AOT backend needs it to become backend-neutral.

### Refactor Goal

Split runtime code into:

- pure semantic helpers usable by both VM and native backend
- VM-specific dispatch and frame management
- native-backend support helpers

### Key Runtime Surfaces To Formalize

- `Variant` operations
- numeric conversions
- string allocation and mutation
- fixed-length string helpers
- array allocation and indexing
- object allocation and dispatch
- error state lifecycle
- intrinsic implementations
- external DLL invocation

### Suggested Runtime Modules

Add or clarify these modules:

- `src/runtime/abi.rs`
- `src/runtime/support.rs`
- `src/runtime/string_runtime.rs`
- `src/runtime/variant_runtime.rs`
- `src/runtime/array_runtime.rs`
- `src/runtime/object_runtime.rs`

The exact file split can vary, but the important point is to separate VM execution from semantic
helpers.

## Executable Generation

The native backend needs to produce a runnable Windows executable.

### Output Stages

1. emit compiled functions and static data to an object file
2. compile or include the runtime support library
3. generate an entry shim that initializes runtime state
4. link everything into a PE executable

### Startup Path

The startup sequence should be:

1. initialize runtime support
2. allocate global/module/static storage
3. initialize host services needed by code-only projects
4. run module initialization if required
5. call `Sub Main`
6. flush output and tear down runtime state

### Linker Strategy

Start with the system toolchain and a minimal linker wrapper.

The backend should be able to:

- emit a single object for generated code
- link it with the Rust runtime support library
- produce a stable `.exe` in a build output directory

## Error Handling Strategy

This is one of the hardest areas and needs an explicit plan.

### Recommendation

Do not use native exceptions as the primary VB error model.

Instead:

- keep `Err` state in the runtime context
- lower `On Error` behavior to explicit branches and handler state changes
- use helper return codes for operations that can fail
- preserve statement-boundary metadata for `Resume Next`

### First AOT Scope

The first AOT milestone should support:

- runtime panics converted to fatal diagnostics
- explicit intrinsic/runtime failures
- a narrow subset of current `On Error` behavior only after the basic backend is stable

Full VB6-compatible `On Error` behavior should come after the base backend can already compile and
run ordinary programs.

## Object Model Strategy

The native backend needs a real object layout story.

### Early Scope

For the first AOT build:

- support internal class objects only
- use runtime-managed object handles
- keep field layout metadata in the runtime
- dispatch methods through runtime or metadata tables rather than inlining everything

### Later Scope

After the base AOT path is stable:

- add interface dispatch tables for `Implements`
- align event plumbing with compiled call sites
- eventually layer COM and late binding on top of the runtime adapter model

## Intrinsics Strategy

Do not special-case too many intrinsics in the compiler backend.

The native backend should mostly lower intrinsics to runtime helper calls:

- string intrinsics
- file I/O
- dialogs
- environment helpers
- type inspection
- array helpers

This keeps compatibility logic in one place and reduces backend complexity.

## Validation Strategy

The AOT backend needs its own validation stream in addition to the current VM tests.

### Test Layers

1. IR construction tests
2. backend codegen tests for individual functions
3. runtime support unit tests
4. executable smoke tests for compiled `.bas` samples
5. differential tests comparing VM output against native-backend output

### Differential Testing

For every supported AOT feature, add paired tests that run:

- bytecode VM backend
- native AOT backend

and compare:

- stdout / `Debug.Print`
- return values
- runtime errors
- file outputs when applicable

This is the fastest way to keep the new backend aligned with the already working interpreter path.

## Milestone Plan

### AOT Milestone A1: Backend-Neutral IR

Objective:

- introduce a shared lower IR so the native backend does not compile directly from bytecode or AST

Deliverables:

- `src/mid` IR definition
- IR builder from bound tree
- IR verifier
- bytecode backend adapted to consume the new IR or a bridge layer

Code tasks:

- define IR value, block, procedure, and module types
- lower current bound statements and expressions into IR
- add an IR pretty-printer for debugging
- keep bytecode execution working throughout the refactor

Exit criteria:

- existing VM path runs through the new IR without regression on the supported subset

### AOT Milestone A2: Runtime ABI And Support Split

Objective:

- define the boundary between compiled code and runtime semantics

Deliverables:

- documented runtime ABI
- `ExecutionContext` definition
- backend-neutral runtime helper surface
- VM/runtime split between semantic helpers and interpreter mechanics

Code tasks:

- define function signatures for runtime helper calls
- extract VM-independent helpers from current runtime modules
- add tests around the new helper layer

Exit criteria:

- both the VM and future native backend can call the same semantic helper APIs

### AOT Milestone A3: Native Function Codegen Skeleton

Objective:

- emit native code for the smallest coherent function subset

Deliverables:

- Cranelift backend crate/module
- function emission for constants, locals, arithmetic, branches, and returns
- object-file emission

Code tasks:

- compile simple procedures with no strings, arrays, objects, or variants
- map IR locals to native values and stack slots
- emit a small linker smoke test

Exit criteria:

- a trivial `Sub Main` program compiles to a native `.exe` and runs successfully

### AOT Milestone A4: Calls, Globals, And Startup

Objective:

- make multi-procedure code-only projects compile and run as native executables

Deliverables:

- direct procedure call support
- module/global/static storage support
- entry shim and startup initialization

Code tasks:

- emit symbol tables and static storage metadata
- add runtime startup and shutdown helpers
- support code-only `.vbp` project entry resolution

Exit criteria:

- ordinary multi-procedure standard-module projects build into runnable `.exe` files

### AOT Milestone A5: Strings And Core Intrinsics

Objective:

- support the first class of nontrivial real-world VB6 programs in native mode

Deliverables:

- runtime-managed string ABI
- native lowering for string operations and `&`
- helper-call lowering for core intrinsics

Code tasks:

- define string handle type and ownership rules
- lower `Debug.Print`, `Len`, `Left$`, `Mid$`, `Right$`, `CStr`, and related helpers
- add compiled smoke tests for ordinary string-heavy samples

Exit criteria:

- code-only business-logic programs that rely on strings and common intrinsics run identically in
  VM and AOT mode

### AOT Milestone A6: Arrays And ByRef

Objective:

- support the storage patterns that most supported VB code relies on

Deliverables:

- runtime-managed array ABI
- native lowering for array load/store and `ReDim`
- native `ByRef` support for locals, globals, and array elements

Code tasks:

- define reference descriptor strategy
- lower `ReDim`, element access, `LBound`, `UBound`, and `For Each` array paths
- add differential tests for `ByRef` mutation and array resizing

Exit criteria:

- array- and `ByRef`-heavy samples no longer require falling back to the VM

### AOT Milestone A7: Variant And Coercion Core

Objective:

- support the central compatibility type without compromising runtime correctness

Deliverables:

- `Variant` ABI representation
- runtime helper lowering for `Variant` operators and conversions
- mixed-type expression support in native mode

Code tasks:

- lower variant boxing/unboxing through runtime helpers
- align native codegen with the runtime coercion matrix
- add extensive differential tests across mixed-type expressions

Exit criteria:

- the native backend can run the same supported `Variant` subset as the VM backend

### AOT Milestone A8: Classes And Internal Object Runtime

Objective:

- make the native backend usable for the current internal class model

Deliverables:

- object handle ABI
- field/property/method support
- interface dispatch for the implemented `Implements` subset

Code tasks:

- lower object creation and member operations
- add metadata-driven dispatch support
- align event-related runtime hooks where already supported by the interpreter

Exit criteria:

- code-only projects using the current internal object model can compile and run natively

### AOT Milestone A9: Error Handling

Objective:

- support the currently implemented `On Error` subset in native mode

Deliverables:

- native handler state management
- `Err` lifecycle integration
- `Resume Next` and label-based error flow for the supported subset

Code tasks:

- lower error-sensitive operations to checked helper calls
- preserve statement-boundary metadata
- compare VM and AOT behavior for supported error-handling samples

Exit criteria:

- the native backend reaches parity with the current interpreter subset for procedural error
  handling

### AOT Milestone A10: Productionization

Objective:

- make the backend usable as a real compiler mode rather than a prototype

Deliverables:

- CLI mode such as `build --backend native`
- output directory structure
- debug/disassembly tooling
- stable diagnostics for backend failures

Code tasks:

- extend the CLI and host entry points
- add build artifacts and diagnostic reporting
- document supported AOT subset and known gaps

Exit criteria:

- users can build a supported project into an `.exe` through a documented CLI flow

## Suggested Execution Order

Implement the native backend in this order:

1. A1: backend-neutral IR
2. A2: runtime ABI and support split
3. A3: native function codegen skeleton
4. A4: calls, globals, and startup
5. A5: strings and core intrinsics
6. A6: arrays and `ByRef`
7. A7: `Variant` and coercion core
8. A8: classes and internal object runtime
9. A9: error handling
10. A10: productionization

This order gets to a runnable native `.exe` quickly, then expands along the same value and object
axes that already drive the interpreter's compatibility roadmap.

## CLI Shape

Recommended user-facing commands:

```text
vba run samples\hello.bas
vba build samples\hello.bas --backend vm
vba build samples\hello.bas --backend native
vba build project.vbp --backend native
```

Possible output structure:

```text
/build
  /native
    hello.exe
    hello.obj
    hello.map
  /bytecode
    hello.vbc
```

## Main Risks

- trying to compile directly from current bytecode and discovering too late that semantic detail is
  missing
- letting VM-specific runtime assumptions leak into the native ABI
- underestimating `Variant` and error-handling complexity
- introducing too much optimization before the backend is semantically correct
- broadening scope to forms or COM too early

## Practical Definition Of Success

The first successful AOT milestone is not "full VB6 native compilation."

It is:

- a code-only project
- compiled from source
- linked into a Windows `.exe`
- using the same binder/runtime semantics as the VM path
- producing the same output as the bytecode backend for a constrained supported subset

Once that exists, the native backend can expand feature by feature without destabilizing the
existing interpreter.
