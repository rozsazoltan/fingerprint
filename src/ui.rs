//! The Rune desktop interface: a quiet OLED-black manager for readers, saved fingerprints,
//! naming and identification tests.

use crate::app::App;

use rune::{
    col, el, row, spacer, text, AppSpec, Color, Cx, El, Image, ImageCache, Key, KeyEvent,
    ScrollSpec, SurfaceFit, TextStyle, Tx, WakeKey,
};
use std::{
    cell::RefCell,
    sync::Arc,
    time::{Duration, Instant},
};

// ------------------------------------------------------------------ type

const TITLE: TextStyle = TextStyle::new(23.0, 600.0).lh(28.0).tracking(-0.4);
const ENROLL_PERCENT: TextStyle = TextStyle::new(38.0, 400.0).lh(46.0).tracking(-0.8);
const ENROLL_HINT: TextStyle = TextStyle::new(18.0, 400.0).lh(24.0);
const BRAND: TextStyle = TextStyle::new(15.0, 600.0).lh(20.0).tracking(-0.1);
const SECTION: TextStyle = TextStyle::new(14.0, 600.0).lh(18.0);
const ITEM: TextStyle = TextStyle::new(13.5, 500.0).lh(18.0);
const BODY: TextStyle = TextStyle::new(13.0, 500.0).lh(18.0);
const SMALL: TextStyle = TextStyle::new(12.0, 500.0).lh(17.0);
const LABEL: TextStyle = TextStyle::new(10.5, 600.0).lh(14.0).tracking(0.9);
const MONO: TextStyle = TextStyle::new(10.5, 600.0).mono().tracking(0.3);
const BTN: TextStyle = TextStyle::new(12.5, 600.0).lh(16.0);
const BTN_SMALL: TextStyle = TextStyle::new(11.5, 500.0).lh(15.0);

// ------------------------------------------------------------------ palette

struct Palette {
    bg: Color,
    sidebar: Color,
    panel: Color,
    panel_hover: Color,
    line: Color,
    line_soft: Color,
    input: Color,
    text: Color,
    muted: Color,
    faint: Color,
    accent: Color,
    accent_ink: Color,
    success: Color,
    danger: Color,
    danger_ink: Color,
    art: Color,
}

fn palette() -> Palette {
    Palette {
        bg: Color::BLACK,
        sidebar: Color::srgb(0x090909),
        panel: Color::srgb(0x161616),
        panel_hover: Color::srgb(0x222222),
        line: Color::srgb(0x353535),
        line_soft: Color::srgb(0x262626),
        input: Color::srgb(0x101010),
        text: Color::srgb(0xF2F2F2),
        muted: Color::srgb(0xB0B0B0),
        faint: Color::srgb(0x909090),
        accent: Color::srgb(0xEEEEEE),
        accent_ink: Color::srgb(0x111111),
        success: Color::srgb(0x36D58B),
        danger: Color::srgb(0xE5484D),
        danger_ink: Color::srgb(0xFFFFFF),
        art: Color::srgb(0x414141).alpha(0.07),
    }
}

// ------------------------------------------------------------------ view-local state

struct RenameDraft {
    slot: u8,
    draft: String,
}

struct Local {
    caret: Option<(String, f64)>,
    caret_visible: bool,
    add_draft: String,
    rename: Option<RenameDraft>,
    pending_delete: Option<(u8, String)>,
    last_selected: usize,
}

impl Local {
    const fn new() -> Self {
        Self {
            caret: None,
            caret_visible: true,
            add_draft: String::new(),
            rename: None,
            pending_delete: None,
            last_selected: usize::MAX,
        }
    }

    fn reset(&mut self) {
        self.caret = None;
        self.add_draft.clear();
        self.rename = None;
        self.pending_delete = None;
        self.last_selected = usize::MAX;
    }
}

thread_local! {
    static LOCAL: RefCell<Local> = const { RefCell::new(Local::new()) };
    static ART: RefCell<Option<Artwork>> = const { RefCell::new(None) };
}

#[derive(Clone, Copy)]
enum Icon {
    Refresh,
    Rotate,
    Plus,
    Pencil,
    Trash,
}

const ICON_BODIES: [&str; 5] = [
    r#"<path d="M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8"/><path d="M21 3v5h-5"/><path d="M21 12a9 9 0 0 1-9 9 9.75 9.75 0 0 1-6.74-2.74L3 16"/><path d="M8 16H3v5"/>"#,
    r#"<path d="M21 12a9 9 0 1 1-9-9c2.52 0 4.93 1 6.74 2.74L21 8"/><path d="M21 3v5h-5"/>"#,
    r#"<path d="M5 12h14"/><path d="M12 5v14"/>"#,
    r#"<path d="M17 3a2.85 2.83 0 1 1 4 4L7.5 20.5 2 22l1.5-5.5Z"/><path d="m15 5 4 4"/>"#,
    r#"<path d="M3 6h18"/><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6"/><path d="M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/><path d="M10 11v6"/><path d="M14 11v6"/>"#,
];

impl Icon {
    fn index(self) -> usize {
        match self {
            Icon::Refresh => 0,
            Icon::Rotate => 1,
            Icon::Plus => 2,
            Icon::Pencil => 3,
            Icon::Trash => 4,
        }
    }

    fn fallback(self) -> &'static str {
        match self {
            Icon::Refresh => "↻",
            Icon::Rotate => "⟳",
            Icon::Plus => "+",
            Icon::Pencil => "✎",
            Icon::Trash => "×",
        }
    }
}

struct Artwork {
    _cache: ImageCache,
    image: Image,
    ridges: [Image; 10],
    _ridge_svgs: [String; 10],
    icons: [Image; 5],
    _icon_svgs: [String; 5],
}

fn art_image() -> Option<Image> {
    ART.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.is_none() {
            let cache = ImageCache::new(Arc::new(|| {}));
            let image = cache.load(&include_bytes!("../assets/fingerprint.svg")[..]);
            let mut paths = [""; 10];
            for (index, path) in include_str!("../assets/fingerprint.svg")
                .lines()
                .filter_map(|line| {
                    line.trim()
                        .strip_prefix("<path d=\"")
                        .and_then(|path| path.strip_suffix("\"/>"))
                })
                .take(paths.len())
                .enumerate()
            {
                paths[index] = path;
            }
            let ridge_svgs = std::array::from_fn(|index| {
                format!(
                    "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"512\" height=\"512\" viewBox=\"217 189 190 190\"><path d=\"{}\" fill=\"none\" stroke=\"#fff\" stroke-width=\"6\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/></svg>",
                    paths[index]
                )
            });
            let ridges = std::array::from_fn(|index| cache.load(ridge_svgs[index].as_bytes()));
            let icon_svgs = ICON_BODIES.map(|body| {
                format!(
                    "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"48\" height=\"48\" viewBox=\"0 0 24 24\"><g fill=\"none\" stroke=\"#fff\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\">{body}</g></svg>"
                )
            });
            let icons = std::array::from_fn(|index| cache.load(icon_svgs[index].as_bytes()));
            let _ = image.wait();
            for ridge in &ridges {
                let _ = ridge.wait();
            }
            for icon in &icons {
                let _ = icon.wait();
            }
            *slot = Some(Artwork {
                _cache: cache,
                image,
                ridges,
                _ridge_svgs: ridge_svgs,
                icons,
                _icon_svgs: icon_svgs,
            });
        }
        slot.as_ref().map(|art| art.image.clone())
    })
}

fn ridge_image(index: usize) -> Option<Image> {
    ART.with(|cell| {
        cell.borrow()
            .as_ref()
            .and_then(|art| art.ridges.get(index).cloned())
    })
}

fn icon_image(icon: Icon) -> Option<Image> {
    ART.with(|cell| {
        cell.borrow()
            .as_ref()
            .and_then(|art| art.icons.get(icon.index()).cloned())
    })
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
    let _ = art_image();
    rune::run(AppSpec::<App> {
        title: "Fingerprint".into(),
        size: (1040.0, 720.0),
        min_size: Some((880.0, 600.0)),
        poll: Some(poll),
        ..AppSpec::new("Fingerprint", (1040.0, 720.0), App::new, view)
    });
}

fn poll(s: &mut App, now: f64, tx: &mut Tx) -> bool {
    let changed = s.poll();
    let blink = LOCAL.with_borrow_mut(|local| {
        let Some((_, next)) = &mut local.caret else {
            return false;
        };
        if *next == 0.0 {
            *next = now + 0.5;
        }
        if now < *next {
            return false;
        }
        *next = now + 0.5;
        local.caret_visible = !local.caret_visible;
        true
    });
    let enrolling = s.enrollment().is_some();
    let wait = if enrolling {
        33
    } else if s.busy || s.cancellable {
        70
    } else {
        250
    };
    tx.wake_after_key(WakeKey::new(1), Duration::from_millis(wait));
    changed || enrolling || blink
}

fn view(s: &App, _cx: &mut Cx<App>) -> El {
    let p = palette();
    if let Some(enrollment) = s.enrollment() {
        return enrollment_view(s, enrollment, &p);
    }
    let lv = sync_local(s);
    col().key("root").w_full().h_full().fill(p.bg).child(
        row()
            .key("body")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(sidebar(s, &p))
            .child(
                el().key("sidebar-rule")
                    .w(1.0)
                    .h_full()
                    .fill(p.line_soft)
                    .a11y_hidden(),
            )
            .child(main_panel(s, &p, &lv)),
    )
}

fn enrollment_view(s: &App, enrollment: &crate::app::EnrollmentView, p: &Palette) -> El {
    let phase = Instant::now()
        .duration_since(enrollment.changed)
        .as_secs_f32();
    let rejected = enrollment.rejected && phase < 0.65;
    let percent = enrollment.percent().min(100);
    let display_percent = percent.max(enrollment.previous_percent.min(100));
    let target_percent = display_percent;
    let from_percent = enrollment.previous_percent.min(target_percent);
    let progress_mix = (phase / 0.3).clamp(0.0, 1.0);
    let animated_percent =
        from_percent as f32 + (target_percent - from_percent) as f32 * progress_mix;
    let ridge_progress = animated_percent * 0.1;
    let filled_ridges = ridge_progress.floor() as usize;
    let partial_ridge = ridge_progress.fract();
    let green = Color::srgb(0x00B56A);
    let save_alpha = progress_mix;
    let waiting_alpha = 0.94 + (phase * 3.2).sin().abs() * 0.06;
    let message = if enrollment.saved {
        "✓ Saved"
    } else if !s.progress.is_empty() {
        s.progress.as_str()
    } else {
        s.status.as_str()
    };

    let mut hero = if let Some(image) = art_image() {
        el().key("enrollment-icon")
            .size(204.0, 204.0)
            .pixels_fit(image.pixels(), SurfaceFit::Fit)
            .pixels_tint(Color::srgb(0x414141).alpha(if enrollment.saved {
                1.0
            } else {
                waiting_alpha
            }))
            .a11y_hidden()
    } else {
        el().key("enrollment-icon").size(204.0, 204.0).a11y_hidden()
    };
    for index in 0..10 {
        let alpha = if index < filled_ridges {
            1.0
        } else if index == filled_ridges {
            partial_ridge
        } else {
            0.0
        };
        if alpha <= 0.0 {
            continue;
        }
        if let Some(image) = ridge_image(index) {
            hero = hero.child(
                el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .pixels_fit(image.pixels(), SurfaceFit::Fit)
                    .pixels_tint(green.alpha(alpha))
                    .a11y_hidden()
                    .key(format!("enrollment-ridge-{index}")),
            );
        }
    }
    let percent_label = if enrollment.saved {
        "100%".to_string()
    } else if display_percent > 0 {
        format!("≈{display_percent}%")
    } else {
        "0%".to_string()
    };
    let status_label = format!("Estimated {display_percent} percent. {message}");

    let mut content = col()
        .key("enrollment-content")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(16.0)
        .center()
        .child(hero)
        .child(
            text(percent_label)
                .font(ENROLL_PERCENT)
                .color(if enrollment.saved {
                    green
                } else if rejected {
                    p.danger
                } else {
                    Color::WHITE
                }),
        )
        .child(
            row()
                .key("enrollment-status")
                .role("status")
                .label(status_label)
                .w_full()
                .center()
                .child(
                    text(message)
                        .font(ENROLL_HINT)
                        .color(if enrollment.saved {
                            green.alpha(save_alpha)
                        } else if rejected {
                            p.danger
                        } else {
                            Color::WHITE
                        })
                        .wrap(),
                ),
        );
    if s.cancellable && !enrollment.saved {
        content = content.child(button(
            "cancel-test",
            "Cancel",
            ButtonKind::Secondary,
            p,
            false,
            |s| s.cancel(),
        ));
    }

    col()
        .key("enrollment")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(Color::BLACK)
        .child(content)
}

// ------------------------------------------------------------------ sidebar

fn sidebar(s: &App, p: &Palette) -> El {
    let mut list = col()
        .key("reader-list")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(3.0)
        .scroll(ScrollSpec::default())
        .role("tablist")
        .label("Fingerprint readers");

    if s.readers.is_empty() {
        list = list.child(
            col()
                .key("readers-empty")
                .w_full()
                .gap(4.0)
                .px(8.0)
                .py(8.0)
                .child(text("No readers found").font(ITEM).color(p.muted))
                .child(
                    text("Connect a reader, then refresh.")
                        .font(SMALL)
                        .color(p.faint)
                        .wrap(),
                ),
        );
    } else {
        for (i, name) in s.readers.iter().enumerate() {
            list = list.child(reader_item(i, name, s, p));
        }
    }

    let note = if s.demo {
        "Demo mode uses a virtual reader."
    } else {
        "Names stay on this PC."
    };
    let update_status = s.updates.status();
    let update_working = s.updates.working();
    let checks_remaining = s.updates.remaining();
    let update_available = s.updates.available().is_some();
    let update_message = update_status.trim();
    let checks_hint = match checks_remaining {
        0 => "No manual checks remaining".to_string(),
        1 => "1 manual check remaining".to_string(),
        n => format!("{n} manual checks remaining"),
    };
    let mut updates = col()
        .key("updates")
        .w_full()
        .gap(8.0)
        .px(8.0)
        .child(
            row()
                .key("sidebar-meta")
                .w_full()
                .gap(10.0)
                .center_y()
                .child(text(note).font(SMALL).color(p.faint).grow(1.0).wrap())
                .child(text(env!("CARGO_PKG_VERSION")).font(SMALL).color(p.faint)),
        )
        .child(
            row()
                .key("sidebar-actions")
                .w_full()
                .gap(6.0)
                .center_y()
                .child(icon_button(
                    "check-updates",
                    Icon::Refresh,
                    "Check for updates",
                    &format!("Check for updates · {checks_hint}"),
                    ButtonKind::Quiet,
                    p,
                    update_working || checks_remaining == 0,
                    34.0,
                    |s: &mut App| s.updates.check(),
                ))
                .child(icon_button(
                    "refresh-readers",
                    Icon::Rotate,
                    "Refresh readers",
                    "Refresh readers",
                    ButtonKind::Quiet,
                    p,
                    s.busy,
                    34.0,
                    |s: &mut App| s.refresh(),
                )),
        );
    if !update_message.is_empty() {
        updates = updates.child(text(update_message).font(SMALL).color(p.muted).wrap());
    }
    if update_available {
        updates = updates.child(
            button(
                "install-update",
                "Update and restart",
                ButtonKind::Primary,
                p,
                update_working || s.busy || s.enrollment().is_some(),
                |s| s.updates.install(),
            )
            .w_full(),
        );
    }

    let mut brand = row()
        .key("brand")
        .w_full()
        .h(34.0)
        .gap(9.0)
        .center_y()
        .child(glyph(24.0))
        .child(text("Fingerprint").font(BRAND).color(p.text))
        .child(spacer());
    if s.demo {
        brand = brand.child(
            el().px(6.0)
                .py(2.0)
                .radius(5.0)
                .fill(p.accent.alpha(0.12))
                .a11y_hidden()
                .child(text("DEMO").font(MONO).color(p.accent)),
        );
    }

    col()
        .key("sidebar")
        .w(248.0)
        .h_full()
        .min_h(0.0)
        .px(16.0)
        .py(16.0)
        .gap(10.0)
        .fill(p.sidebar)
        .child(brand)
        .child(
            row()
                .key("readers-head")
                .w_full()
                .gap(8.0)
                .center_y()
                .px(8.0)
                .child(text("READERS").font(LABEL).color(p.faint))
                .child(spacer())
                .child(
                    text(format!("{}", s.readers.len()))
                        .font(MONO)
                        .color(p.faint),
                ),
        )
        .child(list)
        .child(updates)
}

fn glyph(size: f32) -> El {
    if let Some(image) = art_image() {
        el().size(size, size)
            .pixels_fit(image.pixels(), SurfaceFit::Fit)
            .pixels_tint(Color::srgb(0x777777))
            .a11y_hidden()
    } else {
        el().size(size, size)
            .radius(size / 2.0)
            .fill(Color::srgb(0x777777).alpha(0.2))
            .a11y_hidden()
    }
}

fn reader_display(name: &str) -> (&str, Option<&str>) {
    match name.rsplit_once(" · #") {
        Some((title, id)) => (title, Some(id)),
        None => (name, None),
    }
}

fn reader_item(i: usize, name: &String, s: &App, p: &Palette) -> El {
    let (title, _) = reader_display(name);
    let on = i == s.selected;
    let ink = if on { p.text } else { p.muted };
    let item = row()
        .key(format!("reader-{i}"))
        .role("tab")
        .label(format!("Reader {name}"))
        .description("Select this fingerprint reader")
        .checked(on)
        .focusable(!s.busy)
        .w_full()
        .min_h(38.0)
        .px(10.0)
        .py(6.0)
        .gap(8.0)
        .center_y()
        .radius(8.0)
        .fill(if on {
            p.accent.alpha(0.12)
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(if on {
            p.accent.alpha(0.16)
        } else {
            p.panel_hover.alpha(0.7)
        })
        .press_fill(if on { p.accent.alpha(0.2) } else { p.line })
        .child(
            el().size(6.0, 6.0)
                .radius(3.0)
                .fill(p.success)
                .a11y_hidden(),
        )
        .child(
            text(title)
                .font(ITEM)
                .color(ink)
                .wrap()
                .grow(1.0)
                .a11y_hidden(),
        );

    if s.busy {
        item.disabled(true).opacity(0.6)
    } else {
        item.disabled(false).on_press(move |s: &mut App| {
            clear_transient();
            s.select(i);
        })
    }
}

// ------------------------------------------------------------------ main panel

fn main_panel(s: &App, p: &Palette, lv: &LocalView) -> El {
    let mut main = col().key("main").grow(1.0).h_full().min_h(0.0).fill(p.bg);

    if let Some(image) = art_image() {
        main = main.child(
            el().key("bg-print")
                .pin(None, Some(10.0), Some(6.0), None)
                .size(430.0, 430.0)
                .pixels_fit(image.pixels(), SurfaceFit::Fit)
                .pixels_tint(p.art)
                .a11y_hidden(),
        );
    }

    let mut prints = col()
        .key("fingerprints")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .child(section_head(p))
        .child(add_row(s, p, lv));
    if let Some(confirm) = pending_delete(s, p, lv) {
        prints = prints.child(confirm);
    }
    prints = prints.child(prints_list(s, p, lv));

    main.child(
        col()
            .key("main-content")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .px(32.0)
            .py(22.0)
            .gap(15.0)
            .child(main_header(s, p))
            .child(test_section(s, p))
            .child(
                el().key("main-rule")
                    .w_full()
                    .h(1.0)
                    .fill(p.line_soft)
                    .a11y_hidden(),
            )
            .child(prints),
    )
    .child(
        row()
            .key("creator-credit")
            .w_full()
            .h(24.0)
            .px(32.0)
            .center_y()
            .child(spacer())
            .child(text("Rózsa Zoltán").font(SMALL).color(p.faint)),
    )
}

fn selected_reader(s: &App) -> Option<&String> {
    s.readers.get(s.selected)
}

fn main_header(s: &App, p: &Palette) -> El {
    let (title, subtitle) = match selected_reader(s) {
        Some(reader) => {
            let (name, id) = reader_display(reader);
            let count = s.prints.len();
            let noun = if count == 1 {
                "1 fingerprint".to_string()
            } else {
                format!("{count} fingerprints")
            };
            let subtitle = match id {
                Some(id) => format!("Reader #{id} · {noun}"),
                None => noun,
            };
            (name.to_string(), subtitle)
        }
        None => (
            "No reader selected".to_string(),
            "Select a reader from the sidebar.".to_string(),
        ),
    };

    row()
        .key("main-header")
        .w_full()
        .gap(12.0)
        .center_y()
        .child(
            col()
                .key("main-title")
                .gap(3.0)
                .grow(1.0)
                .child(text(title).font(TITLE).color(p.text))
                .child(text(subtitle).font(SMALL).color(p.muted)),
        )
}

// ------------------------------------------------------------------ testing

#[derive(Clone, Copy)]
enum Tone {
    Idle,
    Busy,
    Success,
    Error,
}

fn status_tone(s: &App) -> Tone {
    if s.matched.is_some() {
        return Tone::Success;
    }
    if s.busy || s.cancellable {
        return Tone::Busy;
    }
    let status = s.status.as_str();
    const SUCCESS: [&str; 4] = ["Identified:", "Added ", "Renamed ", "Deleted "];
    if SUCCESS.iter().any(|prefix| status.starts_with(prefix))
        || status.starts_with("Local label reset")
    {
        return Tone::Success;
    }
    if status == "Ready" && !s.readers.is_empty() {
        return Tone::Success;
    }
    if status == "Identification cancelled." || status == "Enrollment cancelled." {
        return Tone::Idle;
    }
    Tone::Error
}

fn test_section(s: &App, p: &Palette) -> El {
    let (dot, ink) = match status_tone(s) {
        Tone::Success => (p.success, p.text),
        Tone::Busy => (p.accent.mix(Color::WHITE, 0.15), p.text),
        Tone::Error => (p.danger, p.danger.mix(Color::WHITE, 0.35)),
        Tone::Idle => (p.faint, p.muted),
    };

    let mut block = col()
        .key("test-section")
        .w_full()
        .gap(9.0)
        .child(
            row()
                .key("test-controls")
                .w_full()
                .gap(8.0)
                .center_y()
                .child(button(
                    "test-once",
                    "Test",
                    ButtonKind::Primary,
                    p,
                    s.busy,
                    |s| s.test(false),
                ))
                .child(button(
                    "test-continuous",
                    "Continuous",
                    ButtonKind::Secondary,
                    p,
                    s.busy,
                    |s| s.test(true),
                ))
                .child(if s.cancellable {
                    button(
                        "cancel-test",
                        "Cancel",
                        ButtonKind::Secondary,
                        p,
                        false,
                        |s| s.cancel(),
                    )
                } else {
                    el().key("cancel-test-hidden").a11y_hidden()
                }),
        )
        .child(
            row()
                .key("test-status")
                .role("status")
                .label(format!("Test status: {}", s.status))
                .w_full()
                .gap(8.0)
                .center_y()
                .child(el().size(6.0, 6.0).radius(3.0).fill(dot).a11y_hidden())
                .child(text(&s.status).font(BODY).color(ink).wrap().grow(1.0)),
        );

    if s.busy && !s.progress.is_empty() && s.progress != s.status {
        block = block.child(text(&s.progress).font(SMALL).color(p.muted).wrap().px(14.0));
    }

    block
}

// ------------------------------------------------------------------ fingerprints

fn section_head(p: &Palette) -> El {
    row()
        .key("prints-head")
        .w_full()
        .gap(8.0)
        .center_y()
        .child(text("Fingerprints").font(SECTION).color(p.text))
}

fn add_row(s: &App, p: &Palette, lv: &LocalView) -> El {
    let has_reader = selected_reader(s).is_some();
    let can_add = has_reader && !s.busy && !lv.add_draft.trim().is_empty();
    let placeholder = if !has_reader {
        "Select a reader first"
    } else if s.busy {
        "Wait for the current operation to finish"
    } else {
        "Fingerprint name"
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
        .child(icon_button(
            "add-fingerprint",
            Icon::Plus,
            "Add fingerprint",
            "Add fingerprint",
            ButtonKind::Primary,
            p,
            !can_add,
            34.0,
            submit_add,
        ))
}

fn pending_delete(s: &App, p: &Palette, lv: &LocalView) -> Option<El> {
    let (slot, name) = lv.pending_delete.as_ref()?;
    let card = row()
        .key("delete-confirm")
        .w_full()
        .gap(10.0)
        .center_y()
        .px(12.0)
        .py(10.0)
        .radius(10.0)
        .fill(p.panel.mix(p.danger, 0.06))
        .border(1.0, p.danger.alpha(0.30))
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
                    text("This removes the fingerprint from Windows permanently.")
                        .font(SMALL)
                        .color(p.muted)
                        .wrap(),
                ),
        )
        .child(small_button(
            "delete-keep",
            "Keep",
            ButtonKind::Secondary,
            p,
            false,
            |_| {
                clear_delete();
            },
        ))
        .child(small_button(
            "delete-confirm-button",
            "Delete",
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
            "Its saved fingerprints will appear here.",
            p,
        )
        .key("prints-no-reader");
    }
    if s.prints.is_empty() {
        return empty_prints("No fingerprints saved", "Enter a name and select Add.", p)
            .key("prints-empty");
    }

    let mut list = col().key("prints-list-inner").w_full().gap(6.0);
    for (slot, name) in &s.prints {
        list = list.child(print_row(*slot, name, s, p, lv));
    }
    col()
        .key("prints-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .clip_rounded(8.0)
        .scroll(ScrollSpec::default())
        .child(list)
}

fn empty_prints(title: &str, body: &str, p: &Palette) -> El {
    col()
        .key("prints-empty-card")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(5.0)
        .center()
        .px(20.0)
        .py(22.0)
        .radius(12.0)
        .fill(p.panel.alpha(0.35))
        .border(1.0, p.line_soft)
        .child(text(title).font(ITEM).color(p.muted))
        .child(text(body).font(SMALL).color(p.faint).wrap())
}

fn print_row(slot: u8, name: &String, s: &App, p: &Palette, lv: &LocalView) -> El {
    if lv.rename_slot == Some(slot) {
        return rename_card(slot, s, p, lv);
    }

    let matched = s.matched == Some(slot);
    let rename_name = name.clone();
    let delete_name = name.clone();

    let mut card = row()
        .key(format!("print-{slot}"))
        .w_full()
        .h(48.0)
        .px(10.0)
        .gap(10.0)
        .center_y()
        .radius(10.0)
        .fill(if matched {
            p.panel.mix(p.success, 0.07)
        } else {
            p.panel
        })
        .border(
            1.0,
            if matched {
                p.success.alpha(0.35)
            } else {
                p.line_soft
            },
        )
        .hover_fill(if matched {
            p.panel.mix(p.success, 0.11)
        } else {
            p.panel_hover
        });

    let mut title = text(name)
        .key("print-copy")
        .font(ITEM)
        .color(p.text)
        .grow(1.0);
    if name != &format!("Slot {slot}") {
        card = card.child(slot_badge(slot, matched, p));
        title = title.label(format!("{name}, slot {slot}"));
    }
    card = card.child(title);

    if matched {
        card = card.child(
            el().size(6.0, 6.0)
                .radius(3.0)
                .fill(p.success)
                .a11y_hidden(),
        );
    }

    card.child(icon_button(
        &format!("rename-{slot}"),
        Icon::Pencil,
        "Rename",
        "Rename",
        ButtonKind::Quiet,
        p,
        s.busy,
        30.0,
        move |_| open_rename(slot, rename_name.clone()),
    ))
    .child(icon_button(
        &format!("delete-{slot}"),
        Icon::Trash,
        "Delete",
        "Delete",
        ButtonKind::DangerQuiet,
        p,
        s.busy,
        30.0,
        move |_| request_delete(slot, delete_name.clone()),
    ))
}

fn rename_card(slot: u8, s: &App, p: &Palette, lv: &LocalView) -> El {
    col()
        .key(format!("print-{slot}"))
        .w_full()
        .gap(8.0)
        .px(12.0)
        .py(10.0)
        .radius(10.0)
        .fill(p.panel)
        .border(1.0, p.accent.alpha(0.42))
        .child(
            row()
                .key("rename-main")
                .w_full()
                .gap(10.0)
                .center_y()
                .child(slot_badge(slot, false, p))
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
                        .color(p.faint)
                        .grow(1.0),
                )
                .child(small_button(
                    "rename-cancel",
                    "Cancel",
                    ButtonKind::Secondary,
                    p,
                    s.busy,
                    |_| {
                        clear_rename();
                    },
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
    el().size(34.0, 28.0)
        .radius(7.0)
        .center()
        .fill(if active {
            p.success.alpha(0.16)
        } else {
            p.sidebar
        })
        .border(
            1.0,
            if active {
                p.success.alpha(0.4)
            } else {
                p.line_soft
            },
        )
        .a11y_hidden()
        .child(text(format!("{slot:02}")).font(MONO).color(if active {
            p.success
        } else {
            p.muted
        }))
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
    let visible = !disabled
        && LOCAL
            .with_borrow(|l| l.caret_visible && l.caret.as_ref().is_some_and(|(k, _)| k == key));
    let cursor = el()
        .key(format!("{key}-caret-{}", value.len()))
        .size(2.0, 18.0)
        .fill(p.accent.alpha(if visible { 1.0 } else { 0.0 }));
    let content = if value.is_empty() {
        row()
            .center_y()
            .child(cursor)
            .child(text(placeholder.to_string()).font(BODY).color(p.faint))
    } else {
        row()
            .center_y()
            .gap(1.0)
            .child(text(value.to_string()).font(BODY).color(if disabled {
                p.muted
            } else {
                p.text
            }))
            .child(cursor)
    };
    let field = key.to_owned();

    row()
        .key(key)
        .role("textbox")
        .label(label)
        .description(description)
        .a11y_value(value.to_string())
        .focusable(!disabled)
        .disabled(disabled)
        .h(38.0)
        .px(11.0)
        .center_y()
        .radius(8.0)
        .clip_rounded(8.0)
        .fill(if disabled {
            p.panel.alpha(0.4)
        } else {
            p.input
        })
        .border(1.0, if disabled { p.line_soft } else { p.line })
        .hover_border(if disabled {
            p.line_soft
        } else {
            p.muted.alpha(0.6)
        })
        .on_focus_change(move |_: &mut App, active, _| {
            LOCAL.with_borrow_mut(|l| {
                if active {
                    l.caret = Some((field.clone(), 0.0));
                    l.caret_visible = true;
                } else if l.caret.as_ref().is_some_and(|(k, _)| k == &field) {
                    l.caret = None;
                }
            });
        })
        .on_key(move |s: &mut App, ev: &KeyEvent, _tx: &mut Tx| {
            LOCAL.with_borrow_mut(|l| {
                if let Some((_, next)) = &mut l.caret {
                    *next = 0.0;
                    l.caret_visible = true;
                }
            });
            handler(s, ev)
        })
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
    button_with(key, label, kind, p, disabled, 34.0, 13.0, BTN, on_press)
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
        key, label, kind, p, disabled, 28.0, 9.0, BTN_SMALL, on_press,
    )
}

fn icon_view(icon: Icon, size: f32, color: Color) -> El {
    if let Some(image) = icon_image(icon) {
        el().size(size, size)
            .pixels_fit(image.pixels(), SurfaceFit::Fit)
            .pixels_tint(color)
            .a11y_hidden()
    } else {
        el().size(size, size)
            .center()
            .child(
                text(icon.fallback())
                    .font(BTN_SMALL)
                    .color(color)
                    .a11y_hidden(),
            )
            .a11y_hidden()
    }
}

fn button_colors(
    kind: ButtonKind,
    p: &Palette,
    disabled: bool,
) -> (Color, Color, Color, Color, Option<Color>) {
    if disabled {
        match kind {
            ButtonKind::Primary => (p.panel, p.panel, p.panel, p.faint, Some(p.line_soft)),
            ButtonKind::Secondary => (
                Color::TRANSPARENT,
                Color::TRANSPARENT,
                Color::TRANSPARENT,
                p.faint,
                Some(p.line_soft),
            ),
            ButtonKind::Quiet => (
                Color::TRANSPARENT,
                Color::TRANSPARENT,
                Color::TRANSPARENT,
                p.faint,
                None,
            ),
            ButtonKind::Danger => (
                Color::TRANSPARENT,
                Color::TRANSPARENT,
                Color::TRANSPARENT,
                p.faint,
                Some(p.line_soft),
            ),
            ButtonKind::DangerQuiet => (
                Color::TRANSPARENT,
                Color::TRANSPARENT,
                Color::TRANSPARENT,
                p.faint,
                None,
            ),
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
            ButtonKind::Secondary => (
                p.panel.alpha(0.6),
                p.panel_hover,
                p.line,
                p.text,
                Some(p.line),
            ),
            ButtonKind::Quiet => (
                Color::TRANSPARENT,
                p.panel_hover.alpha(0.8),
                p.line,
                p.muted,
                None,
            ),
            ButtonKind::Danger => (
                p.danger,
                p.danger.mix(Color::WHITE, 0.10),
                p.danger.mix(Color::BLACK, 0.12),
                p.danger_ink,
                None,
            ),
            ButtonKind::DangerQuiet => (
                Color::TRANSPARENT,
                p.danger.alpha(0.10),
                p.danger.alpha(0.18),
                p.muted,
                None,
            ),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn icon_button(
    key: &str,
    icon: Icon,
    label: &str,
    help: &str,
    kind: ButtonKind,
    p: &Palette,
    disabled: bool,
    size: f32,
    on_press: impl Fn(&mut App) + 'static,
) -> El {
    let (fill, hover, press, ink, border) = button_colors(kind, p, disabled);
    let mut b = el()
        .key(key)
        .role("button")
        .label(label.to_string())
        .help(help.to_string())
        .focusable(!disabled)
        .disabled(disabled)
        .size(size, size)
        .radius(8.0)
        .fill(fill)
        .hover_fill(hover)
        .press_fill(press)
        .press_scale(0.985)
        .center()
        .child(icon_view(icon, 16.0, ink));
    if let Some(line) = border {
        b = b
            .border(1.0, line)
            .hover_border(if disabled { line } else { line.mix(ink, 0.25) });
    }
    if disabled {
        b
    } else {
        b.on_press(move |s: &mut App| on_press(s))
    }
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
    let (fill, hover, press, ink, border) = button_colors(kind, p, disabled);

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
        .radius(8.0)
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
