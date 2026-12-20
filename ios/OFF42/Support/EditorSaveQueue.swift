import Foundation
import Observation

/// A delayed save and an explicit close share one writer. Changes during encoding need another pass.
@MainActor
@Observable
final class EditorSaveQueue {
    private var revision = 0
    private var saved = 0
    @ObservationIgnored private var timer: Task<Void, Never>?
    @ObservationIgnored private var writer: Task<Bool, Never>?
    var dirty: Bool { revision != saved }

    func changed(after delay: Duration, save: @escaping @MainActor () async -> Void) {
        revision += 1
        timer?.cancel()
        timer = Task { [weak self] in
            do { try await Task.sleep(for: delay) } catch { return }
            guard !Task.isCancelled else { return }
            self?.timer = nil
            await save()
        }
    }

    func flush(_ write: @escaping @MainActor () async throws -> Void, onError: @escaping @MainActor (Error) -> Void) async -> Bool {
        timer?.cancel()
        timer = nil
        while dirty {
            if writer == nil {
                let target = revision
                writer = Task { @MainActor in
                    defer { self.writer = nil }
                    do {
                        try await write()
                        self.saved = target
                        return true
                    } catch {
                        onError(error)
                        return false
                    }
                }
            }
            guard let pending = writer, await pending.value else { return false }
        }
        return true
    }
}
