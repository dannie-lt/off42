//! Clock and identifier source of a store. Tests and the browser inject [`ManualEnvironment`]; desktop and
//! mobile use [`SystemEnvironment`] (not on wasm32, where `SystemTime` is unavailable).

/// Where a store gets the time and new identifiers (walls and groups) from.
pub trait Environment: Send {
    /// Milliseconds since 1970-01-01 UTC.
    fn now_ms(&mut self) -> i64;
    /// A new unique identifier in UUID text form (upper case, as Swift's `UUID().uuidString`).
    fn new_id(&mut self) -> String;
}

/// SplitMix64: a small, well-distributed generator for identifiers (not for cryptography).
fn splitmix(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Formats 128 bits as a version-4 UUID string.
fn uuid_text(hi: u64, lo: u64) -> String {
    let hi = (hi & 0xFFFF_FFFF_FFFF_0FFF) | 0x0000_0000_0000_4000;
    let lo = (lo & 0x3FFF_FFFF_FFFF_FFFF) | 0x8000_0000_0000_0000;
    format!(
        "{:08X}-{:04X}-{:04X}-{:04X}-{:012X}",
        hi >> 32,
        (hi >> 16) & 0xFFFF,
        hi & 0xFFFF,
        lo >> 48,
        lo & 0xFFFF_FFFF_FFFF
    )
}

/// A clock the caller sets and identifiers from a seed: deterministic, works everywhere (wasm included).
#[derive(Debug, Clone)]
pub struct ManualEnvironment {
    /// The time returned by `now_ms` until changed.
    pub now_ms: i64,
    state: u64,
}

impl ManualEnvironment {
    /// A clock standing at `now_ms`; identifiers follow from `seed`.
    pub fn new(now_ms: i64, seed: u64) -> Self {
        ManualEnvironment { now_ms, state: seed }
    }
}

impl Environment for ManualEnvironment {
    fn now_ms(&mut self) -> i64 {
        self.now_ms
    }
    fn new_id(&mut self) -> String {
        let hi = splitmix(&mut self.state);
        let lo = splitmix(&mut self.state);
        uuid_text(hi, lo)
    }
}

/// The system clock and identifiers seeded from it and the process.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone)]
pub struct SystemEnvironment {
    state: u64,
}

#[cfg(not(target_arch = "wasm32"))]
impl Default for SystemEnvironment {
    fn default() -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        let local = 0u8;
        let addr = &local as *const u8 as u64;
        SystemEnvironment { state: nanos ^ (u64::from(std::process::id()) << 32) ^ addr.rotate_left(17) }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Environment for SystemEnvironment {
    fn now_ms(&mut self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0)
    }
    fn new_id(&mut self) -> String {
        let t = self.now_ms() as u64;
        self.state ^= t.rotate_left(29);
        let hi = splitmix(&mut self.state);
        let lo = splitmix(&mut self.state);
        uuid_text(hi, lo)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_ids_are_uuid_shaped_and_unique() {
        let mut e = ManualEnvironment::new(5, 1);
        let a = e.new_id();
        let b = e.new_id();
        assert_ne!(a, b);
        assert_eq!(a.len(), 36);
        assert_eq!(&a[14..15], "4");
        assert_eq!(e.now_ms(), 5);
        let mut again = ManualEnvironment::new(5, 1);
        assert_eq!(again.new_id(), a);
    }
}
