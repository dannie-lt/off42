import AppKit
import Shared
import PDFKit

/// Focused format/output regressions, called by --selftest and the native lifecycle audit.
enum PPTFilesAudit {
    static func fixture() -> Deck {
        var deck = Deck.makeDefault()
        deck.slides = []
        for (index, text) in ["VISIBLE-FIRST", "HIDDEN-MIDDLE", "VISIBLE-LAST"].enumerated() {
            var slide = Slide(layout: deck.layoutIndex(type: "blank") ?? 0)
            var object = SlideObject(id: 2, kind: .textBox, frame: CGRect(x: 40, y: 40, width: 500, height: 100))
            object.text = TextBody(paragraphs: [Paragraph(text, run: RunProps(size: 28, color: PColor(rgb: 0x123456)))])
            object.text?.paragraphs[0].runs[0].props.bold = true
            object.line = LineStyle(color: PColor(rgb: 0x2244AA), width: 3, dash: .dash)
            slide.objects = [object]
            slide.hidden = index == 1
            slide.notes = "  Notes \(index + 1)\twith CR\rand LF\nlast line  "
            deck.slides.append(slide)
        }
        var table = TableModel(rows: 2, columns: 2, width: 300)
        table.firstRow = false; table.bandRows = false; table.borderColor = PColor(rgb: 0xCC3311); table.borderWidth = 2.5
        table.cells[0][0].text.paragraphs = [Paragraph("A")]
        table.cells[0][1].text.paragraphs = [Paragraph("B")]
        table.cells[1][0].text.paragraphs = [Paragraph("C")]
        table.cells[1][1].text.paragraphs = [Paragraph("D")]
        var object = SlideObject(id: 3, kind: .table, frame: CGRect(x: 50, y: 200, width: 300, height: 56))
        object.table = table
        deck.slides[0].objects.append(object)
        return deck
    }

    static func run() -> Int {
        var checks = 0, failures = 0
        func check(_ name: String, _ ok: Bool) {
            checks += 1; if !ok { failures += 1 }
            print(ok ? "PASS" : "FAIL", "PPT files:", name)
        }
        let deck = fixture()
        checkPreviews(check)
        for ext in ["pptx", "odp"] {
            do {
                let picture = Data(base64Encoded: "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAIAAAB7QOjdAAAAD0lEQVR4nGN8H6fIwMAAAAgCAXDmdv9wAAAAAElFTkSuQmCC")!
                var source = deck
                var object = SlideObject(id: 42, kind: .picture, frame: CGRect(x: 20, y: 40, width: 100, height: 50))
                object.media = source.addMedia(picture, ext: "png")
                source.slides[0].objects.append(object)
                var package = try ZipArchive(data: DeckIO.write(source, ext: ext))
                let attachment = Data([42, 0, 255])
                package["Metadata/extension.bin"] = attachment
                let original = package.data()
                var opened = try DeckIO.read(original, ext: ext)
                let unchanged = try DeckIO.write(opened, ext: ext)
                check(ext + " unchanged file preserves the exact archive including foreign data", unchanged == original)
                opened.slides[0].objects.removeAll { $0.kind == .picture }
                let saved = try ZipArchive(data: DeckIO.write(opened, ext: ext))
                check(ext + " deletion removes the native picture and preserves the foreign entry",
                      !saved.entries.values.contains(picture) && saved["Metadata/extension.bin"] == attachment)
                let other = ext == "odp" ? "pptx" : "odp"
                let converted = try ZipArchive(data: DeckIO.write(opened, ext: other))
                check(ext + " conversion excludes source-specific foreign entries", converted["Metadata/extension.bin"] == nil)
            } catch { check(ext + " media deletion and conversion: " + error.localizedDescription, false) }
        }
        // Magic Move is written as PowerPoint Morph (with a fade fallback) and read back; ODP keeps a fade.
        do {
            var source = deck
            source.slides[1].transition = Transition(kind: .magicMove, duration: 1.2)
            let pptx = try DeckIO.write(source, ext: "pptx")
            let opened = try DeckIO.read(pptx, ext: "pptx")
            check("pptx Magic Move round trips as Morph", opened.slides[1].transition.kind == .magicMove)
            let xml = String(data: try ZipArchive(data: pptx)["ppt/slides/slide2.xml"] ?? Data(), encoding: .utf8) ?? ""
            check("pptx Magic Move has a fade fallback", xml.contains("p159:morph") && xml.contains("<mc:Fallback><p:transition") && xml.contains("<p:fade/>"))
            let odp = try DeckIO.read(DeckIO.write(source, ext: "odp"), ext: "odp")
            check("odp Magic Move is written as a fade", odp.slides[1].transition.kind == .fade)
        } catch { check("Magic Move round trip: " + error.localizedDescription, false) }
        // Magic Move pairs objects by name, then by text; unmatched objects fade.
        do {
            var a = SlideObject(id: 1, kind: .shape, frame: CGRect(x: 0, y: 0, width: 10, height: 10)); a.name = "Logo"
            var b = SlideObject(id: 2, kind: .textBox, frame: CGRect(x: 0, y: 20, width: 50, height: 10)); b.text = TextBody(paragraphs: [Paragraph("Revenue")])
            let c = SlideObject(id: 3, kind: .shape, frame: CGRect(x: 50, y: 50, width: 10, height: 10))
            var a2 = a; a2.id = 7; a2.frame = CGRect(x: 100, y: 100, width: 40, height: 40)
            var b2 = b; b2.id = 8; b2.frame.origin.y = 200
            let d = SlideObject(id: 9, kind: .shape, frame: CGRect(x: 5, y: 5, width: 10, height: 10))
            let pairs = SlideShowController.magicMovePairs([a, b, c], [d, b2, a2])
            check("Magic Move matches objects by name and text", pairs.count == 2 && pairs.contains { $0.0.id == 1 && $0.1.id == 7 } && pairs.contains { $0.0.id == 2 && $0.1.id == 8 })
        }
        for ext in ["pptx", "odp", "potx", "otp"] {
            do {
                let bytes = try DeckIO.write(deck, ext: ext)
                let result = try DeckIO.read(bytes, ext: ext)
                let untouched = try DeckIO.write(result, ext: ext)
                check(ext + " unchanged file round trips byte for byte", untouched == bytes)
                check(ext + " slide order and hidden state", result.slides.count == 3 && result.slides[1].hidden && !result.slides[0].hidden && result.slides[2].objects.first?.text?.plainText == "VISIBLE-LAST")
                check(ext + " notes preserve whitespace, CR, LF and tabs", result.slides.first?.notes == deck.slides[0].notes)
                let text = result.slides[0].objects.first?.text?.paragraphs.first?.runs.first
                check(ext + " rich text survives", text?.text == "VISIBLE-FIRST" && text?.props.bold == true && text?.props.size == 28)
                let line = result.slides[0].objects.first?.line
                check(ext + " shape border colour width and dash survive", line?.color?.resolved(result.theme) == PColor(rgb: 0x2244AA).resolved(result.theme) && abs((line?.width ?? 0) - 3) < 0.02 && line?.dash == .dash)
                let table = result.slides[0].objects.first(where: { $0.kind == .table })?.table
                check(ext + " table contents and borders survive", table?.cells[1][1].text.plainText == "D" && table?.borderColor?.resolved(result.theme) == PColor(rgb: 0xCC3311).resolved(result.theme) && abs((table?.borderWidth ?? 0) - 2.5) < 0.02)
                check(ext + " slide dimensions survive", abs(result.size.width - deck.size.width) < 0.02 && abs(result.size.height - deck.size.height) < 0.02)
            } catch { check(ext + " round trip: " + error.localizedDescription, false) }
        }
        for ending in ["\r", "\n", "\r\n", "\u{2028}", "\u{0B}"] {
            var special = deck
            let expected = "  before\t" + ending + "after  "
            special.slides[0].objects[0].text?.paragraphs = [Paragraph(expected)]
            do {
                let result = try DeckIO.read(DeckIO.write(special, ext: "odp"), ext: "odp")
                check("ODP preserves authored inline whitespace \(ending.debugDescription)", result.slides[0].objects[0].text?.plainText == expected)
            } catch { check("ODP inline whitespace fixture", false) }
        }
        func rejected(_ name: String, _ data: Data, _ ext: String) {
            do { _ = try DeckIO.read(data, ext: ext); check(name, false) }
            catch { check(name, true) }
        }
        do {
            let original = try DeckIO.write(deck, ext: "pptx")
            var zip = try ZipArchive(data: original)
            zip["ppt/slides/slide2.xml"] = nil
            rejected("missing referenced slide is an error, not silent slide loss", zip.data(), "pptx")
            zip = try ZipArchive(data: original)
            zip["ppt/_rels/presentation.xml.rels"] = Data((zip.string("ppt/_rels/presentation.xml.rels") ?? "").replacingOccurrences(of: "../", with: "../").replacingOccurrences(of: "slides/slide2.xml", with: "missing.xml").utf8)
            rejected("broken slide relationship is rejected", zip.data(), "pptx")
            zip = try ZipArchive(data: original)
            zip["ppt/slides/slide1.xml"] = Data((zip.string("ppt/slides/slide1.xml") ?? "").replacingOccurrences(of: "id=\"2\"", with: "id=\"9223372036854775807\"").utf8)
            rejected("overflowing object identifier is rejected before normalization", zip.data(), "pptx")
            zip = try ZipArchive(data: original)
            zip["ppt/presentation.xml"] = Data("<unrelated/>".utf8)
            rejected("unrelated XML cannot become an empty PPTX", zip.data(), "pptx")
        } catch { check("malformed PPTX fixtures", false) }
        func odf(_ body: String, presentation: Bool = true) -> Data {
            var zip = ZipArchive()
            zip["content.xml"] = Data(("<office:document-content xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" xmlns:draw=\"urn:oasis:names:tc:opendocument:xmlns:drawing:1.0\" xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" xmlns:svg=\"urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0\"><office:body><office:\(presentation ? "presentation" : "spreadsheet")>" + body + "</office:\(presentation ? "presentation" : "spreadsheet")></office:body></office:document-content>").utf8)
            zip["mimetype"] = Data("application/vnd.oasis.opendocument.presentation".utf8)
            return zip.data()
        }
        let repeated = "<draw:page draw:name=\"Repeated\"><draw:frame svg:x=\"1cm\" svg:y=\"1cm\" svg:width=\"10cm\" svg:height=\"3cm\"><table:table><table:table-column table:number-columns-repeated=\"3\"/><table:table-row table:number-rows-repeated=\"2\"><table:table-cell table:number-columns-repeated=\"3\"><text:p>repeat</text:p></table:table-cell></table:table-row></table:table></draw:frame></draw:page>"
        do {
            let data = odf(repeated), result = try DeckIO.read(data, ext: "unknown")
            let table = result.slides.first?.objects.first(where: { $0.kind == .table })?.table
            check("ODP compressed/non-first mimetype is detected", DeckIO.isODF(data))
            check("ODP table expands repeated rows and cells without loss", table?.rows.count == 2 && table?.columns.count == 3 && table?.cells.flatMap { $0 }.allSatisfy { $0.text.plainText == "repeat" } == true)
        } catch { check("ODP repeats: " + error.localizedDescription, false) }
        rejected("wrong ODF document type is rejected", odf("", presentation: false), "odp")
        rejected("negative repeated text is rejected", odf("<draw:page><draw:frame><draw:text-box><text:p><text:s text:c=\"-1\"/></text:p></draw:text-box></draw:frame></draw:page>"), "odp")
        rejected("unbounded repeated table is rejected", odf(repeated.replacingOccurrences(of: "number-columns-repeated=\"3\"", with: "number-columns-repeated=\"9223372036854775807\"")), "odp")
        rejected("negative table repetition is rejected", odf(repeated.replacingOccurrences(of: "number-rows-repeated=\"2\"", with: "number-rows-repeated=\"-2\"")), "odp")
        for width in [-1, 0, 100_000, Int.max] { check("invalid bitmap width \(width) is rejected", Renderer.image(deck.slides[0], deck: deck, pixelWidth: width) == nil) }
        check("standard 1920px output geometry", Renderer.bitmapSize(deck: deck, pixelWidth: 1920)?.height == 1080)
        var invalidDeck = deck; invalidDeck.size.width = .infinity
        check("nonfinite slide dimensions are rejected", Renderer.image(invalidDeck.slides[0], deck: invalidDeck, pixelWidth: 1920) == nil)
        let folder = URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("ppt-files-" + UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: folder) }
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            let destination = folder.appendingPathComponent("Slide 01.png"), original = Data("keep existing file".utf8)
            try original.write(to: destination)
            do { _ = try SlideImages.export(deck, to: folder, jpeg: false, width: -1); check("invalid export throws", false) } catch { check("invalid image export preserves existing file", (try? Data(contentsOf: destination)) == original) }
            let images = try SlideImages.export(deck, to: folder.appendingPathComponent("visible"), jpeg: false, width: 320)
            check("image export omits hidden slides and retains original numbering", images.map(\.lastPathComponent) == ["Slide 01.png", "Slide 03.png"])
            let all = try SlideImages.export(deck, to: folder.appendingPathComponent("all"), jpeg: false, width: 320, includeHidden: true)
            check("image export includes hidden slides when requested", all.count == 3)
            let movie = folder.appendingPathComponent("existing.mp4")
            try original.write(to: movie)
            for seconds in [Double.infinity, 1e300, -1] {
                var options = VideoExport.Options(); options.secondsPerSlide = seconds
                do { try VideoExport.export(deck, to: movie, options: options); check("invalid movie timing throws", false) }
                catch { check("invalid movie timing preserves the existing destination", (try? Data(contentsOf: movie)) == original) }
            }
        } catch { check("image export fixtures: " + error.localizedDescription, false) }
        var pdf = PDFDocument(data: Renderer.pdf(deck))
        check("PDF skips hidden slides and retains visible content", pdf?.pageCount == 2 && pdf?.string?.contains("VISIBLE-LAST") == true && pdf?.string?.contains("HIDDEN-MIDDLE") == false)
        pdf = PDFDocument(data: Renderer.pdf(deck, includeHidden: true))
        check("PDF includes hidden slides when requested", pdf?.pageCount == 3 && pdf?.string?.contains("HIDDEN-MIDDLE") == true)
        pdf = PDFDocument(data: Renderer.pdf(deck, handouts: 2))
        check("handout PDF packs visible slides", pdf?.pageCount == 1 && pdf?.string?.contains("VISIBLE-FIRST") == true && pdf?.string?.contains("VISIBLE-LAST") == true)
        var long = deck; long.slides = [deck.slides[0]]
        long.slides[0].notes = (0..<180).map { "Note line \($0) complete text" }.joined(separator: "\n") + "\nLAST-NOTE-TOKEN"
        let ranges = Renderer.notesPageRanges(long.slides[0], deck: long, page: CGSize(width: 595, height: 842))
        check("note pagination accounts for every UTF-16 character", ranges.first?.location == 0 && ranges.last.map(NSMaxRange) == (long.slides[0].notes as NSString).length && zip(ranges, ranges.dropFirst()).allSatisfy { NSMaxRange($0.0) == $0.1.location })
        pdf = PDFDocument(data: Renderer.pdf(long, notes: true))
        check("long notes PDF contains its first and last lines on continuation pages", (pdf?.pageCount ?? 0) > 1 && pdf?.string?.contains("Note line 0") == true && pdf?.string?.contains("LAST-NOTE-TOKEN") == true)
        long.size = CGSize(width: 300, height: 1200)
        pdf = PDFDocument(data: Renderer.pdf(long, notes: true))
        check("portrait slide cannot consume the notes text region", pdf?.string?.contains("LAST-NOTE-TOKEN") == true)
        print("PPT file/output regressions: \(checks - failures)/\(checks) passed")
        return failures
    }

    private static func checkPreviews(_ check: (String, Bool) -> Void) {
        let count = 10_003, columns = 4, height: CGFloat = 146.25
        let pitch = height + 28 + 20
        var complete = true, largest = 0
        for y: CGFloat in [-30, 0, 190, 195, 180_000, 485_720, 600_000] {
            let dirty = CGRect(x: 0, y: y, width: 1200, height: 720)
            let candidates = SorterView.candidateSlides(in: dirty, count: count, columns: columns, pitch: pitch)
            largest = max(largest, candidates.count)
            for i in 0..<count {
                let top = 28 + CGFloat(i / columns) * pitch
                let rect = CGRect(x: 0, y: top, width: 260, height: height)
                if rect.insetBy(dx: -10, dy: -30).intersects(dirty), !candidates.contains(i) { complete = false }
            }
        }
        check("sorter covers the full redraw region including first and last rows", complete && largest > 0 && largest <= 28)

        var deck = Deck()
        deck.layouts = [Layout(name: "Blank", type: "blank", background: .solid(PColor(rgb: 0xff0000)))]
        deck.slides = [Slide(layout: 0)]
        let cache = ThumbnailCache()
        func preview(_ deck: Deck) -> NSImage {
            cache.image(deck.slides[0], index: 0, deck: deck, width: 64)
        }
        func center(_ image: NSImage) -> NSColor? {
            guard let cg = image.cgImage(forProposedRect: nil, context: nil, hints: nil) else { return nil }
            return NSBitmapImageRep(cgImage: cg).colorAt(x: cg.width / 2, y: cg.height / 2)?.usingColorSpace(.sRGB)
        }
        let red = preview(deck)
        check("unchanged slide reuses thumbnail", preview(deck) === red && (center(red)?.redComponent ?? 0) > 0.95)
        deck.layouts[0].background = .solid(PColor(rgb: 0x0000ff))
        let blue = preview(deck)
        check("same layout count with a new background refreshes pixels", (center(blue)?.blueComponent ?? 0) > 0.95)
        guard let first = red.tiffRepresentation, let second = blue.tiffRepresentation else {
            check("media fixtures", false)
            return
        }
        let key = "same.tiff"
        deck.media[key] = first
        deck.slides[0].background = .picture(key)
        let doc = PresentationDocument(), undo = UndoManager()
        doc.undoManager = undo
        undo.groupsByEvent = false
        doc.replaceDeck(deck)
        check("picture background before replacement", (center(preview(doc.deck))?.redComponent ?? 0) > 0.95)
        undo.beginUndoGrouping()
        doc.change("Replace") { $0.media[key] = second }
        undo.endUndoGrouping()
        let edited = doc.deck
        check("same-name replacement updates image and thumbnail", edited.media[key] == second && (center(preview(edited))?.blueComponent ?? 0) > 0.95)
        undo.undo()
        check("media undo restores original bytes and pixels", doc.deck == deck && (center(preview(doc.deck))?.redComponent ?? 0) > 0.95)
        undo.redo()
        check("media redo restores replacement bytes and pixels", doc.deck == edited && (center(preview(doc.deck))?.blueComponent ?? 0) > 0.95)
        do {
            let saved = try DeckIO.write(doc.deck, ext: "pptx")
            let reopened = try DeckIO.read(saved, ext: "pptx")
            check("reopened media renders replacement pixels", reopened.media.values.contains(second) &&
                  !reopened.slides.isEmpty && (center(preview(reopened))?.blueComponent ?? 0) > 0.95)
        } catch { check("reopen media: " + error.localizedDescription, false) }
    }

    static func runUI(_ owner: DeckWindowController) -> Int {
        guard let doc = owner.doc else { print("FAIL PPT lifecycle: no document"); return 1 }
        var checks = 0, failures = 0
        func check(_ name: String, _ ok: Bool) { checks += 1; if !ok { failures += 1 }; print(ok ? "PASS" : "FAIL", "PPT lifecycle:", name) }
        owner.commitEditing(); doc.endSilentEdit()
        let original = doc.deck, undo = doc.undoManager, state = EditState(slide: owner.current, selection: owner.selection)
        let originalMode = owner.mode, originalNotesShown = owner.notesShown
        let originalURL = doc.fileURL, originalType = doc.fileType
        let manager = UndoManager(); manager.groupsByEvent = false; doc.undoManager = manager
        // The harness calls actions synchronously in one run-loop turn. Represent each user event explicitly;
        // production AppKit supplies these groups automatically, including focus-change/end-edit callbacks.
        func event(_ body: () -> Void) {
            manager.beginUndoGrouping()
            body()
            manager.endUndoGrouping()
        }
        defer {
            owner.canvas.editor.cancel(); doc.replaceDeck(original); doc.undoManager = undo
            doc.fileURL = originalURL; doc.fileType = originalType
            doc.onChange?(fixture()); doc.restoreState?(state)
            owner.setMode(originalMode); owner.setNotesShown(originalNotesShown)
        }
        do {
            let source = try DeckIO.write(fixture(), ext: "pptx")
            try doc.read(from: source, ofType: "org.openxmlformats.presentationml.presentation")
            check("unchanged document starts clean", !doc.hasUnsavedChanges)
            guard let object = owner.currentSlide?.objects.first else { check("lifecycle fixture", false); return failures }
            owner.canvas.editor.begin(object, at: nil, selectAll: true)
            check("opening text editor alone does not mark document dirty", !doc.hasUnsavedChanges)
            owner.canvas.editor.textView.insertText("PENDING-SAVED", replacementRange: owner.canvas.editor.textView.selectedRange())
            check("visible pending text marks document dirty", doc.hasUnsavedChanges)
            manager.beginUndoGrouping()
            let saved = try doc.data(ofType: "org.openxmlformats.presentationml.presentation")
            manager.endUndoGrouping()
            let reopened = try DeckIO.read(saved, ext: "pptx")
            check("Save serializes the visible editor draft", reopened.slides[0].objects.first?.text?.plainText == "PENDING-SAVED" && !owner.canvas.editor.isActive)
            manager.undo()
            check("Undo after Save restores prior slide text", doc.deck.slides[0].objects.first?.text?.plainText == "VISIBLE-FIRST")
            manager.redo()
            check("Redo after Save restores committed text", doc.deck.slides[0].objects.first?.text?.plainText == "PENDING-SAVED")
            event { owner.select(slide: 2) }
            owner.canvas.editor.begin(owner.currentSlide!.objects[0], at: nil, selectAll: true)
            owner.canvas.editor.textView.insertText("REVERT-DRAFT", replacementRange: owner.canvas.editor.textView.selectedRange())
            do { try doc.read(from: Data([0, 1, 2]), ofType: "org.openxmlformats.presentationml.presentation"); check("failed Revert throws", false) }
            catch { check("failed Revert preserves draft, selected slide and model", owner.canvas.editor.textView.string == "REVERT-DRAFT" && owner.canvas.editor.isActive && owner.current == 2 && doc.deck.slides.count == 3) }
            var replacement = fixture(); replacement.slides = [replacement.slides[0]]
            try doc.read(from: DeckIO.write(replacement, ext: "pptx"), ofType: "org.openxmlformats.presentationml.presentation")
            check("successful Revert discards draft and resets stale slide selection", !owner.canvas.editor.isActive && owner.current == 0 && doc.deck.slides.count == 1 && owner.selection.isEmpty)
            check("Revert refreshes the canvas and clears stale Undo", owner.displayedSlide.objects.first?.text?.plainText == "VISIBLE-FIRST" && !manager.canUndo && !doc.hasUnsavedChanges)
            manager.beginUndoGrouping(); doc.silentChange { $0.slides[0].notes = "DIRTY-NOTES" }; manager.endUndoGrouping()
            try doc.read(from: source, ofType: "org.openxmlformats.presentationml.presentation")
            doc.endSilentEdit()
            check("Revert discards pending notes undo transaction", !manager.canUndo && doc.deck.slides[0].notes == fixture().slides[0].notes && !doc.hasUnsavedChanges)

            func type(_ text: String, in view: NSTextView) {
                event {
                    owner.window?.makeKeyAndOrderFront(nil)
                    owner.window?.makeFirstResponder(view)
                    let local = view.undoManager
                    local?.beginUndoGrouping()
                    view.insertText(text, replacementRange: NSRange(location: 0, length: (view.string as NSString).length))
                    local?.endUndoGrouping()
                    view.breakUndoCoalescing()
                }
            }
            event { owner.setMode(.normal); owner.setNotesShown(true) }
            type("NATIVE-NOTES-DRAFT", in: owner.notesView)
            let notesUndo = owner.notesView.undoManager
            check("native notes typing updates the model and owns a local Undo", doc.deck.slides[0].notes == "NATIVE-NOTES-DRAFT" && notesUndo?.canUndo == true)
            do { try doc.read(from: Data([0, 1, 2]), ofType: "org.openxmlformats.presentationml.presentation"); check("failed notes Revert throws", false) }
            catch { check("failed Revert preserves native notes text and Undo", owner.notesView.string == "NATIVE-NOTES-DRAFT" && notesUndo?.canUndo == true) }
            try doc.read(from: source, ofType: "org.openxmlformats.presentationml.presentation")
            check("successful Revert clears native notes Undo history", notesUndo?.canUndo == false && owner.notesView.string == fixture().slides[0].notes)
            type("SLIDE-ONE-NOTES", in: owner.notesView)
            event { owner.select(slide: 1) }
            check("switching slides cannot apply the previous notes Undo to another slide", notesUndo?.canUndo == false && owner.notesView.string == fixture().slides[1].notes && doc.deck.slides[0].notes == "SLIDE-ONE-NOTES")

            event { owner.setMode(.notesPage) }
            if let pageText = owner.notesPage.subviews.compactMap({ $0 as? NSTextView }).first {
                type("NOTES-PAGE-DRAFT", in: pageText)
                let pageUndo = pageText.undoManager
                check("native notes-page typing records local Undo", pageUndo?.canUndo == true && doc.deck.slides[1].notes == "NOTES-PAGE-DRAFT")
                event { owner.select(slide: 2) }
                check("notes-page switch clears actions for the previous slide", pageUndo?.canUndo == false && pageText.string == fixture().slides[2].notes)
                type("NOTES-PAGE-REVERT-DRAFT", in: pageText)
                try doc.read(from: source, ofType: "org.openxmlformats.presentationml.presentation")
                let notesPageRestored = pageUndo?.canUndo == false && pageText.string == fixture().slides[0].notes
                if !notesPageRestored {
                    print("PPT lifecycle notes-page Revert state: slide=\(owner.current), canUndo=\(String(describing: pageUndo?.canUndo)), actual=\(String(reflecting: pageText.string)), expected=\(String(reflecting: fixture().slides[0].notes))")
                }
                check("Revert clears the notes-page local Undo stack", notesPageRestored)
            } else { check("native notes-page editor exists", false) }

            var titled = Deck.makeDefault()
            titled.setText(slide: 0, placeholder: "ctrTitle", [Paragraph("ORIGINAL-OUTLINE")])
            let titledData = try DeckIO.write(titled, ext: "pptx")
            try doc.read(from: titledData, ofType: "org.openxmlformats.presentationml.presentation")
            event { owner.setMode(.outline) }
            type("IMMEDIATE-OUTLINE-SAVE", in: owner.outline)
            let outlineUndo = owner.outline.undoManager
            check("unflushed outline draft marks the document dirty", owner.outline.hasPendingChanges && doc.hasUnsavedChanges && outlineUndo?.canUndo == true)
            manager.beginUndoGrouping()
            let outlineSaved = try doc.data(ofType: "org.openxmlformats.presentationml.presentation")
            manager.endUndoGrouping()
            check("Save flushes outline typing without waiting for its timer", try DeckIO.read(outlineSaved, ext: "pptx").slides[0].title == "IMMEDIATE-OUTLINE-SAVE")
            type("DISCARDED-OUTLINE-DRAFT", in: owner.outline)
            try doc.read(from: titledData, ofType: "org.openxmlformats.presentationml.presentation")
            check("Revert cancels delayed outline edits and its local Undo stack", !owner.outline.hasPendingChanges && outlineUndo?.canUndo == false && owner.outline.string == "ORIGINAL-OUTLINE" && doc.deck.slides[0].title == "ORIGINAL-OUTLINE")
            if let keyPath = ProcessInfo.processInfo.environment["K42_KEY_FIXTURE"] {
                let key = URL(fileURLWithPath: keyPath)
                let package = key.deletingLastPathComponent().appendingPathComponent("keynote-package.key", isDirectory: true)
                for input in [key, package] {
                    let before = try Data(contentsOf: input.hasDirectoryPath ? input.appendingPathComponent("Index/Document.iwa") : input)
                    var opened: PresentationDocument?, openError: Error?, openDone = false
                    NSDocumentController.shared.openDocument(withContentsOf: input, display: true) { document, _, error in
                        opened = document as? PresentationDocument; openError = error; openDone = true
                    }
                    let openDeadline = Date(timeIntervalSinceNow: 5)
                    while !openDone && Date() < openDeadline { RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.01)) }
                    guard let imported = opened, let window = imported.controller else { check("Keynote controller opens document: \(String(describing: openError))", false); continue }
                    check("Keynote controller creates untitled imported deck", imported.fileURL == nil && imported.deck.slides.count == 2 && imported.fileType == "org.openxmlformats.presentationml.presentation")
                    guard let text = window.currentSlide?.objects.first else { check("Keynote text object exists", false); imported.close(); continue }
                    window.canvas.editor.begin(text, at: nil, selectAll: true)
                    window.canvas.editor.textView.insertText("KEYNOTE-EDITED", replacementRange: window.canvas.editor.textView.selectedRange())
                    let output = key.deletingLastPathComponent().appendingPathComponent(input.hasDirectoryPath ? "package-save.pptx" : "key-save.pptx")
                    var done = false, saveError: Error?
                    imported.undoManager?.beginUndoGrouping()
                    imported.save(to: output, ofType: "org.openxmlformats.presentationml.presentation", for: .saveAsOperation) { error in saveError = error; done = true }
                    imported.undoManager?.endUndoGrouping()
                    let deadline = Date(timeIntervalSinceNow: 5)
                    while !done && Date() < deadline { RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.01)) }
                    let saved = try? DeckIO.read(Data(contentsOf: output), ext: "pptx")
                    let after = try Data(contentsOf: input.hasDirectoryPath ? input.appendingPathComponent("Index/Document.iwa") : input)
                    check("Keynote native edit and Save As reopens without changing source", done && saveError == nil && before == after && saved?.slides.first?.objects.first?.text?.plainText == "KEYNOTE-EDITED")
                    imported.close()
                }
            } else { check("Keynote lifecycle fixture supplied", false) }
        } catch { check("lifecycle fixture: " + error.localizedDescription, false) }
        print("PPT document lifecycle regressions: \(checks - failures)/\(checks) passed")
        return failures
    }
}
