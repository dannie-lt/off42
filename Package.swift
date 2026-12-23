// swift-tools-version:5.9
import PackageDescription
import Foundation

// App extensions start in NSExtensionMain instead of main.
let extensionEntry = ["-Xlinker", "-e", "-Xlinker", "_NSExtensionMain"]

// Distribution builds use scripts/build-mac.sh to link the shared Rust image codec.
let imageLibrary = Context.environment["OFF42_MAC_IMAGE_LIBRARY"]

// DOC42 edits Markdown and HTML through the shared Rust document core (scripts/build-mac.sh builds it). Without the
// library DOC42 still builds, and converts Markdown/HTML on opening instead of editing their source.
let markupLibrary = Context.environment["OFF42_MAC_MARKUP_LIBRARY"]

// LBL42 draws, checks and prints labels entirely through the shared Rust label core (scripts/build-mac.sh builds it).
// Without the library the LBL42 target is left out of the package.
let labelLibrary = Context.environment["OFF42_MAC_LABEL_LIBRARY"]
let labelProducts: [Product] = labelLibrary == nil ? [] : [.executable(name: "LBL42", targets: ["LBL42"])]
let labelTargets: [Target] = labelLibrary.map { [
    .systemLibrary(name: "COff42Label", path: "Sources/COff42Label"),
    .executableTarget(name: "LBL42", dependencies: ["Shared", "COff42Label"], path: "Sources/LBL42",
                      linkerSettings: [.unsafeFlags([$0])]),
] } ?? []

// Suite42: PDF42, DOC42, XLS42, IMG42, PPT42, SCN42, LBL42, EML42, CAL42, NOT42, COM42. Every app uses the Shared module
// (menus, toolbar, look, localization, interface icons).
let package = Package(
    name: "Suite42",
    platforms: [.macOS(.v14)],
    products: [
        .library(name: "Shared", targets: ["Shared"]),
        .executable(name: "PDF42", targets: ["PDF42"]),
        .executable(name: "XLS42", targets: ["XLS42"]),
        .executable(name: "DOC42", targets: ["DOC42"]),
        .executable(name: "IMG42", targets: ["IMG42"]),
        .executable(name: "PPT42", targets: ["PPT42"]),
        .executable(name: "SCN42", targets: ["SCN42"]),
        .executable(name: "EML42", targets: ["EML42"]),
        .executable(name: "CAL42", targets: ["CAL42"]),
        .executable(name: "NOT42", targets: ["NOT42"]),
        .executable(name: "COM42", targets: ["COM42"]),
        // PKCS#11 smart-card helper: runs the card's middleware module out of process (x86_64 under Rosetta if needed).
        .executable(name: "P11Bridge42", targets: ["P11Bridge42"]),
        // Quick Look extension binaries, packaged as .appex bundles by build.sh.
        .executable(name: "QLPreview42", targets: ["QLPreview42"]),
        .executable(name: "QLThumbnail42", targets: ["QLThumbnail42"]),
    ] + labelProducts,
    targets: [
        .target(name: "Shared", path: "Sources/Shared", resources: [.copy("Resources/Translations"), .copy("Resources/Technical"), .copy("Resources/Labels")]),
        // Works with the Command Line Tools alone, without the XCTest framework in full Xcode.
        .executableTarget(name: "localization42audit", dependencies: ["Shared"], path: "Tests/SharedTests"),
        .executableTarget(name: "production42audit", dependencies: ["Shared"], path: "Tests/ProductionTests"),
        .executableTarget(name: "PDF42", dependencies: ["Shared"], path: "Sources/PDF42"),
        .executableTarget(name: "XLS42", dependencies: ["Shared"], path: "Sources/XLS42"),
        .systemLibrary(name: "COff42Markup", path: "Sources/COff42Markup"),
        .executableTarget(name: "DOC42", dependencies: markupLibrary == nil ? ["Shared"] : ["Shared", "COff42Markup"], path: "Sources/DOC42",
                          swiftSettings: markupLibrary == nil ? [] : [.define("OFF42_MAC_MARKUP_CORE")],
                          linkerSettings: markupLibrary.map { [.unsafeFlags([$0])] } ?? []),
        .systemLibrary(name: "COff42Image", path: "Sources/COff42Image"),
        .executableTarget(name: "IMG42", dependencies: imageLibrary == nil ? ["Shared"] : ["Shared", "COff42Image"],
                          path: "Sources/IMG42", swiftSettings: imageLibrary == nil ? [] : [.define("OFF42_MAC_IMAGE_CORE")],
                          linkerSettings: imageLibrary.map { [.unsafeFlags([$0])] } ?? []),
        .executableTarget(name: "PPT42", dependencies: ["Shared"], path: "Sources/PPT42"),
        .executableTarget(name: "SCN42", dependencies: ["Shared"], path: "Sources/SCN42"),
        // Mail, calendar, notes and calls share the OFF42 account and contacts (package-level API).
        .target(name: "SharedContacts", dependencies: ["Shared"], path: "Sources/SharedContacts"),
        .executableTarget(name: "EML42", dependencies: ["Shared", "SharedContacts"], path: "Sources/EML42"),
        .executableTarget(name: "CAL42", dependencies: ["Shared", "SharedContacts"], path: "Sources/CAL42"),
        .executableTarget(name: "NOT42", dependencies: ["Shared", "SharedContacts"], path: "Sources/NOT42"),
        // Speech recognition for calls: transcribe.cpp (MIT). build.sh puts the framework into COM42.app.
        .binaryTarget(name: "CTranscribe", url: "https://github.com/handy-computer/transcribe.cpp/releases/download/v0.6.0/TranscribeCpp.xcframework.zip",
                      checksum: "f28118bb9223a5165319fff039af5ba0c8d645b55840ea9644c7d9ca88363ccd"),
        .executableTarget(name: "COM42", dependencies: ["Shared", "SharedContacts", "CTranscribe"], path: "Sources/COM42",
                          linkerSettings: [.unsafeFlags(["-Xlinker", "-rpath", "-Xlinker", "@executable_path/../Frameworks"])]),
        .executableTarget(name: "P11Bridge42", path: "Sources/P11Bridge42"),
        // Quick Look for formats macOS shows as plain text or not at all: Markdown, OpenDocument spreadsheets, TSV.
        .target(name: "Previews42", dependencies: ["Shared"], path: "Sources/Previews42"),
        .executableTarget(name: "QLPreview42", dependencies: ["Previews42"], path: "Sources/QLPreview42",
                          linkerSettings: [.linkedFramework("QuickLookUI"), .unsafeFlags(extensionEntry)]),
        .executableTarget(name: "QLThumbnail42", dependencies: ["Previews42"], path: "Sources/QLThumbnail42",
                          linkerSettings: [.linkedFramework("QuickLookThumbnailing"), .unsafeFlags(extensionEntry)]),
        // Development tool: renders previews/thumbnails to files without Quick Look.
        .executableTarget(name: "ql42render", dependencies: ["Previews42"], path: "Sources/ql42render"),
    ] + labelTargets
)
