#if !APP_STORE
import Foundation

/// Run by COM42 --selftest. With COM42_UPDATE_TEST=<a published COM42 zip> and COM42_UPDATE_OLD=<a COM42.app> the real
/// signature, the notarization and the replacement are checked too, on copies.
public enum AppUpdateSelfTest {
    public static func checks() -> [(String, Bool)] {
        var out: [(String, Bool)] = []
        let base = "https://github.com/dannie-lt/off42/releases/download/v1/", digest = "sha256:" + String(repeating: "a", count: 64)
        func asset(_ name: String, url: String? = nil, digest d: String? = digest) -> [String: Any] {
            ["name": name, "size": 5, "digest": d as Any? ?? NSNull(), "browser_download_url": url ?? base + name]
        }
        func newest(_ releases: [[String: Any]], current: String = "1.1.2") -> String? {
            let json = try! JSONSerialization.data(withJSONObject: releases)
            return AppUpdate.newest(in: json, app: "COM42", current: current, arch: "arm64")?.version
        }
        func release(_ assets: [[String: Any]], pre: Bool = false, draft: Bool = false) -> [String: Any] { ["draft": draft, "prerelease": pre, "assets": assets] }
        let mixed = [release([asset("COM42-1.2.0-arm64.zip"), asset("COM42-1.10.0-arm64.zip"), asset("NOT42-3.0.0-arm64.zip"), asset("COM42-4.0.0-x86_64.zip")])]
        out.append(("The newest version for this app and processor is chosen", newest(mixed) == "1.10.0" && newest(mixed, current: "1.10.0") == nil && newest(mixed, current: "2.0") == nil))
        out.append(("Previews, drafts, files without a checksum and files from elsewhere are not offered",
                    newest([release([asset("COM42-2.0.0-arm64.zip")], pre: true), release([asset("COM42-2.0.0-arm64.zip")], draft: true),
                            release([asset("COM42-2.0.0-arm64.zip", digest: nil), asset("COM42-2.0.1-arm64.zip", url: "https://example.com/COM42-2.0.1-arm64.zip"),
                                     asset("COM42-2.0.2-arm64.zip", url: "https://github.com/other/off42/releases/download/v1/x.zip"), asset("COM42-9-beta-arm64.zip")])]) == nil
                    && AppUpdate.newest(in: Data("{}".utf8), app: "COM42", current: "1.0", arch: "arm64") == nil))
        let files = FileManager.default, dir = files.temporaryDirectory.appendingPathComponent("off42-update-\(UUID().uuidString)")
        defer { try? files.removeItem(at: dir) }
        func text(_ url: URL) -> String? { try? String(contentsOf: url.appendingPathComponent("v"), encoding: .utf8) }
        func fake(_ path: String, _ v: String) -> URL {
            let url = dir.appendingPathComponent(path); try? files.createDirectory(at: url, withIntermediateDirectories: true)
            try? v.write(to: url.appendingPathComponent("v"), atomically: true, encoding: .utf8); return url
        }
        let old = fake("Apps/T.app", "1"), kept = dir.appendingPathComponent("kept")
        let first = AppUpdate.replace(old, with: fake("a/T.app", "2"), keeping: kept), second = AppUpdate.replace(old, with: fake("b/T.app", "3"), keeping: kept)
        out.append(("The new version takes the place, the previous one is kept", first && second && text(old) == "3" && text(kept.appendingPathComponent("T.app")) == "2"))
        out.append(("Without a new version the old one stays", !AppUpdate.replace(old, with: dir.appendingPathComponent("none/T.app"), keeping: kept) && text(old) == "3"))
        out.append(("An app that is not signed by this publisher is refused", !AppUpdate.isDistributed(old, notarized: true) && !AppUpdate.isDistributed(URL(fileURLWithPath: "/System/Applications/Notes.app"))))
        let env = ProcessInfo.processInfo.environment
        guard let zip = env["COM42_UPDATE_TEST"].map({ URL(fileURLWithPath: $0) }), let installed = env["COM42_UPDATE_OLD"].map({ URL(fileURLWithPath: $0) }), let data = try? Data(contentsOf: zip) else { return out }
        let here = dir.appendingPathComponent("Apps/COM42.app"); try? files.copyItem(at: installed, to: here)
        let version = String(zip.lastPathComponent.split(separator: "-")[1])
        func offer(_ v: String, _ sum: String) -> AppUpdate.Offer { .init(version: v, url: zip, size: data.count, sha256: sum) }
        let sum = AppUpdate.checksum(data)
        out.append(("A changed download is refused", (try? AppUpdate.unpack(zip, offer: offer(version, String(sum.reversed())), replacing: here)) == nil))
        out.append(("Another version than promised is refused", (try? AppUpdate.unpack(zip, offer: offer("99.0.0", sum), replacing: here)) == nil))
        if let new = try? AppUpdate.unpack(zip, offer: offer(version, sum), replacing: here) {
            out.append(("The published app passes: signature, notarization, replacement", AppUpdate.replace(here, with: new, keeping: kept) && AppUpdate.isDistributed(here, notarized: true)))
            // One changed byte in a resource.
            let icon = here.appendingPathComponent("Contents/Resources/AppIcon.icns")
            if let h = try? FileHandle(forWritingTo: icon) { _ = try? h.seek(toOffset: 100); h.write(Data([1, 2, 3])); try? h.close() }
            out.append(("A tampered app is refused", !AppUpdate.isDistributed(here, notarized: true)))
        } else { out.append(("The published app passes: signature, notarization, replacement", false)) }
        return out
    }
}
#endif
