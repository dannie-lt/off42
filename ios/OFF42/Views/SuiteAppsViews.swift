import SwiftUI
import WebKit

// MARK: - Shared Offline Persistence Helpers for iOS Suite Apps

private enum SuiteMobileStore {
    static func fileURL(_ name: String) -> URL {
        FileStore.documents.appendingPathComponent(name)
    }

    static func load<T: Decodable>(_ name: String, as type: T.Type) -> T? {
        guard let data = try? Data(contentsOf: fileURL(name)) else { return nil }
        return try? JSONDecoder().decode(type, from: data)
    }

    static func save<T: Encodable>(_ value: T, to name: String) {
        if let data = try? JSONEncoder().encode(value) {
            try? data.write(to: fileURL(name), options: .atomic)
        }
    }
}

// MARK: - 1. EML42 (iOS Mail — Offline .eml Reader & Composer)

private struct MobileEmail: Identifiable, Codable, Equatable {
    var id: String
    var from: String
    var to: String
    var subject: String
    var date: String
    var body: String
}

struct MailMobileView: View {
    @State private var emails: [MobileEmail] = []
    @State private var showCompose = false
    @State private var toText = ""
    @State private var subjectText = ""
    @State private var bodyText = ""
    @State private var searchText = ""

    private var filtered: [MobileEmail] {
        let q = searchText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if q.isEmpty { return emails }
        return emails.filter { "\($0.from) \($0.subject) \($0.body)".lowercased().contains(q) }
    }

    var body: some View {
        List {
            ForEach(filtered) { mail in
                NavigationLink {
                    ScrollView {
                        VStack(alignment: .leading, spacing: 12) {
                            Text(mail.subject).font(.title3.bold())
                            Text("От: \(mail.from)\nКому: \(mail.to)\n\(mail.date)")
                                .font(.caption).foregroundStyle(.secondary)
                            Divider()
                            Text(mail.body).font(.body)
                        }
                        .padding()
                        .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .navigationTitle("EML42")
                } label: {
                    VStack(alignment: .leading, spacing: 3) {
                        Text(mail.subject).font(.headline).lineLimit(1)
                        Text(mail.from).font(.subheadline).foregroundStyle(.secondary).lineLimit(1)
                        Text(mail.body).font(.caption).foregroundStyle(.secondary).lineLimit(2)
                    }
                    .padding(.vertical, 2)
                }
            }
            .onDelete { idx in
                emails.remove(atOffsets: idx)
                SuiteMobileStore.save(emails, to: "eml42-mobile.json")
            }
        }
        .searchable(text: $searchText, prompt: "Поиск писем")
        .navigationTitle("EML42 · Почта")
        .toolbar {
            Button { showCompose = true } label: { Image(systemName: "square.and.pencil") }
        }
        .sheet(isPresented: $showCompose) {
            NavigationStack {
                Form {
                    TextField("Кому", text: $toText)
                    TextField("Тема", text: $subjectText)
                    TextEditor(text: $bodyText).frame(minHeight: 180)
                }
                .navigationTitle("Новое письмо")
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) { Button("Отмена") { showCompose = false } }
                    ToolbarItem(placement: .confirmationAction) {
                        Button("Сохранить") {
                            let m = MobileEmail(
                                id: UUID().uuidString,
                                from: "you@off42.cc",
                                to: toText.isEmpty ? "recipient@off42.cc" : toText,
                                subject: subjectText.isEmpty ? "Новое письмо" : subjectText,
                                date: DateFormatter.localizedString(from: Date(), dateStyle: .short, timeStyle: .short),
                                body: bodyText
                            )
                            emails.insert(m, at: 0)
                            SuiteMobileStore.save(emails, to: "eml42-mobile.json")
                            toText = ""; subjectText = ""; bodyText = ""
                            showCompose = false
                        }
                    }
                }
            }
        }
        .onAppear {
            if emails.isEmpty {
                emails = SuiteMobileStore.load("eml42-mobile.json", as: [MobileEmail].self) ?? [
                    MobileEmail(id: "w1", from: "team@off42.cc", to: "you@off42.cc", subject: "Добро пожаловать в EML42", date: "Сегодня", body: "Читайте, ищите и создавайте письма .eml прямо на iPhone и iPad без обязательной регистрации.")
                ]
            }
        }
    }
}

// MARK: - 2. COM42 (iOS Voice & Video Calls on com.off42.cc)

private struct MobileComRoom: Identifiable, Codable, Equatable {
    var id: String { slug }
    var slug: String
    var title: String
    var audioOnly: Bool
}

private struct ComWebStageView: UIViewRepresentable {
    let url: URL
    func makeUIView(context: Context) -> WKWebView {
        let cfg = WKWebViewConfiguration()
        cfg.allowsInlineMediaPlayback = true
        cfg.mediaTypesRequiringUserActionForPlayback = []
        let wv = WKWebView(frame: .zero, configuration: cfg)
        wv.load(URLRequest(url: url))
        return wv
    }
    func updateUIView(_ uiView: WKWebView, context: Context) {}
}

struct ComMobileView: View {
    @State private var rooms: [MobileComRoom] = []
    @State private var joinInput = ""
    @State private var activeURL: URL? = nil

    var body: some View {
        List {
            Section("Быстрый старт") {
                Button { startCall(slug: randomSlug(), audioOnly: true) } label: {
                    Label("Голосовой звонок (Звуковая нить)", systemImage: "waveform")
                }
                Button { startCall(slug: randomSlug(), audioOnly: false) } label: {
                    Label("Видеозвонок Cinema-First", systemImage: "video")
                }
                HStack {
                    TextField("Ссылка или код комнаты…", text: $joinInput)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                    Button("Войти") {
                        let clean = extractSlug(joinInput)
                        if !clean.isEmpty {
                            startCall(slug: clean, audioOnly: joinInput.contains("audioOnly=1"))
                            joinInput = ""
                        }
                    }
                }
            }
            if !rooms.isEmpty {
                Section("Недавние комнаты") {
                    ForEach(rooms) { r in
                        Button { startCall(slug: r.slug, audioOnly: r.audioOnly) } label: {
                            HStack {
                                Image(systemName: r.audioOnly ? "waveform" : "video")
                                VStack(alignment: .leading) {
                                    Text(r.title).font(.headline)
                                    Text("https://com.off42.cc/join/\(r.slug)").font(.caption).foregroundStyle(.secondary)
                                }
                            }
                        }
                    }
                }
            }
        }
        .navigationTitle("COM42 · Звонки")
        .fullScreenCover(isPresented: Binding(get: { activeURL != nil }, set: { if !$0 { activeURL = nil } })) {
            NavigationStack {
                if let url = activeURL {
                    ComWebStageView(url: url).ignoresSafeArea()
                        .toolbar {
                            ToolbarItem(placement: .cancellationAction) {
                                Button("Закрыть") { activeURL = nil }
                            }
                        }
                }
            }
        }
        .onAppear {
            if rooms.isEmpty {
                rooms = SuiteMobileStore.load("com42-mobile.json", as: [MobileComRoom].self) ?? []
            }
        }
    }

    private func randomSlug() -> String {
        "call-\(String(UUID().uuidString.prefix(6)).lowercased())"
    }

    private func extractSlug(_ raw: String) -> String {
        let t = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        let part = t.components(separatedBy: "/join/").last ?? t.replacingOccurrences(of: "com42://join/", with: "")
        let noQ = part.split(whereSeparator: { $0 == "?" || $0 == "#" }).first.map(String.init) ?? part
        return noQ.lowercased().filter { $0.isLetter || $0.isNumber || $0 == "-" || $0 == "_" }
    }

    private func startCall(slug: String, audioOnly: Bool) {
        let rec = MobileComRoom(slug: slug, title: audioOnly ? "Голос · \(slug)" : "Видео · \(slug)", audioOnly: audioOnly)
        rooms.removeAll { $0.slug == slug }
        rooms.insert(rec, at: 0)
        SuiteMobileStore.save(rooms, to: "com42-mobile.json")
        let suffix = audioOnly ? "?audioOnly=1" : ""
        activeURL = URL(string: "https://com.off42.cc/join/\(slug)\(suffix)")
    }
}

// MARK: - 3. CAL42 (iOS Calendar + COM42 Call Links)

private struct MobileCalEvent: Identifiable, Codable, Equatable {
    var id: String
    var title: String
    var date: Date
    var callURL: String
}

struct CalendarMobileView: View {
    @State private var events: [MobileCalEvent] = []
    @State private var showAdd = false
    @State private var titleText = ""
    @State private var eventDate = Date()
    @State private var attachCall = true

    var body: some View {
        List {
            ForEach(events.sorted { $0.date < $1.date }) { ev in
                VStack(alignment: .leading, spacing: 4) {
                    Text(ev.title).font(.headline)
                    Text(ev.date.formatted(date: .abbreviated, time: .shortened))
                        .font(.caption).foregroundStyle(.secondary)
                    if !ev.callURL.isEmpty, let url = URL(string: ev.callURL) {
                        Link("Открыть звонок COM42 ↗", destination: url).font(.caption)
                    }
                }
                .padding(.vertical, 2)
            }
            .onDelete { idx in
                events.remove(atOffsets: idx)
                SuiteMobileStore.save(events, to: "cal42-mobile.json")
            }
        }
        .navigationTitle("CAL42 · Календарь")
        .toolbar {
            Button { showAdd = true } label: { Image(systemName: "plus") }
        }
        .sheet(isPresented: $showAdd) {
            NavigationStack {
                Form {
                    TextField("Название события", text: $titleText)
                    DatePicker("Время", selection: $eventDate)
                    Toggle("Прикрепить звонок COM42", isOn: $attachCall)
                }
                .navigationTitle("Новое событие")
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) { Button("Отмена") { showAdd = false } }
                    ToolbarItem(placement: .confirmationAction) {
                        Button("Добавить") {
                            let slug = "cal-\(String(UUID().uuidString.prefix(6)).lowercased())"
                            let ev = MobileCalEvent(
                                id: UUID().uuidString,
                                title: titleText.isEmpty ? "Встреча" : titleText,
                                date: eventDate,
                                callURL: attachCall ? "https://com.off42.cc/join/\(slug)" : ""
                            )
                            events.append(ev)
                            SuiteMobileStore.save(events, to: "cal42-mobile.json")
                            titleText = ""
                            showAdd = false
                        }
                    }
                }
            }
        }
        .onAppear {
            if events.isEmpty {
                events = SuiteMobileStore.load("cal42-mobile.json", as: [MobileCalEvent].self) ?? []
            }
        }
    }
}

// MARK: - 4. NOT42 (iOS Markdown Notes with #tags & Checklists)

private struct MobileNote: Identifiable, Codable, Equatable {
    var id: String
    var body: String
}

struct NotesMobileView: View {
    @State private var notes: [MobileNote] = []
    @State private var searchText = ""

    private var filteredIndices: [Int] {
        let q = searchText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        return notes.indices.filter { q.isEmpty || notes[$0].body.lowercased().contains(q) }
    }

    var body: some View {
        List {
            ForEach(filteredIndices, id: \.self) { i in
                NavigationLink {
                    TextEditor(text: Binding(
                        get: { notes[i].body },
                        set: { notes[i].body = $0; SuiteMobileStore.save(notes, to: "not42-mobile.json") }
                    ))
                    .font(.system(.body, design: .monospaced))
                    .padding()
                    .navigationTitle(noteTitle(notes[i].body))
                } label: {
                    VStack(alignment: .leading, spacing: 3) {
                        Text(noteTitle(notes[i].body)).font(.headline).lineLimit(1)
                        Text(notes[i].body).font(.caption).foregroundStyle(.secondary).lineLimit(2)
                    }
                    .padding(.vertical, 2)
                }
            }
            .onDelete { idx in
                let toRemove = idx.map { filteredIndices[$0] }.sorted(by: >)
                for i in toRemove { notes.remove(at: i) }
                SuiteMobileStore.save(notes, to: "not42-mobile.json")
            }
        }
        .searchable(text: $searchText, prompt: "Поиск заметок и #тегов")
        .navigationTitle("NOT42 · Заметки")
        .toolbar {
            Button {
                notes.insert(MobileNote(id: UUID().uuidString, body: "# Новая заметка\n\n- [ ] "), at: 0)
                SuiteMobileStore.save(notes, to: "not42-mobile.json")
            } label: { Image(systemName: "square.and.pencil") }
        }
        .onAppear {
            if notes.isEmpty {
                notes = SuiteMobileStore.load("not42-mobile.json", as: [MobileNote].self) ?? [
                    MobileNote(id: "n1", body: "# Добро пожаловать в NOT42\n\n#off42 #заметки\n- [x] Локальные Markdown-заметки\n- [ ] Добавить свои задачи")
                ]
            }
        }
    }

    private func noteTitle(_ md: String) -> String {
        md.split(separator: "\n").first.map { $0.trimmingCharacters(in: CharacterSet(charactersIn: "# ")) } ?? "Заметка"
    }
}
