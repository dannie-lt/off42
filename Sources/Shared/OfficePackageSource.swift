import CryptoKit
import Foundation

/// Source package accompanying a native editor model. The reference is the native writer's
/// projection immediately after import. Comparing against it distinguishes a deleted app-owned
/// part from a foreign attachment which the model has never represented.
public final class OfficePackageSource {
    public let format: String
    private let original: Data
    private let reference: [String: SHA256.Digest]
    private let attachments: [String: Data]
    private let stored: Set<String>
    private let dependencies: Set<String>
    private let records: [String: [XMLElement]]
    private static let types = "[Content_Types].xml"
    private static let manifest = "META-INF/manifest.xml"
    private static let manifestNS = "urn:oasis:names:tc:opendocument:xmlns:manifest:1.0"
    private static let relNS = "http://schemas.openxmlformats.org/package/2006/relationships"

    public convenience init(original: Data, format: String, projection: Data) throws {
        try self.init(original: original, source: ZipArchive(data: original), format: format, projection: ZipArchive(data: projection))
    }

    /// The reader already unpacked the original. Compare native entries directly,
    /// without compressing and then inflating the writer's reference projection.
    package init(original: Data, source: ZipArchive, format: String, projection base: ZipArchive) throws {
        self.original = original
        self.format = format
        reference = Self.digests(base)
        let opc = base[Self.types] != nil
        let registry = opc ? Self.types : Self.manifest
        guard base[registry] != nil else { throw ZipError.corrupt }

        // Writers may rename ordinary media and slides. Their original paths must not be
        // resurrected after the user deletes an object. Use relationship roles from the imported model.
        func relationships(_ zip: ZipArchive) throws -> [String: [XMLElement]] {
            var result = [String: [XMLElement]]()
            for path in zip.order where path.hasSuffix(".rels") {
                result[path] = try Self.children(zip[path]!)
            }
            return result
        }
        let srcRels = opc ? try relationships(source) : [:]
        let baseRels = opc ? try relationships(base) : [:]
        let roles = baseRels.mapValues { nodes in Set(nodes.compactMap { Self.attr($0, "Type") }) }
        let allRoles = roles.values.reduce(into: Set<String>()) { $0.formUnion($1) }
        var owned = Set(base.order)
        // Only follow native relationship roles from native owners. An opaque part may have
        // its own image relationship; that image belongs to the opaque part even if a slide
        // elsewhere in the package also has an image.
        var pending = Array(owned)
        pending.append("")
        while let owner = pending.popLast() {
            let path = Self.relationshipPath(for: owner)
            guard let nodes = srcRels[path] else { continue }
            let projectedRoles = roles[path] ?? allRoles
            for node in nodes where projectedRoles.contains(Self.attr(node, "Type") ?? "") {
                if let target = Self.target(node, at: path), owned.insert(target).inserted { pending.append(target) }
            }
        }
        if !opc {
            // ODF gives images and embedded objects their own paths. Writers can choose a new name.
            for name in ["content.xml", "styles.xml"] {
                guard let data = source[name] else { continue }
                let doc = try XMLDocument(data: data, options: [.nodeLoadExternalEntitiesNever])
                for node in try doc.nodes(forXPath: "//*[local-name()='image']") {
                    guard let el = node as? XMLElement,
                          let href = el.attribute(forLocalName: "href", uri: "http://www.w3.org/1999/xlink")?.stringValue else { continue }
                    let path = href.hasPrefix("./") ? String(href.dropFirst(2)) : href
                    owned.insert(path.removingPercentEncoding ?? path)
                }
            }
        }
        let foreign = source.entries.filter { path, _ in
            !owned.contains(path) && !path.hasSuffix(".rels") && !Self.invalidated(path)
        }
        var parts = foreign
        var requiredTargets = Set<String>()
        var additions = [String: [XMLElement]]()
        for (path, nodes) in srcRels {
            let owner = Self.owner(of: path)
            if foreign[owner] != nil {
                parts[path] = source[path]
                requiredTargets.formUnion(nodes.compactMap { Self.target($0, at: path) })
            } else {
                let kept = nodes.filter { node in Self.target(node, at: path).map { foreign[$0] != nil } ?? false }
                if !kept.isEmpty { additions[path] = kept }
            }
        }
        let extensions = Set(parts.keys.map { ($0 as NSString).pathExtension.lowercased() })
        let sourceRecords = try source[registry].map(Self.children) ?? []
        let registered = sourceRecords.filter { element in
            if opc {
                if let path = Self.attr(element, "PartName") {
                    return parts[String(path.drop(while: { $0 == "/" })).removingPercentEncoding ?? ""] != nil
                }
                return Self.attr(element, "Extension").map { extensions.contains($0.lowercased()) } ?? false
            }
            guard let path = element.attribute(forLocalName: "full-path", uri: Self.manifestNS)?.stringValue else { return false }
            return parts[path] != nil || (path.hasSuffix("/") && parts.keys.contains(where: { $0.hasPrefix(path) }))
        }
        if !registered.isEmpty { additions[registry] = registered }
        attachments = parts
        stored = source.storedUncompressed.intersection(parts.keys)
        records = additions
        dependencies = requiredTargets
    }

    public func saving(_ generated: Data, as destinationFormat: String) throws -> Data {
        guard format == destinationFormat else { return generated }
        return try saving(ZipArchive(data: generated), encode: { generated })
    }

    package func saving(_ generated: ZipArchive, as destinationFormat: String) throws -> Data {
        guard format == destinationFormat else { return generated.data() }
        return try saving(generated, encode: { generated.data() })
    }

    private func saving(_ generated: ZipArchive, encode: () -> Data) throws -> Data {
        if Self.digests(generated) == reference { return original }
        guard !attachments.isEmpty else { return encode() }
        var output = generated
        for (path, data) in attachments {
            if let existing = output[path], existing != data { throw Self.conflict(path) }
            output[path] = data
        }
        if let missing = dependencies.first(where: { output[$0] == nil }) { throw Self.conflict(missing) }
        output.storedUncompressed.formUnion(stored)
        for (path, elements) in records {
            if path.hasSuffix(".rels"), !Self.owner(of: path).isEmpty, output[Self.owner(of: path)] == nil { continue }
            let data = output[path] ?? Data("<Relationships xmlns=\"\(Self.relNS)\"/>".utf8)
            let xml = try XMLDocument(data: data, options: [.nodePreserveAll, .nodeLoadExternalEntitiesNever])
            guard let root = xml.rootElement() else { throw ZipError.corrupt }
            for element in elements {
                let key = Self.key(element)
                let existing = (root.children ?? []).compactMap { $0 as? XMLElement }.first { Self.key($0) == key }
                if let existing {
                    if path == Self.types, Self.attr(existing, "ContentType") != Self.attr(element, "ContentType") {
                        // A Default is package-wide. Keep the destination default and scope the imported type
                        // to the retained parts that relied on the source default.
                        guard let ext = Self.attr(element, "Extension"), let type = Self.attr(element, "ContentType") else { throw Self.conflict(path) }
                        for name in attachments.keys where (name as NSString).pathExtension.caseInsensitiveCompare(ext) == .orderedSame {
                            let partName = "/" + name
                            let hasOverride = (root.children ?? []).compactMap { $0 as? XMLElement }.contains { Self.attr($0, "PartName") == partName }
                            if !hasOverride && !elements.contains(where: { Self.attr($0, "PartName") == partName }) {
                                let override = XMLElement(name: "Override", uri: root.uri)
                                override.addAttribute(XMLNode.attribute(withName: "PartName", stringValue: partName) as! XMLNode)
                                override.addAttribute(XMLNode.attribute(withName: "ContentType", stringValue: type) as! XMLNode)
                                root.addChild(override)
                            }
                        }
                    } else if path.hasSuffix(".rels") && (Self.attr(existing, "Type") != Self.attr(element, "Type") || Self.attr(existing, "Target") != Self.attr(element, "Target")) {
                        // The spreadsheet theme is selected by relationship type, without an r:id in workbook.xml.
                        let workbookTheme = path == "xl/_rels/workbook.xml.rels" &&
                            Self.attr(element, "Type") == "http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme"
                        guard path == "_rels/.rels" || workbookTheme else { throw Self.conflict(path) }
                        let copy = element.copy() as! XMLElement
                        var i = 1
                        let ids = Set((root.children ?? []).compactMap { ($0 as? XMLElement).flatMap { Self.attr($0, "Id") } })
                        while ids.contains("rIdRetained\(i)") { i += 1 }
                        copy.attribute(forName: "Id")?.stringValue = "rIdRetained\(i)"
                        root.addChild(copy)
                    }
                } else {
                    let copy = element.copy() as! XMLElement
                    // ODF attributes can depend on a prefix declared only on the old document root.
                    if path == Self.manifest, let prefix = element.prefix, !prefix.isEmpty {
                        copy.addNamespace(XMLNode.namespace(withName: prefix, stringValue: Self.manifestNS) as! XMLNode)
                    }
                    root.addChild(copy)
                }
            }
            output[path] = xml.xmlData
        }
        return output.data()
    }

    private static func digests(_ zip: ZipArchive) -> [String: SHA256.Digest] {
        var hashes = [String: SHA256.Digest]()
        for (name, data) in zip.entries {
            var value = data
            // Some writers stamp the clock on every serialization of the same model.
            if ["docProps/core.xml", "meta.xml"].contains(name), let text = String(data: data, encoding: .utf8) {
                value = Data(text.replacingOccurrences(of: #"<(dcterms:(?:modified|created)|meta:creation-date|dc:date)\b[^>]*>[^<]*</\1>"#, with: "", options: .regularExpression).utf8)
            }
            hashes[name] = SHA256.hash(data: value)
        }
        return hashes
    }

    private static func invalidated(_ path: String) -> Bool {
        let lower = path.lowercased()
        return lower.hasPrefix("_xmlsignatures/") || lower == "meta-inf/documentsignatures.xml" ||
            lower == "meta-inf/macrosignatures.xml" || lower == "xl/calcchain.xml" ||
            lower.hasPrefix("thumbnails/") || lower.hasPrefix("docprops/thumbnail.")
    }

    private static func children(_ data: Data) throws -> [XMLElement] {
        let doc = try XMLDocument(data: data, options: [.nodeLoadExternalEntitiesNever])
        guard let root = doc.rootElement() else { throw ZipError.corrupt }
        return (root.children ?? []).compactMap { $0 as? XMLElement }
    }
    private static func attr(_ node: XMLElement, _ key: String) -> String? { node.attribute(forName: key)?.stringValue }
    private static func key(_ node: XMLElement) -> String {
        let value = attr(node, "PartName") ?? attr(node, "Extension")?.lowercased() ?? attr(node, "Id") ??
            node.attribute(forLocalName: "full-path", uri: manifestNS)?.stringValue ?? ""
        return (node.localName ?? "") + "|" + value
    }
    private static func relationshipPath(for owner: String) -> String {
        guard !owner.isEmpty else { return "_rels/.rels" }
        let part = owner as NSString
        let name = "_rels/" + part.lastPathComponent + ".rels"
        return (part.deletingLastPathComponent as NSString).appendingPathComponent(name)
    }
    private static func owner(of path: String) -> String {
        guard path != "_rels/.rels" else { return "" }
        let file = path as NSString
        let parent = (file.deletingLastPathComponent as NSString).deletingLastPathComponent
        return (parent as NSString).appendingPathComponent(String(file.lastPathComponent.dropLast(5)))
    }
    private static func target(_ element: XMLElement, at path: String) -> String? {
        guard attr(element, "TargetMode") != "External", let value = attr(element, "Target") else { return nil }
        return String(OOXMLSignature.resolve(value, from: "/" + owner(of: path)).dropFirst())
    }
    private static func conflict(_ path: String) -> NSError {
        NSError(domain: "OFF42.FileFormat", code: 1, userInfo: [NSLocalizedDescriptionKey: "Cannot preserve the original package entry: " + path])
    }
}
