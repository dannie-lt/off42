import ContactsUI
import SwiftUI
import UniformTypeIdentifiers

// EML42 on iPhone and iPad: the full message (new, reply ⌘R, reply all, forward, draft) in a sheet — From, To with
// the shared contacts, Cc, Subject, the text, attachments; Send (⇧⌘D) goes through Outbox with Undo Send.

/// The fields of the compose sheet and how a reply, forward or draft fills them (the Mac's ComposeView.fill()).
struct EmlDraft: Equatable {
    var accountId = "local"
    var to = ""
    var cc = ""
    var subject = ""
    var body = ""
    var attachments: [EmlAttachment] = []

    static func make(_ ctx: EmlComposeContext, accounts: [EmlAccount]) -> EmlDraft {
        var d = EmlDraft()
        d.accountId = accounts.first?.id ?? "local"
        if !ctx.initialTo.isEmpty { d.to = ctx.initialTo }
        if let draft = ctx.editingDraft {
            d.accountId = draft.accountId
            d.to = draft.to; d.cc = draft.cc; d.subject = draft.subject; d.body = draft.textBody; d.attachments = draft.attachments
        } else if let orig = ctx.replyTo {
            if let acc = accounts.first(where: { $0.id == orig.accountId }) { d.accountId = acc.id }
            if ctx.forward {
                d.subject = EmlAppState.forwardSubject(orig.subject)
                d.body = ctx.initialBody + "\n\n" + tr("eml_forwarded_header") + "\n" + tr("eml_forwarded_from", orig.from) + "\n\n" + orig.quotableText
                d.attachments = orig.attachments
            } else {
                d.to = orig.from
                if ctx.replyAll {
                    let mine = Set(accounts.map { $0.email.lowercased() })
                    d.cc = [orig.to, orig.cc].joined(separator: ",").split(separator: ",")
                        .map { $0.trimmingCharacters(in: .whitespaces) }
                        .filter { !$0.isEmpty && !mine.contains(emlAddress($0).lowercased()) && $0 != "You" && $0 != "Вы" }
                        .joined(separator: ", ")
                }
                d.subject = EmlAppState.replySubject(orig.subject)
                d.body = ctx.initialBody + "\n\n> " + orig.quotableText.replacingOccurrences(of: "\n", with: "\n> ")
            }
        } else if !ctx.initialBody.isEmpty {
            d.body = ctx.initialBody
        }
        return d
    }

    var isEmpty: Bool {
        to.trimmingCharacters(in: .whitespaces).isEmpty && cc.trimmingCharacters(in: .whitespaces).isEmpty
            && subject.trimmingCharacters(in: .whitespaces).isEmpty && body.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            && attachments.isEmpty
    }

    func message(_ ctx: EmlComposeContext, accounts: [EmlAccount], mailbox: EmlMailboxKind) -> EmlMessage {
        let acc = accounts.first(where: { $0.id == accountId }) ?? accounts.first
        return EmlMessage(id: UUID().uuidString, accountId: acc?.id ?? "local", mailbox: mailbox, uid: nil,
                          messageId: "<\(UUID().uuidString)@eml42.off42>", inReplyTo: ctx.replyTo?.messageId ?? ctx.editingDraft?.inReplyTo,
                          from: acc?.email ?? "me@local.off42", to: to, cc: cc,
                          subject: subject.isEmpty ? tr("eml_no_subject") : subject, dateISO: EmlDates.rfc(Date()),
                          textBody: body, htmlBody: nil, attachments: attachments, isRead: true, isStarred: false)
    }

    /// Adds an address to a comma-separated list.
    static func appending(_ addr: String, to list: String) -> String {
        list.trimmingCharacters(in: .whitespaces).isEmpty ? addr : "\(list), \(addr)"
    }
}

struct EmlComposeView: View {
    @ObservedObject var state: EmlAppState
    @ObservedObject var contacts: EmlContactStore
    let ctx: EmlComposeContext
    @Environment(\.dismiss) private var dismiss
    @State private var draft = EmlDraft()
    @State private var original = EmlDraft()
    @State private var filled = false
    @State private var showImporter = false
    @State private var confirmClose = false
    @FocusState private var focus: Field?
    @ObservedObject private var addressBook = EmlSystemAddressBook.shared
    @State private var pickingContact = false

    private enum Field { case to, cc, subject, body }

    private var title: String {
        if ctx.editingDraft != nil { return tr("eml_draft") }
        guard ctx.replyTo != nil else { return tr("eml_new_message") }
        return ctx.forward ? tr("eml_forward") : (ctx.replyAll ? tr("eml_reply_all") : tr("eml_reply"))
    }

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                if state.accounts.count > 1 {
                    headerRow(tr("eml_from")) {
                        Picker(tr("eml_from"), selection: $draft.accountId) {
                            ForEach(state.accounts) { Text($0.email).tag($0.id) }
                        }
                        .labelsHidden()
                        .pickerStyle(.menu)
                        Spacer()
                    }
                }
                headerRow(tr("eml_to")) {
                    TextField("", text: $draft.to)
                        .textContentType(.emailAddress).keyboardType(.emailAddress)
                        .textInputAutocapitalization(.never).autocorrectionDisabled()
                        .focused($focus, equals: .to)
                        .accessibilityLabel(tr("eml_to"))
                        .accessibilityIdentifier("eml-compose-to")
                    contactsMenu
                }
                if focus == .to { suggestionRows(for: $draft.to) }
                headerRow(tr("eml_cc")) {
                    TextField("", text: $draft.cc)
                        .keyboardType(.emailAddress).textInputAutocapitalization(.never).autocorrectionDisabled()
                        .focused($focus, equals: .cc)
                        .accessibilityLabel(tr("eml_cc"))
                        .accessibilityIdentifier("eml-compose-cc")
                }
                if focus == .cc { suggestionRows(for: $draft.cc) }
                headerRow(tr("eml_subject")) {
                    TextField("", text: $draft.subject)
                        .font(.body.weight(.semibold))
                        .focused($focus, equals: .subject)
                        .accessibilityLabel(tr("eml_subject"))
                        .accessibilityIdentifier("eml-compose-subject")
                }
                TextEditor(text: $draft.body)
                    .font(.body)
                    .scrollContentBackground(.hidden)
                    .focused($focus, equals: .body)
                    .padding(.horizontal, 12).padding(.vertical, 6)
                    .accessibilityLabel(tr("eml_message_text"))
                    .accessibilityIdentifier("eml-compose-body")
                if !draft.attachments.isEmpty { attachmentStrip }
            }
            .background(Theme.background)
            .safeAreaInset(edge: .bottom, spacing: 0) { bottomBar }
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(tr("cancel")) { close() }
                        .keyboardShortcut(.cancelAction)
                        .accessibilityIdentifier("eml-compose-cancel")
                        .confirmationDialog(tr("eml_keep_draft_q"), isPresented: $confirmClose, titleVisibility: .visible) {
                            Button(tr("eml_save_draft")) { finish(send: false) }
                            Button(tr("eml_delete_draft"), role: .destructive) { dismiss() }
                        }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button { finish(send: true) } label: { KitIcon(name: "paperplane", side: 22) }
                        .disabled(draft.to.trimmingCharacters(in: .whitespaces).isEmpty)
                        .keyboardShortcut("d", modifiers: [.command, .shift])
                        .accessibilityLabel(tr("eml_send"))
                        .accessibilityIdentifier("eml-compose-send")
                }
            }
            .fileImporter(isPresented: $showImporter, allowedContentTypes: [.item], allowsMultipleSelection: true) { result in
                guard case .success(let urls) = result else { return }
                for u in urls { addAttachment(u) }
            }
        }
        .interactiveDismissDisabled(draft != original)
        .background {
            EmlContactPicker(isPresented: $pickingContact) { entry in
                draft.to = EmlDraft.appending(entry.formatted, to: draft.to)
            }
        }
        .onAppear { addressBook.loadIfAllowed() }
        .onAppear {
            guard !filled else { return }
            filled = true
            draft = EmlDraft.make(ctx, accounts: state.accounts)
            original = draft
            focus = draft.to.isEmpty ? .to : .body
        }
    }

    private func headerRow<C: View>(_ label: String, @ViewBuilder _ content: () -> C) -> some View {
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                Text(label).font(.body).foregroundStyle(Theme.sub).fixedSize().accessibilityHidden(true)
                content()
            }
            .padding(.horizontal, 16)
            .frame(minHeight: 46)
            Divider().padding(.leading, 16)
        }
    }

    private var contactsMenu: some View {
        Menu {
            ForEach(contacts.contacts) { c in
                Button(c.email.isEmpty ? c.name : "\(c.title) <\(c.email)>") {
                    draft.to = EmlDraft.appending(c.email.isEmpty ? c.name : c.email, to: draft.to)
                }
            }
            if !contacts.contacts.isEmpty { Divider() }
            // The system picker runs out of process: choosing one person needs no access to all contacts.
            Button { pickingContact = true } label: { Label(tr("eml_choose_from_contacts"), suite: "person") }
                .accessibilityIdentifier("eml-compose-pick-contact")
            if addressBook.status == .notDetermined {
                Button { addressBook.requestAccess() } label: { Label(tr("eml_suggest_from_contacts"), suite: "search") }
                    .accessibilityIdentifier("eml-compose-allow-contacts")
            }
        } label: {
            KitIcon(name: "person", side: 22).foregroundStyle(Theme.accentText).frame(width: 40, height: 40).contentShape(Rectangle())
        }
        .accessibilityLabel(tr("eml_add_from_contacts"))
        .accessibilityIdentifier("eml-compose-contacts")
    }

    /// Address suggestions under To/Cc while an address is typed: OFF42 contacts, then the system Contacts once the
    /// user allowed it.
    @ViewBuilder
    private func suggestionRows(for field: Binding<String>) -> some View {
        let found = EmlAutocomplete.suggestions(for: field.wrappedValue, contacts: contacts.contacts, system: addressBook.entries)
        if !found.isEmpty {
            VStack(spacing: 0) {
                ForEach(Array(found.enumerated()), id: \.element) { i, e in
                    Button { field.wrappedValue = EmlAutocomplete.complete(field.wrappedValue, with: e) } label: {
                        HStack(spacing: 10) {
                            EmlAvatar(name: e.name.isEmpty ? e.email : e.name, side: 28)
                            VStack(alignment: .leading, spacing: 0) {
                                if !e.name.isEmpty { Text(e.name).font(.subheadline.weight(.medium)).foregroundStyle(.primary) }
                                Text(e.email).font(.footnote).foregroundStyle(Theme.sub)
                            }
                            Spacer(minLength: 0)
                        }
                        .padding(.horizontal, 16).padding(.vertical, 6)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityIdentifier("eml-suggestion-\(i)")
                }
                Divider().padding(.leading, 16)
            }
            .background(Theme.fill.opacity(0.5))
        }
    }

    private var attachmentStrip: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                ForEach(Array(draft.attachments.enumerated()), id: \.offset) { idx, att in
                    HStack(spacing: 8) {
                        EmlFileBadge(filename: att.filename, width: 26, height: 30)
                        VStack(alignment: .leading, spacing: 0) {
                            Text(att.filename).font(.footnote.weight(.medium)).lineLimit(1)
                            Text(ByteCountFormatter.string(fromByteCount: Int64(att.sizeBytes), countStyle: .file))
                                .font(.caption).foregroundStyle(Theme.sub)
                        }
                        Button { draft.attachments.remove(at: idx) } label: {
                            KitIcon(name: "close", side: 14).foregroundStyle(Theme.sub).frame(width: 32, height: 32).contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(tr("eml_remove_item", att.filename))
                    }
                    .padding(.leading, 8)
                    .padding(.vertical, 4)
                    .frame(maxWidth: 260)
                    .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.buttonRadius, style: .continuous))
                }
            }
            .padding(.horizontal, 16).padding(.vertical, 8)
        }
        .accessibilityIdentifier("eml-compose-attachments")
    }

    private var bottomBar: some View {
        HStack(spacing: 4) {
            Button { showImporter = true } label: { Label(tr("eml_attach"), suite: "attach") }
                .accessibilityIdentifier("eml-compose-attach")
            Button {
                let code = String(UUID().uuidString.prefix(6)).lowercased()
                draft.body += (draft.body.isEmpty || draft.body.hasSuffix("\n") ? "" : "\n") + tr("eml_join_call", "https://com.off42.cc/join/mail-\(code)") + "\n"
            } label: { Label(tr("eml_add_call"), suite: "video") }
                .accessibilityIdentifier("eml-compose-call")
            Spacer()
            Button(tr("eml_save_draft")) { finish(send: false) }
                .keyboardShortcut("s", modifiers: .command)
                .accessibilityIdentifier("eml-compose-save-draft")
        }
        .labelStyle(.titleAndIcon)
        .font(.subheadline)
        .buttonStyle(.bordered)
        .buttonBorderShape(.roundedRectangle(radius: Theme.buttonRadius))
        .padding(.horizontal, 12).padding(.vertical, 8)
        .background(.bar)
    }

    private func addAttachment(_ u: URL) {
        let access = u.startAccessingSecurityScopedResource()
        defer { if access { u.stopAccessingSecurityScopedResource() } }
        guard let data = try? Data(contentsOf: u) else { return }
        let mime = UTType(filenameExtension: u.pathExtension.lowercased())?.preferredMIMEType ?? "application/octet-stream"
        draft.attachments.append(EmlAttachment(filename: u.lastPathComponent, mimeType: mime, sizeBytes: data.count,
                                               dataBase64: data.base64EncodedString()))
    }

    private func close() {
        if draft == original || draft.isEmpty { dismiss() } else { confirmClose = true }
    }

    private func finish(send: Bool) {
        let msg = draft.message(ctx, accounts: state.accounts, mailbox: send ? .outbox : .drafts)
        state.finishCompose(msg, replacing: ctx.editingDraft, send: send)
        dismiss()
    }
}

// MARK: - System pickers and editors (Apple UI; nothing is written without the user's Save)

/// CNContactPickerViewController for one email address: runs out of process, so it needs no Contacts access.
struct EmlContactPicker: UIViewControllerRepresentable {
    @Binding var isPresented: Bool
    var onPick: (EmlAddressEntry) -> Void

    func makeUIViewController(context: Context) -> UIViewController { UIViewController() }

    func updateUIViewController(_ host: UIViewController, context: Context) {
        context.coordinator.parent = self
        guard isPresented, host.presentedViewController == nil else { return }
        let picker = CNContactPickerViewController()
        picker.delegate = context.coordinator
        picker.displayedPropertyKeys = [CNContactEmailAddressesKey]
        picker.predicateForEnablingContact = NSPredicate(format: "emailAddresses.@count > 0")
        picker.predicateForSelectionOfContact = NSPredicate(format: "emailAddresses.@count == 1")
        DispatchQueue.main.async { host.present(picker, animated: true) }
    }

    func makeCoordinator() -> Coordinator { Coordinator(parent: self) }

    final class Coordinator: NSObject, CNContactPickerDelegate {
        var parent: EmlContactPicker
        init(parent: EmlContactPicker) { self.parent = parent }

        private func name(_ c: CNContact) -> String {
            let n = [c.givenName, c.familyName].filter { !$0.isEmpty }.joined(separator: " ")
            return n.isEmpty ? c.organizationName : n
        }

        func contactPicker(_ picker: CNContactPickerViewController, didSelect contact: CNContact) {
            if let e = contact.emailAddresses.first { parent.onPick(EmlAddressEntry(name: name(contact), email: e.value as String)) }
            parent.isPresented = false
        }

        func contactPicker(_ picker: CNContactPickerViewController, didSelect property: CNContactProperty) {
            if let email = property.value as? String { parent.onPick(EmlAddressEntry(name: name(property.contact), email: email)) }
            parent.isPresented = false
        }

        func contactPickerDidCancel(_ picker: CNContactPickerViewController) { parent.isPresented = false }
    }
}

/// "Add to Contacts": the system new-contact card prefilled with the sender (CNContactViewController). The person
/// is written to the system Contacts only when the user taps Done there; then it is also kept in the OFF42 contacts.
struct EmlNewSystemContact: UIViewControllerRepresentable {
    let name: String
    let email: String
    var onFinish: (CNContact?) -> Void

    func makeUIViewController(context: Context) -> UINavigationController {
        let c = CNMutableContact()
        let parts = name.split(separator: " ", maxSplits: 1).map(String.init)
        c.givenName = parts.first ?? ""
        c.familyName = parts.count > 1 ? parts[1] : ""
        if !email.isEmpty { c.emailAddresses = [CNLabeledValue(label: CNLabelWork, value: email as NSString)] }
        let vc = CNContactViewController(forNewContact: c)
        vc.contactStore = CNContactStore()
        vc.delegate = context.coordinator
        return UINavigationController(rootViewController: vc)
    }

    func updateUIViewController(_ nav: UINavigationController, context: Context) {}

    func makeCoordinator() -> Coordinator { Coordinator(onFinish: onFinish) }

    final class Coordinator: NSObject, CNContactViewControllerDelegate {
        let onFinish: (CNContact?) -> Void
        init(onFinish: @escaping (CNContact?) -> Void) { self.onFinish = onFinish }

        func contactViewController(_ vc: CNContactViewController, didCompleteWith contact: CNContact?) { onFinish(contact) }
    }
}
