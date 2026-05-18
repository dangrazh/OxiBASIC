Sub Main()

    Dim coll As Collection
    Set coll = New Collection
    coll.Add "Item 1"
    coll.Add "Item 2"
    coll.Add "Item 3"

    debug.print "Items in collection: " & coll.Count

    Dim item As Variant
    For Each item In coll
       Debug.Print item
    Next item

    dim out as String
    out = "Line 1" & vbCrLf & "Line 2" & vbCrLf & "Line 3"
    debug.print out

End Sub