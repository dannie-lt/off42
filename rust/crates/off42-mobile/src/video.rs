//! Subtitles for the video player of the Images app (Android, iOS): reading SRT, WebVTT and ASS/SSA files (UTF-8,
//! UTF-16 or Windows-1251, see `img42_core::media::parse_subtitles`) and writing cues back as SRT.

use img42_core::media as core;

/// One subtitle: shown from `start_ms` to `end_ms` (inclusive), plain text with "\n" between lines.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct VideoSubtitleCue {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

/// A subtitle file as read: its format ("srt", "vtt" or "ass") and its cues in time order.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct VideoSubtitles {
    pub format: String,
    pub cues: Vec<VideoSubtitleCue>,
}

/// Reads a subtitle file. Markup (`<i>`, `{\an8}`) is removed; a file without a single cue is an error.
#[uniffi::export]
pub fn video_parse_subtitles(bytes: Vec<u8>) -> crate::Result<VideoSubtitles> {
    let track = core::parse_subtitles(&bytes).map_err(|message| crate::Off42Error::Failed { message })?;
    if track.cues.is_empty() {
        return Err(crate::Off42Error::Failed { message: "No valid subtitle cues found".into() });
    }
    Ok(VideoSubtitles {
        format: track.format,
        cues: track.cues.into_iter().map(|c| VideoSubtitleCue { start_ms: c.start_ms, end_ms: c.end_ms, text: c.text }).collect(),
    })
}

/// Writes cues as an SRT file (UTF-8, CRLF line ends, numbered from 1) with every time moved by `offset_ms`
/// (positive delays the subtitles). Cues that end before zero are left out; one that starts before zero starts at
/// zero. Empty lines inside a cue's text are dropped, since an empty line ends a cue in SRT.
#[uniffi::export]
pub fn video_subtitles_to_srt(cues: Vec<VideoSubtitleCue>, offset_ms: i64) -> String {
    let mut sorted = cues;
    sorted.sort_by_key(|c| (c.start_ms, c.end_ms));
    let mut out = String::new();
    let mut n = 0;
    for cue in sorted {
        let end = cue.end_ms as i64 + offset_ms;
        if end < 0 {
            continue;
        }
        let start = (cue.start_ms as i64 + offset_ms).max(0);
        let text: Vec<&str> = cue.text.lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).collect();
        if text.is_empty() {
            continue;
        }
        n += 1;
        out.push_str(&format!("{n}\r\n{} --> {}\r\n{}\r\n\r\n", srt_time(start as u64), srt_time(end.max(start) as u64), text.join("\r\n")));
    }
    out
}

fn srt_time(ms: u64) -> String {
    format!("{:02}:{:02}:{:02},{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_srt_vtt_ass_and_cp1251() {
        let srt = video_parse_subtitles(b"1\n00:00:01,000 --> 00:00:02,500\n<i>Hello</i>\nworld\n\n2\n00:00:03,000 --> 00:00:04,000\nBye\n".to_vec()).unwrap();
        assert_eq!(srt.format, "srt");
        assert_eq!(srt.cues[0], VideoSubtitleCue { start_ms: 1000, end_ms: 2500, text: "Hello\nworld".into() });
        let vtt = video_parse_subtitles(b"WEBVTT\n\n00:01.000 --> 00:02.000\nHi\n".to_vec()).unwrap();
        assert_eq!((vtt.format.as_str(), vtt.cues[0].start_ms), ("vtt", 1000));
        let ass = b"[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\nDialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,A\\NB\n";
        assert_eq!(video_parse_subtitles(ass.to_vec()).unwrap().cues[0].text, "A\nB");
        // "Привет" in Windows-1251.
        let cp = [b"1\n00:00:00,000 --> 00:00:01,000\n".as_slice(), &[0xCF, 0xF0, 0xE8, 0xE2, 0xE5, 0xF2], b"\n"].concat();
        assert_eq!(video_parse_subtitles(cp).unwrap().cues[0].text, "Привет");
        assert!(video_parse_subtitles(b"not subtitles".to_vec()).is_err());
    }

    #[test]
    fn writes_shifted_srt_that_reads_back() {
        let cues = vec![
            VideoSubtitleCue { start_ms: 3_000, end_ms: 4_000, text: "Second".into() },
            VideoSubtitleCue { start_ms: 500, end_ms: 1_200, text: "Gone".into() },
            VideoSubtitleCue { start_ms: 1_000, end_ms: 3_723_456, text: "First\n\nline".into() },
        ];
        let srt = video_subtitles_to_srt(cues, -1_100);
        assert!(srt.starts_with("1\r\n00:00:00,000 --> 00:00:00,100\r\nGone\r\n\r\n2\r\n00:00:00,000 --> 01:02:02,356\r\nFirst\r\nline\r\n"), "{srt}");
        let back = video_parse_subtitles(srt.into_bytes()).unwrap();
        assert_eq!(back.cues.len(), 3);
        assert_eq!(back.cues[2], VideoSubtitleCue { start_ms: 1_900, end_ms: 2_900, text: "Second".into() });
        // A cue that ends before zero is dropped.
        assert_eq!(video_subtitles_to_srt(vec![VideoSubtitleCue { start_ms: 0, end_ms: 100, text: "x".into() }], -200), "");
    }
}
