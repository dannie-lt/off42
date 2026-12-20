//! Window-free checks of pane apps: walk a `Screen`, find buttons, rows and texts, and drive events the way a host
//! would (running `Picked`/`Confirmed` answers is left to the test).
use crate::*;

/// Every visible string of a screen (titles, rows, texts, bubbles, calendar items, wall cards, dialog), in order.
pub fn texts(screen: &Screen) -> Vec<String> {
    let mut out = vec![screen.title.clone(), screen.top.title.clone(), screen.top.subtitle.clone(), screen.status.clone()];
    for menu in &screen.menus {
        out.push(menu.title.clone());
        out.extend(menu.items.iter().map(|i| i.label.clone()));
    }
    out.extend(screen.top.nav.iter().chain(&screen.top.actions).map(|b| b.label.clone()));
    if let Some(s) = &screen.top.segmented {
        out.extend(s.items.iter().cloned());
    }
    for group in &screen.strip {
        out.extend(group.iter().map(|b| b.label.clone()));
    }
    for column in [&screen.sidebar, &screen.list, &screen.detail] {
        for block in column.blocks.iter().chain(&column.footer) {
            block_texts(block, &mut out);
        }
    }
    if let Some(dialog) = &screen.dialog {
        out.push(dialog.title.clone());
        for block in &dialog.blocks {
            block_texts(block, &mut out);
        }
        out.extend(dialog.buttons.iter().map(|b| b.label.clone()));
    }
    out.retain(|s| !s.is_empty());
    out
}

fn spans(paragraphs: &[Paragraph], out: &mut Vec<String>) {
    for p in paragraphs {
        out.push(p.spans.iter().map(|s| s.text.as_str()).collect());
    }
}

fn block_texts(block: &Block, out: &mut Vec<String>) {
    match block {
        Block::Heading { text, .. } | Block::Text { text, .. } | Block::Label { text } => out.push(text.clone()),
        Block::Rich { paragraphs, .. } => spans(paragraphs, out),
        Block::Person { title, subtitle, actions, .. } => {
            out.push(title.clone());
            out.push(subtitle.clone());
            out.extend(actions.iter().map(|b| b.label.clone()));
        }
        Block::Buttons { buttons } | Block::Chips { chips: buttons } => out.extend(buttons.iter().map(|b| b.label.clone())),
        Block::Tabs(s) => out.extend(s.items.iter().cloned()),
        Block::List { rows, empty, .. } => {
            if rows.is_empty() {
                out.push(empty.clone());
            }
            for r in rows {
                out.extend([r.title.clone(), r.subtitle.clone(), r.detail.clone(), r.trailing.clone()]);
            }
        }
        Block::Cards { cards } => {
            for c in cards {
                out.extend([c.title.clone(), c.subtitle.clone()]);
                out.extend(c.actions.iter().map(|b| b.label.clone()));
            }
        }
        Block::Form { fields, .. } => {
            for f in fields {
                out.push(f.label.clone());
                match &f.kind {
                    FieldKind::Text { value, .. } | FieldKind::Date { value } | FieldKind::Time { value } => {
                        out.push(value.clone())
                    }
                    FieldKind::Choice { options, selected } => out.push(options.get(*selected).cloned().unwrap_or_default()),
                    FieldKind::Note { text } => out.push(text.clone()),
                    FieldKind::Toggle { .. } => {}
                }
            }
        }
        Block::Editor { input, .. } => out.push(input.value.clone()),
        Block::Input { input, buttons } => {
            out.push(input.value.clone());
            out.extend(buttons.iter().map(|b| b.label.clone()));
        }
        Block::Chat { bubbles, .. } => {
            for b in bubbles {
                out.extend([b.author.clone(), b.text.clone(), b.time.clone(), b.status.clone()]);
                if let Some(c) = &b.attachment {
                    out.push(c.title.clone());
                }
            }
        }
        Block::Calendar(view) => {
            out.extend(view.columns.iter().map(|c| c.label.clone()));
            out.extend(view.weekdays.iter().cloned());
            out.extend(view.all_day.iter().chain(&view.timed).chain(&view.chips).map(|i| i.title.clone()));
        }
        Block::MiniMonth(m) => out.push(m.title.clone()),
        Block::Wall(w) => {
            for c in &w.cards {
                out.push(c.title.clone());
                spans(&c.body, out);
            }
            out.extend(w.groups.iter().map(|g| g.title.clone()));
        }
        Block::Empty { title, text, button, .. } => {
            out.extend([title.clone(), text.clone()]);
            if let Some(b) = button {
                out.push(b.label.clone());
            }
        }
        Block::Divider => {}
    }
}

/// Whether some visible string contains `needle`.
pub fn shows(screen: &Screen, needle: &str) -> bool {
    texts(screen).iter().any(|t| t.contains(needle))
}

/// All blocks of all columns and the dialog.
pub fn blocks(screen: &Screen) -> Vec<&Block> {
    let mut out: Vec<&Block> = Vec::new();
    for column in [&screen.sidebar, &screen.list, &screen.detail] {
        out.extend(column.blocks.iter().chain(&column.footer));
    }
    if let Some(d) = &screen.dialog {
        out.extend(d.blocks.iter());
    }
    out
}

/// Every button on the screen (top bar, strip, blocks, cards, dialog) and every menu item as a button.
pub fn buttons(screen: &Screen) -> Vec<Button> {
    let mut out: Vec<Button> = screen.top.nav.iter().chain(&screen.top.actions).cloned().collect();
    for group in &screen.strip {
        out.extend(group.iter().cloned());
    }
    for block in blocks(screen) {
        match block {
            Block::Person { actions, .. } => out.extend(actions.iter().cloned()),
            Block::Buttons { buttons } | Block::Chips { chips: buttons } | Block::Input { buttons, .. } => {
                out.extend(buttons.iter().cloned())
            }
            Block::Cards { cards } => {
                for c in cards {
                    out.extend(c.actions.iter().cloned());
                }
            }
            Block::Empty { button: Some(b), .. } => out.push(b.clone()),
            Block::MiniMonth(m) => out.extend([m.prev.clone(), m.next.clone()]),
            _ => {}
        }
    }
    if let Some(d) = &screen.dialog {
        out.extend(d.buttons.iter().cloned());
    }
    for menu in &screen.menus {
        for item in &menu.items {
            out.push(Button { id: item.id.clone(), label: item.label.clone(), enabled: item.enabled, ..Default::default() });
        }
    }
    out
}

/// The button or menu item with this id.
pub fn button(screen: &Screen, id: &str) -> Option<Button> {
    buttons(screen).into_iter().find(|b| b.id == id)
}

/// Rows of the list with this id.
pub fn rows<'a>(screen: &'a Screen, list: &str) -> Vec<&'a Row> {
    blocks(screen)
        .into_iter()
        .filter_map(|b| match b {
            Block::List { id, rows, .. } if id == list => Some(rows.iter().collect::<Vec<_>>()),
            _ => None,
        })
        .flatten()
        .collect()
}

/// The form field with this id (in any form or the dialog).
pub fn field<'a>(screen: &'a Screen, id: &str) -> Option<&'a Field> {
    blocks(screen).into_iter().find_map(|b| match b {
        Block::Form { fields, .. } => fields.iter().find(|f| f.id == id),
        _ => None,
    })
}

/// Click an enabled button or menu item by id; panics when it is missing or disabled (a test bug or a regression).
pub fn click(app: &mut dyn PaneApp, id: &str) -> Vec<Effect> {
    let screen = app.screen();
    match button(&screen, id) {
        Some(b) if b.enabled => app.event(Event::Click(id.into())),
        Some(_) => panic!("button {id} is disabled"),
        None => panic!("no button {id}; buttons: {:?}", buttons(&screen).iter().map(|b| b.id.clone()).collect::<Vec<_>>()),
    }
}

/// Type into a field or input (whole value).
pub fn type_text(app: &mut dyn PaneApp, id: &str, value: &str) -> Vec<Effect> {
    app.event(Event::Text { id: id.into(), value: value.into() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walks_columns_dialog_and_menus() {
        let screen = Screen {
            menus: vec![Menu { title: "File".into(), items: vec![MenuItem::new("new", "New").enabled(false)] }],
            sidebar: Column::new(200, vec![Block::List { id: "folders".into(), rows: vec![Row::new("inbox", "Inbox")], empty: "None".into() }]),
            detail: Column::new(0, vec![Block::buttons(vec![Button::new("reply", "Reply")])]),
            dialog: Some(Dialog { id: "d".into(), title: "Account".into(), blocks: vec![Block::Form { id: "f".into(), fields: vec![Field::text("email", "Email", "a@b")] }], buttons: vec![], width: 0 }),
            ..Default::default()
        };
        assert!(shows(&screen, "Inbox") && shows(&screen, "Account") && shows(&screen, "a@b"));
        assert_eq!(rows(&screen, "folders").len(), 1);
        assert!(button(&screen, "reply").unwrap().enabled);
        assert!(!button(&screen, "new").unwrap().enabled);
        assert!(field(&screen, "email").is_some());
    }
}
