Declare Function GetUserNameA Lib "advapi32.dll" (ByVal lpBuffer As String, nSize As Long) As Long

Sub Main()
    debug.print "Current User: " & GetUserName()
End Sub

Function GetUserName() As String
    Dim UserName As String * 255
    GetUserNameA UserName, 255
    GetUserName = Left$(UserName, InStr(UserName, Chr$(0)) - 1)
End Function