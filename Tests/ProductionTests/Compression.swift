import Foundation
import Shared
import zlib

func checkCompression() -> [String] {
    var failures = [String]()
    do {
        let bytes = Data("123456789".utf8)
        let repeated = Data(repeating: 42, count: 150_000)
        var zip = ZipArchive()
        zip["stored"] = bytes
        zip.storedUncompressed.insert("stored")
        zip["compressed"] = repeated
        zip["empty"] = Data()
        let encoded = zip.data()
        let back = try ZipArchive(data: (Data([1, 2]) + encoded).dropFirst(2))
        if back.entries != zip.entries || back.order != zip.order || !back.storedUncompressed.contains("stored") {
            failures.append("stored, deflated or empty entry changed")
        }
        let selected = try ZipArchive(data: encoded, retaining: ["compressed"])
        if selected.order != ["compressed"] || selected["compressed"] != repeated || selected["stored"] != nil {
            failures.append("filtered archive retained unwanted data")
        }
        var broken = encoded
        guard let range = broken.range(of: bytes) else { return ["missing stored data"] }
        broken[range.lowerBound] ^= 1
        if (try? ZipArchive(data: broken, retaining: ["compressed"])) != nil {
            failures.append("discarded member escaped checksum validation")
        }
        // Change only the central CRC of a deflated, multi-buffer member.
        var wrongCRC = encoded
        guard let name = wrongCRC.range(of: Data("compressed".utf8), options: .backwards),
              name.lowerBound >= 46, wrongCRC[name.lowerBound - 36] == 8 else {
            return failures + ["missing deflated entry"]
        }
        wrongCRC[name.lowerBound - 30] ^= 1
        if (try? ZipArchive(data: wrongCRC, retaining: ["stored"])) != nil {
            failures.append("discarded deflated member escaped checksum validation")
        }
        let storedOnly = try ZipArchive(data: encoded, retaining: ["stored"])
        if storedOnly.entries != ["stored": bytes] { failures.append("discarded layer leaked into results") }
        // The old fixed 1 KiB allowance silently produced six invalid bytes on noisy images.
        var noise = Data(count: 8 << 20)
        noise.withUnsafeMutableBytes { arc4random_buf($0.baseAddress!, $0.count) }
        for input in [Data(), repeated, noise] {
            let encoded = try zlibCompress(input)
            var decoded = Data(count: max(1, input.count))
            var size = uLong(decoded.count)
            let status = decoded.withUnsafeMutableBytes { dst in
                encoded.withUnsafeBytes { src in
                    uncompress(dst.bindMemory(to: UInt8.self).baseAddress, &size,
                               src.bindMemory(to: UInt8.self).baseAddress, uLong(src.count))
                }
            }
            if status != Z_OK || size != input.count || decoded.prefix(input.count) != input {
                failures.append("PDF stream did not decode to \(input.count) original bytes")
            }
        }
    } catch { failures.append(String(describing: error)) }
    return failures
}
