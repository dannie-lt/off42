import SwiftUI

// EML42 on iPhone and iPad: Settings — mailboxes (IMAP/SMTP accounts of the user's own mail servers; passwords in the
// Keychain), contacts import and .eml files. Connecting a mailbox lives here, not in the sidebar (as on the Mac).

struct EmlSettingsView: View {
    @ObservedObject var state: EmlAppState
    @ObservedObject var contacts: EmlContactStore
    @Environment(\.dismiss) private var dismiss
    @State private var path: [String] = []
    @State private var removing: EmlAccount? = nil

    var body: some View {
        NavigationStack(path: $path) {
            Form {
                Section {
                    if state.accounts.isEmpty {
                        Text(tr("eml_no_mailboxes_yet")).foregroundStyle(Theme.sub)
                    }
                    ForEach(state.accounts) { acc in
                        HStack(spacing: 12) {
                            Circle().fill(emlAvatarColor(for: acc.email)).frame(width: 9, height: 9)
                            VStack(alignment: .leading, spacing: 2) {
                                Text(acc.email).lineLimit(1)
                                Text(verbatim: "\(acc.provider) · \(acc.imapHost)").font(.footnote).foregroundStyle(Theme.sub).lineLimit(1)
                            }
                            Spacer()
                            Button(tr("eml_remove")) { removing = acc }
                                .foregroundStyle(Theme.danger)
                                .buttonStyle(.borderless)
                                .accessibilityIdentifier("eml-remove-\(acc.email)")
                        }
                    }
                    NavigationLink(value: "add") { Label(tr("eml_add_mailbox"), suite: "plus") }
                        .accessibilityIdentifier("eml-add-mailbox")
                    if !state.accounts.isEmpty {
                        Button { state.syncAll() } label: { Label(tr("eml_get_new_mail"), suite: "refresh") }
                    }
                } header: { Text(tr("eml_mailboxes")) } footer: { Text(tr("eml_keychain_note")) }

                Section {
                    Button { contacts.importFromSystemContacts() } label: { Label(tr("eml_import_contacts"), suite: "download") }
                        .accessibilityIdentifier("eml-import-contacts")
                    if !contacts.syncStatus.isEmpty { Text(contacts.syncStatus).font(.footnote).foregroundStyle(Theme.sub) }
                } header: { Text(tr("eml_contacts")) } footer: { Text(tr("eml_contacts_shared_note")) }

                Section {
                    Button {
                        dismiss()
                        DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) { state.showEMLImporter = true }
                    } label: { Label(tr("eml_import_mail"), suite: "open") }
                } footer: { Text(tr("eml_local_note")) }
            }
            .navigationTitle(tr("eml_settings"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button(tr("done")) { dismiss() }.accessibilityIdentifier("eml-settings-done")
                }
            }
            .navigationDestination(for: String.self) { _ in EmlAddAccountView(state: state) { path.removeAll() } }
            .alert(tr("eml_remove_q", removing?.email ?? ""), isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } })) {
                Button(tr("eml_remove"), role: .destructive) { if let acc = removing { state.removeAccount(acc) }; removing = nil }
                Button(tr("cancel"), role: .cancel) { removing = nil }
            } message: { Text(tr("eml_remove_note")) }
        }
        .onAppear {
            if state.showAddAccount { path = ["add"]; state.showAddAccount = false }
        }
    }
}

/// Connect a mailbox: the address finds the servers; the password goes to the Keychain.
struct EmlAddAccountView: View {
    @ObservedObject var state: EmlAppState
    let done: () -> Void
    @State private var email = ""
    @State private var password = ""
    @State private var imapHost = ""
    @State private var smtpHost = ""
    @State private var showServers = false
    @State private var testStatus = ""
    @State private var testOK = false
    @State private var testing = false

    private static let providers: [(name: String, domain: String)] = [
        ("Gmail", "gmail.com"), ("iCloud", "icloud.com"), ("Outlook", "outlook.com"),
        ("Yahoo", "yahoo.com"), ("Fastmail", "fastmail.com"), ("Zoho", "zoho.com"),
    ]

    private var trimmedEmail: String { email.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var detected: EmlAccount.Detected { EmlAccount.autoDetect(email: trimmedEmail) }

    var body: some View {
        Form {
            Section {
                TextField("name@example.com", text: $email)
                    .textContentType(.emailAddress).keyboardType(.emailAddress)
                    .textInputAutocapitalization(.never).autocorrectionDisabled()
                    .accessibilityLabel(tr("eml_email"))
                    .accessibilityIdentifier("eml-account-email")
                    .onChange(of: email) { _, v in
                        let d = EmlAccount.autoDetect(email: v)
                        imapHost = d.imapHost
                        smtpHost = d.smtpHost
                    }
                SecureField(tr("eml_password_or_app"), text: $password)
                    .textContentType(.password)
                    .accessibilityIdentifier("eml-account-password")
                Menu {
                    ForEach(Self.providers, id: \.name) { p in
                        Button(p.name) {
                            let user = email.split(separator: "@").first.map(String.init) ?? ""
                            email = (user.isEmpty ? "name" : user) + "@\(p.domain)"
                        }
                    }
                } label: { Label(tr("eml_provider"), suite: "globe") }
            } footer: {
                VStack(alignment: .leading, spacing: 6) {
                    Text(tr("eml_add_account_note"))
                    if trimmedEmail.contains("@") {
                        Text(verbatim: "\(detected.provider) · \(imapHost.isEmpty ? detected.imapHost : imapHost)")
                        if let help = detected.helpURL, let u = URL(string: help) {
                            Link(tr("eml_create_app_password"), destination: u)
                        }
                    }
                }
            }

            Section {
                DisclosureGroup(tr("eml_servers"), isExpanded: $showServers) {
                    LabeledContent(tr("eml_imap_server")) {
                        TextField(tr("eml_imap_server"), text: $imapHost).multilineTextAlignment(.trailing)
                            .textInputAutocapitalization(.never).autocorrectionDisabled().keyboardType(.URL)
                    }
                    LabeledContent(tr("eml_smtp_server")) {
                        TextField(tr("eml_smtp_server"), text: $smtpHost).multilineTextAlignment(.trailing)
                            .textInputAutocapitalization(.never).autocorrectionDisabled().keyboardType(.URL)
                    }
                }
            }

            Section {
                Button(testing ? tr("eml_checking_connection") : tr("eml_test_connection")) { test() }
                    .disabled(trimmedEmail.isEmpty || password.isEmpty || testing)
                    .accessibilityIdentifier("eml-account-test")
                if !testStatus.isEmpty {
                    Text(testStatus).font(.footnote).foregroundStyle(testOK ? Color.green : Color.orange)
                }
            }
        }
        .navigationTitle(tr("eml_add_mailbox"))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .confirmationAction) {
                Button(tr("eml_add")) { add() }
                    .disabled(!trimmedEmail.contains("@"))
                    .accessibilityIdentifier("eml-account-add")
            }
        }
    }

    private func account(id: String) -> EmlAccount {
        let d = detected
        return EmlAccount(id: id, displayName: trimmedEmail, email: trimmedEmail, provider: d.provider,
                          imapHost: imapHost.isEmpty ? d.imapHost : imapHost, imapPort: d.imapPort,
                          smtpHost: smtpHost.isEmpty ? d.smtpHost : smtpHost, smtpPort: d.smtpPort, username: trimmedEmail)
    }

    private func add() {
        state.addAccount(account(id: "acc-\(trimmedEmail.lowercased())"), password: password)
        state.syncAll()
        done()
    }

    private func test() {
        testing = true
        testOK = false
        testStatus = tr("eml_connecting")
        let acc = account(id: "test")
        let pwd = password
        Task {
            do {
                _ = try await EmlIMAP.syncInbox(account: acc, password: pwd, limit: 1)
                testing = false; testOK = true; testStatus = tr("eml_connected_ok")
            } catch {
                testing = false; testStatus = error.localizedDescription
            }
        }
    }
}

// MARK: - Contacts (shared OFF42 address book)

struct EmlContactList: View {
    @ObservedObject var state: EmlAppState
    @ObservedObject var contacts: EmlContactStore
    @State private var query = ""
    @State private var adding = false

    var body: some View {
        let items = contacts.search(query)
        List(selection: $state.selectedContactId) {
            ForEach(items) { c in
                HStack(spacing: 12) {
                    EmlAvatar(name: c.title, side: 36)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(c.title).font(.body.weight(.semibold)).lineLimit(1)
                        Text(!c.email.isEmpty ? c.email : c.phone).font(.subheadline).foregroundStyle(Theme.sub).lineLimit(1)
                    }
                    Spacer()
                    if c.isRegisteredInCOM42 {
                        Text(verbatim: "COM42").font(.caption2.weight(.semibold)).foregroundStyle(.indigo)
                            .padding(.horizontal, 6).padding(.vertical, 2)
                            .background(Color.indigo.opacity(0.12), in: RoundedRectangle(cornerRadius: Theme.tagRadius, style: .continuous))
                    }
                }
                .tag(c.id)
                .accessibilityIdentifier("eml-contact-\(c.id)")
                .swipeActions {
                    Button(role: .destructive) { contacts.delete(c.id) } label: { Label(tr("eml_delete"), suite: "trash") }
                }
            }
        }
        .listStyle(.plain)
        .overlay {
            if items.isEmpty {
                VStack(spacing: 10) {
                    Text(tr("eml_no_contacts_yet")).font(.headline).foregroundStyle(Theme.sub)
                    Text(tr("eml_contacts_shared_note")).font(.footnote).foregroundStyle(Theme.dim).multilineTextAlignment(.center)
                    HStack(spacing: 8) {
                        Button(tr("eml_add_contact")) { adding = true }
                        Button(tr("eml_import_contacts")) { contacts.importFromSystemContacts() }
                    }
                    .buttonStyle(.bordered)
                    .buttonBorderShape(.roundedRectangle(radius: Theme.buttonRadius))
                }
                .padding(24)
            }
        }
        .searchable(text: $query, prompt: tr("eml_search_contacts"))
        .navigationTitle(tr("eml_contacts"))
        .toolbar {
            ToolbarItemGroup(placement: .topBarTrailing) {
                Button { contacts.importFromSystemContacts() } label: { KitIcon(name: "download", side: 22) }
                    .accessibilityLabel(tr("eml_import_contacts"))
                Button { adding = true } label: { KitIcon(name: "plus", side: 22) }
                    .accessibilityLabel(tr("eml_add_contact"))
                    .accessibilityIdentifier("eml-contact-add")
            }
        }
        .sheet(isPresented: $adding) { EmlNewContactSheet(contacts: contacts) { state.selectedContactId = $0 } }
        .onAppear { contacts.load() }
    }
}

struct EmlNewContactSheet: View {
    @ObservedObject var contacts: EmlContactStore
    let saved: (String) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var email = ""
    @State private var phone = ""
    @State private var company = ""

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField(tr("eml_name"), text: $name).textContentType(.name).accessibilityIdentifier("eml-new-contact-name")
                    TextField(tr("eml_email"), text: $email).textContentType(.emailAddress).keyboardType(.emailAddress)
                        .textInputAutocapitalization(.never).autocorrectionDisabled().accessibilityIdentifier("eml-new-contact-email")
                    TextField(tr("eml_phone"), text: $phone).textContentType(.telephoneNumber).keyboardType(.phonePad)
                    TextField(tr("eml_company"), text: $company).textContentType(.organizationName)
                } footer: { Text(tr("eml_contact_appears_note")) }
            }
            .navigationTitle(tr("eml_new_contact"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(tr("cancel")) { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button(tr("eml_save")) {
                        let c = EmlContact(id: UUID().uuidString, name: name.trimmingCharacters(in: .whitespacesAndNewlines),
                                           email: email.trimmingCharacters(in: .whitespacesAndNewlines),
                                           phone: phone.trimmingCharacters(in: .whitespacesAndNewlines),
                                           company: company.trimmingCharacters(in: .whitespacesAndNewlines),
                                           com42Slug: "", favorite: false, source: "local")
                        contacts.upsert(c)
                        saved(c.id)
                        dismiss()
                    }
                    .disabled(name.trimmingCharacters(in: .whitespaces).isEmpty && email.trimmingCharacters(in: .whitespaces).isEmpty)
                    .accessibilityIdentifier("eml-new-contact-save")
                }
            }
        }
        .presentationDetents([.medium, .large])
    }
}

struct EmlContactDetail: View {
    @ObservedObject var state: EmlAppState
    @ObservedObject var contacts: EmlContactStore
    let contact: EmlContact
    @Environment(\.emlInlineDetail) private var inlineDetail

    var body: some View {
        let c = contact
        let related = state.messages.filter {
            !c.email.isEmpty && ($0.from.localizedCaseInsensitiveContains(c.email) || $0.to.localizedCaseInsensitiveContains(c.email))
        }
        ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                HStack(spacing: 14) {
                    EmlAvatar(name: c.title, side: 56)
                    VStack(alignment: .leading, spacing: 4) {
                        Text(c.title).font(.title2.weight(.bold))
                        if !c.company.isEmpty { Text(c.company).font(.subheadline).foregroundStyle(Theme.sub) }
                    }
                    Spacer()
                }
                EmlPersonActions(state: state, name: c.title, email: c.email, callSlug: c.directCallSlug).frame(maxWidth: 420)
                VStack(alignment: .leading, spacing: 12) {
                    if !c.email.isEmpty { labelled(tr("eml_email"), c.email) }
                    if !c.phone.isEmpty { labelled(tr("eml_phone"), c.phone) }
                    labelled(tr("eml_source"), c.source == "local" ? tr("eml_source_off42") : tr("eml_source_system"))
                }
                .padding(14)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous))
                if !related.isEmpty {
                    Text(tr("eml_messages_n", related.count)).font(.headline).padding(.top, 4)
                    ForEach(related.prefix(8)) { m in
                        Button {
                            state.sidebar = .box(m.mailbox)
                            state.selectedMessageId = m.id
                            state.syncFromStore()
                        } label: {
                            HStack {
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(m.subject).font(.subheadline.weight(.semibold)).lineLimit(1)
                                    Text(m.snippet).font(.footnote).foregroundStyle(Theme.sub).lineLimit(1)
                                }
                                Spacer()
                                Text(EmlDates.short(m.dateISO)).font(.footnote).foregroundStyle(Theme.dim)
                            }
                            .padding(12)
                            .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.buttonRadius, style: .continuous))
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                    }
                }
                Button(tr("eml_delete_contact"), role: .destructive) {
                    contacts.delete(c.id)
                    state.selectedContactId = nil
                }
                .padding(.top, 8)
            }
            .padding(24)
            .frame(maxWidth: 720, alignment: .leading)
            .frame(maxWidth: .infinity)
        }
        .background(Theme.background)
        .emlDetailTitle(inlineDetail)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("eml-contact-detail")
    }

    private func labelled(_ label: String, _ value: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(label).font(.footnote.weight(.medium)).foregroundStyle(Theme.sub)
            Text(value).textSelection(.enabled)
        }
    }
}
