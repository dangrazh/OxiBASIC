sub Main()

    Call TestLoadDelimFile
    
end sub

Sub TestLoadDelimFile()

    Dim stFile As String
    Dim tData As cDataTable
    dim num_recs As Long
    dim file_size As Long
    ' Dim wbNew As Workbook
    ' Dim wsNew As Worksheet
    
    ' stFile = "P:\Dani\Programming\LargeDataSet.csv"
    stFile = "C:\codex\vba\DataTable\TestSmall.csv"
    ' stFile =     "C:\codex\vba\DataTable\TestMedium_500k.csv"

    Debug.Print Now() & ": Start"
    

    Set tData = New cDataTable
    tData.LoadDelimTextFile stFile, ";", vbCrLf, True   ', , 1
    ' tData.LoadDelimTextFile stFile, ",", vbCrLf, True   ', , 1

        

    Debug.Print Now() & ": done"
    Debug.Assert tData.RecordCount > 1000
    Debug.Print Now() & ": loaded " & tData.RecordCount & " rows and " & tData.ColumnCount & " columns"

    
        
    ' Set wbNew = Workbooks.Add
    ' Set wsNew = wbNew.Worksheets(1)
    
    ' tData.DumpToRange wsNew, wsNew.Range("A1")

    

End Sub

