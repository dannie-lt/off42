import Foundation

/// Confined to the owning view's queue. Limit both retained raster bytes and
/// metadata. Views retain any frame still needed by an active transition.
public final class RenderCache<Key: Hashable, Value> {
    private struct Entry {
        let value: Value
        let cost: Int
        var used: UInt64
    }
    private let budget: Int
    private let capacity: Int
    private var entries: [Key: Entry] = [:]
    private var total = 0
    private var clock: UInt64 = 0

    public init(mebibytes: Int, capacity: Int) {
        self.budget = mebibytes * 1024 * 1024
        self.capacity = capacity
    }

    public subscript(key: Key) -> Value? {
        clock &+= 1
        entries[key]?.used = clock
        return entries[key]?.value
    }

    public func insert(_ value: Value, for key: Key, cost: Int) {
        remove(key)
        guard cost >= 0, cost <= budget, capacity > 0 else { return }
        while total > budget - cost || entries.count >= capacity {
            guard let oldest = entries.min(by: { $0.value.used < $1.value.used }) else { break }
            remove(oldest.key)
        }
        clock &+= 1
        entries[key] = Entry(value: value, cost: cost, used: clock)
        total += cost
    }

    public func remove(_ key: Key) {
        if let old = entries.removeValue(forKey: key) { total -= old.cost }
    }

    public func removeAll() {
        entries.removeAll()
        total = 0
    }
}
