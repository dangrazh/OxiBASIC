Option Explicit

Sub Main()
    dim outfile 

    outfile = FreeFile
    Open "output.txt" For Output As #outfile
    Print #outfile, "Hello, World!"
    Close #outfile

End Sub

