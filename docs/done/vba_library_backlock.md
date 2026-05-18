Please implement the full VBA Library Functionality. ensure you cover the following parts:

- Collection Class
- Constants
- ColorConstants
- DateTime
- FileSystem
- Information
- Interaction
- KeyCodeConstants
- Math
- Strings
- SystemColorConstants
- VbCompareMethod
- VbDateTimeFormat
- VbDayOfWeek
- VbFileAttribute
- VbMsgBoxStyle
- VbMsgBoxResult
- VbStrConv
- VbTriState
- VbVarType

## Current Status

| Family | Status | Notes |
| --- | --- | --- |
| Collection Class | Implemented | Built-in `Collection` supports `Add`, `Remove`, `Item`, `Count`, and `For Each`. |
| Constants | Implemented | Built-in VBA constants and enum-backed values are available through binder-resolved symbols. |
| ColorConstants | Implemented | Common `vb*` color constants are present; `RGB` and `QBColor` are executable. |
| DateTime | Implemented | Core date/time arithmetic, formatting, extraction, and naming helpers are available. |
| FileSystem | Partial | Text, binary, and random-access file modes are supported, including `Get`/`Put`; `SetAttr` is intentionally narrow and only guarantees `vbNormal` / `vbReadOnly` transitions portably. |
| Information | Implemented | `TypeName`, `VarType`, and the current `Is*` helpers are supported. |
| Interaction | Partial | `Choose`, `Switch`, `IIf`, `MsgBox`, `InputBox`, `Shell`, `Command`, and `Environ` work; `DoEvents` remains unsupported. |
| KeyCodeConstants | Implemented | The current built-in constant table includes common key-code values. |
| Math | Partial | Core scalar, finance, and color/math helpers are implemented; `CByte` remains unsupported because the runtime still lacks a first-class `Byte` type. |
| Strings | Partial | Common string and formatting helpers are implemented; `Format*` and `StrConv` follow the documented pragmatic subset rather than full VBA edge-case coverage. |
| SystemColorConstants | Implemented | Common `vb*` system color constants are present through the built-in constant surface. |
| VbCompareMethod | Implemented | Compare-mode constants are available and wired into current string compare helpers. |
| VbDateTimeFormat | Implemented | Date/time format constants are available and used by `FormatDateTime`. |
| VbDayOfWeek | Implemented | Day-of-week constants are available and used by date helpers. |
| VbFileAttribute | Partial | Attribute constants are present; runtime behavior is complete for inspection and partial for mutation. |
| VbMsgBoxStyle | Implemented | Common button/style constants are available and respected by the current dialog runtime. |
| VbMsgBoxResult | Implemented | Result constants are available and align with the current dialog return path. |
| VbStrConv | Partial | Common conversion flags are supported; the runtime still uses a compatibility-focused subset. |
| VbTriState | Implemented | Tri-state constants are available through the built-in constant surface. |
| VbVarType | Implemented | `vb*` vartype constants are available and align with current `VarType` behavior. |
