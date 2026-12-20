//! Subscriptions fetched from a local HTTP server (raw TcpListener): first fetch, conditional 304, replacement of
//! the feed's events, and failures that keep the events.
#![cfg(feature = "net")]

use cal42_core::{CalendarStore, FixedClock, StoreOptions};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

fn feed(version: u32) -> String {
    let mut s = String::from("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nX-WR-CALNAME:Team holidays\r\n");
    let n = if version == 1 { 2 } else { 1 };
    for i in 0..n {
        s += &format!(
            "BEGIN:VEVENT\r\nUID:h{i}-v{version}\r\nDTSTART;VALUE=DATE:2030060{}\r\nSUMMARY:Holiday {i} v{version}\r\nEND:VEVENT\r\n",
            i + 1
        );
    }
    s + "END:VCALENDAR\r\n"
}

/// Serves `feed(version)` with `ETag: "v<version>"`; 304 when the client already has it; 500 when version is 0.
fn serve(state: Arc<Mutex<(u32, Vec<String>)>>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut lines = Vec::new();
            loop {
                let mut l = String::new();
                if reader.read_line(&mut l).unwrap_or(0) == 0 || l == "\r\n" {
                    break;
                }
                lines.push(l.trim_end().to_string());
            }
            let inm = lines
                .iter()
                .find(|l| l.to_ascii_lowercase().starts_with("if-none-match:"))
                .map(|l| l[14..].trim().to_string())
                .unwrap_or_default();
            let mut st = state.lock().unwrap();
            st.1.push(format!(
                "{} | {}",
                lines.first().cloned().unwrap_or_default(),
                inm
            ));
            let version = st.0;
            let etag = format!("\"v{version}\"");
            let resp = if version == 0 {
                "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
            } else if inm == etag {
                format!("HTTP/1.1 304 Not Modified\r\nETag: {etag}\r\nConnection: close\r\n\r\n")
            } else {
                let body = feed(version);
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/calendar; charset=utf-8\r\nETag: {etag}\r\nLast-Modified: Tue, 01 Jan 2030 00:00:00 GMT\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
            };
            let _ = stream.write_all(resp.as_bytes());
        }
    });
    format!("http://{addr}/team.ics")
}

#[test]
fn fetch_conditional_and_replace() {
    let state = Arc::new(Mutex::new((1u32, Vec::new())));
    let url = serve(state.clone());
    let dir = tempfile::tempdir().unwrap();
    let mut s = CalendarStore::open_with(
        dir.path(),
        StoreOptions {
            local_time_zone: "UTC".into(),
        },
        Arc::new(FixedClock(1_900_000_000)),
    )
    .unwrap();
    let cal = s.add_subscription(&url, "", "", 30).unwrap();
    assert_eq!(s.subscriptions_due(), vec![cal.id.clone()]);

    let r = s.refresh_subscription(&cal.id).unwrap();
    assert_eq!(
        (r.status.as_str(), r.events, r.http_status),
        ("updated", 2, 200)
    );
    assert_eq!(s.calendar(&cal.id).unwrap().name, "Team holidays");
    let info = s.calendar(&cal.id).unwrap().subscription.unwrap();
    assert_eq!(info.etag, "\"v1\"");
    assert_eq!(info.last_fetched_utc, 1_900_000_000);
    assert!(s.subscriptions_due().is_empty());
    assert!(s
        .events_in_calendar(&cal.id)
        .iter()
        .all(|e| e.source == "ics-url"));

    // Unchanged feed: conditional request, 304, events kept.
    let r = s.refresh_subscription(&cal.id).unwrap();
    assert_eq!(
        (r.status.as_str(), r.events, r.http_status),
        ("not-modified", 2, 304)
    );
    assert!(state.lock().unwrap().1[1].ends_with("| \"v1\""));

    // New version: all of the feed's events are replaced.
    state.lock().unwrap().0 = 2;
    let r = s.refresh_subscription(&cal.id).unwrap();
    assert_eq!((r.status.as_str(), r.events), ("updated", 1));
    let titles: Vec<String> = s
        .events_in_calendar(&cal.id)
        .into_iter()
        .map(|e| e.title)
        .collect();
    assert_eq!(titles, vec!["Holiday 0 v2"]);

    // Server error: reported, events kept, error recorded.
    state.lock().unwrap().0 = 0;
    let r = s.refresh_subscription(&cal.id).unwrap();
    assert_eq!((r.status.as_str(), r.http_status), ("failed", 500));
    assert_eq!(s.events_in_calendar(&cal.id).len(), 1);
    assert_eq!(
        s.calendar(&cal.id)
            .unwrap()
            .subscription
            .unwrap()
            .last_error,
        "HTTP 500"
    );

    // Saved: reopening keeps the subscription, its state and events; subscriptions.json lists the address.
    let again = CalendarStore::open_with(
        dir.path(),
        StoreOptions {
            local_time_zone: "UTC".into(),
        },
        Arc::new(FixedClock(1_900_000_000)),
    )
    .unwrap();
    assert_eq!(again.events_in_calendar(&cal.id).len(), 1);
    let urls: Vec<String> =
        serde_json::from_slice(&std::fs::read(dir.path().join("subscriptions.json")).unwrap())
            .unwrap();
    assert_eq!(urls, vec![url]);

    // Unreachable address: a failed report, not an error.
    let dead = s
        .add_subscription("http://127.0.0.1:9/none.ics", "Dead", "", 0)
        .unwrap();
    let r = s.refresh_subscription(&dead.id).unwrap();
    assert_eq!(r.status, "failed");
    assert!(!r.error.is_empty());
}
