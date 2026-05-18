Option Explicit

Sub Main()

    Dim haystack As String
    dim needle As String
    Dim greeting_name As String
    haystack = "Hello, World!"
    needle = "World"

    if needle_in_haystack(haystack, needle) Then
        greeting_name = InputBox("What is your name?", "Name")       
        MsgBox "Hi, " & greeting_name & "! Found " & needle & " in " & haystack
    Else
        MsgBox "Did not find " & needle & " in " & haystack
    End If

    dim outfile 

    outfile = FreeFile
    Open "output.txt" For Output As #outfile
    Print #outfile, "Hello, World!"
    Close #outfile

End Sub

sub log_recursive(n as Integer)
    if n <= 0 Then
        Debug.Print "Done!"
    Else
        Debug.Print n
        log_recursive n - 1
    End If
End Sub

Function needle_in_haystack(haystack As String, needle As String) As Boolean
    needle_in_haystack = InStr(haystack, needle) > 0
End Function