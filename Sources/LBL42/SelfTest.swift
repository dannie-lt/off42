import AppKit
import PDFKit
import Shared

/// `LBL42 --selftest`: the linked Rust core, every template, each output and the Swift model's round trip, without UI.
enum LabelSelfTest {
    static func run() -> Bool {
        var failures: [String] = []
        func check(_ ok: @autoclosure () throws -> Bool, _ what: String) {
            do { if try !ok() { failures.append(what) } } catch { failures.append("\(what): \(error.localizedDescription)") }
        }

        // Templates: each opens, checks without problems, renders a label and a sheet or roll, and survives the Swift model.
        let templates = (try? LabelCore.templates(lang: "ru")) ?? []
        check(templates.count >= 15, "templates listed (\(templates.count))")
        check(templates.contains { $0.shelf == "pro" } && templates.contains { $0.shelf == "home" }, "both shelves")
        for info in templates {
            do {
                let model = try LabelCore.template(info.id, lang: "ru")
                let report = try LabelCore.check(model)
                check(report.labels > 0 && report.pages > 0, "\(info.id): labels and pages")
                check(report.problems.isEmpty, "\(info.id): no problems (\(report.problems.first?.message ?? ""))")
                let png = try LabelCore.bytes("labelPng", document: model, ["dpi": 150])
                check(NSImage(data: png) != nil, "\(info.id): label PNG")
                let pdf = model.output.target == "roll" ? try LabelCore.bytes("rollPdf", document: model) : try LabelCore.bytes("sheetPdf", document: model)
                check(PDFDocument(data: pdf)?.pageCount == report.pages, "\(info.id): PDF pages = \(report.pages)")
                // Swift Codable round trip: what this app saves is what the core reads, unchanged.
                let encoded = try LabelModel.encoder.encode(model)
                let decoded = try JSONDecoder().decode(LabelModel.self, from: encoded)
                check(decoded == model, "\(info.id): Swift model round trip")
                try LabelCore.validate(decoded)
                let again = try LabelCore.check(decoded)
                check(again.labels == report.labels, "\(info.id): same labels after round trip")
            } catch {
                failures.append("\(info.id): \(error.localizedDescription)")
            }
        }

        // Sheet preview with used stickers: the first places are skipped and shown as used.
        do {
            var model = try LabelCore.template("addresses", lang: "en")
            model.batch.fillSheet = true
            model.output.used = [0, 1, 2]
            let report = try LabelCore.check(model)
            check(report.skipped == 3, "used stickers skipped")
            let preview = try LabelCore.preview(model, page: 0)
            check(preview.slots.prefix(3).allSatisfy { $0 == nil }, "used places empty in the preview")
            check(preview.places.count == report.stock.perSheet, "one place per sticker")
            let test = try LabelCore.bytes("sheetPdf", document: model, ["test": true])
            check(PDFDocument(data: test) != nil, "test sheet PDF")
        } catch { failures.append("used stickers: \(error.localizedDescription)") }

        // Selecting a data row uses the same copies and row filter as the printed sheet.
        do {
            _ = NSApplication.shared
            var model = try LabelCore.template("stock-items", lang: "en")
            let count = try LabelCore.check(model).perPage
            model.output.used = Array(0..<(count - 1))
            let file = LabelFile(model: model)
            let controller = LabelWindowController(file: file)
            defer { controller.close() }
            func waitForPreview(_ condition: () -> Bool) -> Bool {
                let deadline = Date().addingTimeInterval(30)
                while !condition(), Date() < deadline {
                    RunLoop.current.run(until: Date().addingTimeInterval(0.02))
                }
                return condition()
            }
            controller.selectLabel(forRow: 1)
            check(waitForPreview { controller.selectedLabel == 3 && controller.page == 1 }, "three copies of the first row put the second row on the next sheet")
            let page = try LabelCore.preview(model, page: 1)
            check(zip(page.slots, page.rows).contains { $0.0 == 3 && $0.1 == 1 }, "selected label matches the row on the printed sheet")

            file.change("Filter rows") { $0.batch.rows = "2" }
            check(waitForPreview { controller.selectedLabel == 0 && controller.page == 0 }, "filtering to the selected row moves its first label to index zero")
            controller.selectLabel(forRow: 0)
            file.change("Include the third row") { $0.batch.rows = "2,3" }
            check(waitForPreview { controller.report?.labels == 3 }, "preview finished for the filtered-out row")
            let export = NSMenuItem(title: "", action: #selector(LabelWindowController.exportLabelPNGAction(_:)), keyEquivalent: "")
            check(controller.selectedLabel == nil && !controller.validateMenuItem(export), "a filtered-out row cannot export another row's label")
        } catch { failures.append("data row preview: \(error.localizedDescription)") }

        // Pasted cells keep leading zeros; a hand-off table gets a starting layout with a barcode.
        do {
            let table = try LabelCore.importText("Name\tCode\nBolt M6\t000742\nNut M6\t4607012345677\n")
            check(table.rows.first?[1] == "000742", "pasted cells keep 000742")
            var model = try LabelCore.template("blank", lang: "en")
            model.data = table
            model.layOut(table)
            check(model.elements.contains { if case .code = $0.kind { return true } else { return false } }, "hand-off layout adds a code")
            try LabelCore.validate(model)
            check(try LabelCore.check(model).labels == 2, "one label per row")
        } catch { failures.append("data: \(error.localizedDescription)") }

        // Adaptive layouts: a round sticker gets a ring layout of the jar label; the variants pass every check.
        do {
            let round = try LabelCore.variants("jars", lang: "ru", stock: "apli-01244")
            check(round.first?.arrangement == "ring" && round.first?.class == "round", "round jar label uses the ring layout")
            for v in round { check(try LabelCore.check(v.document).problems.isEmpty, "variant \(v.id) passes the checks") }
            check(try LabelCore.variants("gs1", lang: "en", stock: "apli-01284").allSatisfy { (try? LabelCore.check($0.document).problems.isEmpty) == true },
                  "only passing GS1 layouts are offered")
            check(!(try LabelCore.variants("blank", lang: "ru", stock: "apli-01284")).isEmpty, "blank fits a catalogue sheet")
        } catch { failures.append("variants: \(error.localizedDescription)") }

        // Catalogue search and analogs.
        check(((try? LabelCore.stocks("01284")) ?? []).contains { $0.id == "apli-01284" }, "search by pack number")
        check(!((try? LabelCore.stocks("70x37")) ?? []).isEmpty, "search by size")
        check(((try? LabelCore.printers()) ?? []).count == 6, "six label printers")

        // Printer file for the roll templates.
        do {
            let model = try LabelCore.template("location", lang: "en")
            let response = try LabelCore.call("printerFile", document: model) as? [String: Any]
            let data = (response?["data"] as? String).flatMap { Data(base64Encoded: $0) } ?? Data()
            check(String(decoding: data.prefix(3), as: UTF8.self) == "^XA", "ZPL printer file")
        } catch { failures.append("printer file: \(error.localizedDescription)") }

        // The document class reads and writes .lbl42.
        do {
            let model = try LabelCore.template("jars", lang: "ru")
            let file = LabelFile(model: model)
            let data = try file.data(ofType: LabelFile.typeName)
            let reopened = LabelFile()
            try reopened.read(from: data, ofType: LabelFile.typeName)
            check(reopened.model == model, "document save and reopen")
            var bad = false
            do { try reopened.read(from: Data("{}".utf8), ofType: LabelFile.typeName) } catch { bad = true }
            check(bad, "damaged file refused")
        } catch { failures.append("document: \(error.localizedDescription)") }

        // A series of edits in one field is one undo step. Saving ends that series.
        do {
            let file = LabelFile(model: try LabelCore.template("blank", lang: "en"))
            let undo = file.undoManager!
            func setCopies(_ count: Int) {
                file.change("Copies", coalesce: "copies") { $0.batch.copies = count }
                // Let AppKit close the automatic group before the next edit.
                let limit = Date(timeIntervalSinceNow: 0.25)
                while undo.groupingLevel > 0 && Date() < limit {
                    RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.005))
                }
                check(undo.groupingLevel == 0, "edit event completed")
            }
            let initial = file.model
            setCopies(2)
            setCopies(3)
            let edited = file.model
            check(edited.batch.copies == 3 && file.isDocumentEdited, "coalesced edits mark the document edited")
            undo.undo()
            check(file.model == initial && !file.isDocumentEdited, "one undo restores the original clean label")
            undo.redo()
            check(file.model == edited && file.isDocumentEdited, "redo restores the entire edit")
            setCopies(4)
            let saved = try file.data(ofType: LabelFile.typeName)
            file.updateChangeCount(.changeCleared)
            let copy = LabelFile()
            try copy.read(from: saved, ofType: LabelFile.typeName)
            setCopies(5)
            check(file.model.batch.copies == 5 && file.isDocumentEdited, "editing the saved field starts a new change")
            undo.undo()
            check(file.model == copy.model && file.model.batch.copies == 4 && !file.isDocumentEdited, "undo stops at the saved version")
            undo.redo()
            check(file.model.batch.copies == 5 && file.isDocumentEdited, "redo restores the post-save change")
        } catch { failures.append("coalesced edits: \(error.localizedDescription)") }

        // Graphics: a design using every new style field passes the core unchanged and draws without problems.
        do {
            var model = LabelModel(label: LabelSize(width: 60, height: 60, shape: "round"))
            model.label.bleed = 1
            model.output.dither = true
            var badge = Element(id: "badge", x: 1, y: 1, width: 58, height: 58, kind: .scallop(bumps: 24, depth: 0.06))
            badge.style.fill = .radial(stops: [GradientStop(offset: 0, color: "#fff4ec"), GradientStop(offset: 1, color: "#f3c6d1")])
            var ring = Element(id: "ring", x: 6, y: 6, width: 48, height: 48, kind: .ellipse(stroke: 0.3, fill: false))
            var line = LineStyle(color: "#c81d4e", width: 0.4)
            line.dash = [1.2, 0.8]; line.round = true; line.double = 0.8
            ring.style.stroke = line
            var dots = Element(id: "dots", x: 18, y: 40, width: 24, height: 8, kind: .rect(stroke: 0, fill: true, radius: 4))
            dots.style.fill = .pattern(pattern: "dots", color: "#c81d4e", background: "#ffffff", size: 1.6, angle: 0)
            dots.style.opacity = 0.8; dots.style.blend = "multiply"; dots.clip = "badge"
            var berry = Element(id: "berry", x: 24, y: 9, width: 11, height: 11, kind: .path(d: "M12 4 C17 4 21 8 20 13 C19 19 14 22 12 22 C10 22 5 19 4 13 C3 8 7 4 12 4 Z", view: [24, 24]))
            berry.style.fill = .linear(stops: [GradientStop(offset: 0, color: "#e8345f"), GradientStop(offset: 1, color: "#8e1236")], angle: 90)
            var leaf = Element(id: "leaf", x: 35, y: 13, width: 6, height: 6, kind: .icon(id: "leaf", weight: 2))
            leaf.style.stroke = LineStyle(color: "#3a7d44")
            var arc = Element(id: "arc", x: 6, y: 3.5, width: 48, height: 20,
                              kind: .text(.init(content: "Урожай 2026", size: 8, minSize: 4, bold: true, align: "center", valign: "middle",
                                                font: "inter", tracking: 120, caps: true, arc: 21)))
            arc.style.fill = .solid("#5a1a2c")
            var hex = Element(id: "hex", x: 52, y: 26, width: 4, height: 4, kind: .polygon(sides: 6))
            hex.rotation = 15
            model.elements = [badge, ring, dots, berry, leaf, arc, hex,
                              Element(id: "star", x: 44, y: 40, width: 9, height: 9, kind: .star(points: 12, inner: 0.75)),
                              Element(id: "tag", x: 4, y: 26, width: 4, height: 3, kind: .tag(notch: 1, hole: 0))]
            try LabelCore.validate(model)
            let report = try LabelCore.check(model)
            check(report.problems.isEmpty, "graphics design has no problems (\(report.problems.first?.message ?? ""))")
            let decoded = try JSONDecoder().decode(LabelModel.self, from: LabelModel.encoder.encode(model))
            check(decoded == model, "graphics fields survive the Swift model")
            check(NSImage(data: try LabelCore.bytes("labelPng", document: model, ["dpi": 150])) != nil, "graphics label PNG")
            // Text that runs into a picture is reported.
            var crowded = model
            crowded.update("leaf") { $0.x = 22; $0.y = 4 }
            check(try LabelCore.check(crowded).problems.contains { $0.kind == "overlap" }, "text over an icon is a problem")
        } catch { failures.append("graphics: \(error.localizedDescription)") }

        // The graphics editor, through the window controller and the inspector's own controls, with Undo for each step.
        do {
            _ = NSApplication.shared
            let file = LabelFile(model: try LabelCore.template("blank", lang: "en"))
            let undo = file.undoManager!
            undo.groupsByEvent = false
            let controller = LabelWindowController(file: file)
            func step(_ what: String, _ run: () -> Void) -> LabelModel {
                let before = file.model
                undo.beginUndoGrouping(); run(); undo.endUndoGrouping()
                let after = file.model
                check(after != before, "\(what) changes the label")
                undo.undo()
                check(file.model == before, "\(what) undoes")
                undo.redo()
                check(file.model == after, "\(what) redoes")
                return after
            }
            func controls<T: NSView>(_ type: T.Type) -> [T] {
                func walk(_ v: NSView) -> [T] { (v as? T).map { [$0] } ?? [] + v.subviews.flatMap(walk) }
                return walk(controller.inspector.form.stack)
            }
            func fire(_ control: NSControl) { NSApp.sendAction(control.action!, to: control.target, from: control) }

            var star = ""
            var m = step("add a star") { controller.addStarAction(nil); star = controller.selectedElement ?? "" }
            check(m.element(star).map { if case .star = $0.kind { return true } else { return false } } == true, "star inserted and selected")
            for (what, action) in [("ellipse", controller.addEllipseAction), ("polygon", controller.addPolygonAction),
                                   ("seal", controller.addBurstAction), ("wavy shape", controller.addScallopAction), ("tag", controller.addTagAction)] {
                m = step("add a \(what)") { action(nil) }
                try LabelCore.validate(m)
            }
            // Fill colour through the colour well the inspector shows.
            controller.select(element: star)
            let well = controls(NSColorWell.self).first
            check(well != nil, "fill colour well shown")
            if let well {
                m = step("fill colour") { well.color = NSColor(srgbRed: 1, green: 0, blue: 0, alpha: 1); fire(well) }
                check(m.element(star)?.style.fill == .solid("#ff0000"), "fill colour written")
            }
            // Fill kind through the popup: a gradient.
            if let kind = controls(NSPopUpButton.self).first(where: { $0.itemTitles.contains(L("Gradient")) }) {
                m = step("gradient fill") { kind.selectItem(withTitle: L("Gradient")); fire(kind) }
                check(m.element(star)?.style.fill?.typeID == "linear", "gradient written")
            } else { check(false, "fill kind popup shown") }
            // Outline: switch on, dotted.
            controller.inspector.rebuild()
            if let outline = controls(NSButton.self).first(where: { $0.title == L("Outline") }) {
                outline.state = .on
                m = step("outline on") { fire(outline) }
                check((m.element(star)?.style.stroke?.width ?? 0) > 0, "outline written")
            } else { check(false, "outline switch shown") }
            if let dash = controls(NSPopUpButton.self).first(where: { $0.itemTitles.contains(L("Dotted")) }) {
                m = step("dotted outline") { dash.selectItem(withTitle: L("Dotted")); fire(dash) }
                check(m.element(star)?.style.stroke?.round == true && m.element(star)?.style.stroke?.dash.first == 0, "dots written")
            } else { check(false, "dash popup shown") }
            // Opacity slider and blending.
            controller.inspector.rebuild()
            if let slider = controls(NSSlider.self).first {
                m = step("opacity") { slider.doubleValue = 40; fire(slider) }
                check(m.element(star)?.style.opacity == 0.4, "opacity written")
            } else { check(false, "opacity slider shown") }
            // Stacking: the star goes to the back and returns to the front.
            m = step("send to back") { controller.sendToBackAction(nil) }
            check(m.elements.first?.id == star, "star at the back")
            m = step("bring to front") { controller.bringToFrontAction(nil) }
            check(m.elements.last?.id == star, "star in front")
            // Group with a shift-clicked element; the group moves as one; ungroup.
            let other = m.elements[m.elements.count - 2].id
            controller.extendSelection(other)
            check(controller.selection.count == 2, "shift-click adds to the selection")
            m = step("group") { controller.groupAction(nil) }
            let gid = m.element(star)?.group ?? ""
            check(!gid.isEmpty && m.element(other)?.group == gid, "grouped")
            check(try LabelCore.withGroups([other], in: m) == m.elements.filter { $0.group == gid }.map(\.id), "group members found")
            controller.select(element: star)
            check(controller.selection.count == 2, "selecting one selects its group")
            if let o = m.element(other), let s = m.element(star) {
                m = step("move the group") { controller.canvasMoved(star, to: NSRect(x: s.x + 2, y: s.y + 1, width: s.width, height: s.height)) }
                let moved = m.element(other)
                check(abs((moved?.x ?? 0) - o.x - 2) < 1e-9 && abs((moved?.y ?? 0) - o.y - 1) < 1e-9, "group member moved along")
            } else { check(false, "group members present (\(failures))") }
            m = step("ungroup") { controller.ungroupAction(nil) }
            check(m.element(star)?.group.isEmpty == true && m.element(other)?.group.isEmpty == true, "ungrouped")
            // Text type settings through the inspector.
            undo.beginUndoGrouping(); controller.addTextAction(nil); undo.endUndoGrouping()
            let text = controller.selectedElement ?? ""
            if let font = controls(NSPopUpButton.self).first(where: { $0.itemTitles.contains("Oswald") }) {
                m = step("font") { font.selectItem(withTitle: "Oswald"); fire(font) }
                if case .text(let t) = m.element(text)?.kind { check(t.font == "oswald", "font written") } else { check(false, "text kept") }
            } else { check(false, "font popup shown") }
            if let caps = controls(NSButton.self).first(where: { $0.title == L("Capitals") }) {
                caps.state = .on
                m = step("capitals") { fire(caps) }
                if case .text(let t) = m.element(text)?.kind { check(t.caps, "capitals written") }
            } else { check(false, "capitals switch shown") }
            // A palette recolours the design and sets fonts in one step.
            m = step("palette") { controller.applyPalette("sea", fonts: true) }
            if case .text(let t) = m.element(text)?.kind { check(["oswald", "rubik"].contains(t.font), "palette font") }
            try LabelCore.validate(m)
            // Icons: search by name and by set, and insert one.
            let picker = IconPicker()
            picker.loadView()
            picker.search.stringValue = "leaf"
            picker.reload()
            check(picker.results.contains { $0.id == "leaf" }, "icon search finds leaf")
            check(IconPicker.image("leaf") != nil, "icon drawn for the picker")
            if picker.category.numberOfItems > 1 {
                picker.search.stringValue = ""
                picker.category.selectItem(at: 1)
                picker.reload()
                let set = picker.category.selectedItem?.representedObject as? String ?? ""
                check(!picker.results.isEmpty && picker.results.allSatisfy { $0.categories.contains(set) }, "icons by set")
            } else { check(false, "icon sets listed") }
            let icons = (try? LabelCore.icons(query: "", category: "", lang: "en")) ?? []
            check(icons.count > 100, "icon library (\(icons.count))")
            m = step("insert an icon") {
                let side = 10.0
                controller.insertIcon("leaf", side: side)
            }
            check(m.elements.contains { if case .icon(id: "leaf", _) = $0.kind { return true } else { return false } }, "icon inserted")
            let report = try LabelCore.check(m)
            check(!report.problems.contains { $0.kind == "invalid" }, "edited design is valid")
            controller.close()
        } catch { failures.append("editor: \(error.localizedDescription)") }

        // Regression: the document window's panes fill the window below the toolbar at any size (they were once left at
        // their minimum size in the top of the window, with the rest empty).
        do {
            _ = NSApplication.shared
            var model = try LabelCore.template("stock-items", lang: "en")
            model.output.used = [0]  // no "Used Stickers" hint banner: the panes alone fill the space below the toolbar
            let controller = LabelWindowController(file: LabelFile(model: model))
            if let window = controller.window, let root = window.contentView {
                func panes(_ v: NSView) -> NSSplitView? {
                    if let s = v as? NSSplitView, s.isVertical { return s }
                    return v.subviews.lazy.compactMap(panes).first
                }
                for size in [NSSize(width: 1320, height: 860), NSSize(width: 1000, height: 640)] {
                    window.setContentSize(size)
                    root.layoutSubtreeIfNeeded()
                    if let split = panes(root) {
                        let frame = split.convert(split.bounds, to: nil)
                        let area = (window.contentLayoutGuide as? NSLayoutGuide)?.frame ?? window.contentLayoutRect  // below the toolbar
                        check(abs(frame.width - area.width) < 1, "panes fill the window width at \(Int(size.width))×\(Int(size.height)) (\(Int(frame.width)) of \(Int(area.width)))")
                        check(abs(frame.maxY - area.maxY) < 1 && frame.minY < 40, "panes fill the height below the toolbar at \(Int(size.width))×\(Int(size.height)) (\(Int(frame.minY))–\(Int(frame.maxY)) of \(Int(area.maxY)))")
                    } else { check(false, "document panes found") }
                }
            } else { check(false, "document window") }
        } catch { failures.append("window layout: \(error.localizedDescription)") }

        // Every UI string has Russian and Turkish.
        check(lbl42Strings.count > 300 && lbl42Strings.allSatisfy { $0.count == 3 && !$0[1].isEmpty && !$0[2].isEmpty }, "strings have ru and tr")
        check(Set(lbl42Strings.map { $0[0] }).count == lbl42Strings.count, "each string listed once")
        func specifiers(_ s: String) -> [Character] {
            let c = Array(s)
            return c.indices.dropLast().filter { c[$0] == "%" && (c[$0 + 1] == "@" || c[$0 + 1] == "d") }.map { c[$0 + 1] }.sorted()
        }
        for row in lbl42Strings where row.count == 3 {
            check(specifiers(row[1]) == specifiers(row[0]) && specifiers(row[2]) == specifiers(row[0]), "placeholders kept in “\(row[0])”")
        }
        // The editor's own words are translated (a missing row would show English in a Russian or Turkish window).
        for key in ["Fill", "Outline", "Bring to Front", "Group", "Apply a palette…", "Search icons", "Wavy shape", "Layers"] {
            check(Localization.lookup(key, language: .ru) != key && Localization.lookup(key, language: .tr) != key, "“\(key)” translated")
        }

        // Print check boxes ↔ the batch's row list (approved 2026-12-08).
        check(PrintRows.format(Set([0, 1, 2, 4, 7, 8]), count: 10) == "1-3, 5, 8-9", "checked rows become a compact row list")
        check(PrintRows.format(Set(0..<4), count: 4) == "", "all rows checked: empty list prints every row")
        check(PrintRows.parse("1-3, 5, 8-9", count: 10) == Set([0, 1, 2, 4, 7, 8]), "a row list checks the same rows")
        check(PrintRows.parse("", count: 3) == Set([0, 1, 2]) && PrintRows.parse("0", count: 3).isEmpty, "empty list checks all; nothing checked stays nothing")
        do {
            var model = try LabelCore.template("blank", lang: "en")
            model.data = DataTable(headers: ["Name"], rows: [["a"], ["b"], ["c"]])
            model.batch.mode = "list"
            model.batch.rows = PrintRows.format([0, 2], count: 3)
            let two = try LabelCore.check(model).labels
            model.batch.rows = PrintRows.format([], count: 3)
            let none = try? LabelCore.check(model).labels
            check(two == 2, "two checked rows print two labels (\(two))")
            check(none == nil || none == 0, "no checked row prints no data labels")
        } catch { failures.append("print rows: \(error.localizedDescription)") }
        check(PrintRows.parse("2-99", count: 4) == Set([1, 2, 3]), "a range past the table end stops at the last row")
        if failures.isEmpty {
            print("LBL42 selftest: OK (\(templates.count) templates)")
            return true
        }
        failures.forEach { print("FAIL: \($0)") }
        print("LBL42 selftest: \(failures.count) failures")
        return false
    }
}
