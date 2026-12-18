import Foundation

enum ComRoomKind: String, Codable {
    case channel, direct, meeting
}

struct ComChatMessage: Codable, Equatable {
    var id: String
    var roomId: String
    var sender: String
    var body: String
    var timestampISO: String
    var isSystem: Bool
}

struct ComRoom: Codable, Equatable {
    var id: String
    var slug: String
    var title: String
    var kind: ComRoomKind
    var participants: [String]
}

struct ComServerConfig: Codable, Equatable {
    var publicBaseURL: String = "https://meet.off42.cc"
    var sfuWSURL: String = "wss://sfu.off42.cc"
    var displayName: String = NSFullUserName().isEmpty ? "Sergey" : NSFullUserName()
}

final class ComStore {
    static let shared = ComStore()

    var config = ComServerConfig()
    var rooms: [ComRoom] = []
    var messages: [ComChatMessage] = []
    var onChange: (() -> Void)?

    private let storeURL: URL = {
        let appSup = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!
        let dir = appSup.appendingPathComponent("COM42", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir.appendingPathComponent("comstore.json")
    }()

    private struct DiskPayload: Codable {
        var config: ComServerConfig
        var rooms: [ComRoom]
        var messages: [ComChatMessage]
    }

    init() {
        load()
        if rooms.isEmpty { seedDefaults() }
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
            try? data.write(to: storeURL, options: .atomic)
        }
    }

    func ensureRoom(slug rawSlug: String, title: String? = nil, kind: ComRoomKind = .meeting) -> ComRoom {
        let slug = sanitizeSlug(rawSlug)
        if let existing = rooms.first(where: { $0.slug == slug }) { return existing }
        let room = ComRoom(
            id: "room-\(slug)",
            slug: slug,
            title: title ?? slug.replacingOccurrences(of: "-", with: " ").capitalized,
            kind: kind,
            participants: [config.displayName]
        )
        rooms.insert(room, at: 0)
        save()
        DispatchQueue.main.async { self.onChange?() }
        return room
    }

    func addMessage(roomSlug: String, sender: String, body: String, isSystem: Bool = false) {
        let room = ensureRoom(slug: roomSlug)
        let tf = DateFormatter()
        tf.dateFormat = "HH:mm"
        let msg = ComChatMessage(
            id: UUID().uuidString,
            roomId: room.id,
            sender: sender,
            body: body,
            timestampISO: tf.string(from: Date()),
            isSystem: isSystem
        )
        messages.append(msg)
        save()
        DispatchQueue.main.async { self.onChange?() }
    }

    func messages(for roomId: String) -> [ComChatMessage] {
        messages.filter { $0.roomId == roomId }
    }

    func inviteLink(for room: ComRoom) -> String {
        let base = config.publicBaseURL.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        return "\(base)/join/\(room.slug)"
    }

    func deepLink(for room: ComRoom) -> String {
        "com42://join/\(room.slug)"
    }

    func sanitizeSlug(_ raw: String) -> String {
        let clean = raw.lowercased().filter { $0.isLetter || $0.isNumber || $0 == "-" || $0 == "_" }
        return clean.isEmpty ? "room-\(Int.random(in: 1000...9999))" : clean
    }

    static func parseInviteSlug(_ input: String) -> String? {
        let t = input.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !t.isEmpty else { return nil }
        let candidate: String
        if let r = t.range(of: "/join/", options: .backwards) { candidate = String(t[r.upperBound...]) }
        else if t.hasPrefix("com42://") { candidate = String(t.dropFirst("com42://".count)).replacingOccurrences(of: "join/", with: "") }
        else { candidate = t }
        let noQuery = candidate.split(whereSeparator: { $0 == "?" || $0 == "#" }).first.map(String.init) ?? candidate
        let slug = noQuery.lowercased().filter { $0.isLetter || $0.isNumber || $0 == "-" || $0 == "_" }
        return slug.isEmpty ? nil : slug
    }

    private func seedDefaults() {
        let standup = ComRoom(id: "room-daily-standup", slug: "daily-standup", title: "Daily Standup", kind: .meeting, participants: [config.displayName])
        let general = ComRoom(id: "room-general", slug: "general", title: "# General", kind: .channel, participants: [config.displayName])
        rooms = [standup, general]
        addMessage(roomSlug: "daily-standup", sender: "COM42", body: "Нажмите «Copy Invite Link» и откройте ссылку в Safari или Chrome — гость подключится к звонку и чату прямо в браузере без установки. В «Server Settings…» можно указать ваш продакшн-домен / LiveKit SFU для звонков 3+ участников.", isSystem: true)
    }
}
