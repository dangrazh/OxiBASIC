' Private Declare  Function square Lib "C:\LocalData\Rust\learning\xls-function\target\release\xls_function.dll" (ByVal x As Double) As Double
' Private Declare  Function get_strings Lib "C:\LocalData\Rust\learning\xls-function\target\release\xls_function.dll" (lenght As Integer) As Long
' Private Declare  Sub free_string_array Lib "C:\LocalData\Rust\learning\xls-function\target\release\xls_function.dll" (ByVal ptr As Long, ByVal lenght As Long)

Sub Main()

    ' Dim stReturn As Variant
    ' Dim iLen As Integer
    Dim i As Long
    dim root as Double
    dim square as Double
    root = 5
    square = calc_square(root)

    Debug.Print "Square of " & root & " from is: " & square
    
    'stReturn = get_strings(iLen)
    
    'For i = LBound(stReturn) To UBound(stReturn)
    '    Debug.Print stReturn(i)
    'Next i
    
    Debug.Print "Done"
    
End Sub

Function calc_square(x As Double) As Double

    calc_square = x * x ' Replace with actual call to Rust function
    
End Function