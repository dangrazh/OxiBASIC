# FFI Support Matrix

This document describes the current external `Declare` / DLL interoperability envelope.

The short version is:

- the language surface for `Declare Sub` / `Declare Function` is broadly parsed and bound
- execution support is intentionally limited to `x86_64 Windows`
- the supported execution surface is now treated as an explicit compatibility layer with
  representative regression coverage

## Platform Envelope

| Area | Status | Notes |
| --- | --- | --- |
| Parsing `Declare` syntax | Supported | Available on every host target. |
| Binding `Declare` signatures | Supported | Includes `Alias`, `PtrSafe`, `Any`, callback `AddressOf`, arrays, UDTs, and COM-adjacent object signatures where the binder has metadata. |
| Executing external declarations | Supported only on `x86_64 Windows` | Other targets fail with an explicit runtime diagnostic naming the current OS and architecture. |
| Native ABI | Windows x64 `extern "system"` | Current bridge supports up to 8 arguments. |

## Supported Execution Families

Representative declaration families that are covered by tests today:

| Family | Example shape | Current status |
| --- | --- | --- |
| ANSI string input | `lstrlenA(ByVal s As String)` | Supported |
| Raw pointer/string via `Any` | `lstrlenA(ByVal p As Any)` | Supported |
| Fixed-length string buffer writeback | `GetComputerNameA(ByVal buf As String, ByRef size As Long)` | Supported |
| Implicit `ByRef` scalar temp interop | `GetUserNameA(ByVal buf As String, size As Long)` | Supported |
| Floating-point scalar ABI | `sqrt(ByVal x As Double) As Double` | Supported |
| Mixed scalar ABI | `ldexp(ByVal value As Double, ByVal exponent As Long)` | Supported |
| String return from pointer result | `GetCommandLineW() As String` | Supported in practical pointer-return cases |
| Pointer helpers | `VarPtr`, `StrPtr`, `ObjPtr` | Supported |
| `ByRef Variant` | `RtlMoveMemory dest As Variant, source As Variant` | Supported for the current scalar-compatible subset |
| `ByRef` UDT marshalling | `RtlMoveMemory dest As Point, source As Point` | Supported for deterministic scalar/nested-UDT layouts |
| `ByRef` scalar arrays | `RtlMoveMemory dest() As Long, source() As Long` | Supported for one-dimensional scalar arrays |
| Callbacks | `EnumWindows(ByVal callback As Any, ByVal lParam As Any)` with `AddressOf` | Supported in the current Windows x64 callback-thunk scope |

## COM-Adjacent Boundary

The FFI bridge now distinguishes these native-object cases explicitly:

| Runtime object shape | Can pass as `Object` | Can pass as `Variant(Object)` | Can pass as `Any` / raw-handle path | Notes |
| --- | --- | --- | --- | --- |
| COM-backed object with native interface pointer | Yes | Yes | Yes | Marshals as a native COM/interface pointer. |
| Opaque COM pointer reconstructed from native return | Yes | Yes | Yes | Preserves the pointer, but does not imply full automation dispatch support. |
| Host-backed object with native handle | No | No | Yes | Must be treated as a raw handle, not an automation object. |
| Internal VM object without native handle | No | No | No | Intentionally unsupported for native interop. |

## Current Deliberate Limits

The bridge still does not claim support for:

- non-Windows native execution
- non-`x86_64` Windows native execution
- `Decimal` native ABI marshalling
- structured return values
- `ByVal` UDT or array marshalling
- BSTR/string-bearing `Variant` native marshalling
- UDT string fields in native marshalling
- broad reconstruction of returned COM interfaces into rich automation adapters
- safe long-lived storage of callback pointers after the owning interpreter context ends

Unsupported cases should fail with explicit runtime diagnostics instead of silent coercion.

## Regression Corpus

The VM test suite contains a representative external-call corpus covering the supported declaration
families above. The current corpus includes:

- ANSI string input
- `Any`-based pointer input
- fixed-length string buffer writeback
- floating-point returns
- mixed scalar signatures
- pointer helper calls (`VarPtr`, `StrPtr`)
- `ByRef Variant`
- `ByRef` UDT
- `ByRef` scalar arrays
- callback declarations using `AddressOf`

The suite also asserts that non-supported platforms produce a deliberate runtime diagnostic instead
of a generic failure.

## Relationship To Other Docs

- [linux_support.md](/abs/path/C:/codex/vba/docs/linux_support.md) describes the broader Linux
  execution story and explicitly notes that native `Declare` execution is not available there.
- [runtime.md](/abs/path/C:/codex/vba/docs/runtime.md) describes the runtime architecture and
  summarizes the FFI bridge at a higher level.
