//! Portable media utilities shared across all IMG42 frontends (macOS, Windows, Linux, iOS, Android, Web):
//! subtitle parsing (SRT, WebVTT, ASS/SSA with UTF-8 / UTF-16 / Windows-1251 decoding), timing shift,
//! subtitle search, and the non-destructive `VideoEditPlan` model (Trim, Split/Cut, Crop, Rotate/Flip,
//! Merge, Audio/Mute, Speed, Color adjustments, Export presets).

use serde_json::{json, Value};

pub const MAX_SUBTITLE_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubtitleCue {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubtitleTrack {
    pub format: String,
    pub cues: Vec<SubtitleCue>,
}

impl SubtitleTrack {
    /// Returns the subtitle text active at `time_ms` after applying `offset_ms` (positive delays subtitles).
    pub fn active_text(&self, time_ms: i64, offset_ms: i64) -> Option<String> {
        let query = time_ms.saturating_sub(offset_ms);
        if query < 0 {
            return None;
        }
        let q = query as u64;
        let active: Vec<&str> = self
            .cues
            .iter()
            .filter(|c| q >= c.start_ms && q <= c.end_ms)
            .map(|c| c.text.as_str())
            .collect();
        if active.is_empty() {
            None
        } else {
            Some(active.join("\n"))
        }
    }

    /// Case-insensitive Unicode search across all cues.
    pub fn search(&self, query: &str) -> Vec<&SubtitleCue> {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return self.cues.iter().collect();
        }
        self.cues
            .iter()
            .filter(|c| c.text.to_lowercase().contains(&needle))
            .collect()
    }

    pub fn to_json(&self) -> String {
        let cues: Vec<Value> = self
            .cues
            .iter()
            .map(|c| {
                json!({
                    "startMs": c.start_ms,
                    "endMs": c.end_ms,
                    "text": c.text,
                })
            })
            .collect();
        json!({
            "format": self.format,
            "cues": cues,
        })
        .to_string()
    }
}

/// Decodes subtitle bytes from UTF-8 (with optional BOM), UTF-16 LE/BE, or Windows-1251 fallback.
fn decode_subtitle_text(bytes: &[u8]) -> Result<String, String> {
    if bytes.len() > MAX_SUBTITLE_BYTES {
        return Err("Subtitle file is too large".into());
    }
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        if let Ok(s) = std::str::from_utf8(rest) {
            return Ok(s.to_owned());
        }
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let units: Vec<u16> = rest
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return Ok(String::from_utf16_lossy(&units));
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let units: Vec<u16> = rest
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return Ok(String::from_utf16_lossy(&units));
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return Ok(s.to_owned());
    }
    Ok(decode_windows_1251(bytes))
}

fn decode_windows_1251(bytes: &[u8]) -> String {
    const HIGH: [char; 128] = [
        '\u{0402}', '\u{0403}', '\u{201A}', '\u{0453}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
        '\u{20AC}', '\u{2030}', '\u{0409}', '\u{2039}', '\u{040A}', '\u{040C}', '\u{040B}', '\u{040F}',
        '\u{0452}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
        '\u{FFFD}', '\u{2122}', '\u{0459}', '\u{203A}', '\u{045A}', '\u{045C}', '\u{045B}', '\u{045F}',
        '\u{00A0}', '\u{040E}', '\u{045E}', '\u{0408}', '\u{00A4}', '\u{0490}', '\u{00A6}', '\u{00A7}',
        '\u{0401}', '\u{00A9}', '\u{0404}', '\u{00AB}', '\u{00AC}', '\u{00AD}', '\u{00AE}', '\u{0407}',
        '\u{00B0}', '\u{00B1}', '\u{0406}', '\u{0456}', '\u{0491}', '\u{00B5}', '\u{00B6}', '\u{00B7}',
        '\u{0451}', '\u{2116}', '\u{0454}', '\u{00BB}', '\u{0458}', '\u{0405}', '\u{0455}', '\u{0457}',
        'А', 'Б', 'В', 'Г', 'Д', 'Е', 'Ж', 'З', 'И', 'Й', 'К', 'Л', 'М', 'Н', 'О', 'П',
        'Р', 'С', 'Т', 'У', 'Ф', 'Х', 'Ц', 'Ч', 'Ш', 'Щ', 'Ъ', 'Ы', 'Ь', 'Э', 'Ю', 'Я',
        'а', 'б', 'в', 'г', 'д', 'е', 'ж', 'з', 'и', 'й', 'к', 'л', 'м', 'н', 'о', 'п',
        'р', 'с', 'т', 'у', 'ф', 'х', 'ц', 'ч', 'ш', 'щ', 'ъ', 'ы', 'ь', 'э', 'ю', 'я',
    ];
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        if b < 0x80 {
            out.push(b as char);
        } else {
            out.push(HIGH[(b - 0x80) as usize]);
        }
    }
    out
}

/// Parses SRT, WebVTT, or ASS/SSA subtitle bytes into a normalized `SubtitleTrack`.
pub fn parse_subtitles(bytes: &[u8]) -> Result<SubtitleTrack, String> {
    let raw = decode_subtitle_text(bytes)?;
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let trimmed = normalized.trim_start();
    if trimmed.starts_with("WEBVTT") {
        let cues = parse_srt_or_vtt(&normalized, true);
        return Ok(SubtitleTrack { format: "vtt".into(), cues });
    }
    if normalized.contains("[Events]") && normalized.contains("Dialogue:") {
        let cues = parse_ass(&normalized);
        return Ok(SubtitleTrack { format: "ass".into(), cues });
    }
    let cues = parse_srt_or_vtt(&normalized, false);
    if cues.is_empty() {
        return Err("No valid subtitle cues found".into());
    }
    Ok(SubtitleTrack { format: "srt".into(), cues })
}

fn parse_timestamp(s: &str) -> Option<u64> {
    let token = s.split_whitespace().next()?.trim();
    let (main, frac_str) = token
        .split_once(',')
        .or_else(|| token.split_once('.'))
        .unwrap_or((token, "0"));
    let parts: Vec<&str> = main.split(':').collect();
    let (h, m, sec): (u64, u64, u64) = match parts.as_slice() {
        [h, m, s] => (h.parse().ok()?, m.parse().ok()?, s.parse().ok()?),
        [m, s] => (0, m.parse().ok()?, s.parse().ok()?),
        _ => return None,
    };
    let frac_digits: String = frac_str.chars().take_while(|c| c.is_ascii_digit()).collect();
    let ms: u64 = match frac_digits.len() {
        0 => 0,
        1 => frac_digits.parse::<u64>().ok()? * 100,
        2 => frac_digits.parse::<u64>().ok()? * 10,
        _ => frac_digits[..3].parse::<u64>().ok()?,
    };
    h.checked_mul(3_600_000)?
        .checked_add(m.checked_mul(60_000)?)?
        .checked_add(sec.checked_mul(1_000)?)?
        .checked_add(ms)
}

fn strip_markup(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_angle = false;
    let mut in_brace = false;
    for ch in text.chars() {
        match ch {
            '<' => in_angle = true,
            '>' if in_angle => in_angle = false,
            '{' => in_brace = true,
            '}' if in_brace => in_brace = false,
            _ if !in_angle && !in_brace => out.push(ch),
            _ => {}
        }
    }
    out.trim().to_owned()
}

fn parse_srt_or_vtt(input: &str, is_vtt: bool) -> Vec<SubtitleCue> {
    let mut cues = Vec::new();
    for block in input.split("\n\n") {
        let lines: Vec<&str> = block.lines().map(str::trim_end).collect();
        let Some(arrow_idx) = lines.iter().position(|l| l.contains("-->")) else {
            continue;
        };
        if is_vtt && lines.first().is_some_and(|l| l.starts_with("NOTE") || l.starts_with("STYLE")) {
            continue;
        }
        let timing = lines[arrow_idx];
        let Some((lhs, rhs)) = timing.split_once("-->") else {
            continue;
        };
        let (Some(start_ms), Some(end_ms)) = (parse_timestamp(lhs.trim()), parse_timestamp(rhs.trim())) else {
            continue;
        };
        if end_ms < start_ms {
            continue;
        }
        let body = lines[arrow_idx + 1..]
            .iter()
            .map(|l| strip_markup(l))
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        if !body.is_empty() {
            cues.push(SubtitleCue { start_ms, end_ms, text: body });
        }
    }
    cues.sort_by_key(|c| (c.start_ms, c.end_ms));
    cues
}

fn parse_ass(input: &str) -> Vec<SubtitleCue> {
    let mut cues = Vec::new();
    let mut in_events = false;
    for line in input.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            in_events = t.eq_ignore_ascii_case("[Events]");
            continue;
        }
        if !in_events {
            continue;
        }
        let Some(rest) = t.strip_prefix("Dialogue:") else {
            continue;
        };
        // Standard ASS Dialogue has 9 comma-separated fields before Text (10th field may contain commas).
        let mut fields = rest.splitn(10, ',');
        let _layer = fields.next();
        let Some(start) = fields.next().and_then(|s| parse_timestamp(s.trim())) else { continue };
        let Some(end) = fields.next().and_then(|s| parse_timestamp(s.trim())) else { continue };
        for _ in 0..6 {
            let _ = fields.next();
        }
        let Some(text_raw) = fields.next() else { continue };
        if end < start {
            continue;
        }
        let cleaned = strip_markup(&text_raw.replace("\\N", "\n").replace("\\n", "\n").replace("\\h", " "));
        if !cleaned.is_empty() {
            cues.push(SubtitleCue { start_ms: start, end_ms: end, text: cleaned });
        }
    }
    cues.sort_by_key(|c| (c.start_ms, c.end_ms));
    cues
}

/// Non-destructive home-video edit plan shared across all IMG42 frontends.
#[derive(Debug, Clone, PartialEq)]
pub struct VideoEditPlan {
    pub trim_start_ms: u64,
    pub trim_end_ms: Option<u64>,
    pub cut_ranges: Vec<(u64, u64)>,
    /// Normalized `[x, y, width, height]` in `0.0..=1.0`.
    pub crop: Option<[f64; 4]>,
    pub rotation_deg: i32,
    pub flip_h: bool,
    pub flip_v: bool,
    pub mute: bool,
    pub volume: f64,
    pub speed: f64,
    pub brightness: f64,
    pub contrast: f64,
    pub saturation: f64,
    pub filter: String,
    pub extra_clips: Vec<String>,
    pub crossfade_ms: u32,
    pub export_preset: String,
}

impl Default for VideoEditPlan {
    fn default() -> Self {
        Self {
            trim_start_ms: 0,
            trim_end_ms: None,
            cut_ranges: Vec::new(),
            crop: None,
            rotation_deg: 0,
            flip_h: false,
            flip_v: false,
            mute: false,
            volume: 1.0,
            speed: 1.0,
            brightness: 0.0,
            contrast: 1.0,
            saturation: 1.0,
            filter: "none".into(),
            extra_clips: Vec::new(),
            crossfade_ms: 0,
            export_preset: "original".into(),
        }
    }
}

impl VideoEditPlan {
    pub fn from_json(json_str: &str) -> Result<Self, String> {
        let v: Value = serde_json::from_str(json_str).map_err(|e| format!("Invalid video edit plan: {e}"))?;
        let mut p = Self::default();
        if let Some(n) = v.get("trimStartMs").and_then(Value::as_u64) { p.trim_start_ms = n; }
        p.trim_end_ms = v.get("trimEndMs").and_then(Value::as_u64);
        if let Some(arr) = v.get("cutRanges").and_then(Value::as_array) {
            for item in arr {
                if let Some(pair) = item.as_array().filter(|a| a.len() == 2) {
                    if let (Some(a), Some(b)) = (pair[0].as_u64(), pair[1].as_u64()) {
                        p.cut_ranges.push((a, b));
                    }
                }
            }
        }
        if let Some(arr) = v.get("crop").and_then(Value::as_array).filter(|a| a.len() == 4) {
            let mut rect = [0.0; 4];
            for (i, x) in arr.iter().enumerate() {
                rect[i] = x.as_f64().ok_or("Invalid crop coordinate")?;
            }
            p.crop = Some(rect);
        }
        if let Some(r) = v.get("rotationDeg").and_then(Value::as_i64) { p.rotation_deg = r.rem_euclid(360) as i32; }
        if let Some(b) = v.get("flipH").and_then(Value::as_bool) { p.flip_h = b; }
        if let Some(b) = v.get("flipV").and_then(Value::as_bool) { p.flip_v = b; }
        if let Some(b) = v.get("mute").and_then(Value::as_bool) { p.mute = b; }
        if let Some(x) = v.get("volume").and_then(Value::as_f64) { p.volume = x; }
        if let Some(x) = v.get("speed").and_then(Value::as_f64) { p.speed = x; }
        if let Some(x) = v.get("brightness").and_then(Value::as_f64) { p.brightness = x; }
        if let Some(x) = v.get("contrast").and_then(Value::as_f64) { p.contrast = x; }
        if let Some(x) = v.get("saturation").and_then(Value::as_f64) { p.saturation = x; }
        if let Some(s) = v.get("filter").and_then(Value::as_str) { p.filter = s.to_owned(); }
        if let Some(arr) = v.get("extraClips").and_then(Value::as_array) {
            p.extra_clips = arr.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect();
        }
        if let Some(n) = v.get("crossfadeMs").and_then(Value::as_u64) { p.crossfade_ms = n.min(3000) as u32; }
        if let Some(s) = v.get("exportPreset").and_then(Value::as_str) { p.export_preset = s.to_owned(); }
        Ok(p)
    }

    pub fn validate(&self, duration_ms: u64) -> Result<(), String> {
        let end = self.trim_end_ms.unwrap_or(duration_ms).min(duration_ms);
        if self.trim_start_ms >= end && duration_ms > 0 {
            return Err("Trim start must be before trim end".into());
        }
        for &(a, b) in &self.cut_ranges {
            if a >= b || b > duration_ms {
                return Err("Invalid cut range".into());
            }
        }
        if let Some([x, y, w, h]) = self.crop {
            if ![x, y, w, h].iter().all(|v| v.is_finite())
                || x < 0.0 || y < 0.0 || w <= 0.01 || h <= 0.01 || x + w > 1.0001 || y + h > 1.0001
            {
                return Err("Invalid crop rectangle".into());
            }
        }
        if ![0, 90, 180, 270].contains(&self.rotation_deg) {
            return Err("Rotation must be a multiple of 90 degrees".into());
        }
        if !self.volume.is_finite() || !(0.0..=2.0).contains(&self.volume) {
            return Err("Volume must be between 0 and 200%".into());
        }
        if !self.speed.is_finite() || !(0.25..=4.0).contains(&self.speed) {
            return Err("Speed must be between 0.25x and 4.0x".into());
        }
        if !self.brightness.is_finite() || !(-0.5..=0.5).contains(&self.brightness)
            || !self.contrast.is_finite() || !(0.5..=1.5).contains(&self.contrast)
            || !self.saturation.is_finite() || !(0.0..=2.0).contains(&self.saturation)
        {
            return Err("Color adjustments are out of range".into());
        }
        if !matches!(self.filter.as_str(), "none" | "bw" | "warm" | "cinema") {
            return Err("Unsupported color filter".into());
        }
        if !matches!(self.export_preset.as_str(), "original" | "1080p" | "720p" | "audio_m4a" | "gif") {
            return Err("Unsupported export preset".into());
        }
        Ok(())
    }

    /// True when the edit can be exported via fast lossless stream copy (no video re-encoding).
    pub fn can_stream_copy(&self) -> bool {
        self.crop.is_none()
            && self.cut_ranges.is_empty()
            && !self.flip_h
            && !self.flip_v
            && (self.mute || (self.volume - 1.0).abs() < 1e-3)
            && (self.speed - 1.0).abs() < 1e-3
            && self.brightness.abs() < 1e-3
            && (self.contrast - 1.0).abs() < 1e-3
            && (self.saturation - 1.0).abs() < 1e-3
            && self.filter == "none"
            && self.crossfade_ms == 0
            && self.export_preset == "original"
    }

    pub fn summary_json(&self, duration_ms: u64) -> Result<String, String> {
        self.validate(duration_ms)?;
        let end = self.trim_end_ms.unwrap_or(duration_ms).min(duration_ms);
        let cut_total: u64 = self.cut_ranges.iter().map(|(a, b)| b.saturating_sub(*a)).sum();
        let kept_ms = end.saturating_sub(self.trim_start_ms).saturating_sub(cut_total);
        let output_ms = ((kept_ms as f64) / self.speed).round() as u64;
        Ok(json!({
            "valid": true,
            "canStreamCopy": self.can_stream_copy(),
            "outputDurationMs": output_ms,
        })
        .to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_srt_vtt_ass_and_windows_1251_subtitles() {
        let srt = b"1\r\n00:00:01,500 --> 00:00:04,250\r\n<i>Hello</i> world!\r\n\r\n2\r\n00:00:05,000 --> 00:00:08,000\r\nSecond line\r\n";
        let track = parse_subtitles(srt).unwrap();
        assert_eq!(track.format, "srt");
        assert_eq!(track.cues.len(), 2);
        assert_eq!(track.cues[0].start_ms, 1500);
        assert_eq!(track.cues[0].end_ms, 4250);
        assert_eq!(track.cues[0].text, "Hello world!");
        assert_eq!(track.active_text(2000, 0).as_deref(), Some("Hello world!"));
        assert_eq!(track.active_text(2000, 1000), None);
        assert_eq!(track.search("second").len(), 1);

        let vtt = b"WEBVTT\n\n00:01.000 --> 00:03.500 align:center\nFirst cue\n";
        let track_vtt = parse_subtitles(vtt).unwrap();
        assert_eq!(track_vtt.format, "vtt");
        assert_eq!(track_vtt.cues[0].start_ms, 1000);
        assert_eq!(track_vtt.cues[0].text, "First cue");

        let ass = b"[Script Info]\nTitle: Test\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\nDialogue: 0,0:00:02.50,0:00:05.00,Default,,0,0,0,,{\\i1}Line 1\\NLine 2, with comma\n";
        let track_ass = parse_subtitles(ass).unwrap();
        assert_eq!(track_ass.format, "ass");
        assert_eq!(track_ass.cues[0].start_ms, 2500);
        assert_eq!(track_ass.cues[0].text, "Line 1\nLine 2, with comma");

        // Windows-1251 Russian SRT ("Привет")
        let cp1251 = b"1\n00:00:01,000 --> 00:00:02,000\n\xCF\xF0\xE8\xE2\xE5\xF2\n";
        let ru = parse_subtitles(cp1251).unwrap();
        assert_eq!(ru.cues[0].text, "Привет");
    }

    #[test]
    fn video_edit_plan_validates_and_detects_stream_copy() {
        let plan = VideoEditPlan::from_json(r#"{"trimStartMs":1000,"trimEndMs":5000,"rotationDeg":90,"mute":true}"#).unwrap();
        assert!(plan.validate(10_000).is_ok());
        assert!(plan.can_stream_copy());

        let cropped = VideoEditPlan::from_json(r#"{"crop":[0.1,0.1,0.8,0.8]}"#).unwrap();
        assert!(cropped.validate(10_000).is_ok());
        assert!(!cropped.can_stream_copy());

        let bad = VideoEditPlan::from_json(r#"{"trimStartMs":8000,"trimEndMs":4000}"#).unwrap();
        assert!(bad.validate(10_000).is_err());
    }
}
