import Foundation
import Shared

func checkXref() -> [String] {
    var failures = [String]()
    let prefix = "%PDF-1.4\n1 0 obj\n<<>>\nendobj\n"
    let table = "xref\n0 3\n0000000000 65535 f\r\n0000000009 00000 n\r\n0000000000 00000 n\r\n"
    let trailer = "trailer\n<< /Size 3 >>\nstartxref\n\(prefix.utf8.count)\n%%EOF\n"
    let expectedTable = "xref\n0 3\n0000000002 65535 f\r\n0000000009 00000 n\r\n0000000000 00001 f\r\n"
    let input = Data((prefix + table + trailer).utf8)
    let expected = Data((prefix + expectedTable + trailer).utf8)
    if PaginatedPDF.consistentXref(input) != expected { failures.append("repair changed an object or produced the wrong free list") }
    if PaginatedPDF.consistentXref(expected) != expected { failures.append("repair was not idempotent") }
    let sliced = (Data([1, 2, 3]) + input).dropFirst(3)
    if PaginatedPDF.consistentXref(sliced) != expected { failures.append("nonzero data start index") }
    for unchanged in [
        prefix + table + trailer.replacingOccurrences(of: "/Size", with: "/Prev 1 /Size"),
        prefix + table + "startxref\n99999999999999999999999999999\n%%EOF\n",
        prefix + "xref\n0 99999999999999999999999999999\n" + trailer,
        prefix + "xref\n0 3\n000000" + trailer,
        prefix + table + "startxref\n\(prefix.utf8.count)\n%%EOF"
    ] {
        let bytes = Data(unchanged.utf8)
        if PaginatedPDF.consistentXref(bytes) != bytes { failures.append("unexpected rewrite of incomplete or incremental data") }
    }
    return failures
}
