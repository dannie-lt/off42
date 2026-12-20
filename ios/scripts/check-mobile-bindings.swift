// Compile alongside the generated Swift bindings and the actual editor queue. No UIKit or simulator.
import Foundation

@main
struct MobileBindingCheck {
    enum Failure: Error { case failed(String), writeDenied }

    static func require(_ condition: Bool, _ message: String) throws {
        if !condition { throw Failure.failed(message) }
    }

    static func paragraph(_ session: EditSession) throws -> (UInt64, String) {
        let data = try Data(session.snapshot(optionsJson: "").utf8)
        guard let snapshot = try JSONSerialization.jsonObject(with: data) as? [String: Any],
              let blocks = snapshot["blocks"] as? [[String: Any]],
              let first = blocks.first(where: { $0["type"] as? String == "paragraph" }),
              let id = first["id"] as? NSNumber, let runs = first["runs"] as? [[String: Any]] else {
            throw Failure.failed("missing paragraph")
        }
        return (id.uint64Value, runs.compactMap { $0["text"] as? String }.joined())
    }

    @MainActor
    static func main() async {
        do { try await check() }
        catch { print("FAIL", error); exit(1) }
    }

    @MainActor
    static func check() async throws {
        let doc = try EditSession.blank(kind: .document)
        doc.useFileHistory()
        let (id, _) = try paragraph(doc)
        @MainActor func insert(_ text: String) throws {
            _ = try doc.apply(commandJson: #"{"command":"insert_text","at":{"id":\#(id),"offset":0},"text":"\#(text)"}"#)
        }
        let queue = EditorSaveQueue()
        let delay = Duration.seconds(60)
        var errors = 0
        var snapshots = [SavedDocument]()
        try insert("Первая")
        queue.changed(after: delay) {}
        let failed = await queue.flush({ throw Failure.writeDenied }, onError: { _ in errors += 1 })
        try require(!failed && queue.dirty && errors == 1, "failed write lost the draft")
        let save: @MainActor () async throws -> Void = {
            snapshots.append(try doc.saveDocumentWithPreview(ext: "docx"))
            if snapshots.count == 1 {
                try insert("Вторая ")
                queue.changed(after: delay) {}
                await Task.yield()
            }
        }
        let second = Task { @MainActor in await queue.flush(save, onError: { _ in errors += 1 }) }
        let firstOK = await queue.flush(save, onError: { _ in errors += 1 })
        let secondOK = await second.value
        try require(firstOK && secondOK && !queue.dirty && errors == 1 && snapshots.count == 2, "queue revisions")
        for (result, expected) in zip(snapshots, ["Первая", "Вторая Первая"]) {
            let opened = try EditSession.open(bytes: result.bytes, ext: "docx")
            try require(try paragraph(opened).1 == expected, "DOCX revision")
            try require(result.preview.html.contains(expected), "stale DOCX preview")
        }
        try require(!snapshots[0].preview.html.contains("Вторая"), "first preview changed")
        print("PASS DOCX revisions, failed save, retry, simultaneous flush and previews")

        let sheet = try EditSession.blank(kind: .spreadsheet)
        sheet.useFileHistory()
        _ = try sheet.apply(commandJson: #"{"command":"set_cells","sheet":0,"range":"B2","values":[["OFF42"]]}"#)
        let xlsx = try sheet.save(ext: "xlsx", dropPackageParts: false)
        let cell = try officeRead(bytes: xlsx, ext: "xlsx", index: 0, address: "B2")
        try require(cell.text == "OFF42" && !sheet.status().canUndo, "XLSX file history")
        print("PASS XLSX cell after save")

        let slides = try PresentationSession.open(bytes: officeBlank(kind: .presentation), ext: "pptx")
        slides.useFileHistory()
        _ = try slides.apply(commandJson: #"{"command":"set_notes","slide":0,"notes":"OFF42 round trip"}"#, media: Data())
        let reopened = try PresentationSession.open(bytes: slides.save(ext: "pptx"), ext: "pptx")
        try require(reopened.state().contains("OFF42 round trip"), "PPTX notes")
        print("PASS PPTX notes after save")
    }
}
