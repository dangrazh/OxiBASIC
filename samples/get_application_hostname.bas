Sub Main()
    
      Dim app As Excel.Application
      Dim workbookName As String
      Dim sheetName As String

      Set app = New Excel.Application

      workbookName = app.ActiveWorkbook.Name
      Debug.Print "Workbook: " & workbookName

      sheetName = app.ActiveSheet.Name
      Debug.Print "Worksheet: " & sheetName    



    

End Sub
