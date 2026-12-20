import CryptoKit
import Foundation
import UIKit

// MARK: - COM42 data (the Mac app's ComModels.swift, ported to iOS)
//
// The same structures and the same JSON file as the Mac (`Application Support/COM42/comstore.json` in the app's own
// container) so a conversation means the same thing on every device. Chats, files and calls go through the public
// relay at com.off42.cc (server/com42-relay), exactly as the Mac app: the Mac's local signalling server (port 4280)
// is only reachable on that Mac and is not used for calls by any client.

enum ComRoomKind: String, Codable {
    case channel, direct, meeting, saved
}

enum ComDeliveryStatus: String, Codable, Equatable {
    case pending, sent, delivered, read
}

struct ComChatMessage: Codable, Equatable, Identifiable {
    var id: String
    var roomId: String
    var sender: String
    var senderId: String? = nil
    var body: String
    var timestampISO: String
    var isSystem: Bool
    var replyToId: String? = nil
    var replyPreview: String? = nil
    var attachmentName: String? = nil
    var fileId: String? = nil
    var fileSize: Int? = nil
    var localFilePath: String? = nil
    var deliveryStatus: ComDeliveryStatus? = nil
    var reactions: [String: [String]]? = nil
}

struct ComIncomingCall: Equatable, Identifiable {
    var id: String
    var fromUserId: String
    var fromName: String
    var roomSlug: String
    var audioOnly: Bool
    var receivedAt: Date = Date()
}

struct ComRoom: Codable, Equatable, Identifiable, Hashable {
    var id: String
    var slug: String
    var title: String
    var kind: ComRoomKind
    var participants: [String]
    var hostToken: String? = nil
    var peerUserId: String? = nil
    var lastMessagePreview: String? = nil
    var lastMessageTime: String? = nil
}

struct ComServerConfig: Codable, Equatable {
    var publicBaseURL: String = "https://com.off42.cc"
    var sfuWSURL: String = "wss://com.off42.cc"
    var displayName: String = ComServerConfig.deviceOwnerName
    var myPhone: String = ""
    var myUsername: String = ""
    var myUserId: String = ""
    var myPhoneHash: String = ""
    var alwaysRelayWhenOffline: Bool = false

    var isRegistered: Bool { !myUserId.isEmpty && !myPhone.isEmpty }

    /// iOS does not give apps the owner's name; the device name ("Anna's iPhone") is generic since iOS 16.
    static var deviceOwnerName: String { tr("com_default_name") }
}

/// The app's environment: `COM42_DATA_DIR` (another data folder), `K42_SAMPLE=1` / `K42_COM42_DEMO=1` (the Mac's
/// sample conversation, offline, in a fresh temporary folder unless COM42_DATA_DIR is given).
enum ComEnvironment {
    static var env: [String: String] { ProcessInfo.processInfo.environment }
    static var isSample: Bool { env["K42_SAMPLE"] == "1" || env["K42_COM42_DEMO"] == "1" }
    /// Sample runs and unit tests never talk to the relay.
    static var isOffline: Bool { isSample || env["XCTestConfigurationFilePath"] != nil }
}

final class ComStore {
    static let shared = ComStore()

    var config = ComServerConfig()
    var rooms: [ComRoom] = []
    var messages: [ComChatMessage] = []
    var onChange: (() -> Void)?

    let dataRoot: URL
    private let storeURL: URL

    static func defaultDataRoot() -> URL {
        if let custom = ComEnvironment.env["COM42_DATA_DIR"], !custom.isEmpty {
            return URL(fileURLWithPath: custom, isDirectory: true)
        }
        if ComEnvironment.isSample {
            let dir = FileManager.default.temporaryDirectory.appendingPathComponent("COM42-sample", isDirectory: true)
            try? FileManager.default.removeItem(at: dir)
            return dir
        }
        return FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!
            .appendingPathComponent("COM42", isDirectory: true)
    }

    init(dataRoot: URL = ComStore.defaultDataRoot()) {
        self.dataRoot = dataRoot
        try? FileManager.default.createDirectory(at: dataRoot, withIntermediateDirectories: true)
        storeURL = dataRoot.appendingPathComponent("comstore.json")
        load()
    }

    private struct DiskPayload: Codable {
        var config: ComServerConfig
        var rooms: [ComRoom]
        var messages: [ComChatMessage]
    }

    func load() {
        guard let data = try? Data(contentsOf: storeURL),
              let p = try? JSONDecoder().decode(DiskPayload.self, from: data) else { return }
        config = p.config
        rooms = p.rooms
        messages = p.messages
    }

    func save() {
        let p = DiskPayload(config: config, rooms: rooms, messages: messages)
        if let data = try? JSONEncoder().encode(p) {
            try? data.write(to: storeURL, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
        }
    }

    private func changed() {
        DispatchQueue.main.async { self.onChange?() }
    }

    static func timeStamp(_ date: Date = Date()) -> String {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.dateFormat = "HH:mm"
        return f.string(from: date)
    }

    @discardableResult
    func ensureSavedMessagesRoom() -> ComRoom {
        let slug = config.myUserId.isEmpty ? "saved-local" : "saved-\(config.myUserId)"
        if let existing = rooms.first(where: { $0.kind == .saved }) { return existing }
        let room = ComRoom(id: "room-saved", slug: slug, title: tr("com_saved_messages"), kind: .saved,
                           participants: [config.displayName])
        rooms.insert(room, at: 0)
        save()
        changed()
        return room
    }

    func openDirectChat(with contact: ComContact) -> ComRoom {
        let slug: String
        if let peerUid = contact.registeredUserId, !peerUid.isEmpty, !config.myUserId.isEmpty {
            let pair = [config.myUserId, peerUid].sorted()
            slug = "dm-\(pair[0])-\(pair[1])"
        } else {
            slug = contact.directCallSlug
        }
        if let idx = rooms.firstIndex(where: { $0.slug == slug }) {
            rooms[idx].title = contact.name
            rooms[idx].peerUserId = contact.registeredUserId
            save()
            changed()
            return rooms[idx]
        }
        let room = ComRoom(id: "room-\(slug)", slug: slug, title: contact.name, kind: .direct,
                           participants: [config.displayName, contact.name], hostToken: nil,
                           peerUserId: contact.registeredUserId)
        rooms.insert(room, at: 0)
        save()
        changed()
        return room
    }

    @discardableResult
    func ensureRoom(slug rawSlug: String, title: String? = nil, kind: ComRoomKind = .meeting, asHost: Bool = true) -> ComRoom {
        let slug = sanitizeSlug(rawSlug)
        if let existing = rooms.first(where: { $0.slug == slug }) { return existing }
        let token = asHost ? UUID().uuidString.replacingOccurrences(of: "-", with: "").lowercased() : nil
        let room = ComRoom(id: "room-\(slug)", slug: slug,
                           title: title ?? slug.replacingOccurrences(of: "-", with: " ").capitalized,
                           kind: kind, participants: [config.displayName], hostToken: token)
        rooms.insert(room, at: 0)
        save()
        if let token { registerRoomOnRelay(slug: slug, hostToken: token) }
        changed()
        return room
    }

    /// Registers the room on the relay (POST /api/room/<slug>/create), as the Mac does. The first caller becomes its
    /// organizer; `hostToken` is the room's host key (only its SHA-256 is kept by the relay), which gives the
    /// organizer's identity back to this device and to the call page.
    func registerRoomOnRelay(slug: String, hostToken: String, waitingRoom: Bool = true) {
        guard !ComEnvironment.isOffline else { return }
        var room = rooms.first { $0.slug == slug } ?? ComRoom(id: "room-\(slug)", slug: slug, title: slug, kind: .meeting, participants: [])
        room.hostToken = hostToken
        ComRelayClient.shared.createRoom(room, waitingRoom: waitingRoom)
    }

    var filesDirURL: URL {
        let dir = dataRoot.appendingPathComponent("Files", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir
    }

    func saveLocalFileCopy(from sourceURL: URL, fileId: String) -> (localPath: String, size: Int)? {
        let scoped = sourceURL.startAccessingSecurityScopedResource()
        defer { if scoped { sourceURL.stopAccessingSecurityScopedResource() } }
        guard let data = try? Data(contentsOf: sourceURL) else { return nil }
        let safeName = sourceURL.lastPathComponent.replacingOccurrences(of: "/", with: "_")
        let dst = filesDirURL.appendingPathComponent("\(fileId)-\(safeName)")
        try? data.write(to: dst, options: .atomic)
        return (dst.path, data.count)
    }

    func saveDownloadedFile(data: Data, fileId: String, fileName: String) -> String? {
        let safeName = fileName.replacingOccurrences(of: "/", with: "_")
        let dst = filesDirURL.appendingPathComponent("\(fileId)-\(safeName)")
        guard (try? data.write(to: dst, options: .atomic)) != nil else { return nil }
        return dst.path
    }

    @discardableResult
    func addMessage(roomSlug: String, sender: String, body: String, isSystem: Bool = false, replyToId: String? = nil,
                    replyPreview: String? = nil, attachmentName: String? = nil, fileId: String? = nil, fileSize: Int? = nil,
                    localFilePath: String? = nil, deliveryStatus: ComDeliveryStatus = .sent, customId: String? = nil,
                    time: String? = nil) -> ComChatMessage {
        let room = ensureRoom(slug: roomSlug, asHost: false)
        let ts = time ?? Self.timeStamp()
        let msg = ComChatMessage(id: customId ?? UUID().uuidString, roomId: room.id, sender: sender,
                                 senderId: config.myUserId.isEmpty ? nil : config.myUserId, body: body,
                                 timestampISO: ts, isSystem: isSystem, replyToId: replyToId, replyPreview: replyPreview,
                                 attachmentName: attachmentName, fileId: fileId, fileSize: fileSize,
                                 localFilePath: localFilePath, deliveryStatus: isSystem ? nil : deliveryStatus,
                                 reactions: [:])
        messages.append(msg)
        if let idx = rooms.firstIndex(where: { $0.id == room.id }) {
            rooms[idx].lastMessagePreview = body.isEmpty ? (attachmentName ?? "") : body
            rooms[idx].lastMessageTime = ts
        }
        save()
        changed()
        return msg
    }

    /// Merges relay messages and delivery receipts without deleting the device's own history.
    func mergeRemote(for roomId: String, incoming: [ComChatMessage], receipts: [String: String]) {
        var didChange = false
        for msg in incoming {
            if let idx = messages.firstIndex(where: { $0.id == msg.id }) {
                if messages[idx].reactions != msg.reactions {
                    messages[idx].reactions = msg.reactions
                    didChange = true
                }
            } else {
                messages.append(msg)
                didChange = true
            }
        }
        for (mid, rawStatus) in receipts {
            guard let st = ComDeliveryStatus(rawValue: rawStatus),
                  let idx = messages.firstIndex(where: { $0.id == mid }) else { continue }
            if messages[idx].deliveryStatus != st {
                messages[idx].deliveryStatus = st
                didChange = true
            }
        }
        if let last = messages.last(where: { $0.roomId == roomId && !isFromBlocked($0) }),
           let rIdx = rooms.firstIndex(where: { $0.id == roomId }) {
            let prev = last.body.isEmpty ? (last.attachmentName ?? "") : last.body
            if rooms[rIdx].lastMessagePreview != prev {
                rooms[rIdx].lastMessagePreview = prev
                rooms[rIdx].lastMessageTime = last.timestampISO
                didChange = true
            }
        }
        if didChange {
            save()
            changed()
        }
    }

    /// A message from someone the user blocked (ComSafety.swift).
    func isFromBlocked(_ m: ComChatMessage, blocked: ComBlockList = .shared) -> Bool {
        guard !blocked.people.isEmpty, let room = rooms.first(where: { $0.id == m.roomId }) else { return false }
        let known = Set(ComContactStore.shared.contacts.compactMap(\.registeredUserId) + rooms.compactMap(\.peerUserId))
        return blocked.isBlocked(ComPeople.sender(of: m, in: room, myUserId: config.myUserId,
                                                  myName: config.displayName, knownAccounts: known))
    }

    /// Chat-list previews after blocking or unblocking: the last message not from a blocked person.
    func refreshPreviews(blocked: ComBlockList = .shared) {
        for i in rooms.indices {
            let room = rooms[i]
            guard messages.contains(where: { $0.roomId == room.id }) else { continue }
            let last = ComPeople.previewMessage(messages, room: room, isBlocked: { self.isFromBlocked($0, blocked: blocked) })
            rooms[i].lastMessagePreview = last.map { $0.body.isEmpty ? ($0.attachmentName ?? "") : $0.body }
            rooms[i].lastMessageTime = last?.timestampISO
        }
        save()
        changed()
    }

    func setLocalFilePath(_ path: String, for messageId: String) {
        guard let idx = messages.firstIndex(where: { $0.id == messageId }) else { return }
        messages[idx].localFilePath = path
        save()
        changed()
    }

    func setDeliveryStatus(_ status: ComDeliveryStatus, for messageId: String) {
        guard let idx = messages.firstIndex(where: { $0.id == messageId }) else { return }
        messages[idx].deliveryStatus = status
        save()
        changed()
    }

    func deleteMessage(_ id: String) {
        messages.removeAll { $0.id == id }
        save()
        changed()
    }

    func deleteRoom(_ room: ComRoom) {
        rooms.removeAll { $0.id == room.id }
        messages.removeAll { $0.roomId == room.id }
        save()
        changed()
    }

    func messages(for roomId: String) -> [ComChatMessage] {
        messages.filter { $0.roomId == roomId }
    }

    func inviteLink(for room: ComRoom) -> String {
        let base = config.publicBaseURL.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        return "\(base)/join/\(room.slug)"
    }

    /// The relay's call page for this room, joined at once under the user's name (the Mac's CallWebView URL). The
    /// organizer's host key and a room token, when there are any, go in the fragment (`#hk=…&rt=…`), which the browser
    /// never sends to a server; the page keeps them in its tab and clears the address.
    func embedCallURL(for room: ComRoom, audioOnly: Bool = false, callingName: String? = nil, roomToken: String? = nil) -> URL? {
        var comps = URLComponents(string: inviteLink(for: room))
        var items = [URLQueryItem(name: "autojoin", value: "1"), URLQueryItem(name: "name", value: config.displayName)]
        if audioOnly { items.append(URLQueryItem(name: "audioOnly", value: "1")) }
        if let cn = callingName, !cn.isEmpty { items.append(URLQueryItem(name: "callingName", value: cn)) }
        comps?.queryItems = items
        var fragment: [String] = []
        if let key = room.hostToken, !key.isEmpty { fragment.append("hk=\(key)") }
        if let rt = roomToken, !rt.isEmpty { fragment.append("rt=\(rt)") }
        if !fragment.isEmpty { comps?.percentEncodedFragment = fragment.joined(separator: "&") }
        return comps?.url
    }

    func createQuickMeeting() -> ComRoom {
        let chars = Array("abcdefghjkmnpqrstuvwxyz23456789")
        let code = String((0..<6).map { _ in chars.randomElement()! })
        return ensureRoom(slug: "call-\(code)", title: tr("com_call_at", Self.timeStamp()), kind: .meeting, asHost: true)
    }

    func deepLink(for room: ComRoom) -> String { "com42://join/\(room.slug)" }

    func sanitizeSlug(_ raw: String) -> String {
        let clean = raw.lowercased().filter { $0.isLetter || $0.isNumber || $0 == "-" || $0 == "_" }
        return clean.isEmpty ? "room-\(Int.random(in: 1000...9999))" : clean
    }

    /// The room of an invitation: https://com.off42.cc/join/<slug>, com42://join/<slug>, or a bare slug.
    static func parseInviteSlug(_ input: String) -> String? {
        let t = input.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !t.isEmpty else { return nil }
        let candidate: String
        if let r = t.range(of: "/join/", options: .backwards) { candidate = String(t[r.upperBound...]) }
        else if t.lowercased().hasPrefix("com42://") { candidate = String(t.dropFirst("com42://".count)).replacingOccurrences(of: "join/", with: "") }
        else { candidate = t }
        let noQuery = candidate.split(whereSeparator: { $0 == "?" || $0 == "#" }).first.map(String.init) ?? candidate
        let slug = noQuery.lowercased().filter { $0.isLetter || $0.isNumber || $0 == "-" || $0 == "_" }
        return slug.isEmpty ? nil : slug
    }

    /// A meeting link in a message body (it becomes a card with Join).
    static func meetingLink(in body: String) -> URL? {
        for word in body.split(whereSeparator: { $0 == " " || $0 == "\n" }) {
            let w = String(word)
            if (w.hasPrefix("https://") || w.hasPrefix("com42://")) && w.contains("/join/"), let u = URL(string: w) { return u }
        }
        return nil
    }
}

// MARK: - Contacts (a COM42 copy of the Mac's SharedContacts model; same JSON at Application Support/OFF42/contacts.json)

struct ComContact: Identifiable, Codable, Equatable, Hashable {
    var id: String
    var name: String
    var email: String
    var phone: String
    var company: String
    var com42Slug: String
    var favorite: Bool
    var source: String // "local" | "macos" | "ios"
    var registeredUserId: String? = nil
    var username: String? = nil
    var isOnline: Bool? = nil

    static func normalizePhone(_ raw: String) -> String {
        let digits = raw.filter { $0.isASCII && $0.isNumber }
        guard digits.count >= 7 else { return "" }
        if digits.count == 11 && digits.hasPrefix("8") { return "+7" + digits.dropFirst() }
        return "+" + digits
    }

    static func phoneHash(_ raw: String) -> String {
        let norm = normalizePhone(raw)
        guard !norm.isEmpty else { return "" }
        return SHA256.hash(data: Data(norm.utf8)).map { String(format: "%02x", $0) }.joined()
    }

    var hashedPhone: String { Self.phoneHash(phone) }
    var isRegisteredInCOM42: Bool { !(registeredUserId ?? "").isEmpty }

    var displayInitials: String {
        let parts = name.split(separator: " ")
        if parts.count >= 2 { return String(parts[0].prefix(1) + parts[1].prefix(1)).uppercased() }
        let src = name.isEmpty ? email : name
        return String(src.prefix(2)).uppercased()
    }

    var directCallSlug: String {
        if !com42Slug.isEmpty { return com42Slug }
        let base = (email.split(separator: "@").first.map(String.init) ?? name)
            .lowercased().filter { $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "-") }
        return base.isEmpty ? "call-\(id.prefix(6))" : "dm-\(base)"
    }

    var subtitle: String {
        if let u = username, !u.isEmpty { return "@\(u)" }
        return phone.isEmpty ? email : phone
    }
}

final class ComContactStore: ObservableObject {
    static let shared = ComContactStore()
    @Published var contacts: [ComContact] = []
    private let fileURL: URL

    init(folder: URL? = nil) {
        let dir = folder ?? {
            if ComEnvironment.isSample { return ComStore.shared.dataRoot.appendingPathComponent("OFF42", isDirectory: true) }
            return FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!
                .appendingPathComponent("OFF42", isDirectory: true)
        }()
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        fileURL = dir.appendingPathComponent("contacts.json")
        load()
    }

    private static func ordered(_ a: ComContact, _ b: ComContact) -> Bool {
        if a.favorite != b.favorite { return a.favorite }
        return a.name.localizedCaseInsensitiveCompare(b.name) == .orderedAscending
    }

    func load() {
        guard let d = try? Data(contentsOf: fileURL), let arr = try? JSONDecoder().decode([ComContact].self, from: d) else { return }
        contacts = arr.sorted(by: Self.ordered)
    }

    func save() {
        contacts.sort(by: Self.ordered)
        if let d = try? JSONEncoder().encode(contacts) { try? d.write(to: fileURL, options: .atomic) }
    }

    func upsert(_ c: ComContact, persist: Bool = true) {
        let em = c.email.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if let i = contacts.firstIndex(where: { $0.id == c.id || (!em.isEmpty && $0.email.lowercased() == em) }) {
            contacts[i] = c
        } else {
            contacts.append(c)
        }
        if persist { save() }
    }

    func delete(_ id: String) {
        contacts.removeAll { $0.id == id }
        save()
    }

    func search(_ query: String) -> [ComContact] {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !q.isEmpty else { return contacts }
        return contacts.filter {
            $0.name.lowercased().contains(q) || $0.email.lowercased().contains(q)
                || $0.company.lowercased().contains(q) || $0.phone.lowercased().contains(q)
                || ($0.username ?? "").lowercased().contains(q)
        }
    }
}

// MARK: - Call events in any language

/// Call events are stored as text in the language the sending app had (the Mac stores them localised). Recognise
/// the known event texts in every localisation the app ships and show them in the current language.
enum ComSystemText {
    static let templates = ["com_missed_voice", "com_missed_video", "com_call_ended_all_left",
                            "com_joined_call", "com_left_call", "com_ended_for_all"]

    private static let bundles: [Bundle] = {
        var out: [Bundle] = []
        for loc in Bundle.main.localizations {
            if let p = Bundle.main.path(forResource: loc, ofType: "lproj"), let b = Bundle(path: p) { out.append(b) }
        }
        return out
    }()

    /// Every known spelling of a template (current language first, then each shipped localisation).
    static func spellings(_ key: String) -> [String] {
        var seen = Set<String>()
        var out: [String] = []
        for t in [tr(key)] + bundles.map({ $0.localizedString(forKey: key, value: nil, table: nil) }) where t != key {
            if seen.insert(t).inserted { out.append(t) }
        }
        return out
    }

    static func match(_ body: String) -> (template: String, argument: String?)? {
        let text = body.trimmingCharacters(in: .whitespacesAndNewlines)
        for template in templates {
            for t in spellings(template) {
                if let r = t.range(of: "%@") {
                    let prefix = String(t[..<r.lowerBound]), suffix = String(t[r.upperBound...])
                    guard text.count > prefix.count + suffix.count, text.hasPrefix(prefix), text.hasSuffix(suffix) else { continue }
                    let arg = String(text.dropFirst(prefix.count).dropLast(suffix.count))
                    if !arg.isEmpty { return (template, arg) }
                } else if t == text {
                    return (template, nil)
                }
            }
        }
        return nil
    }

    static func display(_ body: String) -> String {
        guard let m = match(body) else { return body }
        return m.argument.map { tr(m.template, $0) } ?? tr(m.template)
    }

    /// true = missed voice call, false = missed video call, nil = something else.
    static func missedCall(_ body: String) -> Bool? {
        switch match(body)?.template {
        case "com_missed_voice": return true
        case "com_missed_video": return false
        default: return nil
        }
    }
}

// MARK: - Calls history (from the call events in the conversations)

struct ComCallLogEntry: Identifiable, Equatable {
    enum Kind: Equatable { case missedVoice, missedVideo, ended, joined, left }
    var id: String
    var room: ComRoom
    var kind: Kind
    var text: String
    var time: String

    var isMissed: Bool { kind == .missedVoice || kind == .missedVideo }

    /// Newest first; one line per call event the conversations recorded (missed, joined, left, ended).
    static func build(rooms: [ComRoom], messages: [ComChatMessage]) -> [ComCallLogEntry] {
        let byId = Dictionary(rooms.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        var out: [ComCallLogEntry] = []
        for m in messages where m.isSystem {
            guard let room = byId[m.roomId], let match = ComSystemText.match(m.body) else { continue }
            let kind: Kind
            switch match.template {
            case "com_missed_voice": kind = .missedVoice
            case "com_missed_video": kind = .missedVideo
            case "com_joined_call": kind = .joined
            case "com_left_call": kind = .left
            default: kind = .ended
            }
            out.append(ComCallLogEntry(id: m.id, room: room, kind: kind, text: ComSystemText.display(m.body), time: m.timestampISO))
        }
        return out.reversed()
    }
}

// MARK: - Calendar invitations and files in chats

/// The few fields of an iCalendar invitation a chat card shows (and its URL, opened by "Open in CAL42").
struct ComICSSummary: Equatable {
    var title: String?
    var start: Date?
    var end: Date?
    var url: URL?

    static func read(_ url: URL) -> ComICSSummary? {
        guard let text = try? String(contentsOf: url, encoding: .utf8) else { return nil }
        return parse(text)
    }

    static func parse(_ text: String) -> ComICSSummary? {
        var out = ComICSSummary()
        // Unfold continuation lines (RFC 5545 §3.1).
        let unfolded = text.replacingOccurrences(of: "\r\n", with: "\n").replacingOccurrences(of: "\n ", with: "")
        for raw in unfolded.components(separatedBy: .newlines) {
            let line = raw.trimmingCharacters(in: .whitespaces)
            guard let colon = line.firstIndex(of: ":") else { continue }
            let key = line[..<colon].split(separator: ";").first.map(String.init)?.uppercased() ?? ""
            let value = String(line[line.index(after: colon)...])
            switch key {
            case "SUMMARY" where out.title == nil: out.title = value.replacingOccurrences(of: "\\,", with: ",")
            case "DTSTART" where out.start == nil: out.start = date(value)
            case "DTEND" where out.end == nil: out.end = date(value)
            case "URL" where out.url == nil: out.url = URL(string: value)
            default: break
            }
        }
        return out.title == nil && out.start == nil ? nil : out
    }

    static func date(_ v: String) -> Date? {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        if v.hasSuffix("Z") {
            f.timeZone = TimeZone(identifier: "UTC")
            f.dateFormat = "yyyyMMdd'T'HHmmss'Z'"
        } else if v.count == 8 {
            f.dateFormat = "yyyyMMdd"
        } else {
            f.dateFormat = "yyyyMMdd'T'HHmmss"
        }
        return f.date(from: v)
    }
}

/// Which OFF42 app opens a file from a chat (the card says so; iOS then offers it through Open In / Quick Look).
enum ComOff42Apps {
    struct App: Equatable { let name: String; let badge: String; let color: UIColor }

    static func app(for ext: String) -> App? {
        switch ext.lowercased() {
        case "doc", "docx", "odt", "rtf", "md", "txt", "pages": return App(name: "DOC42", badge: "DOC", color: .systemBlue)
        case "xls", "xlsx", "ods", "csv", "tsv", "numbers": return App(name: "XLS42", badge: "XLS", color: .systemGreen)
        case "ppt", "pptx", "odp", "key": return App(name: "PPT42", badge: "PPT", color: .systemOrange)
        case "pdf": return App(name: "PDF42", badge: "PDF", color: .systemRed)
        case "png", "jpg", "jpeg", "heic", "gif", "tif", "tiff", "webp", "bmp": return App(name: "IMG42", badge: "IMG", color: .systemPurple)
        case "ics": return App(name: "CAL42", badge: "CAL", color: .systemRed)
        case "eml": return App(name: "EML42", badge: "EML", color: .systemTeal)
        default: return nil
        }
    }
}
