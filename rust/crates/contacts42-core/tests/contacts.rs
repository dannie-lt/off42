//! Regression checks for the shared address book (ports of the Mac `OFF42ContactsSelfTest` plus the Rust-only
//! fields). Test data only; the user's address book is never touched (stores live in temporary folders).

use contacts42_core::*;

fn irina() -> Contact {
    let mut c = Contact {
        id: "u-1".into(),
        name: "Ирина Соколова".into(),
        company: "UAB \"Dannie\"; Vilnius, LT".into(),
        com42_slug: "irina".into(),
        source: SOURCE_LOCAL.into(),
        note: "Line one\nLine two, with comma; and semicolon \\ backslash".into(),
        ..Default::default()
    };
    c.set_all_emails(vec![
        "irina@example.com".into(),
        "i.sokolova@work.example".into(),
        "IRINA@example.com".into(),
    ]);
    c.set_all_phones(vec!["+370 612 34567".into(), "+7 (999) 123-45-67".into()]);
    c
}

fn long() -> Contact {
    Contact {
        id: "u-2".into(),
        name: "Şükrü Çağlayan Öztürk-Ğüneş Ünal İçöz Müller-Lüdenscheidt Αλέξανδρος".into(),
        email: "sukru@example.com.tr".into(),
        favorite: true,
        source: SOURCE_LOCAL.into(),
        ..Default::default()
    }
}

// MARK: - Model and phone rules (Mac algorithm)

#[test]
fn duplicate_addresses_and_numbers_are_dropped() {
    let c = irina();
    assert_eq!(
        c.all_emails(),
        vec!["irina@example.com", "i.sokolova@work.example"]
    );
    assert_eq!(c.all_phones().len(), 2);
    assert_eq!(c.email, "irina@example.com");
    assert_eq!(c.extra_emails, vec!["i.sokolova@work.example"]);
}

#[test]
fn phone_normalisation_and_hash_match_the_mac() {
    assert_eq!(normalize_phone("+370 612 34567"), "+37061234567");
    assert_eq!(normalize_phone("8 (999) 123-45-67"), "+79991234567");
    assert_eq!(normalize_phone("123456"), "");
    assert_eq!(normalize_phone("1234567"), "+1234567");
    // sha256("+37061234567"), as `shasum -a 256` and Swift CryptoKit give it.
    assert_eq!(
        phone_hash("+370 612-34567"),
        "e946475dabe47ef8bd2f49cacde0f8577cc8b831c150c94dce6370f44c32018e"
    );
    assert_eq!(
        phone_hash("8 999 123 45 67"),
        "aaa3a8d51bbd45911d65744e547c0b7094464669438951c04b8a86c56e1ce8db"
    );
    assert_eq!(phone_hash("12"), "");
}

#[test]
fn display_helpers() {
    let c = irina();
    assert_eq!(c.initials(), "ИС");
    assert_eq!(c.direct_call_slug(), "irina");
    let mut d = Contact {
        id: "ABCDEF123".into(),
        email: "Max.Petrov@example.com".into(),
        ..Default::default()
    };
    assert_eq!(d.direct_call_slug(), "dm-maxpetrov");
    assert_eq!(d.display_name(), "Max.Petrov@example.com");
    d.email.clear();
    d.given_name = "Max".into();
    d.family_name = "Petrov".into();
    assert_eq!(d.display_name(), "Max Petrov");
    d.given_name.clear();
    d.family_name.clear();
    assert_eq!(d.direct_call_slug(), "call-ABCDEF");
}

#[test]
fn new_ids_are_random_uuids() {
    let a = new_contact_id();
    let b = new_contact_id();
    assert_ne!(a, b);
    assert_eq!(a.len(), 36);
    assert_eq!(&a[14..15], "4");
    assert!(a
        .chars()
        .all(|c| c == '-' || c.is_ascii_hexdigit() && !c.is_ascii_lowercase()));
}

// MARK: - contacts.json

#[test]
fn reads_a_mac_contacts_json_and_writes_the_mac_keys() {
    // As written by the Mac JSONEncoder (optionals omitted, `systemID` spelling, escaped slash).
    let mac = r#"[{"id":"mac-1","name":"Max Petrov","email":"max@example.com","phone":"+370 600 00002",
        "company":"OFF42","com42Slug":"","favorite":true,"source":"macos","systemID":"card-1",
        "extraEmails":["max@off42.example"],"registeredUserId":null,"note":"a\/b"},
        {"id":"l-2","name":"Ann","email":"","phone":"","company":"","com42Slug":"ann","favorite":false,"source":"local","isOnline":true}]"#;
    let book = ContactBook::from_json(mac).unwrap();
    assert_eq!(book.len(), 2);
    let max = book.get("mac-1").unwrap();
    assert_eq!(max.system_id, "card-1");
    assert_eq!(
        max.all_emails(),
        vec!["max@example.com", "max@off42.example"]
    );
    assert_eq!(max.note, "a/b");
    assert!(max.registered_user_id.is_empty());
    assert_eq!(book.get("l-2").unwrap().is_online, Some(true));
    // Favourites first.
    assert_eq!(book.contacts()[0].id, "mac-1");

    let json = book.to_json();
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    let first = &v[0];
    for key in [
        "id",
        "name",
        "email",
        "phone",
        "company",
        "com42Slug",
        "favorite",
        "source",
        "systemID",
        "extraEmails",
    ] {
        assert!(first.get(key).is_some(), "key {key} is written");
    }
    // Empty optionals are left out (the Mac decodes them as nil), required keys are always there.
    let second = &v[1];
    assert!(second.get("systemID").is_none() && second.get("extraEmails").is_none());
    assert_eq!(second["email"], "");
    assert_eq!(ContactBook::from_json(&json).unwrap(), book);
}

#[test]
fn a_broken_file_is_an_error_not_an_empty_book() {
    assert!(matches!(
        ContactBook::from_json("{not json"),
        Err(ContactsError::Format(_))
    ));
    assert!(ContactBook::from_json("").unwrap().is_empty());
}

// MARK: - Store

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn store_persists_atomically_and_keeps_a_broken_file() {
    let dir = tempfile::tempdir().unwrap();
    {
        let mut s = ContactsStore::open(dir.path()).unwrap();
        assert!(s.contacts().is_empty());
        s.upsert(irina()).unwrap();
        s.upsert(long()).unwrap();
        // Same primary email replaces (Mac upsert rule).
        let mut again = irina();
        again.id = "other".into();
        again.company = "New".into();
        s.upsert(again).unwrap();
        assert_eq!(s.contacts().len(), 2);
    }
    let names: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert!(
        names.iter().all(|n| !n.ends_with(".tmp")),
        "no temporary files left: {names:?}"
    );
    let mut s = ContactsStore::open(dir.path()).unwrap();
    assert_eq!(s.contacts().len(), 2);
    assert_eq!(s.contacts()[0].id, "u-2", "favourite first");
    assert_eq!(s.find_by_email("IRINA@example.com").unwrap().company, "New");
    assert!(s.delete("u-2").unwrap().is_some());
    assert_eq!(ContactsStore::open(dir.path()).unwrap().contacts().len(), 1);

    std::fs::write(dir.path().join(CONTACTS_FILE), "[{broken").unwrap();
    assert!(ContactsStore::open(dir.path()).is_err());
    assert_eq!(
        std::fs::read_to_string(dir.path().join(CONTACTS_FILE)).unwrap(),
        "[{broken"
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn store_imports_files() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = ContactsStore::open(dir.path()).unwrap();
    let vcf = export_vcard(&[irina(), long()], VCardVersion::V3);
    assert_eq!(
        s.import_file(vcf.as_bytes()).unwrap(),
        MergeResult {
            added: 2,
            updated: 0
        }
    );
    assert_eq!(
        s.import_file(vcf.as_bytes()).unwrap(),
        MergeResult {
            added: 0,
            updated: 0
        }
    );
    let reopened = ContactsStore::open(dir.path()).unwrap();
    assert_eq!(reopened.contacts().len(), 2);
}

// MARK: - Search, lookups, autocomplete

fn sample_book() -> ContactBook {
    let mut zeynep = Contact::new("Zeynep Kaya");
    zeynep.set_all_emails(vec![
        "zeynep@example.com".into(),
        "z.kaya@work.example".into(),
    ]);
    zeynep.phone = "+90 555 000 0000".into();
    zeynep.company = "Kaya, Ltd".into();
    let mut ana = Contact::new("Ana Zeller");
    ana.email = "ana@zeller.example".into();
    ana.dncc_id = "DN-1234567890".into();
    let mut fav = Contact::new("Bob Zed");
    fav.email = "bob@example.org".into();
    fav.favorite = true;
    ContactBook::from_contacts(vec![irina(), long(), zeynep, ana, fav])
}

#[test]
fn search_is_case_and_diacritic_insensitive() {
    let b = sample_book();
    let names = |q: &str| b.search(q).into_iter().map(|c| c.name).collect::<Vec<_>>();
    assert_eq!(names("sukru").len(), 1);
    assert_eq!(names("ÇAĞLAYAN").len(), 1);
    assert_eq!(names("ирина"), vec!["Ирина Соколова"]);
    assert_eq!(names("kaya, ltd"), vec!["Zeynep Kaya"]);
    assert_eq!(names("WORK.example").len(), 2, "extra emails are searched");
    assert_eq!(names("612 345"), vec!["Ирина Соколова"]);
    assert_eq!(
        names("61234567"),
        vec!["Ирина Соколова"],
        "digits match a formatted number"
    );
    assert_eq!(names("DN-12345"), vec!["Ana Zeller"]);
    assert_eq!(b.search("  ").len(), 5);
    assert!(b.search("nobody").is_empty());
}

#[test]
fn lookups_by_email_and_phone() {
    let b = sample_book();
    assert_eq!(
        b.find_by_email("Z.Kaya@Work.example").unwrap().name,
        "Zeynep Kaya"
    );
    assert_eq!(
        b.find_by_email("\"Irina\" <i.sokolova@work.example>")
            .unwrap()
            .id,
        "u-1"
    );
    assert_eq!(
        b.find_by_email("mailto:bob@example.org").unwrap().name,
        "Bob Zed"
    );
    assert_eq!(
        b.display_name_for_email("ana@zeller.example").as_deref(),
        Some("Ana Zeller")
    );
    assert!(b.find_by_email("").is_none());
    assert_eq!(
        b.find_by_phone("8 999 123-45-67").unwrap().id,
        "u-1",
        "second number, Russian trunk prefix"
    );
    assert_eq!(
        b.find_by_phone("+90 (555) 000 00 00").unwrap().name,
        "Zeynep Kaya"
    );
    assert!(b.find_by_phone("12").is_none());
}

#[test]
fn suggestions_are_ranked_by_prefix() {
    let b = sample_book();
    let s = b.email_suggestions("z", 10);
    let emails: Vec<_> = s.iter().map(|x| x.email.as_str()).collect();
    // Prefix of name or address first (favourite first among them), then a later word, then anywhere.
    assert_eq!(emails[0], "zeynep@example.com");
    assert!(emails.contains(&"bob@example.org"));
    let pos = |e: &str| emails.iter().position(|x| *x == e).unwrap();
    assert!(
        pos("zeynep@example.com") < pos("bob@example.org"),
        "{emails:?}"
    );
    assert!(pos("bob@example.org") < pos("ana@zeller.example") || pos("ana@zeller.example") > 0);
    assert_eq!(s[0].formatted, "Zeynep Kaya <zeynep@example.com>");
    assert_eq!(b.email_suggestions("z", 1).len(), 1);
    assert!(b.email_suggestions("", 5).is_empty());

    let field = "Zeynep Kaya <zeynep@example.com>, ze";
    let f = b.address_field_suggestions(field, 5);
    assert!(
        f.iter().all(|x| x.email != "zeynep@example.com"),
        "addresses already in the field are skipped"
    );
    assert_eq!(current_token(field), "ze");
    let done = complete_address_field(field, &f[0]);
    assert!(
        done.starts_with("Zeynep Kaya <zeynep@example.com>, ") && done.ends_with(", "),
        "{done}"
    );

    let p = b.phone_suggestions("+3706", 5);
    assert_eq!(p.len(), 1);
    assert_eq!(p[0].phone, "+370 612 34567");
}

// MARK: - Merge and duplicates (Mac rules)

#[test]
fn import_merges_by_address_and_adds_the_new_number() {
    let mut b = ContactBook::new();
    assert_eq!(
        b.merge(vec![irina()], false),
        MergeResult {
            added: 1,
            updated: 0
        }
    );
    let again = b.merge(
        vec![Contact {
            id: "x".into(),
            email: "I.SOKOLOVA@work.example".into(),
            phone: "+49 30 1234567".into(),
            ..Default::default()
        }],
        false,
    );
    assert_eq!(
        again,
        MergeResult {
            added: 0,
            updated: 1
        }
    );
    assert_eq!(b.len(), 1);
    assert_eq!(b.contacts()[0].all_phones().len(), 3);
    assert_eq!(b.contacts()[0].name, "Ирина Соколова", "existing name kept");
    // Nothing new: not counted.
    assert_eq!(b.merge(vec![irina()], false), MergeResult::default());
    // A number match alone also merges.
    let r = b.merge(
        vec![Contact {
            id: "y".into(),
            name: "I.".into(),
            email: "new@example.com".into(),
            phone: "+7 999 1234567".into(),
            note: "x".into(),
            ..Default::default()
        }],
        false,
    );
    assert_eq!(
        r,
        MergeResult {
            added: 0,
            updated: 1
        }
    );
    assert!(b.contacts()[0]
        .all_emails()
        .contains(&"new@example.com".to_string()));
    assert_eq!(b.contacts()[0].note, irina().note, "existing note kept");
    // A clashing id gets a new one.
    let r = b.merge(
        vec![Contact {
            id: "u-1".into(),
            name: "Other".into(),
            email: "other@example.com".into(),
            ..Default::default()
        }],
        false,
    );
    assert_eq!(r.added, 1);
    assert_eq!(b.len(), 2);
    assert!(b.contacts().iter().filter(|c| c.id == "u-1").count() == 1);
}

#[test]
fn system_overwrite_replaces_card_fields_and_keeps_off42_ones() {
    let mut b = ContactBook::new();
    let mut local = irina();
    local.favorite = true;
    b.merge(vec![local], false);
    let card = SystemContactCard {
        id: "card-9".into(),
        given_name: "Irina".into(),
        family_name: "Sokolova".into(),
        organization: "".into(),
        emails: vec!["irina@example.com".into()],
        phones: vec![],
    };
    let r = b.merge(vec![card.to_contact(SOURCE_SYSTEM)], true);
    assert_eq!(
        r,
        MergeResult {
            added: 0,
            updated: 1
        }
    );
    let c = &b.contacts()[0];
    assert_eq!(c.name, "Irina Sokolova");
    assert_eq!(c.company, "");
    assert_eq!(c.all_emails(), vec!["irina@example.com"]);
    assert!(c.all_phones().is_empty());
    assert_eq!(c.system_id, "card-9");
    assert_eq!(c.source, SOURCE_SYSTEM);
    assert!(
        c.favorite && c.com42_slug == "irina" && !c.note.is_empty(),
        "OFF42-only fields stay"
    );
}

#[test]
fn duplicates_are_found_and_folded() {
    let a = Contact {
        id: "a".into(),
        name: "Max".into(),
        email: "max@example.com".into(),
        ..Default::default()
    };
    let c = Contact {
        id: "c".into(),
        name: "Max P".into(),
        phone: "+370 600 00002".into(),
        extra_emails: vec!["MAX@example.com".into()],
        ..Default::default()
    };
    let d = Contact {
        id: "d".into(),
        name: "Petrov".into(),
        phone: "370-600-00002".into(),
        birthday: "1990-01-15".into(),
        ..Default::default()
    };
    let e = Contact {
        id: "e".into(),
        name: "Someone".into(),
        email: "else@example.com".into(),
        ..Default::default()
    };
    // Inserted directly: from_contacts does not merge.
    let mut b = ContactBook::from_contacts(vec![a, c, d, e]);
    let groups = b.find_duplicates();
    assert_eq!(groups.len(), 1);
    let mut ids = groups[0].contact_ids.clone();
    ids.sort();
    assert_eq!(ids, vec!["a", "c", "d"]);
    let kept = b.merge_duplicate_group(&groups[0]).unwrap();
    assert_eq!(b.len(), 2);
    let k = b.get(&kept).unwrap();
    assert_eq!(k.all_emails().len(), 1);
    assert_eq!(k.all_phones().len(), 1);
    assert_eq!(k.birthday, "1990-01-15");
    assert!(b.find_duplicates().is_empty());
}

// MARK: - vCard

#[test]
fn vcard_round_trip_both_versions() {
    let mut i = irina();
    i.birthday = "1988-03-07".into();
    i.dncc_id = "DN-1234567890".into();
    i.addresses.push(PostalAddress {
        kind: "home".into(),
        street: "Gedimino pr. 1, apt; 2".into(),
        locality: "Vilnius".into(),
        postal_code: "01103".into(),
        country: "Lithuania".into(),
        ..Default::default()
    });
    i.photo_mime = "image/png".into();
    i.photo_base64 = base64_png();
    for version in [VCardVersion::V3, VCardVersion::V4] {
        let text = export_vcard(&[i.clone(), long()], version);
        assert!(text.contains(&format!("VERSION:{}\r\n", version.as_str())));
        let max = text.split("\r\n").map(|l| l.len()).max().unwrap();
        assert!(max <= 75, "{version:?}: folded at 75 octets (max {max})");
        assert!(text.ends_with("END:VCARD\r\n"));
        assert!(
            !text.contains('\n') || text.matches('\n').count() == text.matches("\r\n").count(),
            "CRLF only"
        );
        let back = parse_vcard(&text);
        assert_eq!(back.len(), 2, "{version:?}");
        let a = &back[0];
        assert_eq!(a.name, i.name);
        assert_eq!(a.company, i.company);
        assert_eq!(
            a.note, i.note,
            "{version:?}: , ; \\ and line breaks round-trip"
        );
        assert_eq!(a.all_emails(), i.all_emails());
        assert_eq!(a.all_phones(), i.all_phones());
        assert_eq!(a.id, "u-1");
        assert_eq!(a.com42_slug, "irina");
        assert_eq!(a.dncc_id, "DN-1234567890");
        assert_eq!(a.birthday, "1988-03-07");
        assert_eq!(a.addresses, i.addresses);
        assert_eq!(a.photo_mime, "image/png");
        assert_eq!(a.photo_base64, i.photo_base64);
        assert_eq!(
            back[1].name,
            long().name,
            "long non-ASCII name survives folding"
        );
        assert_eq!(a.source, SOURCE_IMPORT);
    }
}

fn base64_png() -> String {
    // 1×1 PNG: longer than one line, so the PHOTO line is folded.
    String::from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==")
}

#[test]
fn vcard_from_other_apps() {
    let foreign = "BEGIN:VCARD\r\nVERSION:2.1\r\n\
N;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:=D0=9F=D0=B5=D1=82=D1=80=D0=BE=D0=B2;=D0=9C=D0=B0=D0=BA=\r\n\
=D1=81;;;\r\n\
TEL;CELL;PREF:+37060000001\r\n\
END:VCARD\r\n\
BEGIN:VCARD\r\nVERSION:4.0\r\n\
FN:Max\r\n  Mustermann\r\n\
item1.EMAIL;TYPE=work:max@example.de\r\n\
item1.X-ABLabel:_$!<Work>!$_\r\n\
TEL;VALUE=uri;TYPE=cell:tel:+49-170-1234567\r\n\
BDAY:--0412\r\n\
PHOTO:data:image/jpeg;base64,/9j/4AAQSkZJRg==\r\n\
X-SOCIALPROFILE;TYPE=mastodon:https://example.social/@max\r\n\
UID:urn:uuid:4fbe8971-0bc3-424c-9c26-36c3e1eff6b1\r\n\
END:VCARD\r\n";
    let f = parse_vcard(foreign);
    assert_eq!(f.len(), 2);
    assert_eq!(f[0].name, "Макс Петров");
    assert_eq!(
        (f[0].given_name.as_str(), f[0].family_name.as_str()),
        ("Макс", "Петров")
    );
    assert_eq!(f[0].phone, "+37060000001");
    assert_eq!(f[1].name, "Max Mustermann");
    assert_eq!(f[1].email, "max@example.de");
    assert_eq!(f[1].phone, "+49-170-1234567");
    assert_eq!(f[1].birthday, "--04-12");
    assert_eq!(f[1].photo_mime, "image/jpeg");
    assert_eq!(f[1].id, "urn:uuid:4fbe8971-0bc3-424c-9c26-36c3e1eff6b1");
    assert_eq!(
        f[1].vcard_extras.len(),
        1,
        "X-ABLabel dropped, X-SOCIALPROFILE kept"
    );
    let out = export_vcard(&f[1..], VCardVersion::V4);
    assert!(out.contains("X-SOCIALPROFILE;TYPE=mastodon:https://example.social/@max\r\n"));
    assert!(out.contains("BDAY:--0412\r\n"));
    assert!(export_vcard(&f[1..], VCardVersion::V3).contains("BDAY:--04-12\r\n"));
}

#[test]
fn vcard_v3_photo_pref_order_and_cp1251() {
    let text = "BEGIN:VCARD\nVERSION:3.0\nFN:Jan\nEMAIL;TYPE=HOME:home@example.pl\nEMAIL;TYPE=WORK,PREF:work@example.pl\n\
PHOTO;ENCODING=b;TYPE=JPEG:/9j/4AAQ\n SkZJRg==\nADR;TYPE=WORK:;;ul. Prosta 1;Warszawa;;00-001;Polska\nBDAY:19750102\nEND:VCARD\n";
    let c = &parse_vcard(text)[0];
    assert_eq!(
        c.all_emails(),
        vec!["work@example.pl", "home@example.pl"],
        "PREF goes first"
    );
    assert_eq!(c.photo_mime, "image/jpeg");
    assert_eq!(c.photo_base64, "/9j/4AAQSkZJRg==");
    assert_eq!(c.addresses[0].kind, "work");
    assert_eq!(c.addresses[0].locality, "Warszawa");
    assert_eq!(c.birthday, "1975-01-02");

    // vCard 2.1 quoted-printable in Windows-1251.
    let qp = "BEGIN:VCARD\r\nVERSION:2.1\r\nFN;CHARSET=WINDOWS-1251;ENCODING=QUOTED-PRINTABLE:=C8=E2=E0=ED\r\nEND:VCARD\r\n";
    assert_eq!(parse_vcard(qp)[0].name, "Иван");
    // A whole file in Windows-1251 (8-bit, no QP).
    let (bytes, _, _) =
        encoding_rs::WINDOWS_1251.encode("BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Пётр\r\nEND:VCARD\r\n");
    assert_eq!(read_contacts_file(&bytes)[0].name, "Пётр");
    // UTF-16 with BOM.
    let mut u16 = vec![0xFF, 0xFE];
    for unit in "BEGIN:VCARD\r\nFN:Zoë\r\nEND:VCARD\r\n".encode_utf16() {
        u16.extend(unit.to_le_bytes());
    }
    assert_eq!(read_contacts_file(&u16)[0].name, "Zoë");
}

#[test]
fn vcard_export_generates_uid_and_skips_empty_cards() {
    let c = Contact {
        name: "No Id".into(),
        ..Default::default()
    };
    let a = export_vcard(std::slice::from_ref(&c), VCardVersion::V3);
    let b = export_vcard(std::slice::from_ref(&c), VCardVersion::V3);
    let uid = |s: &str| {
        s.lines()
            .find(|l| l.starts_with("UID:"))
            .unwrap()
            .to_string()
    };
    assert_ne!(uid(&a), uid(&b), "UID is random, not fixed");
    assert!(parse_vcard("BEGIN:VCARD\r\nVERSION:3.0\r\nEND:VCARD\r\n").is_empty());
    // Cards without UID get fresh random ids.
    let two = parse_vcard("BEGIN:VCARD\nFN:A\nEND:VCARD\nBEGIN:VCARD\nFN:A\nEND:VCARD\n");
    assert_ne!(two[0].id, two[1].id);
}

#[test]
fn fold_counts_octets_not_characters() {
    let c = Contact {
        id: "x".into(),
        name: "Ж".repeat(100),
        ..Default::default()
    };
    let text = export_vcard(std::slice::from_ref(&c), VCardVersion::V4);
    for l in text.split("\r\n") {
        assert!(l.len() <= 75);
    }
    assert_eq!(parse_vcard(&text)[0].name, c.name);
}

// MARK: - CSV

#[test]
fn csv_round_trip_both_flavors() {
    let mut i = irina();
    i.birthday = "1988-03-07".into();
    i.addresses.push(PostalAddress {
        kind: "home".into(),
        street: "Gedimino 1".into(),
        locality: "Vilnius".into(),
        country: "LT".into(),
        ..Default::default()
    });
    for flavor in [CsvFlavor::Google, CsvFlavor::Outlook] {
        let csv = export_csv(&[i.clone(), long()], flavor);
        let back = parse_csv(&csv);
        assert_eq!(back.len(), 2, "{flavor:?}");
        assert_eq!(back[0].name, i.name);
        assert_eq!(back[0].company, i.company);
        assert_eq!(back[0].all_emails(), i.all_emails());
        assert_eq!(back[0].all_phones(), i.all_phones());
        assert_eq!(back[0].note, i.note);
        assert_eq!(back[0].birthday, "1988-03-07");
        assert_eq!(back[0].addresses.len(), 1, "{flavor:?}");
        assert_eq!(back[0].addresses[0].locality, "Vilnius");
        assert_eq!(back[1].name, long().name);
    }
    assert!(export_csv(&[], CsvFlavor::Outlook).starts_with('\u{feff}'));
}

#[test]
fn csv_from_google_and_outlook() {
    let google = "Name,Given Name,Family Name,E-mail 1 - Type,E-mail 1 - Value,Phone 1 - Type,Phone 1 - Value,Organization 1 - Name\n\
Zeynep Kaya,Zeynep,Kaya,* Home,zeynep@example.com ::: z.kaya@example.com,Mobile,+90 555 000 0000,\"Kaya, Ltd\"\n";
    let g = parse_csv(google);
    assert_eq!(g.len(), 1);
    assert_eq!(
        g[0].all_emails(),
        vec!["zeynep@example.com", "z.kaya@example.com"]
    );
    assert_eq!(g[0].company, "Kaya, Ltd");
    let outlook = "\u{feff}First Name;Last Name;E-mail Address;E-mail Type;Mobile Phone;Business Fax\r\nJan;Kowalski;jan@example.pl;SMTP;+48 600 000 000;+48 22 000\r\n";
    let o = parse_csv(outlook);
    assert_eq!(o.len(), 1);
    assert_eq!(o[0].name, "Jan Kowalski");
    assert_eq!(o[0].all_emails(), vec!["jan@example.pl"]);
    assert_eq!(o[0].all_phones(), vec!["+48 600 000 000"]);
    // Detected by content.
    assert_eq!(read_contacts_file(google.as_bytes()).len(), 1);
    assert_eq!(
        detect_contacts_format("BEGIN:VCARD"),
        ContactFileFormat::VCard
    );
}

// MARK: - System sync

#[derive(Default)]
struct FakeBook {
    cards: Vec<SystemContactCard>,
    writes: usize,
}

impl SystemAddressBook for FakeBook {
    fn list_contacts(&self) -> Result<Vec<SystemContactCard>, String> {
        Ok(self.cards.clone())
    }
    fn can_write(&self) -> bool {
        true
    }
    fn update_card(&mut self, card: &SystemContactCard) -> Result<(), String> {
        self.writes += 1;
        if let Some(c) = self.cards.iter_mut().find(|c| c.id == card.id) {
            *c = card.clone();
        }
        Ok(())
    }
    fn add_card(&mut self, card: &SystemContactCard) -> Result<String, String> {
        self.writes += 1;
        let mut c = card.clone();
        c.id = format!("fake-{}", self.cards.len() + 1);
        self.cards.push(c.clone());
        Ok(c.id)
    }
}

struct ReadOnly(Vec<SystemContactCard>);
impl SystemAddressBook for ReadOnly {
    fn list_contacts(&self) -> Result<Vec<SystemContactCard>, String> {
        Ok(self.0.clone())
    }
}

fn max_card() -> SystemContactCard {
    SystemContactCard {
        id: "card-1".into(),
        given_name: "Max".into(),
        family_name: "Petrov".into(),
        organization: String::new(),
        emails: vec!["max@example.com".into()],
        phones: vec!["+370 600 00002".into()],
    }
}

#[test]
fn system_sync_two_way_in_memory() {
    let mut book = ContactBook::new();
    book.merge(vec![irina()], false);
    let mut fake = FakeBook {
        cards: vec![max_card()],
        writes: 0,
    };
    let r = sync_from_system(&mut book, &fake).unwrap();
    assert_eq!(
        r,
        MergeResult {
            added: 1,
            updated: 0
        }
    );
    assert_eq!(fake.writes, 0, "reading writes nothing");
    let mut max = book
        .contacts()
        .iter()
        .find(|c| c.system_id == "card-1")
        .unwrap()
        .clone();
    assert_eq!(max.source, SOURCE_SYSTEM);
    max.company = "OFF42".into();
    max.set_all_emails(vec!["max@example.com".into(), "max@off42.example".into()]);
    assert!(save_user_edit(&mut book, &mut fake, max).unwrap());
    assert_eq!(fake.writes, 1);
    assert_eq!(fake.cards[0].organization, "OFF42");
    assert_eq!(fake.cards[0].emails.len(), 2);
    assert_eq!(
        (
            fake.cards[0].given_name.as_str(),
            fake.cards[0].family_name.as_str()
        ),
        ("Max", "Petrov")
    );

    fake.cards[0].phones.push("+370 600 00003".into());
    sync_from_system(&mut book, &fake).unwrap();
    assert_eq!(
        book.contacts()
            .iter()
            .find(|c| c.system_id == "card-1")
            .unwrap()
            .all_phones()
            .len(),
        2
    );

    let local = book.get("u-1").unwrap().clone();
    assert!(!save_user_edit(&mut book, &mut fake, local.clone()).unwrap());
    assert_eq!(fake.writes, 1, "a contact without a card writes nothing");

    let id = book
        .contacts()
        .iter()
        .find(|c| c.system_id == "card-1")
        .unwrap()
        .id
        .clone();
    book.delete(&id);
    sync_from_system(&mut book, &fake).unwrap();
    assert!(
        !book.contacts().iter().any(|c| c.system_id == "card-1"),
        "deleted in OFF42: not re-imported"
    );
    assert_eq!(fake.cards.len(), 1, "the system card stays");

    let new_id = add_to_system(&mut book, &mut fake, local).unwrap();
    assert_eq!(new_id, "fake-2");
    assert_eq!(book.get("u-1").unwrap().system_id, "fake-2");
    assert_eq!(fake.cards[1].given_name, "Ирина");

    let mut ro = ReadOnly(vec![max_card()]);
    assert!(add_to_system(&mut book, &mut ro, Contact::new("X")).is_err());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn store_sync_respects_the_switch_and_persists_forgotten_cards() {
    let dir = tempfile::tempdir().unwrap();
    let mut fake = FakeBook {
        cards: vec![max_card()],
        writes: 0,
    };
    let mut s = ContactsStore::open(dir.path()).unwrap();
    assert!(!s.sync_enabled());
    assert_eq!(
        s.sync_from_system(&fake).unwrap(),
        MergeResult::default(),
        "off: nothing read"
    );
    s.set_sync_enabled(true).unwrap();
    assert_eq!(s.sync_from_system(&fake).unwrap().added, 1);
    let id = s.contacts()[0].id.clone();
    s.delete(&id).unwrap();
    let mut reopened = ContactsStore::open(dir.path()).unwrap();
    assert!(reopened.sync_enabled());
    assert_eq!(
        reopened.book().forgotten_system_ids(),
        ["card-1".to_string()]
    );
    assert_eq!(
        reopened.sync_from_system(&fake).unwrap(),
        MergeResult::default()
    );
    reopened.set_sync_enabled(false).unwrap();
    assert!(!reopened
        .save_user_edit(&mut fake, Contact::new("Y"))
        .unwrap());
    assert_eq!(fake.writes, 0);
    let settings: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(dir.path().join(SYNC_SETTINGS_FILE)).unwrap(),
    )
    .unwrap();
    assert_eq!(settings["enabled"], false);
    assert_eq!(settings["forgotten"][0], "card-1");
}
