# Linux Support Matrix

This document describes the current Linux support status of the interpreter and related tooling.

The short version is:

- the core compiler and bytecode VM are largely portable
- many runtime features work on Linux
- Windows-specific interop and host features do not

Linux support here means:

- the Rust project builds on Linux
- VB6/VBA source can be parsed, bound, lowered, and executed by the VM
- the documented feature behaves meaningfully on Linux without pretending to provide Windows-only behavior

## Status Summary

| Area | Linux Status | Notes |
| --- | --- | --- |
| Frontend (`lexer` / `parser` / binder / lowering) | Supported | Pure Rust implementation; no Windows dependency in the normal pipeline. |
| Bytecode VM execution | Supported | Core VM is platform-neutral. |
| Core runtime value semantics | Supported | Scalars, `Variant`, arrays, records, internal objects, error handling, and coercions are runtime-local features. |
| Standard code-only module execution (`.bas`) | Supported | Current CLI/runtime model should work on Linux. |
| Code-only project execution (`.vbp` with `Module=` / `Class=`) | Supported | Host loader is text-driven and not tied to Windows APIs. |
| `.cls` execution | Supported | Existing synthetic/preprocessed class path is portable. |
| `.frm` execution | Not supported | This is still a host backlog item on every platform. |
| LSP server | Supported | Pure Rust stdio server. |
| VS Code extension | Supported with Linux VS Code | The client is Node/VS Code based; it should work if the server binary is built on Linux. |
| File I/O intrinsics | Supported with caveats | Core functionality works, but some metadata/attribute semantics are narrower than Windows. |
| `Shell` intrinsic | Supported | Uses `sh -c ...` on non-Windows. |
| `MsgBox` / `InputBox` | Supported if GUI stack is available | Uses `egui` / `eframe`; requires a working Linux desktop environment. |
| External `Declare` calls | Not supported | Current implementation explicitly supports only `x86_64 Windows`. |
| WinAPI calls | Not supported | Windows-only by definition in the current runtime. |
| COM automation / `IDispatch` | Not supported | Still backlog work and fundamentally Windows-oriented in the current plan. |

## Detailed Matrix

### 1. Core Compiler And VM

| Feature | Linux Status | Notes |
| --- | --- | --- |
| Lexing and parsing | Supported | No OS-specific code in the standard frontend path. |
| Semantic binding | Supported | Platform-neutral. |
| Bytecode generation | Supported | Platform-neutral. |
| Bytecode interpretation | Supported | Platform-neutral VM design. |
| Conditional compilation constants | Partially supported | `Win32` / `Win64` evaluate based on the host; on Linux these should be false. `VBA6` / `VBA7` still exist as compile constants in the current implementation. |

### 2. Language Runtime

| Feature | Linux Status | Notes |
| --- | --- | --- |
| Numeric and string runtime semantics | Supported | Implemented in Rust runtime code. |
| `Variant`, `Empty`, `Null`, `Nothing`, `CVErr` | Supported | Runtime-local behavior. |
| Arrays and `ReDim Preserve` | Supported | Runtime-local behavior. |
| UDT / `Type` records | Supported | Runtime-local behavior. |
| Internal classes, properties, events, `WithEvents` | Supported | Internal object model is interpreter-owned, not OS-bound. |
| `On Error`, `Resume`, `GoSub` | Supported | VM/runtime feature, no OS dependency. |
| Built-in `Collection` | Supported | Runtime-local object implementation. |

### 3. Host And Project Model

| Feature | Linux Status | Notes |
| --- | --- | --- |
| Single-file execution | Supported | `main.rs` / host loader path is portable. |
| Code-only `.vbp` loading | Supported | Current `.vbp` loader is text-based. |
| `.frm` designer support | Not supported | Explicitly rejected today, regardless of OS. |
| `.frx` support | Not supported | Still backlog. |
| Full VB6 form/control runtime | Not supported | Still backlog. |

### 4. File System And Process Surface

| Feature | Linux Status | Notes |
| --- | --- | --- |
| `Open`, `Close`, `Print`, `Write`, `Input`, `Line Input`, `EOF`, `LOF`, `Loc`, `Seek` | Supported | Built on Rust file I/O. |
| Binary/Random `Get` / `Put` | Supported | Uses runtime file-transfer path, not Windows APIs. |
| `FileLen` | Supported | Portable filesystem query. |
| `FileDateTime` | Supported | Portable filesystem timestamp query. |
| `GetAttr` / `SetAttr` | Partial | Attribute behavior is intentionally narrow and does not try to emulate full Windows file attributes on Linux. |
| `FileAttr` | Partial | Works in the current runtime model, but only within the interpreter’s file abstraction. |
| `Shell` | Supported | Uses `sh -c` on Linux. Behavior differs from Windows `cmd /C`. |

### 5. UI And Interaction

| Feature | Linux Status | Notes |
| --- | --- | --- |
| `Debug.Print` | Supported | Console/runtime output sink. |
| `MsgBox` | Supported with GUI | Requires Linux GUI environment and `eframe` support. |
| `InputBox` | Supported with GUI | Same constraint as `MsgBox`. |
| Headless automated tests | Supported | Test backend avoids blocking GUI dialogs. |

### 6. Native Interop

| Feature | Linux Status | Notes |
| --- | --- | --- |
| `Declare Function` / `Declare Sub` general parsing | Supported | The language surface parses everywhere. |
| Executing external declarations | Not supported | Runtime currently errors outside `x86_64 Windows`. |
| Windows DLL loading | Not supported | Explicitly Windows-only implementation. |
| Linux `.so` loading through VB `Declare` | Not supported | No Linux ABI/marshalling backend exists yet. |
| Struct marshalling, callbacks, COM marshalling | Not supported | Backlog / unsupported. |

For the supported Windows-native envelope and declaration families, see
[ffi_support.md](/abs/path/C:/codex/vba/docs/ffi_support.md).

### 7. COM And Automation

| Feature | Linux Status | Notes |
| --- | --- | --- |
| Internal object adapter surface | Supported | Platform-neutral internal abstraction. |
| COM-backed object references | Not supported | Backlog. |
| `IDispatch` invocation | Not supported | Backlog. |
| Office/VBA automation compatibility | Not supported | Backlog and effectively Windows-oriented. |

### 8. Tooling

| Feature | Linux Status | Notes |
| --- | --- | --- |
| `vba_lsp` language server | Supported | Pure Rust stdio server. |
| VS Code extension | Supported | Requires Linux VS Code and a Linux-built `vba_lsp` binary. |
| Native AOT compilation backend | Not supported | Still design-stage only. |

## Current Linux Caveats

The main caveats on Linux today are:

1. External calls declared with `Declare` do not execute.
2. WinAPI-focused sample code will not work.
3. COM automation does not exist yet.
4. GUI intrinsics depend on a working desktop/display environment.
5. Some file metadata and attribute semantics are intentionally narrower than real Windows/VB behavior.

## Practical Guidance

Linux is a reasonable current target if you want to use the project for:

- parsing and analysis
- the LSP server
- running portable VB6/VBA language-subset code
- testing interpreter/runtime semantics that do not depend on WinAPI or COM

Linux is not yet a good target if you need:

- VB6 code that calls Windows DLLs
- Office automation
- COM object interaction
- full designer-era VB6 host behavior

## Recommended Next Steps For Better Linux Support

If Linux execution needs to become a first-class supported target, the next work should be:

1. add Linux CI build and test coverage
2. document or gate GUI/dialog behavior in headless environments
3. add a non-Windows external-call backend or explicitly disable `Declare` earlier with clearer diagnostics
4. expand filesystem compatibility notes and tests on Linux
5. keep Windows-specific COM and WinAPI features isolated behind explicit capability boundaries
