import CryptoKit
import ImageIO
import PDFKit
import SwiftUI
import UIKit

/// First-page thumbnails drawn by the engine, as the files print: page 1 of a document, the top left of a workbook's
/// first sheet, slide 1, PDF page 1, or the picture itself. Kept in memory and in Caches (keyed by the file's path,
/// size and modification date, so an edited file is drawn again); at most two are drawn at a time.
actor Thumbnails {
    static let shared = Thumbnails()

    /// Width of a stored thumbnail in pixels (cards are about 170 points wide at 3x).
    static let pixelWidth: CGFloat = 420

    private let memory = NSCache<NSString, UIImage>()
    private var running = 0
    private var waiting: [CheckedContinuation<Void, Never>] = []

    private static var folder: URL? {
        guard let caches = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first else { return nil }
        let url = caches.appendingPathComponent("thumbnails", isDirectory: true)
        try? FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        return url
    }

    /// Bytes the stored thumbnails take (Settings shows it next to "Clear").
    nonisolated static func diskSize() -> Int {
        guard let folder, let files = try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: [.fileSizeKey]) else { return 0 }
        return files.reduce(0) { $0 + ((try? $1.resourceValues(forKeys: [.fileSizeKey]))?.fileSize ?? 0) }
    }

    /// Removes every stored thumbnail (they are drawn again when shown).
    func clear() {
        memory.removeAllObjects()
        if let folder = Self.folder { try? FileManager.default.removeItem(at: folder) }
    }

    /// The cache key of a file in its current state.
    nonisolated static func key(for url: URL) -> String {
        let values = try? url.resourceValues(forKeys: [.contentModificationDateKey, .fileSizeKey])
        let stamp = "\(url.standardizedFileURL.path)|\(values?.fileSize ?? 0)|\(values?.contentModificationDate?.timeIntervalSince1970 ?? 0)"
        return SHA256.hash(data: Data(stamp.utf8)).map { String(format: "%02x", $0) }.joined()
    }

    /// The thumbnail of a file where it lives (security-scoped access is taken here).
    func image(for url: URL) async -> UIImage? {
        if url.pathExtension.lowercased() == "zip" { return nil }
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        let key = Self.key(for: url)
        // A video: a frame drawn by AVFoundation from the file where it is (never read into memory).
        if VideoFormats.isVideo(url) {
            if let cached = memory.object(forKey: key as NSString) { return cached }
            guard let frame = await VideoFormats.thumbnail(url, width: Self.pixelWidth) else { return nil }
            memory.setObject(frame, forKey: key as NSString)
            return frame
        }
        return await image(key: key) { try FileStore.read(url) } ext: { normalizedExtension(name: url.lastPathComponent) }
    }

    /// The thumbnail of bytes that are not a file yet (templates), under a key of the caller's choice.
    func image(key: String, bytes: @escaping @Sendable () throws -> Data, ext: String) async -> UIImage? {
        await image(key: key, bytes: bytes) { ext }
    }

    private func image(key: String, bytes: @escaping @Sendable () throws -> Data, ext: @escaping @Sendable () -> String) async -> UIImage? {
        if let cached = memory.object(forKey: key as NSString) { return cached }
        let disk = Self.folder?.appendingPathComponent(key + ".png")
        if let disk, let data = try? Data(contentsOf: disk), let image = UIImage(data: data) {
            memory.setObject(image, forKey: key as NSString)
            return image
        }
        await acquire()
        defer { release() }
        let drawn = await Task.detached(priority: .utility) { () -> UIImage? in
            guard let data = try? bytes() else { return nil }
            return Self.render(data, ext: ext())
        }.value
        if let drawn {
            memory.setObject(drawn, forKey: key as NSString)
            if let disk, let png = drawn.pngData() { try? png.write(to: disk, options: .atomic) }
        }
        return drawn
    }

    private func acquire() async {
        if running < 2 { running += 1; return }
        await withCheckedContinuation { waiting.append($0) }
    }

    private func release() {
        if waiting.isEmpty { running -= 1 } else { waiting.removeFirst().resume() }
    }

    /// Draws the first page of a file's bytes, or nil when the engine cannot read it.
    nonisolated static func render(_ bytes: Data, ext: String) -> UIImage? {
        let ext = ext.lowercased()
        switch fileKind(name: ext) {
        case .image?:
            return picture(bytes)
        case .pdf?:
            return PDFDocument(data: bytes).flatMap { firstPage($0) }
        case .presentation?:
            return (try? presentationSlidePdf(bytes: bytes, from: ext, index: 0)).flatMap(PDFDocument.init(data:)).flatMap { firstPage($0) }
        case .spreadsheet?:
            let pdf = try? spreadsheetPdf(bytes: bytes, from: ext, options: PdfOutput.spreadsheetOptions(sheet: 0))
            return pdf.flatMap(PDFDocument.init(data:)).flatMap { firstPage($0, topLeft: true) }
        case .document?:
            let from = TextFiles.isMarkup(ext: ext) || ["docx", "doc", "odt", "rtf", "epub"].contains(ext) ? ext : "txt"
            let job = PdfOutput.Job(bytes: bytes, from: from, options: PdfOutput.optionsJSON(title: "", fileName: ""), resources: [:], text: "")
            return (try? PdfOutput.render(job)).flatMap(PDFDocument.init(data:)).flatMap { firstPage($0) }
        case nil:
            return nil
        }
    }

    /// Page 1 at the stored width. `topLeft` (workbooks) draws the page's top left quarter larger, so cells read.
    nonisolated static func firstPage(_ document: PDFDocument, topLeft: Bool = false) -> UIImage? {
        guard let page = document.page(at: 0) else { return nil }
        let box = page.bounds(for: .mediaBox)
        guard box.width > 0, box.height > 0 else { return nil }
        let rotated = page.rotation % 180 != 0
        let size = rotated ? CGSize(width: box.height, height: box.width) : box.size
        let crop = topLeft ? CGRect(x: 0, y: 0, width: size.width * 0.62, height: size.height * 0.5) : CGRect(origin: .zero, size: size)
        let scale = pixelWidth / crop.width
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        format.opaque = true
        return UIGraphicsImageRenderer(size: CGSize(width: crop.width * scale, height: crop.height * scale), format: format).image { context in
            UIColor.white.setFill()
            context.fill(CGRect(origin: .zero, size: context.format.bounds.size))
            let cg = context.cgContext
            cg.scaleBy(x: scale, y: scale)
            cg.translateBy(x: -crop.minX, y: -crop.minY)
            // PDF space is y-up; PDFPage.draw takes care of rotation once flipped.
            cg.translateBy(x: 0, y: size.height)
            cg.scaleBy(x: 1, y: -1)
            page.draw(with: .mediaBox, to: cg)
        }
    }

    nonisolated static func picture(_ bytes: Data) -> UIImage? {
        guard let source = CGImageSourceCreateWithData(bytes as CFData, nil) else { return nil }
        let options: [CFString: Any] = [kCGImageSourceCreateThumbnailFromImageAlways: true,
                                        kCGImageSourceCreateThumbnailWithTransform: true,
                                        kCGImageSourceThumbnailMaxPixelSize: pixelWidth * 1.4]
        return CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary).map { UIImage(cgImage: $0) }
    }
}

/// A file's thumbnail: white page on the card's grey, top aligned; the placeholder page while it is drawn.
struct ThumbnailView: View {
    let section: AppSection
    /// Resolves the file (a recent entry's bookmark, a file in the folder).
    let url: () -> URL?
    let id: String
    var templateKey: String?
    var templateBytes: (@Sendable () throws -> Data)?
    var templateExt = ""
    @State private var image: UIImage?

    var body: some View {
        GeometryReader { proxy in
            ZStack(alignment: .top) {
                Theme.thumbBackground
                if let image {
                    let aspect = image.size.width / max(image.size.height, 1)
                    let pageWidth = min(proxy.size.width - 24, (proxy.size.height - 10) * aspect * 1.6)
                    Image(uiImage: image)
                        .resizable()
                        .aspectRatio(contentMode: .fill)
                        .frame(width: max(pageWidth, 10), alignment: .top)
                        .frame(maxHeight: proxy.size.height - 10, alignment: .top)
                        .clipped()
                        .shadow(color: .black.opacity(0.12), radius: 1.5, y: 0.5)
                        .padding(.top, 10)
                } else {
                    PlaceholderPage(section: section)
                        .frame(width: proxy.size.width * 0.6)
                        .padding(.top, 10)
                }
            }
        }
        .clipped()
        .accessibilityHidden(true)
        .task(id: id) {
            if let templateKey, let templateBytes {
                image = await Thumbnails.shared.image(key: templateKey, bytes: templateBytes, ext: templateExt)
            } else if let target = url() {
                image = await Thumbnails.shared.image(for: target)
            }
        }
    }
}
