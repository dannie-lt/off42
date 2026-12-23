// Updates for the apps distributed outside the App Store. The App Store edition is updated by the App Store.
#if !APP_STORE
import AppKit
import CryptoKit
import Security

/// Looks at the OFF42 releases on GitHub, downloads a newer version of this app, checks it and puts it in place when the
/// app quits. A running app is never replaced or closed by itself. One switch for all OFF42 apps.
public final class AppUpdate: NSObject, NSMenuItemValidation {
    public static let shared = AppUpdate()

    static let feed = URL(string: "https://api.github.com/repos/dannie-lt/off42/releases?per_page=30")!
    static let page = URL(string: "https://github.com/dannie-lt/off42/releases/latest")!
    static let team = "NZQKW7ST2F"

    /// A call, for example: nothing is downloaded now and the app does not restart.
    public var isBusy: () -> Bool = { false }

    struct Offer: Equatable { let version: String, url: URL, size: Int, sha256: String }
    enum State: Equatable { case idle, checking, downloading(String), ready(String), failed }
    enum Failure: Error { case network, damaged, untrusted, folder }
    private(set) var state = State.idle
    private var staged: URL?
    private var relaunch = false
    private var timer: Timer?

    private static let defaults = UserDefaults(suiteName: "com.sfzorin.suite42") ?? .standard
    static var automatic: Bool {
        get { defaults.object(forKey: "autoUpdate") as? Bool ?? true }
        set { defaults.set(newValue, forKey: "autoUpdate") }
    }

    private let bundle = Bundle.main
    private var current: String { bundle.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0" }
    private var app: String { bundle.bundleURL.deletingPathExtension().lastPathComponent }

    // MARK: Menu

    /// Two items for the application menu. Development builds are not signed for distribution and get none.
    public func menuItems() -> [NSMenuItem] {
        guard Self.isDistributed(bundle.bundleURL) else { return [] }
        start()
        let check = NSMenuItem(title: L("Check for Updates…"), action: #selector(checkNow(_:)), keyEquivalent: "")
        let auto = NSMenuItem(title: L("Update Automatically"), action: #selector(toggle(_:)), keyEquivalent: "")
        for item in [check, auto] { item.target = self }
        return [check, auto]
    }

    /// After "About" in a menu built by hand.
    public func add(to menu: NSMenu) { for item in menuItems() { menu.addItem(item) } }

    public func validateMenuItem(_ item: NSMenuItem) -> Bool {
        if item.action == #selector(toggle(_:)) { item.state = Self.automatic ? .on : .off; return true }
        switch state {
        case .checking: item.title = L("Checking for Updates…"); return false
        case .downloading(let v): item.title = L("Downloading Version %@…", v); return false
        case .ready(let v): item.title = L("Restart and Update to %@", v); return true
        case .idle, .failed: item.title = L("Check for Updates…"); return true
        }
    }

    @objc private func toggle(_ sender: Any?) {
        Self.automatic.toggle()
        if Self.automatic { check(asked: false) }
    }

    @objc private func checkNow(_ sender: Any?) {
        if case .ready = state { return restart() }
        check(asked: true)
    }

    // MARK: Schedule

    private func start() {
        guard timer == nil else { return }
        let timer = Timer(timeInterval: 6 * 3600, repeats: true) { [weak self] _ in self?.check(asked: false) }
        timer.tolerance = 1800
        RunLoop.main.add(timer, forMode: .common)
        self.timer = timer
        DispatchQueue.main.asyncAfter(deadline: .now() + 30) { [weak self] in self?.check(asked: false) }
        NotificationCenter.default.addObserver(self, selector: #selector(quitting), name: NSApplication.willTerminateNotification, object: nil)
    }

    private func check(asked: Bool) {
        guard state == .idle || state == .failed, asked || (Self.automatic && !isBusy()) else { return }
        state = .checking
        Task { @MainActor in
            do {
                guard let offer = Self.newest(in: try await Self.load(Self.feed), app: app, current: current, arch: Self.arch) else {
                    state = .idle
                    if asked { tell(L("%@ is up to date", app), L("Version %@ is the newest one.", current)) }
                    return
                }
                guard FileManager.default.isWritableFile(atPath: bundle.bundleURL.deletingLastPathComponent().path), !bundle.bundlePath.contains("/AppTranslocation/") else { throw Failure.folder }
                state = .downloading(offer.version)
                staged = try await Self.fetch(offer, replacing: bundle.bundleURL)
                state = .ready(offer.version)
                if asked { offerRestart(offer.version) }
            } catch {
                state = .failed
                guard asked else { return }
                switch error {
                case Failure.untrusted, Failure.damaged: tell(L("The update was not installed"), L("The downloaded file did not pass the check. Your current version stays in place."))
                case Failure.folder: openPage(L("Move %@ to the Applications folder to update it from here, or download the new version yourself.", app))
                default: tell(L("Could not check for updates"), L("Check the internet connection and try again."))
                }
            }
        }
    }

    // MARK: Finding and checking

    static var arch: String {
        #if arch(arm64)
        "arm64"
        #else
        "x86_64"
        #endif
    }

    /// Releases for other systems and previews are passed over; apps of one release may have different versions.
    static func newest(in json: Data, app: String, current: String, arch: String) -> Offer? {
        struct Release: Decodable {
            struct Asset: Decodable { let name: String, size: Int, digest: String?, browser_download_url: URL }
            let draft: Bool, prerelease: Bool, assets: [Asset]
        }
        guard let releases = try? JSONDecoder().decode([Release].self, from: json) else { return nil }
        var best: Offer?
        for asset in releases.filter({ !$0.draft && !$0.prerelease }).flatMap(\.assets) {
            guard asset.name.hasPrefix(app + "-"), asset.name.hasSuffix("-\(arch).zip"), let digest = asset.digest, digest.hasPrefix("sha256:"),
                  asset.browser_download_url.scheme == "https", asset.browser_download_url.host == "github.com",
                  asset.browser_download_url.path.hasPrefix("/dannie-lt/off42/releases/download/") else { continue }
            let version = String(asset.name.dropFirst(app.count + 1).dropLast(arch.count + 5))
            guard version.range(of: #"^\d+(\.\d+){1,3}$"#, options: .regularExpression) != nil, isNewer(version, than: best?.version ?? current) else { continue }
            best = Offer(version: version, url: asset.browser_download_url, size: asset.size, sha256: String(digest.dropFirst(7)))
        }
        return best
    }

    static func isNewer(_ a: String, than b: String) -> Bool { a.compare(b, options: .numeric) == .orderedDescending }

    private static func load(_ url: URL) async throws -> Data {
        var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 30)
        request.setValue("application/vnd.github+json", forHTTPHeaderField: "Accept")
        // GitHub needs a name; the usual one would tell the version of the system.
        request.setValue("OFF42", forHTTPHeaderField: "User-Agent")
        let (data, response) = try await URLSession(configuration: .ephemeral).data(for: request)
        guard (response as? HTTPURLResponse)?.statusCode == 200 else { throw Failure.network }
        return data
    }

    private static func fetch(_ offer: Offer, replacing old: URL) async throws -> URL {
        var request = URLRequest(url: offer.url); request.setValue("OFF42", forHTTPHeaderField: "User-Agent")
        let (file, response) = try await URLSession(configuration: .ephemeral).download(for: request)
        defer { try? FileManager.default.removeItem(at: file) }
        guard (response as? HTTPURLResponse)?.statusCode == 200 else { throw Failure.network }
        return try await Task.detached(priority: .utility) { try unpack(file, offer: offer, replacing: old) }.value
    }

    static func checksum(_ data: Data) -> String { SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined() }

    /// Returns the checked app, on the same disk as the old one.
    static func unpack(_ file: URL, offer: Offer, replacing old: URL) throws -> URL {
        let data = try Data(contentsOf: file, options: .mappedIfSafe)
        guard data.count == offer.size, checksum(data) == offer.sha256 else { throw Failure.damaged }
        let folder = try FileManager.default.url(for: .itemReplacementDirectory, in: .userDomainMask, appropriateFor: old, create: true)
        do {
            let ditto = Process()
            ditto.executableURL = URL(fileURLWithPath: "/usr/bin/ditto"); ditto.arguments = ["-x", "-k", file.path, folder.path]
            try ditto.run(); ditto.waitUntilExit()
            let new = folder.appendingPathComponent(old.lastPathComponent)
            guard ditto.terminationStatus == 0, let info = NSDictionary(contentsOf: new.appendingPathComponent("Contents/Info.plist")),
                  info["CFBundleShortVersionString"] as? String == offer.version,
                  let id = info["CFBundleIdentifier"] as? String, id == Bundle(url: old)?.bundleIdentifier else { throw Failure.damaged }
            if let need = info["LSMinimumSystemVersion"] as? String {
                let os = ProcessInfo.processInfo.operatingSystemVersion
                guard !isNewer(need, than: "\(os.majorVersion).\(os.minorVersion).\(os.patchVersion)") else { throw Failure.untrusted }
            }
            guard isDistributed(new, identifier: id, notarized: true) else { throw Failure.untrusted }
            return new
        } catch { try? FileManager.default.removeItem(at: folder); throw error }
    }

    /// Signed by this publisher's Developer ID, whole, and (for a new version) notarized by Apple.
    static func isDistributed(_ url: URL, identifier: String? = nil, notarized: Bool = false) -> Bool {
        var code: SecStaticCode?, rule: SecRequirement?
        var text = "anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] exists and certificate leaf[field.1.2.840.113635.100.6.1.13] exists and certificate leaf[subject.OU] = \"\(team)\""
        if let identifier { text += " and identifier \"\(identifier)\"" }
        if notarized { text += " and notarized" }
        guard SecStaticCodeCreateWithPath(url as CFURL, [], &code) == errSecSuccess, let code,
              SecRequirementCreateWithString(text as CFString, [], &rule) == errSecSuccess else { return false }
        // The running app is only asked who signed it: checking every file would slow the start.
        let flags = notarized ? kSecCSCheckAllArchitectures | kSecCSCheckNestedCode | kSecCSStrictValidate : kSecCSDoNotValidateResources
        return SecStaticCodeCheckValidity(code, SecCSFlags(rawValue: flags), rule) == errSecSuccess
    }

    // MARK: Putting in place

    private func restart() {
        guard !isBusy() else { return tell(L("Finish the call first"), L("The update will be installed when you quit %@.", app)) }
        relaunch = true
        NSApp.terminate(nil)
        // Still here: the user kept a document open.
        relaunch = false
    }

    @objc private func quitting() {
        guard let staged else { return }
        self.staged = nil
        let kept = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0].appendingPathComponent("OFF42/Previous Versions", isDirectory: true)
        let placed = Self.replace(bundle.bundleURL, with: staged, keeping: kept)
        if !placed { NSLog("OFF42: the update could not be put in place") }
        guard relaunch else { return }
        let again = Process()
        again.executableURL = URL(fileURLWithPath: "/bin/sh")
        again.arguments = ["-c", "n=0; while kill -0 \"$1\" 2>/dev/null && [ $n -lt 150 ]; do sleep 0.2; n=$((n+1)); done; exec /usr/bin/open \"$2\"", "sh", String(getpid()), bundle.bundlePath]
        try? again.run()
    }

    /// The old version is kept until the next update. If the new one cannot be moved in, the old one comes back.
    static func replace(_ old: URL, with new: URL, keeping folder: URL) -> Bool {
        let files = FileManager.default, aside = new.deletingLastPathComponent().appendingPathComponent("old-" + old.lastPathComponent)
        do {
            try files.moveItem(at: old, to: aside)
            do { try files.moveItem(at: new, to: old) } catch { try? files.moveItem(at: aside, to: old); return false }
        } catch { return false }
        let kept = folder.appendingPathComponent(old.lastPathComponent)
        try? files.createDirectory(at: folder, withIntermediateDirectories: true)
        try? files.removeItem(at: kept)
        if (try? files.moveItem(at: aside, to: kept)) != nil { try? files.removeItem(at: new.deletingLastPathComponent()) }
        return true
    }

    // MARK: Messages

    private func tell(_ title: String, _ text: String) {
        let alert = NSAlert(); alert.messageText = title; alert.informativeText = text; alert.addButton(withTitle: L("OK")); alert.runModal()
    }

    private func offerRestart(_ version: String) {
        let alert = NSAlert()
        alert.messageText = L("%@ %@ is ready", app, version)
        alert.informativeText = L("It will be installed when you quit the app. You can also restart now.")
        alert.addButton(withTitle: L("Restart Now")); alert.addButton(withTitle: L("Later"))
        if alert.runModal() == .alertFirstButtonReturn { restart() }
    }

    private func openPage(_ text: String) {
        let alert = NSAlert(); alert.messageText = L("A new version is available"); alert.informativeText = text
        alert.addButton(withTitle: L("Open Download Page")); alert.addButton(withTitle: L("Cancel"))
        if alert.runModal() == .alertFirstButtonReturn { NSWorkspace.shared.open(Self.page) }
    }
}
#endif
