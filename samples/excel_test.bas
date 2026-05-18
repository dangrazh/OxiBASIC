Sub Main()
    Dim app As Excel.Application
    Dim values() As Variant
    Dim block As Variant
    Dim wb As Excel.Workbook
    Dim ws As Excel.Worksheet

    Set app = CreateObject("Excel.Application")
    Set wb = app.ActiveWorkbook
    Set ws = app.ActiveSheet

    Debug.Print "App: " & app.Name
    Debug.Print "Workbook: " & wb.Name
    Debug.Print "Sheet: " & ws.Name

    ReDim values(1 To 2, 1 To 3)
    values(1, 1) = "Name"
    values(1, 2) = "Qty"
    values(1, 3) = "Active"
    values(2, 1) = "Widget"
    values(2, 2) = 12
    values(2, 3) = True

    ws.Range("A1:C2").Value2 = values

    Debug.Print "UsedRange: " & ws.UsedRange.Address
    Debug.Print "A1: " & CStr(ws.Cells(1, 1).Value2)
    Debug.Print "B2: " & CStr(ws.Cells(2, 2).Value2)
    Debug.Print "C2: " & CStr(ws.Cells(2, 3).Value2)

    block = ws.Range("A1:C2").Value2
    Debug.Print "Bounds r1=" & CStr(LBound(block, 1)) & " r2=" & CStr(UBound(block, 1))
    Debug.Print "Bounds c1=" & CStr(LBound(block, 2)) & " c2=" & CStr(UBound(block, 2))

    

    wb.Worksheets.Add
    app.Worksheets.Item("Sheet2").Range("B3").Select
    Debug.Print "Selection: " & app.Selection.Address

    wb.SaveAs "C:\codex\vba\excel\test_write.xlsx"
    Debug.Print "Saved path: " & wb.Path

    debug.print "Now reading from another file"
    Dim wb2 As Excel.Workbook
    Set wb2 = app.Workbooks.Open("C:\codex\vba\excel\test_read.xlsx")
    Dim ws2 As Excel.Worksheet
    Set ws2 = wb2.ActiveSheet   
    dim block2 as variant
    block2 = ws2.Range("A1:E4").Value2
    Debug.Print "Bounds r1=" & CStr(LBound(block2, 1)) & " r2=" & CStr(UBound(block2, 1))
    debug.Print "A1: " & CStr(ws2.Cells(1, 1).Value)
    Debug.Print "B1: " & CStr(ws2.Cells(1, 2).Value)
    Debug.Print "C1: " & CStr(ws2.Cells(1, 3).Value)

    debug.Print "A2: " & CStr(ws2.Cells(2, 1).Value)
    Debug.Print "B2: " & CStr(ws2.Cells(2, 2).Value)
    Debug.Print "C2: " & CStr(ws2.Cells(2, 3).Value)

End Sub