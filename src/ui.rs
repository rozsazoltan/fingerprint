//! The Rune desktop interface: one window, one selected reader, and every action the backend
//! exposes. Visual language: warm graphite, acid-lime primary, calm mint signal, coral danger.

use crate::app::App;

use rune::{
    col, el, row, spacer, text, AppSpec, Color, Cx, El, Key, KeyEvent, ScrollSpec, TextStyle, Tx,
    WakeKey,
};
use std::{cell::RefCell, time::Duration};

// ------------------------------------------------------------------ type

const DISPLAY: TextStyle = TextStyle::new(28.0, 700.0).lh(32.0).tracking(-0.6);
const CARD_TITLE: TextStyle = TextStyle::new(21.0, 700.0).lh(25.0).tracking(-0.3);
const BRAND: TextStyle = TextStyle::new(20.0, 700.0).lh(24.0).tracking(-0.4);
const ITEM: TextStyle = TextStyle::new(14.0, 600.0).lh(18.0);
const BODY: TextStyle = TextStyle::new(13.0, 500.0).lh(18.0);
const SMALL: TextStyle = TextStyle::new(12.0, 500.0).lh(17.0);
const OVERLINE: TextStyle = TextStyle::new(10.5, 700.0).lh(14.0).tracking(1.25);
const MONO: TextStyle = TextStyle::new(11.0, 600.0).mono().tracking(0.5);
const BTN: TextStyle = TextStyle::new(12.5, 600.0).lh(16.0);
const BTN_SMALL: TextStyle = TextStyle::new(11.5, 600.0).lh(15.0);

// ------------------------------------------------------------------ palette

struct Palette {
    bg: Color,
    panel: Color,
    panel2: Color,
    line: Color,
    text: Color,
    muted: Color,
    faint: Color,
    accent: Color,
    accent_ink: Color,
    signal: Color,
    signal_ink: Color,
    danger: Color,
    danger_ink: Color,
    input: Color,
    hover: Color,
}

fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            bg: Color::srgb(0x0B0E11),
            panel: Color::srgb(0x12171E),
            panel2: Color::srgb(0x1A212B),
            line: Color::srgb(0x29323D),
            text: Color::srgb(0xF3EFE6),
            muted: Color::srgb(0x9AA5B1),
            faint: Color::srgb(0x66727E),
            accent: Color::srgb(0xD7FF5A),
            accent_ink: Color::srgb(0x101605),
            signal: Color::srgb(0x6FE7C8),
            signal_ink: Color::srgb(0x061711),
            danger: Color::srgb(0xFF7B6B),
            danger_ink: Color::srgb(0x1C0705),
            input: Color::srgb(0x0D1217),
            hover: Color::srgb(0x202833),
        }
    } else {
        Palette {
            bg: Color::srgb(0xEFEAE0),
            panel: Color::srgb(0xFBF9F4),
            panel2: Color::srgb(0xF3EEE4),
            line: Color::srgb(0xD8D0C1),
            text: Color::srgb(0x171A1D),
            muted: Color::srgb(0x5B646D),
            faint: Color::srgb(0x8A9097),
            accent: Color::srgb(0x2E5B2A),
            accent_ink: Color::srgb(0xFFFFFF),
            signal: Color::srgb(0x0D7258),
            signal_ink: Color::srgb(0xFFFFFF),
            danger: Color::srgb(0xB43A2F),
            danger_ink: Color::srgb(0xFFFFFF),
            input: Color::srgb(0xFFFFFF),
            hover: Color::srgb(0xE8E2D6),
        }
    }
}

// ------------------------------------------------------------------ view-local state

struct RenameDraft {
    slot: u8,
    draft: String,
}

struct Local {
    add_draft: String,
    rename: Option<RenameDraft>,
    pending_delete: Option<(u8, String)>,
    last_selected: usize,
}

impl Local {
    const fn new() -> Self {
        Self {
            add_draft: String::new(),
            rename: None,
            pending_delete: None,
            last_selected: usize::MAX,
        }
    }

    fn reset(&mut self) {
        self.add_draft.clear();
        self.rename = None;
        self.pending_delete = None;
        self.last_selected = usize::MAX;
    }
}

thread_local! {
    static LOCAL: RefCell<Local> = const { RefCell::new(Local::new()) };
}

struct LocalView {
    add_draft: String,
    rename_slot: Option<u8>,
    rename_draft: String,
    pending_delete: Option<(u8, String)>,
}

fn sync_local(s: &App) -> LocalView {
    LOCAL.with(|cell| {
        let mut l = cell.borrow_mut();
        if l.last_selected != s.selected {
            l.last_selected = s.selected;
            l.add_draft.clear();
            l.rename = None;
            l.pending_delete = None;
        }
        if let Some(r) = &l.rename {
            if !s.prints.iter().any(|(slot, _)| *slot == r.slot) {
                l.rename = None;
            }
        }
        if let Some((slot, _)) = &l.pending_delete {
            if !s.prints.iter().any(|(id, _)| id == slot) {
                l.pending_delete = None;
            }
        }
        LocalView {
            add_draft: l.add_draft.clone(),
            rename_slot: l.rename.as_ref().map(|r| r.slot),
            rename_draft: l
                .rename
                .as_ref()
                .map(|r| r.draft.clone())
                .unwrap_or_default(),
            pending_delete: l.pending_delete.clone(),
        }
    })
}

fn clear_transient() {
    LOCAL.with(|cell| {
        let mut l = cell.borrow_mut();
        l.rename = None;
        l.pending_delete = None;
    });
}

fn open_rename(slot: u8, name: String) {
    LOCAL.with(|cell| {
        let mut l = cell.borrow_mut();
        l.rename = Some(RenameDraft { slot, draft: name });
        l.pending_delete = None;
    });
}

fn clear_rename() {
    LOCAL.with(|cell| cell.borrow_mut().rename = None);
}

fn request_delete(slot: u8, name: String) {
    LOCAL.with(|cell| {
        let mut l = cell.borrow_mut();
        l.pending_delete = Some((slot, name));
        l.rename = None;
    });
}

fn clear_delete() {
    LOCAL.with(|cell| cell.borrow_mut().pending_delete = None);
}

// ------------------------------------------------------------------ entry

pub fn run() {
    LOCAL.with(|cell| cell.borrow_mut().reset());
    rune::run(AppSpec::<App> {
        title: "Fingerprint".into(),
        size: (1060.0, 760.0),
        min_size: Some((900.0, 640.0)),
        poll: Some(poll),
        ..AppSpec::new("Fingerprint", (1060.0, 760.0), App::new, view)
    });
}

/// Background work finishes on worker threads; poll the channel and keep a light timer alive so
/// the window also notices later completion the moment it lands.
fn poll(s: &mut App, _now: f64, tx: &mut Tx) -> bool {
    let changed = s.poll();
    let wait = if s.busy || s.cancellable { 70 } else { 250 };
    tx.wake_after_key(WakeKey::new(1), Duration::from_millis(wait));
    changed
}

fn view(s: &App, cx: &mut Cx<App>) -> El {
    let p = palette(cx.system_dark());
    let lv = sync_local(s);
    col()
        .key("root")
        .w_full()
        .h_full()
        .fill(p.bg)
        .child(header(s, &p))
        .child(
            el().key("header-rule")
                .w_full()
                .h(1.0)
                .fill(p.line)
                .a11y_hidden(),
        )
        .child(
            row()
                .key("body")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .child(sidebar(s, &p, &lv))
                .child(
                    el().key("sidebar-rule")
                        .w(1.0)
                        .h_full()
                        .fill(p.line)
                        .a11y_hidden(),
                )
                .child(main_panel(s, &p, &lv)),
        )
}

// ------------------------------------------------------------------ header

fn header(s: &App, p: &Palette) -> El {
    let mut right = row().gap(12.0).center_y();
    if s.demo {
        right = right.child(chip("DEMO DATA", p.accent_ink, p.accent));
    }
    right = right
        .child(status_pill(s, p))
        .child(el().w(1.0).h(32.0).fill(p.line).a11y_hidden())
        .child(stat("READERS", s.readers.len().to_string(), p))
        .child(stat("PRINTS", s.prints.len().to_string(), p));

    row()
        .key("header")
        .w_full()
        .h(88.0)
        .px(28.0)
        .gap(14.0)
        .center_y()
        .fill(p.panel)
        .gradient(p.panel, p.panel.mix(p.accent, 0.025))
        .child(logo(p))
        .child(
            col()
                .key("brand")
                .gap(2.0)
                .child(text("Fingerprint").font(BRAND).color(p.text))
                .child(
                    text("LOCAL BIOMETRIC MANAGER")
                        .font(OVERLINE)
                        .color(p.muted),
                ),
        )
        .child(spacer())
        .child(right)
}

fn logo(p: &Palette) -> El {
    col()
        .key("logo")
        .size(42.0, 42.0)
        .radius(12.0)
        .fill(p.accent)
        .center()
        .gap(4.0)
        .a11y_hidden()
        .child(el().w(20.0).h(3.0).radius(1.5).fill(p.accent_ink))
        .child(el().w(13.0).h(3.0).radius(1.5).fill(p.accent_ink))
        .child(el().w(20.0).h(3.0).radius(1.5).fill(p.accent_ink))
        .child(el().w(16.0).h(3.0).radius(1.5).fill(p.accent_ink))
}

fn stat(label: &str, value: String, p: &Palette) -> El {
    col()
        .gap(1.0)
        .child(
            text(value)
                .font(TextStyle::new(18.0, 700.0).lh(22.0))
                .color(p.text),
        )
        .child(text(label).font(OVERLINE).color(p.muted))
}

fn status_pill(s: &App, p: &Palette) -> El {
    let (label, bg, ink) = if s.busy {
        ("WORKING", p.accent.alpha(0.16), p.accent)
    } else {
        ("IDLE", p.panel2, p.muted)
    };
    row()
        .key("status-pill")
        .role("status")
        .label(format!("Status: {label}"))
        .h(28.0)
        .px(10.0)
        .gap(6.0)
        .center_y()
        .radius(14.0)
        .fill(bg)
        .child(el().size(6.0, 6.0).radius(3.0).fill(ink).a11y_hidden())
        .child(text(label).font(MONO).color(ink))
}

fn chip(label: &str, fg: Color, bg: Color) -> El {
    row()
        .h(24.0)
        .px(9.0)
        .gap(6.0)
        .center_y()
        .radius(12.0)
        .fill(bg)
        .child(el().size(6.0, 6.0).radius(3.0).fill(fg).a11y_hidden())
        .child(text(label.to_string()).font(MONO).color(fg))
}

// ------------------------------------------------------------------ sidebar

fn sidebar(s: &App, p: &Palette, _lv: &LocalView) -> El {
    let mut list = col()
        .key("reader-list")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(6.0)
        .scroll(ScrollSpec::default())
        .role("tablist")
        .label("Fingerprint readers");

    if s.readers.is_empty() {
        list = list.child(
            col()
                .key("readers-empty")
                .w_full()
                .gap(6.0)
                .px(14.0)
                .py(14.0)
                .radius(12.0)
                .fill(p.panel2)
                .border(1.0, p.line)
                .child(text("No readers connected").font(ITEM).color(p.text))
                .child(
                    text("Connect a fingerprint reader, then refresh the list.")
                        .font(SMALL)
                        .color(p.muted)
                        .wrap(),
                ),
        );
    } else {
        for (i, name) in s.readers.iter().enumerate() {
            list = list.child(reader_item(i, name, s, p));
        }
    }

    let note_title = if s.demo {
        "Demo mode"
    } else {
        "Stored locally"
    };
    let note_body = if s.demo {
        "Simulated fingerprint data. No hardware is touched."
    } else {
        "Name labels stay on this PC. Fingerprints remain on the reader."
    };

    col()
        .key("sidebar")
        .w(286.0)
        .h_full()
        .min_h(0.0)
        .px(18.0)
        .py(20.0)
        .gap(12.0)
        .fill(p.panel)
        .gradient(p.panel, p.panel.mix(p.bg, 0.30))
        .child(
            row()
                .key("readers-head")
                .w_full()
                .gap(8.0)
                .center_y()
                .child(text("READERS").font(OVERLINE).color(p.muted))
                .child(spacer())
                .child(
                    text(format!("{:02}", s.readers.len()))
                        .font(MONO)
                        .color(p.faint),
                ),
        )
        .child(list)
        .child(
            col()
                .key("local-note")
                .w_full()
                .gap(4.0)
                .px(12.0)
                .py(10.0)
                .radius(12.0)
                .fill(p.panel2)
                .border(1.0, p.line)
                .child(text(note_title).font(ITEM).color(p.text))
                .child(text(note_body).font(SMALL).color(p.muted).wrap()),
        )
        .child(button(
            "refresh-readers",
            "Refresh readers",
            ButtonKind::Secondary,
            p,
            s.busy,
            |s| s.refresh(),
        ))
}

fn reader_item(i: usize, name: &String, s: &App, p: &Palette) -> El {
    let on = i == s.selected;
    let ink = if on { p.accent_ink } else { p.text };
    let mut item = row()
        .key(format!("reader-{i}"))
        .role("tab")
        .label(format!("Reader {name}"))
        .description("Select this fingerprint reader")
        .checked(on)
        .focusable(!s.busy)
        .w_full()
        .h(50.0)
        .px(12.0)
        .gap(10.0)
        .center_y()
        .radius(12.0)
        .fill(if on { p.accent } else { Color::TRANSPARENT })
        .hover_fill(if on {
            p.accent.mix(Color::WHITE, 0.10)
        } else {
            p.hover
        })
        .press_fill(if on {
            p.accent.mix(Color::BLACK, 0.10)
        } else {
            p.line
        })
        .child(
            el().size(26.0, 26.0)
                .radius(8.0)
                .center()
                .fill(if on {
                    p.accent_ink.alpha(0.16)
                } else {
                    p.panel2
                })
                .a11y_hidden()
                .child(text(format!("{:02}", i + 1)).font(MONO).color(if on {
                    p.accent_ink
                } else {
                    p.muted
                })),
        )
        .child(text(name).font(ITEM).color(ink).grow(1.0).a11y_hidden());

    if on {
        item = item.child(
            el().size(8.0, 8.0)
                .radius(4.0)
                .fill(p.accent_ink)
                .a11y_hidden(),
        );
    }

    if s.busy {
        item.disabled(true).opacity(0.65)
    } else {
        item.disabled(false).on_press(move |s: &mut App| {
            clear_transient();
            s.select(i);
        })
    }
}

// ------------------------------------------------------------------ main

fn main_panel(s: &App, p: &Palette, lv: &LocalView) -> El {
    let mut layout = col()
        .key("main")
        .grow(1.0)
        .h_full()
        .min_h(0.0)
        .px(28.0)
        .py(22.0)
        .gap(16.0)
        .fill(p.bg)
        .gradient(p.bg, p.bg.mix(p.accent, 0.045))
        .child(hero(s, p))
        .child(session_card(s, p))
        .child(section_head(s, p))
        .child(add_row(s, p, lv));
    if let Some(confirm) = pending_delete(s, p, lv) {
        layout = layout.child(confirm);
    }
    layout.child(prints_list(s, p, lv))
}

fn selected_reader(s: &App) -> Option<&String> {
    s.readers.get(s.selected)
}

fn hero(s: &App, p: &Palette) -> El {
    let reader = selected_reader(s);
    let title = reader
        .cloned()
        .unwrap_or_else(|| "No reader selected".to_string());
    let title_color = if reader.is_some() { p.text } else { p.muted };
    let subtitle = if reader.is_some() {
        format!("Reader {} of {}", s.selected + 1, s.readers.len())
    } else if s.readers.is_empty() {
        "Connect a reader, then use Refresh readers.".to_string()
    } else {
        "Choose a reader from the list on the left.".to_string()
    };
    let can_test = reader.is_some() && !s.busy;

    row()
        .key("hero")
        .w_full()
        .gap(16.0)
        .center_y()
        .child(
            col()
                .key("hero-title")
                .grow(1.0)
                .gap(4.0)
                .child(text("SELECTED READER").font(OVERLINE).color(p.muted))
                .child(text(title).font(DISPLAY).color(title_color).wrap())
                .child(text(subtitle).font(BODY).color(p.muted).wrap()),
        )
        .child(
            row()
                .key("test-actions")
                .gap(8.0)
                .center_y()
                .child(button(
                    "test-once",
                    "Test once",
                    ButtonKind::Primary,
                    p,
                    !can_test,
                    |s| s.test(false),
                ))
                .child(button(
                    "test-continuous",
                    "Continuous",
                    ButtonKind::Secondary,
                    p,
                    !can_test,
                    |s| s.test(true),
                ))
                .child(button(
                    "cancel-test",
                    "Cancel",
                    ButtonKind::DangerQuiet,
                    p,
                    !s.cancellable,
                    |s| s.cancel(),
                )),
        )
}

fn matched_name(s: &App, slot: u8) -> Option<&str> {
    s.prints
        .iter()
        .find(|(id, _)| *id == slot)
        .map(|(_, name)| name.as_str())
}

fn session_card(s: &App, p: &Palette) -> El {
    let matched = s.matched;
    let result_title = if matched.is_some() {
        "Fingerprint matched"
    } else if s.busy {
        "Listening for a finger"
    } else {
        "No active match"
    };
    let result_ink = if matched.is_some() {
        p.signal
    } else if s.busy {
        p.accent
    } else {
        p.text
    };
    let detail = if let Some(slot) = matched {
        let name = matched_name(s, slot).unwrap_or("Enrolled fingerprint");
        format!("{name} · slot {slot:02}")
    } else if s.status.trim().is_empty() {
        "Ready.".to_string()
    } else {
        s.status.clone()
    };
    let side_chip = if matched.is_some() {
        chip("MATCH", p.signal_ink, p.signal)
    } else if s.busy {
        chip("LIVE", p.accent_ink, p.accent)
    } else {
        chip("IDLE", p.muted, p.panel2)
    };

    let mut card = col()
        .key("session-card")
        .w_full()
        .gap(14.0)
        .px(20.0)
        .py(18.0)
        .radius(18.0)
        .fill(p.panel)
        .gradient(
            p.panel,
            p.panel
                .mix(if matched.is_some() { p.signal } else { p.bg }, 0.10),
        )
        .border(
            1.0,
            if matched.is_some() {
                p.signal.alpha(0.55)
            } else {
                p.line
            },
        )
        .child(
            row()
                .key("session-main")
                .w_full()
                .gap(14.0)
                .center_y()
                .child(result_orb(matched.is_some(), s.busy, p))
                .child(
                    col()
                        .key("session-copy")
                        .grow(1.0)
                        .gap(4.0)
                        .child(text("LIVE RESULT").font(OVERLINE).color(p.muted))
                        .child(text(result_title).font(CARD_TITLE).color(result_ink))
                        .child(text(detail).font(BODY).color(p.muted).wrap()),
                )
                .child(side_chip),
        );

    if s.busy || !s.progress.trim().is_empty() {
        let message = if s.progress.trim().is_empty() {
            "Working…".to_string()
        } else {
            s.progress.clone()
        };
        let ratio = if s.busy {
            progress_ratio(&message).unwrap_or(0.34)
        } else {
            progress_ratio(&message).unwrap_or(1.0)
        };
        card = card.child(
            col()
                .key("progress")
                .w_full()
                .gap(7.0)
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .center_y()
                        .child(text("PROGRESS").font(OVERLINE).color(p.muted))
                        .child(spacer())
                        .child(text(message.clone()).font(MONO).color(p.accent)),
                )
                .child(progress_bar(ratio, &message, p)),
        );
    }

    card
}

fn result_orb(matched: bool, busy: bool, p: &Palette) -> El {
    let ring = if matched {
        p.signal
    } else if busy {
        p.accent
    } else {
        p.line
    };
    let dot = if matched {
        p.signal
    } else if busy {
        p.accent
    } else {
        p.faint
    };
    el().size(46.0, 46.0)
        .radius(23.0)
        .center()
        .fill(p.panel2)
        .border(2.0, ring)
        .a11y_hidden()
        .child(
            el().size(
                if matched { 18.0 } else { 14.0 },
                if matched { 18.0 } else { 14.0 },
            )
            .radius(9.0)
            .fill(dot),
        )
}

fn progress_ratio(message: &str) -> Option<f32> {
    if let Some(v) = percent_ratio(message) {
        return Some(v);
    }
    for token in message.split_whitespace() {
        let token = token.trim_matches(|c: char| !c.is_ascii_digit() && c != '/' && c != '.');
        let Some((left, right)) = token.split_once('/') else {
            continue;
        };
        let (Ok(a), Ok(b)) = (left.parse::<f32>(), right.parse::<f32>()) else {
            continue;
        };
        if b > 0.0 {
            return Some((a / b).clamp(0.0, 1.0));
        }
    }
    None
}

fn percent_ratio(text: &str) -> Option<f32> {
    let mut num = String::new();
    let mut saw_percent = false;
    for ch in text.chars() {
        if ch.is_ascii_digit() || (ch == '.' && !num.contains('.')) {
            num.push(ch);
        } else if !num.is_empty() {
            if ch == '%' {
                saw_percent = true;
            }
            break;
        }
    }
    if !saw_percent {
        return None;
    }
    let v: f32 = num.parse().ok()?;
    Some((v / 100.0).clamp(0.0, 1.0))
}

fn progress_bar(ratio: f32, label: &str, p: &Palette) -> El {
    let r = ratio.clamp(0.02, 1.0);
    row()
        .key("progress-track")
        .w_full()
        .h(6.0)
        .radius(3.0)
        .clip_rounded(3.0)
        .fill(p.panel2)
        .role("progressbar")
        .label("Operation progress")
        .a11y_value(label.to_string())
        .child(
            el().h_full()
                .grow(r)
                .fill(p.accent)
                .radius(3.0)
                .a11y_hidden(),
        )
        .child(el().h_full().grow((1.0 - r).max(0.0)).a11y_hidden())
}

fn section_head(s: &App, p: &Palette) -> El {
    let title = if selected_reader(s).is_some() {
        "Fingerprints on this reader"
    } else {
        "Fingerprints"
    };
    row()
        .key("prints-head")
        .w_full()
        .gap(10.0)
        .center_y()
        .child(
            col()
                .gap(2.0)
                .grow(1.0)
                .child(text("ENROLLED FINGERPRINTS").font(OVERLINE).color(p.muted))
                .child(
                    text(title)
                        .font(TextStyle::new(16.0, 700.0).lh(20.0))
                        .color(p.text),
                ),
        )
        .child(chip(&format!("{:02}", s.prints.len()), p.muted, p.panel2))
}

fn add_row(s: &App, p: &Palette, lv: &LocalView) -> El {
    let has_reader = selected_reader(s).is_some();
    let can_add = has_reader && !s.busy && !lv.add_draft.trim().is_empty();
    let placeholder = if !has_reader {
        "Select a reader first"
    } else if s.busy {
        "Wait for the current operation to finish"
    } else {
        "Name this fingerprint…"
    };
    row()
        .key("add-row")
        .w_full()
        .gap(8.0)
        .center_y()
        .child(
            input_field(
                "add-input",
                &lv.add_draft,
                placeholder,
                "New fingerprint name",
                "Type a name for the fingerprint to enroll",
                s.busy || !has_reader,
                p,
                handle_add_key,
            )
            .grow(1.0),
        )
        .child(button(
            "add-fingerprint",
            "Add fingerprint",
            ButtonKind::Primary,
            p,
            !can_add,
            submit_add,
        ))
}

fn pending_delete(s: &App, p: &Palette, lv: &LocalView) -> Option<El> {
    let (slot, name) = lv.pending_delete.as_ref()?;
    let card = row()
        .key("delete-confirm")
        .w_full()
        .gap(12.0)
        .center_y()
        .px(14.0)
        .py(12.0)
        .radius(14.0)
        .fill(p.danger.alpha(0.10))
        .border(1.0, p.danger.alpha(0.45))
        .child(
            el()
                .size(28.0, 28.0)
                .radius(14.0)
                .center()
                .fill(p.danger.alpha(0.18))
                .a11y_hidden()
                .child(text("!").font(ITEM).color(p.danger)),
        )
        .child(
            col()
                .grow(1.0)
                .gap(2.0)
                .child(
                    text(format!("Delete \"{name}\" from slot {slot:02}?"))
                        .font(ITEM)
                        .color(p.text),
                )
                .child(
                    text("This permanently removes the fingerprint from the reader. It cannot be undone.")
                        .font(SMALL)
                        .color(p.muted)
                        .wrap(),
                ),
        )
        .child(button("delete-keep", "Keep", ButtonKind::Secondary, p, false, |_| {
            clear_delete();
        }))
        .child(button(
            "delete-confirm-button",
            "Delete fingerprint",
            ButtonKind::Danger,
            p,
            s.busy,
            |s| {
                let pending = LOCAL.with(|cell| cell.borrow_mut().pending_delete.take());
                if let Some((slot, _)) = pending {
                    s.delete(slot);
                }
            },
        ));
    Some(card)
}

fn prints_list(s: &App, p: &Palette, lv: &LocalView) -> El {
    if selected_reader(s).is_none() {
        return empty_prints(
            "Select a reader",
            "Its enrolled fingerprints will appear here.",
            p,
        )
        .key("prints-no-reader");
    }
    if s.prints.is_empty() {
        return empty_prints(
            "No fingerprints enrolled",
            "Type a name above and choose Add fingerprint to enroll one.",
            p,
        )
        .key("prints-empty");
    }

    let mut list = col().key("prints-list-inner").w_full().gap(8.0);
    for (slot, name) in &s.prints {
        list = list.child(print_row(*slot, name, s, p, lv));
    }
    col()
        .key("prints-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .clip_rounded(10.0)
        .scroll(ScrollSpec::default())
        .child(list)
}

fn empty_prints(title: &str, body: &str, p: &Palette) -> El {
    col()
        .key("prints-empty-card")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(6.0)
        .center()
        .px(20.0)
        .py(22.0)
        .radius(16.0)
        .fill(p.panel.alpha(0.55))
        .border(1.0, p.line)
        .child(text(title).font(ITEM).color(p.text))
        .child(text(body).font(SMALL).color(p.muted).wrap())
}

fn print_row(slot: u8, name: &String, s: &App, p: &Palette, lv: &LocalView) -> El {
    if lv.rename_slot == Some(slot) {
        return rename_card(slot, s, p, lv);
    }

    let matched = s.matched == Some(slot);
    let row_fill = if matched {
        p.signal.alpha(0.12)
    } else {
        p.panel
    };
    let row_line = if matched {
        p.signal.alpha(0.65)
    } else {
        p.line
    };
    let rename_name = name.clone();
    let delete_name = name.clone();

    let mut card = row()
        .key(format!("print-{slot}"))
        .w_full()
        .h(58.0)
        .px(12.0)
        .gap(10.0)
        .center_y()
        .radius(14.0)
        .fill(row_fill)
        .border(1.0, row_line)
        .hover_fill(if matched {
            p.signal.alpha(0.16)
        } else {
            p.panel2
        })
        .child(slot_badge(slot, matched, p))
        .child(
            col()
                .key("print-copy")
                .grow(1.0)
                .gap(2.0)
                .child(text(name).font(ITEM).color(p.text).grow(1.0))
                .child(
                    text(format!("Slot {slot:02}"))
                        .font(MONO)
                        .color(if matched { p.signal } else { p.muted }),
                ),
        );

    if matched {
        card = card.child(chip("MATCH", p.signal_ink, p.signal));
    }

    card = card
        .child(small_button(
            &format!("rename-{slot}"),
            "Rename",
            ButtonKind::Quiet,
            p,
            s.busy,
            move |_| open_rename(slot, rename_name.clone()),
        ))
        .child(small_button(
            &format!("delete-{slot}"),
            "Delete",
            ButtonKind::DangerQuiet,
            p,
            s.busy,
            move |_| request_delete(slot, delete_name.clone()),
        ));

    card
}

fn rename_card(slot: u8, s: &App, p: &Palette, lv: &LocalView) -> El {
    col()
        .key(format!("print-{slot}"))
        .w_full()
        .gap(10.0)
        .px(14.0)
        .py(12.0)
        .radius(14.0)
        .fill(p.panel)
        .border(1.0, p.accent.alpha(0.65))
        .child(
            row()
                .key("rename-main")
                .w_full()
                .gap(10.0)
                .center_y()
                .child(slot_badge(slot, true, p))
                .child(
                    input_field(
                        &format!("rename-input-{slot}"),
                        &lv.rename_draft,
                        "Leave empty to reset the label",
                        &format!("Rename fingerprint in slot {slot:02}"),
                        "Type a new name, then press Enter to save",
                        s.busy,
                        p,
                        move |s, ev| handle_rename_key(s, ev, slot),
                    )
                    .grow(1.0),
                ),
        )
        .child(
            row()
                .key("rename-actions")
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    text("Enter saves · Esc cancels")
                        .font(SMALL)
                        .color(p.muted)
                        .grow(1.0),
                )
                .child(small_button(
                    "rename-cancel",
                    "Cancel",
                    ButtonKind::Quiet,
                    p,
                    s.busy,
                    |_| clear_rename(),
                ))
                .child(small_button(
                    "rename-save",
                    "Save",
                    ButtonKind::Primary,
                    p,
                    s.busy,
                    move |s| submit_rename(s, slot),
                )),
        )
}

fn slot_badge(slot: u8, active: bool, p: &Palette) -> El {
    el().size(38.0, 34.0)
        .radius(10.0)
        .center()
        .fill(if active {
            p.accent.alpha(0.16)
        } else {
            p.panel2
        })
        .border(1.0, if active { p.accent.alpha(0.55) } else { p.line })
        .a11y_hidden()
        .child(
            text(format!("{slot:02}"))
                .font(MONO)
                .color(if active { p.accent } else { p.muted }),
        )
}

// ------------------------------------------------------------------ input

#[allow(clippy::too_many_arguments)]
fn input_field(
    key: &str,
    value: &str,
    placeholder: &str,
    label: &str,
    description: &str,
    disabled: bool,
    p: &Palette,
    handler: impl Fn(&mut App, &KeyEvent) -> bool + 'static,
) -> El {
    let content = if value.is_empty() {
        text(placeholder.to_string())
            .font(BODY)
            .color(p.faint)
            .grow(1.0)
    } else {
        text(value.to_string())
            .font(BODY)
            .color(if disabled { p.muted } else { p.text })
            .grow(1.0)
    };

    row()
        .key(key)
        .role("textbox")
        .label(label)
        .description(description)
        .a11y_value(value.to_string())
        .focusable(!disabled)
        .disabled(disabled)
        .h(42.0)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .radius(10.0)
        .clip_rounded(10.0)
        .fill(if disabled { p.panel2 } else { p.input })
        .border(1.0, if disabled { p.line.alpha(0.6) } else { p.line })
        .hover_border(if disabled { p.line } else { p.muted })
        .on_key(move |s: &mut App, ev: &KeyEvent, _tx: &mut Tx| handler(s, ev))
        .child(
            el().size(3.0, 18.0)
                .radius(1.5)
                .fill(if disabled { p.line } else { p.accent })
                .a11y_hidden(),
        )
        .child(el().grow(1.0).a11y_hidden().child(content))
}

fn push_chars(buf: &mut String, typed: &str) {
    for ch in typed.chars() {
        if ch.is_control() {
            continue;
        }
        if buf.chars().count() >= 80 {
            break;
        }
        buf.push(ch);
    }
}

fn handle_add_key(s: &mut App, ev: &KeyEvent) -> bool {
    if s.busy {
        return true;
    }
    match &ev.key {
        Key::Text(typed) => {
            if ev.mods.cmd || ev.mods.ctrl || ev.mods.alt {
                return false;
            }
            LOCAL.with(|cell| push_chars(&mut cell.borrow_mut().add_draft, typed));
            true
        }
        Key::Backspace => {
            LOCAL.with(|cell| {
                cell.borrow_mut().add_draft.pop();
            });
            true
        }
        Key::Enter => {
            submit_add(s);
            true
        }
        Key::Escape => {
            LOCAL.with(|cell| cell.borrow_mut().add_draft.clear());
            true
        }
        _ => false,
    }
}

fn submit_add(s: &mut App) {
    let draft = LOCAL.with(|cell| cell.borrow().add_draft.trim().to_string());
    if draft.is_empty() {
        return;
    }
    s.add(draft);
    if s.busy {
        LOCAL.with(|cell| cell.borrow_mut().add_draft.clear());
    }
}

fn handle_rename_key(s: &mut App, ev: &KeyEvent, slot: u8) -> bool {
    if s.busy {
        return true;
    }
    match &ev.key {
        Key::Text(typed) => {
            if ev.mods.cmd || ev.mods.ctrl || ev.mods.alt {
                return false;
            }
            LOCAL.with(|cell| {
                let mut l = cell.borrow_mut();
                if let Some(r) = l.rename.as_mut().filter(|r| r.slot == slot) {
                    push_chars(&mut r.draft, typed);
                }
            });
            true
        }
        Key::Backspace => {
            LOCAL.with(|cell| {
                let mut l = cell.borrow_mut();
                if let Some(r) = l.rename.as_mut().filter(|r| r.slot == slot) {
                    r.draft.pop();
                }
            });
            true
        }
        Key::Enter => {
            submit_rename(s, slot);
            true
        }
        Key::Escape => {
            clear_rename();
            true
        }
        _ => false,
    }
}

fn submit_rename(s: &mut App, slot: u8) {
    let draft = LOCAL.with(|cell| {
        let mut l = cell.borrow_mut();
        let draft = l
            .rename
            .as_ref()
            .filter(|r| r.slot == slot)
            .map(|r| r.draft.clone())
            .unwrap_or_default();
        l.rename = None;
        draft
    });
    s.rename(slot, draft);
}

// ------------------------------------------------------------------ buttons

#[derive(Clone, Copy)]
enum ButtonKind {
    Primary,
    Secondary,
    Quiet,
    Danger,
    DangerQuiet,
}

fn button(
    key: &str,
    label: &str,
    kind: ButtonKind,
    p: &Palette,
    disabled: bool,
    on_press: impl Fn(&mut App) + 'static,
) -> El {
    button_with(key, label, kind, p, disabled, 38.0, 14.0, BTN, on_press)
}

fn small_button(
    key: &str,
    label: &str,
    kind: ButtonKind,
    p: &Palette,
    disabled: bool,
    on_press: impl Fn(&mut App) + 'static,
) -> El {
    button_with(
        key, label, kind, p, disabled, 30.0, 10.0, BTN_SMALL, on_press,
    )
}

#[allow(clippy::too_many_arguments)]
fn button_with(
    key: &str,
    label: &str,
    kind: ButtonKind,
    p: &Palette,
    disabled: bool,
    height: f32,
    pad_x: f32,
    style: TextStyle,
    on_press: impl Fn(&mut App) + 'static,
) -> El {
    let (fill, hover, press, ink, border): (Color, Color, Color, Color, Option<Color>) = if disabled
    {
        match kind {
            ButtonKind::Danger | ButtonKind::DangerQuiet => (
                Color::TRANSPARENT,
                Color::TRANSPARENT,
                Color::TRANSPARENT,
                p.faint,
                Some(p.line),
            ),
            ButtonKind::Primary | ButtonKind::Secondary | ButtonKind::Quiet => match kind {
                ButtonKind::Primary => (p.panel2, p.panel2, p.panel2, p.faint, Some(p.line)),
                _ => (
                    Color::TRANSPARENT,
                    Color::TRANSPARENT,
                    Color::TRANSPARENT,
                    p.faint,
                    None,
                ),
            },
        }
    } else {
        match kind {
            ButtonKind::Primary => (
                p.accent,
                p.accent.mix(Color::WHITE, 0.14),
                p.accent.mix(Color::BLACK, 0.12),
                p.accent_ink,
                None,
            ),
            ButtonKind::Secondary => (p.panel2, p.hover, p.line, p.text, Some(p.line)),
            ButtonKind::Quiet => (Color::TRANSPARENT, p.hover, p.line, p.muted, None),
            ButtonKind::Danger => (
                p.danger,
                p.danger.mix(Color::WHITE, 0.12),
                p.danger.mix(Color::BLACK, 0.12),
                p.danger_ink,
                None,
            ),
            ButtonKind::DangerQuiet => (
                Color::TRANSPARENT,
                p.danger.alpha(0.12),
                p.danger.alpha(0.20),
                p.danger,
                Some(p.danger.alpha(0.45)),
            ),
        }
    };

    let mut b = row()
        .key(key)
        .role("button")
        .label(label.to_string())
        .focusable(!disabled)
        .disabled(disabled)
        .h(height)
        .px(pad_x)
        .gap(6.0)
        .center_y()
        .radius(if height >= 36.0 { 10.0 } else { 8.0 })
        .fill(fill)
        .hover_fill(hover)
        .press_fill(press)
        .press_scale(0.985)
        .child(text(label.to_string()).font(style).color(ink));
    if let Some(line) = border {
        b = b
            .border(1.0, line)
            .hover_border(if disabled { line } else { line.mix(ink, 0.25) });
    }
    if disabled {
        b.disabled(true)
    } else {
        b.on_press(move |s: &mut App| on_press(s))
    }
}
