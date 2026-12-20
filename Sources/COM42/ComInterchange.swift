import AppKit
import EventKit
import Shared
import SharedContacts
import SwiftUI

// MARK: - Chat export (text and PDF), all on this Mac

enum ComChatExport {
    static func lines(room: ComRoom, messages: [ComChatMessage]) -> [String] {
        messages.map { m in
            let when = ComChatExport.displayDate(m.timestampISO)
            var body = m.isSystem ? ComSystemText.display(m.body) : m.body
            if let a = m.attachmentName, !a.isEmpty { body += (body.isEmpty ? "" : " ") + "[\(a)]" }
            if let r = m.replyPreview, !r.isEmpty { body = "» \(r)\n" + body }
            return m.isSystem ? "[\(when)] \(body)" : "[\(when)] \(m.sender): \(body)"
        }
    }

    static func text(room: ComRoom, messages: [ComChatMessage]) -> String {
        "\(room.title)\n\(String(repeating: "=", count: max(3, room.title.count)))\n\n"
            + lines(room: room, messages: messages).joined(separator: "\n") + "\n"
    }

    static func displayDate(_ iso: String) -> String {
        let p = ISO8601DateFormatter()
        p.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        let d = p.date(from: iso) ?? ISO8601DateFormatter().date(from: iso)
        guard let d else { return iso }
        let f = DateFormatter()
        f.locale = Locale(identifier: Language.current.rawValue)
        f.dateStyle = .short
        f.timeStyle = .short
        return f.string(from: d)
    }

    static func exportSelected(pdf: Bool) {
        let state = ComAppState.shared
        guard let room = state.selectedRoom else { return }
        let msgs = state.messagesForSelected()
        if pdf {
            let doc = OFF42PDF.document(title: room.title, subtitle: L("%d messages", msgs.count),
                                        body: lines(room: room, messages: msgs).joined(separator: "\n"))
            OFF42PDF.save(doc, suggestedName: room.title, title: room.title)
        } else {
            let p = NSSavePanel()
            p.allowedContentTypes = [.plainText]
            p.nameFieldStringValue = OFF42PDF.sanitizedFileName(room.title) + ".txt"
            if p.runModal() == .OK, let u = p.url {
                try? text(room: room, messages: msgs).write(to: u, atomically: true, encoding: .utf8)
            }
        }
    }
}

// MARK: - Schedule a call: an event with the join link in a calendar on this Mac (EventKit, write-only access)

struct ComCallEventDraft: Equatable {
    var title: String
    var start: Date
    var minutes: Int
    var link: String

    var end: Date { start.addingTimeInterval(Double(minutes) * 60) }
    var notes: String { L("Join the COM42 call: %@", link) }
    var url: URL? { URL(string: link) }
}

protocol ComCalendarWriter {
    func requestAccess(_ completion: @escaping (Bool) -> Void)
    func save(_ draft: ComCallEventDraft) throws
}

final class EventKitCallWriter: ComCalendarWriter {
    private lazy var store = EKEventStore()

    func requestAccess(_ completion: @escaping (Bool) -> Void) {
        store.requestWriteOnlyAccessToEvents { ok, _ in DispatchQueue.main.async { completion(ok) } }
    }

    func save(_ draft: ComCallEventDraft) throws {
        let ev = EKEvent(eventStore: store)
        ComCallEvent.fill(ev, from: draft)
        ev.calendar = store.defaultCalendarForNewEvents
        try store.save(ev, span: .thisEvent, commit: true)
    }
}

enum ComCallEvent {
    /// The fields an event gets: the link is both the event URL and the first line of the notes,
    /// so CAL42 and other calendar apps show a join button.
    static func fill(_ ev: EKEvent, from d: ComCallEventDraft) {
        ev.title = d.title
        ev.startDate = d.start
        ev.endDate = d.end
        ev.url = d.url
        ev.location = "COM42"
        ev.notes = d.notes
        ev.alarms = [EKAlarm(relativeOffset: -10 * 60)]
    }

    static func draft(for room: ComRoom, now: Date = Date()) -> ComCallEventDraft {
        let cal = Calendar.current
        let nextHour = cal.date(bySetting: .minute, value: 0, of: now.addingTimeInterval(3600)) ?? now
        return ComCallEventDraft(title: L("Call: %@", room.title), start: nextHour, minutes: 30,
                                 link: ComStore.shared.inviteLink(for: room))
    }
}

struct ComScheduleCallSheet: View {
    @Environment(\.dismiss) private var dismiss
    @State var draft: ComCallEventDraft
    @State private var error: String?
    var writer: ComCalendarWriter = EventKitCallWriter()

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(L("Schedule Call")).font(.title3.bold())
            Form {
                TextField(L("Title"), text: $draft.title)
                DatePicker(L("Starts"), selection: $draft.start)
                Picker(L("Duration"), selection: $draft.minutes) {
                    ForEach([15, 30, 45, 60, 90], id: \.self) { Text(L("%d min", $0)).tag($0) }
                }
                LabeledContent(L("Call link")) { Text(draft.link).textSelection(.enabled).lineLimit(1) }
            }
            .formStyle(.grouped)
            Text(L("The event goes to your default calendar on this Mac. COM42 can only add events, not read them."))
                .font(.caption).foregroundStyle(.secondary)
            if let error { Text(error).font(.caption).foregroundStyle(.red) }
            HStack {
                Spacer()
                Button(L("Cancel")) { dismiss() }.keyboardShortcut(.cancelAction)
                Button(L("Add to Calendar")) { add() }
                    .buttonStyle(.borderedProminent)
                    .keyboardShortcut(.defaultAction)
                    .disabled(draft.title.trimmingCharacters(in: .whitespaces).isEmpty)
            }
        }
        .padding(22)
        .frame(width: 440)
    }

    private func add() {
        writer.requestAccess { ok in
            guard ok else {
                error = L("No access to calendars. Allow it in System Settings › Privacy & Security › Calendars.")
                return
            }
            do {
                try writer.save(draft)
                ComAppState.shared.showToast(L("Call added to Calendar"))
                dismiss()
            } catch {
                self.error = L("Couldn't add the event")
            }
        }
    }
}

enum ComScheduleCall {
    private static var window: NSWindow?

    static func show() {
        guard let room = ComAppState.shared.selectedRoom else { return }
        let host = NSHostingController(rootView: ComScheduleCallSheet(draft: ComCallEvent.draft(for: room)))
        let w = NSWindow(contentViewController: host)
        w.title = L("Schedule Call")
        w.styleMask = [.titled, .closable]
        w.isReleasedWhenClosed = false
        w.center()
        window = w
        w.makeKeyAndOrderFront(nil)
    }
}

// MARK: - Self-test pieces (no calendars or contacts of the user are touched)

enum ComInterchangeSelfTest {
    static func run(_ check: (String, Bool) -> Void) {
        let roomName = "Команда", eventName = "Call"  // test data, not interface text
        let room = ComRoom(id: "r1", slug: "team-42", title: roomName, kind: .meeting, participants: [])
        let msgs = [
            ComChatMessage(id: "1", roomId: "r1", sender: "Irina", body: "Привет!\nВторая строка", timestampISO: "2026-12-20T10:00:00Z", isSystem: false),
            ComChatMessage(id: "2", roomId: "r1", sender: "Max", body: "", timestampISO: "2026-12-20T10:01:00Z", isSystem: false,
                           attachmentName: "Contract.docx"),
        ]
        let txt = ComChatExport.text(room: room, messages: msgs)
        check("chat export: text has the room, senders, multi-line bodies and attachment names",
              txt.hasPrefix("Команда\n") && txt.contains("Irina: Привет!\nВторая строка") && txt.contains("Max: [Contract.docx]"))
        let d = ComCallEventDraft(title: eventName, start: Date(timeIntervalSince1970: 1_800_000_000), minutes: 45,
                                  link: "https://com.off42.cc/join/team-42")
        let ev = EKEvent(eventStore: EKEventStore())
        ComCallEvent.fill(ev, from: d)
        check("schedule call: event has the join link as URL and in notes, 45 min, 10-minute alert",
              ev.url?.absoluteString == d.link && (ev.notes ?? "").contains(d.link)
              && ev.endDate.timeIntervalSince(ev.startDate) == 2700 && ev.alarms?.first?.relativeOffset == -600)
        check("privacy: the relay is asked only for an exact Dannie ID — never a phone number, email or name",
              ComRelayClient.lookupQuery("DN-1234567890") == "DN-1234567890"
              && ComRelayClient.lookupQuery(" dn 1234567890 ") == "DN-1234567890"
              && ComRelayClient.lookupQuery("+37060000001") == nil && ComRelayClient.lookupQuery("37060000001") == nil
              && ComRelayClient.lookupQuery("ona@example.com") == nil && ComRelayClient.lookupQuery("Ona") == nil
              && ComRelayClient.lookupQuery("DN-12345678901") == nil && ComRelayClient.lookupQuery("0612345678") == nil)
    }
}
