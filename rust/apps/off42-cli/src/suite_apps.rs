//! CLI subcommands for EML42 (`eml`), COM42 (`com`), CAL42 (`cal`) and NOT42 (`not`).

// Keep the calendar CLI's existing JSON and iCalendar contract.
#[path = "calendar_cli.rs"]
mod calendar_cli;
use calendar_cli::{export_ics, parse_ics, CalendarEvent};
use com42_core::links::{
    invite_link as invite_url, new_call_slug, parse_invite_slug, sanitize_slug,
};
use eml42_core::{
    build_message, format_address_list, parse_address_list, Address, BuildOptions, Draft, Message,
};
use not42_core::markdown::summarize;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

type Result<T> = std::result::Result<T, String>;

const DEFAULT_COM_BASE: &str = "https://com.off42.cc";

pub fn run_eml(args: &[&str]) -> Result<()> {
    match args {
        ["read", path, rest @ ..] => {
            let as_json = rest.contains(&"--json");
            let bytes = fs::read(path).map_err(|e| format!("{path}: {e}"))?;
            let msg = Message::parse(&bytes);
            if as_json {
                let s = serde_json::to_string_pretty(&msg).map_err(|e| e.to_string())?;
                println!("{s}");
            } else {
                println!("From:    {}", format_address_list(&msg.from));
                println!("To:      {}", format_address_list(&msg.to));
                if !msg.cc.is_empty() {
                    println!("Cc:      {}", format_address_list(&msg.cc));
                }
                println!("Date:    {}", msg.date_header);
                println!("Subject: {}", msg.subject);
                if !msg.attachments.is_empty() {
                    let names: Vec<String> = msg
                        .attachments
                        .iter()
                        .map(|a| format!("{} ({} B)", a.filename, a.size))
                        .collect();
                    println!("Files:   {}", names.join(", "));
                }
                println!();
                if !msg.text_body.is_empty() {
                    println!("{}", msg.text_body);
                } else if let Some(html) = &msg.html_body {
                    println!("{html}");
                }
            }
            Ok(())
        }
        ["compose", out_path, rest @ ..] => {
            let from = flag_val(rest, "--from").unwrap_or_default();
            let to = flag_val(rest, "--to").unwrap_or_default();
            let cc = flag_val(rest, "--cc").unwrap_or_default();
            let subject = flag_val(rest, "--subject").unwrap_or_default();
            let body = if let Some(bf) = flag_val(rest, "--body-file") {
                fs::read_to_string(&bf).map_err(|e| format!("{bf}: {e}"))?
            } else {
                flag_val(rest, "--body").unwrap_or_default()
            };
            if from.is_empty() || to.is_empty() {
                return Err(
                    "Usage: off42 eml compose OUT.eml --from ADDR --to ADDR --subject TEXT [--body TEXT | --body-file FILE]"
                        .into(),
                );
            }
            let draft = Draft {
                from: Address::parse(&from).ok_or("Invalid From address")?,
                to: parse_address_list(&to),
                cc: parse_address_list(&cc),
                subject,
                text_body: body,
                ..Default::default()
            };
            if draft.to.is_empty() { return Err("Invalid To address".into()); }
            let eml_bytes = build_message(&draft, &BuildOptions::now()).map_err(|e|e.to_string())?.raw;
            fs::write(out_path, eml_bytes).map_err(|e| format!("{out_path}: {e}"))?;
            println!("wrote {out_path}");
            Ok(())
        }
        ["search", dir, query] => {
            let q = query.to_lowercase();
            let mut files = Vec::new();
            collect_ext(Path::new(dir), "eml", &mut files)?;
            files.sort();
            let mut hits = 0usize;
            for f in files {
                if let Ok(bytes) = fs::read(&f) {
                    let msg = Message::parse(&bytes);
                        let hay = format!(
                            "{} {} {} {}",
                            format_address_list(&msg.from), format_address_list(&msg.to), msg.subject, msg.text_body
                        )
                        .to_lowercase();
                        if hay.contains(&q) {
                            hits += 1;
                            println!(
                                "{}\t{}\t{}\t{}",
                                f.display(),
                                format_address_list(&msg.from),
                                msg.subject,
                                msg.snippet()
                            );
                        }
                }
            }
            if hits == 0 {
                eprintln!("off42 eml: no matches for \"{query}\"");
            }
            Ok(())
        }
        _ => Err(
            "Usage:\n  off42 eml read IN.eml [--json]\n  off42 eml compose OUT.eml --from ADDR --to ADDR --subject TEXT [--body TEXT | --body-file FILE]\n  off42 eml search DIR QUERY"
                .into(),
        ),
    }
}

pub fn run_com(args: &[&str]) -> Result<()> {
    match args {
        ["link", slug, rest @ ..] => {
            let base = flag_val(rest, "--base").unwrap_or_else(|| DEFAULT_COM_BASE.into());
            let audio = rest.contains(&"--audio");
            let mut url = invite_url(&base, &sanitize_slug(slug));
            if audio {
                url.push_str("?audioOnly=1");
            }
            println!("{url}");
            Ok(())
        }
        ["parse", input] => {
            let slug = parse_invite_slug(input)
                .ok_or_else(|| format!("could not extract COM42 room slug from \"{input}\""))?;
            println!("{slug}");
            Ok(())
        }
        ["new", rest @ ..] => {
            let base = flag_val(rest, "--base").unwrap_or_else(|| DEFAULT_COM_BASE.into());
            let audio = rest.contains(&"--audio");
            let as_json = rest.contains(&"--json");
            let slug = flag_val(rest, "--slug")
                .map(|s| sanitize_slug(&s))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(new_call_slug);
            let mut web = invite_url(&base, &slug);
            if audio {
                web.push_str("?audioOnly=1");
            }
            let deep = format!("com42://join/{slug}");
            if as_json {
                let obj = serde_json::json!({
                    "slug": slug,
                    "audioOnly": audio,
                    "webUrl": web,
                    "deepLink": deep,
                });
                println!("{}", serde_json::to_string_pretty(&obj).unwrap());
            } else {
                println!("slug\t{slug}");
                println!("web\t{web}");
                println!("app\t{deep}");
            }
            Ok(())
        }
        _ => Err(
            "Usage:\n  off42 com new [--slug NAME] [--audio] [--base URL] [--json]\n  off42 com link SLUG [--audio] [--base URL]\n  off42 com parse URL"
                .into(),
        ),
    }
}

pub fn run_cal(args: &[&str]) -> Result<()> {
    match args {
        ["list", path, rest @ ..] => {
            let as_json = rest.contains(&"--json");
            let text = fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
            let events = parse_ics(&text);
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&events).map_err(|e| e.to_string())?
                );
            } else {
                for ev in &events {
                    let call = ev.call_url.as_deref().unwrap_or("");
                    println!(
                        "{}\t{}\t{}\t{}\t{}",
                        ev.start_iso, ev.end_iso, ev.title, ev.location, call
                    );
                }
            }
            Ok(())
        }
        ["new", out_path, rest @ ..] => {
            let ev = event_from_flags(rest)?;
            let ics = export_ics(&[ev]);
            fs::write(out_path, ics).map_err(|e| format!("{out_path}: {e}"))?;
            println!("wrote {out_path}");
            Ok(())
        }
        ["add", in_path, out_path, rest @ ..] => {
            let existing = fs::read_to_string(in_path).map_err(|e| format!("{in_path}: {e}"))?;
            let mut events = parse_ics(&existing);
            events.push(event_from_flags(rest)?);
            let ics = export_ics(&events);
            fs::write(out_path, ics).map_err(|e| format!("{out_path}: {e}"))?;
            println!("wrote {out_path} ({} events)", events.len());
            Ok(())
        }
        _ => Err(
            "Usage:\n  off42 cal list IN.ics [--json]\n  off42 cal new OUT.ics --title TEXT --start YYYY-MM-DDTHH:MM --end YYYY-MM-DDTHH:MM [--location TEXT] [--notes TEXT] [--call-url URL]\n  off42 cal add IN.ics OUT.ics --title TEXT --start YYYY-MM-DDTHH:MM --end YYYY-MM-DDTHH:MM [...]"
                .into(),
        ),
    }
}

pub fn run_not(args: &[&str]) -> Result<()> {
    match args {
        ["info", path, rest @ ..] => {
            let as_json = rest.contains(&"--json");
            let text = fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
            let id = Path::new(path)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("note");
            let meta = summarize(&text, id);
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&note_meta(id, &meta)).map_err(|e| e.to_string())?
                );
            } else {
                println!("title\t{}", meta.title);
                println!("tags\t{}", meta.tags.join(", "));
                println!("links\t{}", meta.links.join(", "));
                println!("tasks\t{} open, {} done", meta.open_tasks, meta.done_tasks);
            }
            Ok(())
        }
        ["index", dir, rest @ ..] => {
            let as_json = rest.contains(&"--json");
            let mut files = Vec::new();
            collect_ext(Path::new(dir), "md", &mut files)?;
            files.sort();
            let mut metas = Vec::new();
            let mut backlinks: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for f in &files {
                if let Ok(text) = fs::read_to_string(f) {
                    let id = f.file_stem().and_then(|s| s.to_str()).unwrap_or("note");
                    let m = summarize(&text, id);
                    for l in &m.links {
                        backlinks
                            .entry(l.to_lowercase())
                            .or_default()
                            .push(m.title.clone());
                    }
                    metas.push((id, m));
                }
            }
            if as_json {
                let notes: Vec<_> = metas.iter().map(|(id, m)| note_meta(id, m)).collect();
                let obj = serde_json::json!({ "notes": notes, "backlinks": backlinks });
                println!("{}", serde_json::to_string_pretty(&obj).unwrap());
            } else {
                for (id, m) in &metas {
                    println!(
                        "{}\t[{}]\topen:{} done:{}\t{}",
                        id,
                        m.tags.join(","),
                        m.open_tasks,
                        m.done_tasks,
                        m.title
                    );
                }
            }
            Ok(())
        }
        ["tasks", dir, rest @ ..] => {
            let only_open = rest.contains(&"--open");
            let mut files = Vec::new();
            collect_ext(Path::new(dir), "md", &mut files)?;
            files.sort();
            for f in files {
                if let Ok(text) = fs::read_to_string(&f) {
                    for (idx, line) in text.lines().enumerate() {
                        let t = line.trim();
                        let is_open = t.starts_with("- [ ]") || t.starts_with("* [ ]");
                        let is_done = t.starts_with("- [x]")
                            || t.starts_with("- [X]")
                            || t.starts_with("* [x]");
                        if is_open || (!only_open && is_done) {
                            println!("{}:{}\t{}", f.display(), idx + 1, t);
                        }
                    }
                }
            }
            Ok(())
        }
        ["new", out_path, rest @ ..] => {
            let title = flag_val(rest, "--title").unwrap_or_else(|| "Новая заметка".into());
            let tags = flag_val(rest, "--tags").unwrap_or_default();
            let tag_line = if tags.is_empty() {
                String::new()
            } else {
                let formatted: Vec<String> = tags
                    .split(',')
                    .map(|s| s.trim().trim_start_matches('#'))
                    .filter(|s| !s.is_empty())
                    .map(|s| format!("#{s}"))
                    .collect();
                format!("\n{}\n", formatted.join(" "))
            };
            let content = format!("# {title}\n{tag_line}\n- [ ] \n");
            fs::write(out_path, content).map_err(|e| format!("{out_path}: {e}"))?;
            println!("wrote {out_path}");
            Ok(())
        }
        _ => Err(
            "Usage:\n  off42 not info IN.md [--json]\n  off42 not index DIR [--json]\n  off42 not tasks DIR [--open]\n  off42 not new OUT.md --title TEXT [--tags a,b]"
                .into(),
        ),
    }
}

// Preserve the CLI's original JSON field names independently of the store model.
fn note_meta(id: &str, m: &not42_core::NoteSummary) -> serde_json::Value {
    serde_json::json!({"id": id, "title": m.title, "tags": m.tags, "links": m.links,
                       "openTasks": m.open_tasks, "doneTasks": m.done_tasks})
}

fn event_from_flags(rest: &[&str]) -> Result<CalendarEvent> {
    let title = flag_val(rest, "--title").unwrap_or_default();
    let start_iso = flag_val(rest, "--start").unwrap_or_default();
    let end_iso = flag_val(rest, "--end").unwrap_or_default();
    if title.is_empty() || start_iso.is_empty() || end_iso.is_empty() {
        return Err(
            "required flags: --title TEXT --start YYYY-MM-DDTHH:MM --end YYYY-MM-DDTHH:MM".into(),
        );
    }
    let start = cal42_core::time::parse_wall(&start_iso).ok_or("Invalid start date")?;
    let end = cal42_core::time::parse_wall(&end_iso).ok_or("Invalid end date")?;
    if start_iso.len() != 16 || end_iso.len() != 16 || end <= start {
        return Err("Use YYYY-MM-DDTHH:MM and an end time after the start".into());
    }
    Ok(CalendarEvent {
        id: format!("ev-{}@off42.cc", now_nanos()),
        title,
        start_iso,
        end_iso,
        location: flag_val(rest, "--location").unwrap_or_default(),
        notes: flag_val(rest, "--notes").unwrap_or_default(),
        call_url: flag_val(rest, "--call-url"),
        calendar_name: flag_val(rest, "--calendar").unwrap_or_else(|| "Personal".into()),
    })
}

fn flag_val(args: &[&str], flag: &str) -> Option<String> {
    args.windows(2)
        .find(|w| w[0] == flag)
        .map(|w| w[1].to_string())
}

fn collect_ext(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) -> Result<()> {
    let entries = fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_symlink() {
            continue;
        }
        if p.is_dir() {
            collect_ext(&p, ext, out)?;
        } else if p
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.eq_ignore_ascii_case(ext))
            .unwrap_or(false)
        {
            out.push(p);
        }
    }
    Ok(())
}

fn now_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}
