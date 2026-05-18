# Excel Host Emulation Plan

## Summary

This repository already has the main extension points needed for an Excel host emulation layer:

- `AutomationHost` can expose host globals, creatable objects, and COM-like type metadata.
- The binder can consume host-published `ComTypeInfo` and `AutomationGlobalInfo`.
- The VM can load host globals and dispatch through the existing adapter model.

That means Excel host support is not a compiler rewrite. It is primarily a host/runtime implementation effort, plus a few targeted enhancements where Excel semantics exceed the current automation surface.

Relevant integration points:

- [src/runtime/automation.rs](C:/codex/vba/src/runtime/automation.rs:14)
- [src/semantic/binder.rs](C:/codex/vba/src/semantic/binder.rs:42)
- [src/semantic/binder.rs](C:/codex/vba/src/semantic/binder.rs:2064)
- [src/semantic/binder.rs](C:/codex/vba/src/semantic/binder.rs:2452)
- [src/vm/mod.rs](C:/codex/vba/src/vm/mod.rs:871)
- [src/host/mod.rs](C:/codex/vba/src/host/mod.rs:174)

## Goals

The initial target should be a headless Excel-style macro host for workbook and worksheet automation, not full Excel parity.

The first useful scope is:

- `Application`
- `Workbooks`
- `Workbook`
- `Worksheets`
- `Worksheet`
- `Range`
- basic workbook state
- cell reads/writes
- range addressing
- a narrow event surface

The following should be explicitly deferred from the initial implementation:

- full formula engine
- recalculation chain
- formatting fidelity
- charts and shapes
- PivotTables
- ListObjects
- ActiveX controls
- real COM interop with installed Excel

## Proposed Module Layout

Add a new `src/excel/` module and expose it from [src/lib.rs](C:/codex/vba/src/lib.rs:1).

Suggested file layout:

- `src/excel/mod.rs`
- `src/excel/host.rs`
- `src/excel/types.rs`
- `src/excel/model.rs`
- `src/excel/address.rs`
- `src/excel/events.rs`
- `src/excel/tests.rs`
- `src/excel/adapters/application.rs`
- `src/excel/adapters/workbooks.rs`
- `src/excel/adapters/workbook.rs`
- `src/excel/adapters/worksheets.rs`
- `src/excel/adapters/worksheet.rs`
- `src/excel/adapters/range.rs`

## Phase 1: Host Shell

Create `ExcelAutomationHost` in `src/excel/host.rs` implementing `AutomationHost`.

Responsibilities:

- expose globals via `known_globals()`
- expose type metadata via `known_type_infos()`
- create objects via `create_object()`
- optionally resolve running objects later via `get_object()`

Initial globals:

- `Application -> Excel.Application`
- optionally `ActiveWorkbook`
- optionally `ActiveSheet`
- optionally `Selection`

Initial constructors:

- `ExcelAutomationHost::new_empty()`
- `ExcelAutomationHost::with_workbook(...)`

The first version should be purely in-memory.

Deliverable:

- host can be passed into `HostRuntime`
- binder sees Excel globals and object types
- code can bind and run against `Application.Name`, `Application.ActiveWorkbook`, and `ActiveSheet.Name`
- All new objects and their members / functions as well as new types are known to the LSP implementation and dot-triggered intellisense works on these new objects.

## Phase 2: In-Memory Workbook Model

Add the core model to `src/excel/model.rs`.

Suggested structs:

- `ExcelAppModel`
- `WorkbookCollection`
- `WorkbookModel`
- `WorksheetCollection`
- `WorksheetModel`
- `CellValue`
- `RangeRef`
- `SelectionState`

Minimum workbook state:

- workbook name
- workbook path
- saved flag
- ordered worksheet collection
- worksheet lookup by case-insensitive name
- sparse cell storage keyed by `(row, col)`
- active workbook index
- active worksheet index
- active selection

The first pass should support values only:

- empty
- string
- number
- boolean
- error
- date

Do not implement formulas initially.

Deliverable:

- adapters can resolve and mutate workbook, worksheet, and cell state without any file I/O dependency

Detailed implementation plan for this repo:

- `ExcelAppModel`
  - owns the top-level application state
  - fields:
    - `application_name`
    - `visible`
    - `workbooks: WorkbookCollection`
    - `active_workbook_index: Option<usize>`
  - helper methods:
    - `new_empty()`
    - `with_workbook(...)`
    - `active_workbook()`
    - `active_workbook_mut()`
    - `active_sheet()`
    - `active_sheet_mut()`

- `WorkbookCollection`
  - wraps ordered `Vec<WorkbookModel>`
  - provides:
    - count
    - zero-based internal access
    - case-insensitive lookup by workbook name
    - append and replace helpers

- `WorkbookModel`
  - fields:
    - `name`
    - `path: Option<String>`
    - `saved: bool`
    - `worksheets: WorksheetCollection`
    - `active_sheet_index: Option<usize>`
    - `selection: Option<SelectionState>`
  - helper methods:
    - `new(name)`
    - `with_sheet(name, worksheet)`
    - `active_sheet()`
    - `active_sheet_mut()`
    - `set_selection(...)`

- `WorksheetCollection`
  - wraps ordered `Vec<WorksheetModel>`
  - provides:
    - count
    - zero-based internal access
    - case-insensitive lookup by sheet name
    - append helpers

- `WorksheetModel`
  - fields:
    - `name`
    - `cells: HashMap<(i64, i64), CellValue>`
  - helper methods:
    - `new(name)`
    - `cell(row, col)`
    - `set_cell(row, col, value)`
    - `clear_cell(row, col)`
    - `used_cells()`

- `CellValue`
  - enum covering the initial scalar surface only:
    - `Empty`
    - `String(String)`
    - `Number(f64)`
    - `Boolean(bool)`
    - `Error(i32)`
    - `Date(f64)`
  - notes:
    - no formula AST
    - no formatting layer
    - no array values yet

- `RangeRef`
  - a pure model-level rectangular reference
  - fields:
    - `start: CellAddress`
    - `end: CellAddress`
  - helper methods:
    - canonicalized constructor
    - `single_cell(row, col)`

- `SelectionState`
  - fields:
    - `worksheet_index`
    - `range: RangeRef`
  - scoped to the workbook model so it does not need its own workbook index

Behavioral rules for the first Phase 2 pass:

- rows and columns are 1-based when stored through public helpers
- storing `CellValue::Empty` should remove the sparse cell entry instead of keeping empty payloads everywhere
- workbook and worksheet lookup should be case-insensitive
- `WorkbookModel::selection` should always point at a worksheet inside the same workbook
- if a workbook has worksheets but no active sheet index, the first worksheet should be used as the default active sheet

Testing requirements for Phase 2:

- creating a workbook with one sheet yields a valid active sheet
- workbook lookup by name is case-insensitive
- worksheet lookup by name is case-insensitive
- cell writes and reads roundtrip for all Phase 2 value kinds
- writing `Empty` removes the sparse entry
- selection state can be updated independently of cell values

## Phase 3: Address Parsing

Add `src/excel/address.rs`.

Support these addressing forms first:

- `A1`
- `A1:B5`
- `Cells(row, col)`

Both row and column indexes should be 1-based.

Needed helpers:

- column label to index
- index to column label
- parse single-cell A1 address
- parse rectangular A1 range

This module should be heavily unit-tested early because all `Range` behavior depends on it.

Deliverable:

- a stable address parser used by worksheet and range adapters

Detailed implementation plan for this repo:

- `CellAddress`
  - keep as the public 1-based row/column carrier
  - add constructor validation so invalid zero/negative indexes are rejected early

- `RangeAddress`
  - keep as the parsed rectangular address carrier
  - support single-cell construction and two-endpoint construction
  - do not assume canonical ordering at parse time; leave normalization to `RangeRef`

- parsing helpers in `src/excel/address.rs`
  - `column_label_to_index(label: &str) -> Result<i64, ...>`
  - `index_to_column_label(index: i64) -> Result<String, ...>`
  - `parse_cell_address(input: &str) -> Result<CellAddress, ...>`
  - `parse_range_address(input: &str) -> Result<RangeAddress, ...>`
  - `cells_address(row: i64, column: i64) -> Result<CellAddress, ...>`

Behavioral rules:

- column labels are ASCII alphabetic only and case-insensitive
- row and column indexes are strictly 1-based
- `A1` parses as a single-cell range when used through `parse_range_address`
- `A1:B5` parses as a two-corner rectangular range
- malformed addresses such as empty strings, missing row numbers, non-letter column parts, zero indexes, or multiple `:` separators should fail explicitly

Testing requirements:

- roundtrip representative columns:
  - `A <-> 1`
  - `Z <-> 26`
  - `AA <-> 27`
  - `AZ <-> 52`
  - `XFD <-> 16384`
- parse single-cell addresses such as `A1` and `BC23`
- parse rectangular ranges such as `A1:B5`
- reject invalid inputs such as `A`, `1A`, `A0`, `A1:B2:C3`

Integration target for later phases:

- `Worksheet.Range("A1")`
- `Worksheet.Range("A1:B5")`
- `Worksheet.Cells(1, 2)`
- selection and `RangeRef` normalization in the Phase 2 model

## Phase 4: Runtime Adapters

Implement Excel object adapters on top of `ComAdapterContract` in [src/runtime/com_adapter_contract.rs](C:/codex/vba/src/runtime/com_adapter_contract.rs:43).

Phase 4 in this repo should be split into a first-pass scalar runtime surface and a later array-enabled expansion. The first pass is the right implementation target because Phase 5 still blocks multi-cell `Value` and `Value2`.

The concrete Phase 4 implementation should live under:

- `src/excel/adapters/application.rs`
- `src/excel/adapters/workbooks.rs`
- `src/excel/adapters/workbook.rs`
- `src/excel/adapters/worksheets.rs`
- `src/excel/adapters/worksheet.rs`
- `src/excel/adapters/range.rs`

The adapters should all operate against the shared in-memory `SharedExcelState` from Phase 2 and the `RangeRef` / address helpers from Phases 2 and 3.

### Excel.Application

Properties:

- `Name`
- `ActiveWorkbook`
- `ActiveSheet`
- `Selection`
- `Workbooks`
- `Worksheets`

Methods:

- `Range(address)`
- `Cells(row, col)`
- `Quit` as a no-op at first

### Excel.Workbooks

Properties:

- `Count`

Methods:

- `Item(indexOrName)`
- `Add`
- `Open(path)` as a fake/in-memory open first

Default member:

- `Item`

### Excel.Workbook

Properties:

- `Name`
- `Path`
- `Saved`
- `Worksheets`
- `ActiveSheet`

Methods:

- `Close`
- `Save`
- `SaveAs(path)`

### Excel.Worksheets

Properties:

- `Count`

Methods:

- `Item(indexOrName)`
- `Add([Before], [After], [Count], [Type])`

Default member:

- `Item`

### Excel.Worksheet

Properties:

- `Name`
- `Index`
- `UsedRange`

Methods:

- `Range(address)`
- `Cells(row, col)`

### Excel.Range

Properties:

- `Value`
- `Value2`
- `Row`
- `Column`
- `Rows`
- `Columns`
- `Count`
- `Address`

Methods:

- `Item(row, [column])`
- `Offset([rowOffset], [columnOffset])`
- `Resize([rowSize], [columnSize])`
- `Select`

Deliverable:

- simple workbook automation macros can navigate workbooks, sheets, cells, and ranges

Detailed implementation plan for this repo:

- `ExcelApplicationAdapter`
  - keep the existing members from Phase 1
  - add object factories for:
    - `Excel.Workbooks`
    - `Excel.Worksheets`
    - `Excel.Range`
  - implement:
    - `Selection` by reading `WorkbookModel::selection` for the active sheet and defaulting to `A1`
    - `Workbooks` by returning a collection adapter over `ExcelAppModel::workbooks`
    - `Worksheets` by projecting the active workbook’s worksheet collection
    - `Range(address)` by parsing A1 text through `parse_range_address(...)`
    - `Cells(row, col)` by producing a single-cell `RangeRef`
  - behavioral rules:
    - all row and column indexes are 1-based
    - `Range(...)` and `Cells(...)` should fail with a runtime error on invalid addresses or invalid indexes

- `ExcelWorkbooksAdapter`
  - back directly onto `WorkbookCollection`
  - implement:
    - `Count`
    - `Item(indexOrName)` using either 1-based numeric access or case-insensitive name lookup
    - `Add` by appending a new in-memory workbook named `Book{n}`
    - `Open(path)` as an in-memory open that seeds the workbook name from the file name and stores the path
  - set `default_member_name()` to `Item`
  - on `Add` and `Open`, update `active_workbook_index`

- `ExcelWorkbookAdapter`
  - extend the current Phase 1 adapter with:
    - `Worksheets`
    - `Save`
    - `SaveAs(path)`
    - `Close`
  - behavioral rules:
    - `Worksheets` returns a collection adapter for the workbook
    - `Save` and `SaveAs` update the model’s `saved` flag
    - `SaveAs` also updates `path`
    - `Close` is a no-op in the first pass

- `ExcelWorksheetsAdapter`
  - back directly onto `WorksheetCollection`
  - implement:
    - `Count`
    - `Item(indexOrName)` using 1-based numeric access or case-insensitive name lookup
    - `Add` by appending `Sheet{n}`
  - set `default_member_name()` to `Item`
  - on `Add`, update:
    - `WorkbookModel::active_sheet_index`
    - `WorkbookModel::selection` so later `Selection` reflects the new active sheet

- `ExcelWorksheetAdapter`
  - extend the current Phase 1 adapter with:
    - `UsedRange`
    - `Range(address)`
    - `Cells(row, col)`
  - behavioral rules:
    - `UsedRange` should compute a bounding box from the sparse cell store
    - for an empty sheet, `UsedRange` should return `A1`
    - `Range(address)` should delegate to the Phase 3 parser and wrap the result in `RangeRef`
    - `Cells(row, col)` should return a single-cell `Range`

- `ExcelRangeAdapter`
  - should hold:
    - `SharedExcelState`
    - `workbook_index`
    - `worksheet_index`
    - `RangeRef`
  - implement scalar members first:
    - `Value`
    - `Value2`
    - `Row`
    - `Column`
    - `Count`
    - `Address`
    - `Rows`
    - `Columns`
    - `Item(row, [column])`
    - `Offset([rowOffset], [columnOffset])`
    - `Resize([rowSize], [columnSize])`
    - `Select`
  - behavioral rules:
    - `Value` and `Value2`
      - for a single cell, convert between `CellValue` and `AutomationValue`
      - for multiple cells, fail explicitly until Phase 5 array support exists
    - `Address`
      - return an absolute A1-style address such as `$A$1` or `$A$1:$B$3`
    - `Item`
      - support `Item(row, column)` relative to the current range
      - support `Item(index)` as a 1-based row-major cell ordinal inside the range
    - `Offset`
      - preserve range size
      - fail if the result would move above row 1 or left of column 1
    - `Resize`
      - preserve the range origin
      - use omitted or zero arguments to mean “keep the current extent” in the first pass
    - `Select`
      - update `active_workbook_index`
      - update `active_sheet_index`
      - store `SelectionState` on the workbook
  - set `default_member_name()` to `Value`

- type metadata in `src/excel/types.rs`
  - expand the Phase 1 metadata so binder and LSP stay aligned with runtime support
  - add `ComTypeInfo` for:
    - `Excel.Workbooks`
    - `Excel.Worksheets`
    - `Excel.Range`
  - add new members on:
    - `Excel.Application`
    - `Excel.Workbook`
    - `Excel.Worksheet`
  - keep signatures deliberately scalar-friendly for the first pass:
    - `Range(address As String) As Excel.Range`
    - `Cells(row As Long, column As Long) As Excel.Range`
    - `Value` / `Value2` as `Variant`

Testing requirements for Phase 4:

1. `Application.Range("A1").Value2 = "Hello"` then `ActiveSheet.Range("A1").Value2` returns `"Hello"`.
2. `Application.Cells(2, 2).Value = 42` roundtrips through the sparse cell model.
3. `ActiveSheet.UsedRange.Address` expands around the actual populated cells.
4. `Workbooks.Add` increases `Workbooks.Count` and makes the new workbook active.
5. `Worksheets.Add` increases `Worksheets.Count` and makes the new sheet active.
6. `Range("B3").Select` updates `Application.Selection.Address` to `$B$3`.
7. `Range("A1:B2").Value2` fails with a clear array-support runtime error until Phase 5 is implemented.

## Phase 5: Fix the Main Excel Blockers

There are two repo-level gaps that will matter quickly.

### Blocker 1: Automation arrays

Current automation marshaling rejects arrays and variant arrays:

- [src/runtime/com_adapter_contract.rs](C:/codex/vba/src/runtime/com_adapter_contract.rs:82)
- [src/runtime/com_adapter_contract.rs](C:/codex/vba/src/runtime/com_adapter_contract.rs:126)

This must be extended because multi-cell `Range.Value` and `Range.Value2` require 2-D array transfers.

Suggested change:

- extend `AutomationValue` with an array representation
- add conversion helpers between `Value::Array` and automation arrays
- preserve VB/VBA lower bounds, ideally 1-based for Excel range arrays

### Blocker 2: COM `ByRef` signatures

The binder currently rejects COM members with `ByRef` parameters:

- [src/semantic/binder.rs](C:/codex/vba/src/semantic/binder.rs:2501)

First approach:

- avoid `ByRef` in initial Excel metadata where possible
- only relax binder/runtime behavior when a concrete API requires it

Deliverable:

- `Range("A1:B2").Value2` can roundtrip a 2-D array

Detailed implementation plan for this repo:

- extend `AutomationValue` in [src/runtime/com_adapter_contract.rs](C:/codex/vba/src/runtime/com_adapter_contract.rs:1)
  - add an `Array` variant carrying:
    - flattened values
    - explicit lower/upper bounds for each dimension
  - keep the array payload typed as automation scalars and automation objects, not raw `Value`

- add an `AutomationArray` carrier
  - fields:
    - `dimensions: Vec<ArrayDimension>`
    - `values: Vec<AutomationValue>`
  - flatten in the same row-major order already used by `ArrayValue`

- bridge between `AutomationArray` and the existing runtime array model
  - `automation_from_value(Value::Array(...))`
    - reject unallocated arrays
    - preserve each dimension’s lower and upper bounds
    - recursively marshal each element into `AutomationValue`
  - `value_from_automation(AutomationValue::Array(...))`
    - build a real `ArrayValue`
    - keep 1-based bounds for arrays originating from Excel ranges
    - use `Variant` as the element type for Excel range transfers

- add an `ArrayValue` constructor for explicit dimensions
  - current `from_values(...)` only handles 1-D zero-based arrays
  - Phase 5 needs a helper that accepts:
    - `element_type`
    - explicit `Vec<ArrayDimension>`
    - flattened `Vec<Value>`
  - validate that payload length matches the bounds product

- update `ExcelRangeAdapter`
  - reads:
    - scalar range returns a scalar `AutomationValue`
    - rectangular range returns a 2-D `AutomationArray`
    - use bounds `(1 To rowCount, 1 To columnCount)`
  - writes:
    - scalar range still accepts a scalar
    - rectangular range expects a 2-D `AutomationArray`
    - validate dimension count and extents against the target range
    - write flattened elements back into worksheet cells row by row

- conversion rules between worksheet cells and automation arrays
  - supported cell payloads:
    - empty
    - string
    - number
    - boolean
    - error
    - date
  - unsupported for Excel `Value` / `Value2`:
    - objects
    - records
  - single-cell assignment should reject array payloads

- testing requirements for Phase 5
  1. `Range("A1:B2").Value2` returns a 2-D array with bounds `1 To 2, 1 To 2`.
  2. A `Variant(1 To 2, 1 To 2)` array assigned to `Range("A1:B2").Value2` writes all four cells.
  3. Reading the same range back preserves the 2-D bounds.
  4. Shape mismatch fails clearly.
  5. Unallocated arrays still fail clearly in COM marshaling.

Current note for this repo:

- The Excel host now roundtrips 2-D range arrays through `Value` / `Value2`.
- Direct indexing of a `Variant` variable that contains an array value is still a separate interpreter limitation and is not part of Excel host emulation itself.

## Phase 6: Curated Excel Type Metadata

Add hand-authored metadata to `src/excel/types.rs` using:

- `ComTypeInfo`
- `ComMemberInfo`
- `ParameterSymbol`

This should be a curated subset, not an attempt to ingest the entire Excel type library.

Priorities:

- default members on collections
- chained return object types
- optional parameters
- common recorded-macro members

The binder’s typed COM path depends on this metadata quality:

- [src/semantic/binder.rs](C:/codex/vba/src/semantic/binder.rs:2452)
- [src/semantic/binder.rs](C:/codex/vba/src/semantic/binder.rs:2517)

Initial metadata target:

- around 40 to 60 members total

Deliverable:

- early-bound Excel-style code binds cleanly enough for LSP and static checking

Detailed implementation plan for this repo:

- keep `src/excel/types.rs` hand-authored
  - do not attempt type library import yet
  - keep the metadata limited to the runtime surface the host actually supports
  - prefer correctness over breadth

- curate the metadata around the implemented object graph
  - `Excel.Application`
  - `Excel.Workbooks`
  - `Excel.Workbook`
  - `Excel.Worksheets`
  - `Excel.Worksheet`
  - `Excel.Range`

- ensure every supported runtime member has matching metadata
  - `Application`
    - `Name`
    - `Visible`
    - `ActiveWorkbook`
    - `ActiveSheet`
    - `Selection`
    - `Workbooks`
    - `Worksheets`
    - `Range(address)`
    - `Cells(row, column)`
    - `Quit`
  - `Workbook`
    - `Name`
    - `Path`
    - `Saved`
    - `Worksheets`
    - `ActiveSheet`
    - `Close`
    - `Save`
    - `SaveAs(path)`
  - `Worksheet`
    - `Name`
    - `Index`
    - `UsedRange`
    - `Range(address)`
    - `Cells(row, column)`
  - `Range`
    - `Value`
    - `Value2`
    - `Row`
    - `Column`
    - `Count`
    - `Address`
    - `Rows`
    - `Columns`
    - `Item(row, [column])`
    - `Offset([rowOffset], [columnOffset])`
    - `Resize([rowSize], [columnSize])`
    - `Select`

- use metadata to model Excel collection semantics explicitly
  - mark `Workbooks.Item` as the default member of `Excel.Workbooks`
  - mark `Worksheets.Item` as the default member of `Excel.Worksheets`
  - keep `Range.Value` as the default member of `Excel.Range`
  - this enables shorthand forms such as:
    - `app.Workbooks(1)`
    - `app.Worksheets("Sheet1")`
    - `Selection` in value position

- preserve object-return typing for chainable calls
  - examples:
    - `Application.Workbooks -> Excel.Workbooks`
    - `Workbooks.Item(...) -> Excel.Workbook`
    - `Workbook.Worksheets -> Excel.Worksheets`
    - `Worksheets.Item(...) -> Excel.Worksheet`
    - `Worksheet.Range(...) -> Excel.Range`
    - `Range.Offset(...) -> Excel.Range`
    - `Range.Resize(...) -> Excel.Range`

- prefer optional parameters where the runtime already supports omission
  - `Range.Item(row, [column])`
  - `Range.Offset([rowOffset], [columnOffset])`
  - `Range.Resize([rowSize], [columnSize])`
  - do not add optional parameters to runtime members that still reject them at runtime

- binder follow-through for this phase
  - the typed COM binder should treat `object.Property(args)` as a default-member invocation when:
    - `Property` is a zero-argument COM property get
    - the property returns another COM object type
    - that returned COM type exposes a default member
  - this is required for Excel collection shorthand to bind correctly

- testing requirements for Phase 6
  1. Typed code using `app.ActiveWorkbook` and `app.ActiveSheet` binds without diagnostics.
  2. Typed collection shorthand such as `app.Workbooks(1)` binds without diagnostics.
  3. Typed collection shorthand such as `app.Worksheets("Sheet1")` binds without diagnostics.
  4. Typed optional-argument chains such as `Range("A1").Offset().Resize()` bind without diagnostics.
  5. LSP completions on `Application.` continue to expose the Excel members from the curated metadata.

Current note for this repo:

- Phase 6 should track the implemented host surface, not future Excel ambitions.
- If a member is not runnable in the adapters yet, it should generally not be added to the metadata just to make IntelliSense look broader than runtime reality.

## Phase 7: Runtime Wiring

Wire Excel host construction into the public runtime APIs.

Likely additions:

- helper constructors in `src/excel/host.rs`
- convenience wrappers in `src/host/mod.rs`

Suggested APIs:

- `HostRuntime::with_excel_host(...)`
- `compile_input_path_in_excel_runtime(...)`
- `run_input_path_in_excel_runtime(...)`

Do not change the default CLI behavior in [src/main.rs](C:/codex/vba/src/main.rs:26) initially. Keep Excel host activation explicit.

Deliverable:

- tests and future tools can opt into Excel emulation without affecting current runtime behavior

Detailed implementation plan for this repo:

- keep Excel host activation explicit at the API boundary
  - default host/runtime paths should remain generic
  - Excel emulation should be enabled through dedicated constructors and helpers

- convenience constructors
  - in `src/host/mod.rs`
    - `HostRuntime::with_excel_host()`
    - `HostSession::compile_in_excel_runtime(...)`
  - in `src/excel/host.rs`
    - `ExcelAutomationHost::runtime()`
    - `ExcelAutomationHost::runtime_with_workbook(...)`

- convenience compile/run wrappers
  - keep the existing explicit-option helpers:
    - `compile_input_path_in_excel_runtime(path, options)`
    - `run_input_path_in_excel_runtime(path, options)`
  - add default-options wrappers for callers that just want the Excel host:
    - `compile_input_path_in_excel_runtime_default(path)`
    - `run_input_path_in_excel_runtime_default(path)`

- crate exports
  - re-export the Excel runtime helpers from `src/lib.rs` so library consumers do not need to reach into `host::` internals

- CLI behavior for this repo
  - do not make Excel host mode implicit in the default `vba` binary
  - add an explicit `--excel-host` flag to opt into the Excel runtime
  - leave the plain path form using `HostRuntime::default()`
  - this keeps the CLI aligned with the generic host architecture and avoids baking Excel assumptions into every invocation

- testing requirements for Phase 7
  1. A path compiled through the default runtime still behaves like the generic host path.
  2. A path compiled through `compile_input_path_in_excel_runtime(...)` binds `Application`.
  3. A path run through `run_input_path_in_excel_runtime(...)` executes Excel host code end to end.
  4. `HostSession::compile_in_excel_runtime(...)` succeeds for a small Excel sample.
  5. The CLI argument parser accepts `--excel-host <path>` and still accepts `<path>` without the flag.

Current note for this repo:

- Earlier work temporarily wired the CLI directly to `HostRuntime::with_excel_host()`.
- Phase 7 should normalize that into an explicit opt-in runtime selection rather than leaving Excel mode as an implicit global default.

## Phase 8: Events

The runtime already has event subscription infrastructure for COM-backed sources:

- [src/runtime/com_adapter_contract.rs](C:/codex/vba/src/runtime/com_adapter_contract.rs:59)
- [src/runtime/com_adapter_contract.rs](C:/codex/vba/src/runtime/com_adapter_contract.rs:63)
- [src/vm/thread_context.rs](C:/codex/vba/src/vm/thread_context.rs:169)

Use that for a narrow Excel event surface first.

Initial event set:

- `Application.WorkbookOpen`
- `Workbook.BeforeClose`
- `Worksheet.Change`
- optionally `Worksheet.SelectionChange`

Implementation approach:

- model mutation enqueues pending events
- adapters surface them via `take_pending_events()`
- existing VM subscription routing dispatches `WithEvents` handlers

Deliverable:

- `WithEvents App As Excel.Application` and basic sheet events become viable

Detailed implementation plan for this repo:

- reuse the existing COM event plumbing
  - `supported_events()` advertises which event names an Excel adapter exposes
  - `take_pending_events()` returns queued `ComEventInvocation` values
  - `ThreadContext` already subscribes `WithEvents` variables against COM adapters through that interface

- add stable logical event source IDs for Excel COM objects
  - do not rely on `Rc` pointer identity because the Excel host frequently creates fresh wrapper objects
  - use `ComAdapterContract::native_interface_pointer()` to expose stable logical identities for:
    - `Excel.Workbook`
    - `Excel.Worksheet`
  - keep event delivery keyed to those stable IDs so:
    - `Set sheet = Application.ActiveSheet`
    - `sheet.Range("B2").Select`
    - `sheet.Range("B2").Value2 = "x"`
    all target the same `WithEvents sheet` subscription

- use a shared pending-event queue inside `SharedExcelState`
  - mutating adapters can enqueue events regardless of which adapter object the VM later drains
  - the invoked adapter can drain the shared queue and return all pending COM events

- implemented first-pass event surface for this repo
  - `Excel.Workbook`
    - `BeforeClose`
  - `Excel.Worksheet`
    - `Change`
    - `SelectionChange`

- event payloads in the current implementation
  - `Workbook.BeforeClose`
    - no arguments in the first pass
  - `Worksheet.Change`
    - one argument: the target `Excel.Range`
  - `Worksheet.SelectionChange`
    - one argument: the selected `Excel.Range`

- adapter responsibilities
  - `ExcelWorkbookAdapter`
    - advertise `BeforeClose`
    - enqueue `BeforeClose` when `Close` is invoked
  - `ExcelRangeAdapter`
    - enqueue `Change` after `Value` / `Value2` writes
    - enqueue `SelectionChange` after `Select`
  - `ExcelWorksheetAdapter`
    - advertise worksheet event names
    - expose a stable logical worksheet ID

- testing requirements for Phase 8
  1. `Dim WithEvents book As Excel.Workbook` receives `book_BeforeClose`.
  2. `Dim WithEvents sheet As Excel.Worksheet` receives `sheet_Change`.
  3. `Dim WithEvents sheet As Excel.Worksheet` receives `sheet_SelectionChange`.
  4. Event delivery still works when the mutating call happens through a different wrapper object than the original `WithEvents` assignment.

Current note for this repo:

- `Application.WorkbookOpen` was part of the original aspirational event list, but it is not included in the shipped Phase 8 subset yet.
- The current implementation intentionally ships the stable workbook and worksheet events first rather than exposing a broader event surface with unresolved VM re-entrancy issues.

## Phase 9: Persistence

Only add persistence after the in-memory automation surface is stable.

Persistence should be implemented through the Open Office Document / OOXML spreadsheet formats used by:

- `.xlsx`
- `.xlsm`

The first implementation should be intentionally narrow:

- workbook reading
- workbook writing
- worksheet structure
- cell values

Out of scope for the first pass:

- formatting and styles
- charts and drawings
- workbook macros/VBA project payload handling beyond preserving the container format as needed
- calculation chain semantics
- formula evaluation

Formula cells may be treated as plain text values in the first implementation.

Deliverable:

- workbook state can be loaded from and saved to `.xlsx` / `.xlsm` files with worksheet names and cell contents preserved

Detailed implementation plan for this repo:

- file format target
  - use the OOXML workbook container structure
  - support opening and saving:
    - `.xlsx`
    - `.xlsm`
  - treat both as ZIP-based document packages with workbook and worksheet XML parts

- persistence module layout
  - add a focused Excel persistence layer under `src/excel/` rather than mixing file-format logic into adapters
  - suggested files:
    - `src/excel/persistence/mod.rs`
    - `src/excel/persistence/ooxml.rs`
    - `src/excel/persistence/read.rs`
    - `src/excel/persistence/write.rs`

- read path
  - load workbook package from disk
  - parse:
    - workbook part
    - worksheet parts
    - shared strings if present
  - map workbook data into the existing in-memory model:
    - `WorkbookModel`
    - `WorksheetModel`
    - `CellValue`
  - preserve worksheet order and names
  - convert cell payloads into the Phase 2 scalar model:
    - shared string / inline string -> `CellValue::String`
    - numeric -> `CellValue::Number`
    - boolean -> `CellValue::Boolean`
    - error -> `CellValue::Error`
    - date may remain numeric unless a clear date encoding path is already available
  - formula cells:
    - do not evaluate
    - read the formula expression as plain text content when present
    - store it as `CellValue::String`

- write path
  - serialize the in-memory workbook model back to OOXML workbook and worksheet parts
  - generate worksheet XML from sparse cell storage
  - write only the minimum workbook structures needed for Excel/OpenXML consumers to open the file
  - first-pass serialization rules:
    - write strings as inline strings or shared strings
    - write numbers as numeric cells
    - write booleans as boolean cells
    - write errors only if a stable mapping is already available, otherwise fail explicitly
    - write formula-like text values as plain string cells
  - formatting may be omitted entirely

- `.xlsm` handling
  - first-pass requirement is workbook contents, not macro project editing
  - acceptable first behavior:
    - read workbook sheets and cell values from `.xlsm`
    - write workbook sheets and cell values back in an OOXML-compatible workbook package
  - if macro payload preservation is not yet implemented, document that clearly and fail conservatively rather than silently corrupting files

- runtime integration
  - wire persistence through the existing Excel runtime members rather than inventing separate APIs
  - `Workbooks.Open(path)` should populate a real workbook model from `.xlsx` / `.xlsm`
  - `Workbook.Save` and `Workbook.SaveAs(path)` should write the current workbook model to disk
  - keep the in-memory model as the source of truth during execution

- testing requirements for Phase 9
  1. Open a simple `.xlsx` file with multiple worksheets and verify worksheet names plus representative cell values.
  2. Save an in-memory workbook to `.xlsx` and reopen it through the same path.
  3. Open a simple `.xlsm` workbook and verify worksheet names plus representative cell values.
  4. Save a workbook containing strings, numbers, and booleans, then reopen and verify roundtrip fidelity.
  5. Verify that formula cells are loaded as plain text values rather than evaluated expressions.
  6. Verify that formatting differences do not affect read/write success because formatting is intentionally ignored.

Current note for this repo:

- This phase should focus on workbook contents only.
- Any format, style, or visual fidelity concerns should remain deferred.
- Formula support in this phase means storage and roundtrip as text, not calculation semantics.
- The current implementation now reads and writes workbook contents for `.xlsx` and `.xlsm`.
- `.xlsx` files are written as fresh minimal OOXML packages containing workbook and worksheet parts only.
- `.xlsm` files are read for worksheet names and cell values, and saves preserve unmodeled package entries from an existing `.xlsm` source package.
- Writing a brand-new `.xlsm` without an existing `.xlsm` template source is intentionally rejected for now so macro-related package parts are not silently discarded.

## Phase 10: Testing Strategy

Add tests at three layers.

### Unit tests

Focus:

- `address.rs`
- `model.rs`
- array marshaling
- `Range.Offset`
- `Range.Resize`
- `Range.Item`

### Binder tests

Focus:

- early-bound chains such as `Application.Workbooks.Item(1).Worksheets("Sheet1").Range("A1").Value`
- host globals such as `ActiveSheet.Range("A1")`
- `WithEvents App As Excel.Application`

### VM and integration tests

Use:

- [src/host/mod.rs](C:/codex/vba/src/host/mod.rs:174)
- [src/host/mod.rs](C:/codex/vba/src/host/mod.rs:201)

Construct a `HostRuntime` with an `ExcelAutomationHost` and run end-to-end modules against it.

Recommended first test corpus:

1. Read/write scalar cells through `Range("A1").Value2`.
2. Read/write scalar cells through `Cells(1, 1).Value2`.
3. Multi-cell roundtrip through 2-D arrays.
4. `Worksheets("Sheet1")` and `Worksheets(1)` default-member behavior.
5. `UsedRange` over sparse data.
6. `Selection` after `Range("B2").Select`.
7. `Worksheet.Change` fires once for a write.

## Suggested Milestones

### Milestone 1

- `Application`, `Workbook`, `Worksheet`, `Range`
- scalar `Value2`
- `A1` and `Cells`
- no events
- no persistence

### Milestone 2

- 2-D array `Value2`
- `Workbooks` and `Worksheets` collections
- `UsedRange`
- `Selection`
- `Select`
- minimal workbook open/save abstraction

### Milestone 3

- events
- broader metadata coverage
- compatibility pass against a macro corpus

## Estimated Change Hotspots

Existing files most likely to be touched:

- [src/lib.rs](C:/codex/vba/src/lib.rs:1)
- [src/host/mod.rs](C:/codex/vba/src/host/mod.rs:20)
- [src/runtime/com_adapter_contract.rs](C:/codex/vba/src/runtime/com_adapter_contract.rs:5)
- [src/semantic/binder.rs](C:/codex/vba/src/semantic/binder.rs:2452)

The VM should need only limited changes because the current host/global/adapter architecture is already aligned with this work.

## Recommended Initial Scope

Do not target “Excel compatibility” as a single goal.

Target this instead:

- headless Excel host emulation
- workbook and worksheet automation
- cell and range reads/writes
- small event subset
- no formula engine in the first pass

That scope is large but tractable within the current architecture. Anything broader risks turning into an unbounded Excel clone project before the first useful compatibility wins are delivered.
