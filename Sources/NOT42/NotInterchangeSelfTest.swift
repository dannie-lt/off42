import Foundation

/// Import/export/sync regressions. Runs on a temporary NOT42 data folder (`NOT42_DATA_DIR`); the user's notes are
/// never read. Must run before anything else touches `NoteStore`.
enum NotInterchangeSelfTest {
    static func run(_ check: (Bool, String) -> Void) {
        let fm = FileManager.default
        let root = fm.temporaryDirectory.appendingPathComponent("not42-selftest-\(getpid())", isDirectory: true)
        try? fm.removeItem(at: root)
        defer { try? fm.removeItem(at: root) }
        setenv("NOT42_DATA_DIR", root.appendingPathComponent("data").path, 1)

        // An Obsidian-style vault (fixture text, not interface text).
        let vault = root.appendingPathComponent("Vault", isDirectory: true)
        let projects = vault.appendingPathComponent("Projects", isDirectory: true)
        try? fm.createDirectory(at: projects.appendingPathComponent("img"), withIntermediateDirectories: true)
        try? fm.createDirectory(at: vault.appendingPathComponent(".obsidian"), withIntermediateDirectories: true)
        try? fm.createDirectory(at: vault.appendingPathComponent("Assets"), withIntermediateDirectories: true)
        try? Data([0x89, 0x50, 0x4E, 0x47]).write(to: vault.appendingPathComponent("Assets/diagram.png"))
        try? Data("pdf".utf8).write(to: projects.appendingPathComponent("img/spec sheet.pdf"))
        try? "{}".write(to: vault.appendingPathComponent(".obsidian/app.json"), atomically: true, encoding: .utf8)
        let plan = """
        ---
        title: План запуска
        tags: [launch, q1]
        aliases:
          - Plan
        ---
        Связано с [[Идеи|идеями]] и [[Бюджет#Итог]].

        * [ ] Первое
        + [x] Второе
        ![[diagram.png|400]]
        [Spec](img/spec%20sheet.pdf "spec")
        #two words# and #ready

        ```
        * [ ] not a task, code
        ```
        """
        try? plan.write(to: projects.appendingPathComponent("Plan.md"), atomically: true, encoding: .utf8)
        try? "Просто текст.\nВторая строка.".write(to: vault.appendingPathComponent("Notes.txt"), atomically: true, encoding: .utf8)

        let imported = NotMarkdownImport.importFolder(vault)
        let p = imported.first { $0.stem == "Plan" }
        check(imported.count == 2 && p?.group == "Projects", "Markdown import: vault files found, hidden .obsidian skipped (\(imported.count))")
        if let b = p?.body {
            check(b.hasPrefix("---\ntitle: План запуска") && b.contains("# План запуска\n"), "Markdown import: YAML front matter kept, title becomes the heading")
            check(b.contains("- [ ] Первое") && b.contains("- [x] Второе") && b.contains("* [ ] not a task, code"),
                  "Markdown import: * and + checklists normalized; code blocks untouched")
            check(b.contains("![diagram.png](attachments/diagram.png)") && b.contains("[Spec](attachments/spec%20sheet.pdf)")
                  && p?.attachments.count == 2, "Markdown import: ![[embeds]] and relative links point to copied attachments")
            check(b.contains("[[Идеи|идеями]]") && b.contains("#two-words") && b.contains("#launch #q1"),
                  "Markdown import: wiki links kept; Bear multi-word tags and front-matter tags become #tags")
        }

        // Evernote export with formatting, a checklist, a link, an image and tags.
        let png = Data([0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A])
        let enex = """
        <?xml version="1.0" encoding="UTF-8"?>
        <!DOCTYPE en-export SYSTEM "http://xml.evernote.com/pub/evernote-export3.dtd">
        <en-export><note><title>Встреча &amp; итоги</title>
        <content><![CDATA[<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE en-note SYSTEM "http://xml.evernote.com/pub/enml2.dtd">
        <en-note><h1>Итоги</h1><div>Обсудили <b>бюджет</b>&nbsp;и <i>сроки</i>.</div><div><en-todo checked="true"/>Отправить письмо</div>
        <div><en-todo/>Позвонить</div><ul><li>Один</li><li>Два</li></ul><div><a href="https://off42.example">Сайт</a></div>
        <en-media hash="HASH" type="image/png"/></en-note>]]></content>
        <created>20261201T101500Z</created><tag>work</tag><tag>q1 plan</tag>
        <resource><data encoding="base64">\(png.base64EncodedString())</data><mime>image/png</mime>
        <resource-attributes><file-name>photo.png</file-name></resource-attributes></resource></note></en-export>
        """
        let hash = NotENEXImport.md5(png)
        let notes = NotENEXImport.parse(Data(enex.replacingOccurrences(of: "HASH", with: hash).utf8))
        let e = notes.first
        check(notes.count == 1 && e?.stem == "Встреча & итоги" && e?.attachments["photo.png"] == .data(png),
              "Evernote .enex: note, title and attachment data read")
        if let b = e?.body {
            check(b.hasPrefix("# Встреча & итоги\n") && b.contains("## ") == false && b.contains("# Итоги") && b.contains("**бюджет**")
                  && b.contains("*сроки*") && b.contains("- [x] Отправить письмо") && b.contains("- [ ] Позвонить")
                  && b.contains("- Один\n- Два") && b.contains("[Сайт](https://off42.example)")
                  && b.contains("![photo.png](attachments/photo.png)") && b.contains("#work #q1-plan"),
                  "Evernote .enex: ENML becomes Markdown (heading, bold, italic, checklist, list, link, image, tags)")
        }

        // Into the store, then out as a zip and back in.
        let store = NoteStore.shared
        let before = store.notes.count
        let added = NotImport.add(imported, wallTitle: "Vault", store: store) + NotImport.add(notes, wallTitle: nil, store: store)
        check(added == 3 && store.notes.count == before + 3 && store.walls.contains { $0.title == "Projects" }
              && fm.fileExists(atPath: store.attachmentsURL.appendingPathComponent("diagram.png").path)
              && fm.fileExists(atPath: store.attachmentsURL.appendingPathComponent("photo.png").path),
              "Import into NOT42: notes written, sub-folder becomes a wall, attachments copied")
        let zip = root.appendingPathComponent("Export.zip")
        let folder = root.appendingPathComponent("export/NOT42", isDirectory: true)
        let originals = store.notes
        let written = (try? NotExport.writeFolder(originals, to: folder, store: store, byWall: true)) ?? 0
        try? NotExport.zip(folder, to: zip)
        check(written == originals.count && fm.fileExists(atPath: zip.path), "Zip export: every note written (\(written)) and zipped")
        let back = NotImport.importURLs([zip], into: store)
        let projectsWall = store.walls.first { $0.title == "Projects" }?.id ?? ""
        check(back == originals.count && store.notes(onWall: projectsWall).count == 2,
              "Zip re-import: \(back) of \(originals.count) notes come back onto their walls")
        let planBack = store.notes.filter { $0.title == "План запуска" }
        check(planBack.count == 2 && planBack[0].body == planBack[1].body, "Zip round-trip keeps the Markdown identical")
        let enexBack = store.notes.filter { $0.title == "Встреча & итоги" }
        check(enexBack.count == 2 && enexBack.allSatisfy { $0.body.contains("](attachments/photo") }
              && enexBack.allSatisfy { n in NotExport.referencedAttachments(n, store: store).count == 1 },
              "Zip round-trip keeps attachments linked")
        let txt = NotExport.plainText("# T\n- [x] Done **bold**\n[Site](https://a.example) and ![p](attachments/p.png)")
        check(txt == "T\n☑ Done bold\nSite (https://a.example) and [p]", "Plain-text export removes Markdown marks")

        // Notes folder sync.
        let plan2 = NotFolderSyncPlan.plan(local: ["a.md": "1", "b.md": "2", "c.md": "3", "d.md": "4", "f.md": "6"],
                                           remote: ["a.md": "1", "b.md": "9", "c.md": "3x", "e.md": "5", "f.md": "7"],
                                           base: ["a.md": "1", "b.md": "2", "c.md": "3", "d.md": "4", "e.md": "0", "f.md": "0"])
        check(plan2 == [.same("a.md"), .toLocal("b.md"), .toLocal("c.md"), .trashLocal("d.md"), .toLocal("e.md"), .conflict("f.md")],
              "Folder sync plan: newer side wins, deletion only of unchanged files, both-changed is a conflict")
        let remote = root.appendingPathComponent("Synced", isDirectory: true)
        try? fm.createDirectory(at: remote, withIntermediateDirectories: true)
        let trashDir = root.appendingPathComponent("Trash", isDirectory: true)
        try? fm.createDirectory(at: trashDir, withIntermediateDirectories: true)
        let sync = NotFolderSync(settingsURL: root.appendingPathComponent("folder-sync.json"))
        sync.trash = { u in try? fm.moveItem(at: u, to: trashDir.appendingPathComponent(u.lastPathComponent)) }
        sync.now = { Date(timeIntervalSince1970: 1_800_000_000) }
        sync.set(folder: remote)
        sync.sync(store: store)
        let localNames = Set(((try? fm.contentsOfDirectory(atPath: store.folderURL.path)) ?? []).filter { $0.hasSuffix(".md") })
        let remoteNames = Set(((try? fm.contentsOfDirectory(atPath: remote.path)) ?? []).filter { $0.hasSuffix(".md") })
        check(!localNames.isEmpty && localNames == remoteNames && fm.fileExists(atPath: remote.appendingPathComponent("attachments/photo.png").path),
              "Folder sync: first pass copies every note and attachment to the folder")
        guard let name = localNames.sorted().first else { return }
        try? "# Edited outside\n".write(to: remote.appendingPathComponent(name), atomically: true, encoding: .utf8)
        sync.sync(store: store)
        check((try? String(contentsOf: store.folderURL.appendingPathComponent(name), encoding: .utf8)) == "# Edited outside\n",
              "Folder sync: a change in the folder comes into NOT42")
        try? "# Mine\n".write(to: store.folderURL.appendingPathComponent(name), atomically: true, encoding: .utf8)
        try? "# Theirs\n".write(to: remote.appendingPathComponent(name), atomically: true, encoding: .utf8)
        let actions = sync.sync(store: store)
        let copies = ((try? fm.contentsOfDirectory(atPath: store.folderURL.path)) ?? []).filter { $0.contains("(conflict ") }
        let copyText = copies.first.flatMap { try? String(contentsOf: store.folderURL.appendingPathComponent($0), encoding: .utf8) }
        check(actions.contains(.conflict(name)) && copies.count == 1 && copyText == "# Theirs\n"
              && (try? String(contentsOf: remote.appendingPathComponent(name), encoding: .utf8)) == "# Mine\n"
              && fm.fileExists(atPath: remote.appendingPathComponent(copies[0]).path),
              "Folder sync: both changed → both versions kept on both sides, nothing lost")
        let quiet = sync.sync(store: store)
        check(quiet.allSatisfy { if case .same = $0 { return true } else { return false } }, "Folder sync: a second pass changes nothing")
        try? fm.removeItem(at: remote.appendingPathComponent(name))
        sync.sync(store: store)
        check(!fm.fileExists(atPath: store.folderURL.appendingPathComponent(name).path) && fm.fileExists(atPath: trashDir.appendingPathComponent(name).path),
              "Folder sync: a note deleted in the folder goes to the Trash, not deleted outright")
    }
}
