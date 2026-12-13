//! E-paper tag pictures (#316, step 2; ours): a machine's state drawn at a tag's pixels, as the
//! wiki's mockups (Design: Labels and E-paper Tags, `etag-wide.png`, `etag-laser.png`), sent to the
//! tag as a PNG through its radio (`docs/design/prusa-sdk-extension.md` part 15, `tag_mac`).
//!
//! A new picture only when what it shows changes (owner 2026-12-09, "a"): the state, the person,
//! the file. No percentage or progress bar (owner 2026-12-10): it would stand still between pictures. [`Card`] is exactly what is drawn,
//! so two equal cards are the same picture.
//!
//! Fonts: Archivo Narrow 700, Noto Sans Mono 400 (`fonts/README-ttf.txt`, OFL).

use ab_glyph::{Font, FontRef, PxScale, ScaleFont, point};

static ARCHIVO: &[u8] = include_bytes!("fonts/archivo-narrow-700.ttf");
static MONO: &[u8] = include_bytes!("fonts/noto-sans-mono-400.ttf");

/// `oepl_tag.shows` for a tag that shows the space's Open / Closed rather than a machine (#336).
pub const SHOWS_SPACE: &str = "@space";

/// What a tag shows of a machine; equal cards draw the same picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    /// The machine's name.
    pub name: String,
    /// Its state word, upper case: `PRINTING`, `BURNING`, `IDLE`, `ATTENTION`, `OFFLINE`.
    pub state: String,
    /// Whether a job runs (the 1.54" band is red then).
    pub running: bool,
    /// The big line right: "ready 16:06", or the state's own text when no job runs.
    pub headline: String,
    /// Who started the job.
    pub by: Option<String>,
    /// The job's file.
    pub file: Option<String>,
    /// Temperatures or the like, one short line ("230/230°  85/85°").
    pub detail: Option<String>,
    /// The small line at the bottom ("updated 14:52").
    pub footer: String,
}

impl Card {
    /// What makes a new picture worth sending (owner 2026-12-09, "a"): the machine, its state, who
    /// and the file. Not the ready time (it moves with the estimate) or the footer.
    pub fn key(&self) -> String {
        serde_json::json!([self.name, self.state, self.by, self.file]).to_string()
    }
}

/// An RGB canvas, white.
struct Canvas {
    w: u32,
    h: u32,
    px: Vec<u8>,
}

const BLACK: [u8; 3] = [0, 0, 0];
const WHITE: [u8; 3] = [255, 255, 255];
/// 57.json's colortable "red": [255, 0, 0].
const RED: [u8; 3] = [255, 0, 0];

impl Canvas {
    fn new(w: u32, h: u32) -> Canvas {
        Canvas {
            w,
            h,
            px: vec![255; (w * h * 3) as usize],
        }
    }

    fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: [u8; 3]) {
        for yy in y.max(0)..(y + h).min(self.h as i32) {
            for xx in x.max(0)..(x + w).min(self.w as i32) {
                let i = ((yy as u32 * self.w + xx as u32) * 3) as usize;
                self.px[i..i + 3].copy_from_slice(&c);
            }
        }
    }

    /// Text with its top-left at (x, y), cut at `max_w` with "…"; 1 bit (no grey on a tag).
    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        font: &[u8],
        size: f32,
        spacing: f32,
        x: i32,
        y: i32,
        max_w: i32,
        s: &str,
        c: [u8; 3],
    ) {
        let f = FontRef::try_from_slice(font).expect("a bundled font");
        let sf = f.as_scaled(PxScale::from(size));
        let fit = fit(&sf, s, max_w as f32);
        let mut pen = x as f32;
        let base = y as f32 + sf.ascent();
        let mut last = None;
        for ch in fit.chars() {
            let id = sf.glyph_id(ch);
            if let Some(p) = last {
                pen += sf.kern(p, id);
            }
            let g = id.with_scale_and_position(sf.scale(), point(pen, base));
            pen += sf.h_advance(id) + spacing;
            last = Some(id);
            if let Some(o) = f.outline_glyph(g) {
                let b = o.px_bounds();
                o.draw(|gx, gy, v| {
                    // ponytail: a fixed cut, no hinting; strokes of small text stay whole at 0.3
                    if v >= 0.3 {
                        self.rect(
                            b.min.x as i32 + gx as i32,
                            b.min.y as i32 + gy as i32,
                            1,
                            1,
                            c,
                        );
                    }
                });
            }
        }
    }

    fn png(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut e = png::Encoder::new(&mut out, self.w, self.h);
        e.set_color(png::ColorType::Rgb);
        e.set_depth(png::BitDepth::Eight);
        let mut w = e.write_header().expect("png header");
        w.write_image_data(&self.px).expect("png data");
        w.finish().expect("png end");
        out
    }
}

/// The width of `s` in pixels at `size`.
fn text_w(font: &[u8], size: f32, s: &str) -> i32 {
    let f = FontRef::try_from_slice(font).expect("a bundled font");
    width(&f.as_scaled(PxScale::from(size)), s) as i32
}

fn width<F: Font>(sf: &ab_glyph::PxScaleFont<F>, s: &str) -> f32 {
    s.chars().map(|c| sf.h_advance(sf.glyph_id(c))).sum()
}

/// `s`, cut with "…" so it fits in `max` pixels.
fn fit<F: Font>(sf: &ab_glyph::PxScaleFont<F>, s: &str, max: f32) -> String {
    if width(sf, s) <= max {
        return s.to_owned();
    }
    let mut t: String = s.to_owned();
    while !t.is_empty() && width(sf, &format!("{t}…")) > max {
        t.pop();
    }
    format!("{}…", t.trim_end())
}

/// Words of `s` in lines that fit `max` pixels, at most `n` lines (the last cut with "…").
fn wrap(font: &[u8], size: f32, s: &str, max: f32, n: usize) -> Vec<String> {
    let f = FontRef::try_from_slice(font).expect("a bundled font");
    let sf = f.as_scaled(PxScale::from(size));
    let mut lines: Vec<String> = Vec::new();
    for word in s.split_whitespace() {
        match lines.last_mut() {
            Some(l) if width(&sf, &format!("{l} {word}")) <= max => {
                l.push(' ');
                l.push_str(word);
            }
            _ => lines.push(word.to_owned()),
        }
    }
    if lines.len() > n {
        let rest = lines[n - 1..].join(" ");
        lines.truncate(n - 1);
        lines.push(rest);
    }
    if let Some(l) = lines.last_mut() {
        *l = fit(&sf, l, max);
    }
    lines
}

/// The 2.13" picture (`etag-wide.png`, drawn there at twice these pixels): a black column left
/// with the name and the state; right the headline, who, the
/// file, a detail line and the footer with the MC mark.
pub fn draw_wide(card: &Card, w: u32, h: u32) -> Vec<u8> {
    let mut c = Canvas::new(w, h);
    let (wi, hi) = (w as i32, h as i32);
    let left = wi * 92 / 256;
    c.rect(0, 0, left, hi, BLACK);
    // left column: name (up to 3 lines), state
    let names = wrap(ARCHIVO, 20.0, &card.name, (left - 14) as f32, 3);
    for (i, l) in names.iter().enumerate() {
        c.text(
            ARCHIVO,
            20.0,
            0.0,
            7,
            5 + i as i32 * 19,
            left - 14,
            l,
            WHITE,
        );
    }
    c.text(
        ARCHIVO,
        15.0,
        1.0,
        7,
        hi - 21,
        left - 12,
        &card.state,
        WHITE,
    );
    // right column
    let x = left + 8;
    let rw = wi - x - 6;
    c.text(ARCHIVO, 22.0, 0.0, x, 3, rw, &card.headline, BLACK);
    let mut y = 31;
    if let Some(by) = &card.by {
        c.text(ARCHIVO, 16.0, 0.0, x, y, rw, &format!("by {by}"), BLACK);
        y += 19;
    }
    if let Some(file) = &card.file {
        c.text(ARCHIVO, 15.0, 0.0, x, y, rw, file, BLACK);
        y += 18;
    }
    if let Some(d) = &card.detail {
        c.text(ARCHIVO, 16.0, 0.0, x, y, rw, d, BLACK);
    }
    c.text(MONO, 13.0, 0.0, x, hi - 21, rw - 30, &card.footer, BLACK);
    // the MC mark, bottom right
    c.rect(wi - 26, hi - 22, 22, 18, BLACK);
    c.text(ARCHIVO, 13.0, 1.0, wi - 23, hi - 20, 20, "MC", WHITE);
    c.png()
}

/// The 1.54" picture (`etag-printing.png`, `etag-idle.png`, drawn there at twice these pixels): the
/// name and the MC mark, a band with the state (red while a job runs, black otherwise) and who,
/// then the headline, the file, a detail line and the footer.
pub fn draw_square(card: &Card, w: u32, h: u32) -> Vec<u8> {
    let mut c = Canvas::new(w, h);
    let (wi, hi) = (w as i32, h as i32);
    let rw = wi - 12;
    c.text(ARCHIVO, 27.0, 0.0, 6, 1, rw - 28, &card.name, BLACK);
    c.rect(wi - 26, 5, 20, 18, BLACK);
    c.text(ARCHIVO, 12.0, 1.0, wi - 24, 8, 18, "MC", WHITE);
    let band = if card.running { RED } else { BLACK };
    c.rect(0, 32, wi, 36, band);
    c.text(ARCHIVO, 28.0, 1.0, 6, 34, rw, &card.state, WHITE);
    if let Some(by) = &card.by {
        let s = fit_text(ARCHIVO, 20.0, by, rw / 2);
        let x = wi - 6 - text_w(ARCHIVO, 20.0, &s);
        c.text(ARCHIVO, 20.0, 0.0, x, 40, rw / 2, &s, WHITE);
    }
    let mut y = 70;
    c.text(ARCHIVO, 30.0, 0.0, 6, y, rw, &card.headline, BLACK);
    y += 38;
    if let Some(file) = &card.file {
        c.text(ARCHIVO, 21.0, 0.0, 6, y, rw, file, BLACK);
        y += 23;
    }
    if let Some(d) = &card.detail {
        c.text(ARCHIVO, 21.0, 0.0, 6, y, rw, d, BLACK);
    }
    c.text(MONO, 16.0, 0.0, 6, hi - 21, rw, &card.footer, BLACK);
    c.png()
}

/// `s` cut with "…" to fit `max` pixels at `size`.
fn fit_text(font: &[u8], size: f32, s: &str, max: i32) -> String {
    let f = FontRef::try_from_slice(font).expect("a bundled font");
    fit(&f.as_scaled(PxScale::from(size)), s, max as f32)
}

/// A tag's picture at its pixels: the wide layout when wider than high, otherwise the square one.
pub fn draw(card: &Card, w: u32, h: u32) -> Vec<u8> {
    if w > h {
        draw_wide(card, w, h)
    } else {
        draw_square(card, w, h)
    }
}

/// The tag types this draws, by hwType: (width, height) from OpenEPaperLink's tag type files
/// (`oepl_tagtypes.tsv`); the 2.13" (0x58) wide and the 1.54" (0x57) square.
// ponytail: only the two types here; others get "no layout" until one is tried on a tag.
pub fn tag_size(hw: u8) -> Option<(u32, u32)> {
    if !matches!(hw, 0x57 | 0x58) {
        return None;
    }
    let id = format!("{hw:02X}");
    include_str!("oepl_tagtypes.tsv")
        .lines()
        .skip(1)
        .map(|l| l.split('\t').collect::<Vec<_>>())
        .find(|f| f.len() == 5 && f[0] == id)
        .and_then(|f| Some((f[2].parse().ok()?, f[3].parse().ok()?)))
}

/// A tag type's name in OpenEPaperLink's type file (`TLSR BWR 1.54"`), by hwType.
pub fn tag_name(hw: u8) -> Option<String> {
    let id = format!("{hw:02X}");
    include_str!("oepl_tagtypes.tsv")
        .lines()
        .skip(1)
        .map(|l| l.split('\t').collect::<Vec<_>>())
        .find(|f| f.len() == 5 && f[0] == id)
        .map(|f| f[1].to_owned())
}

/// What a machine's tag shows now: its card, at `now` in the space's time zone `tz`.
/// A time as HH:MM in the space's time zone; empty when either is unknown.
fn hhmm(t: i64, tz: &str) -> String {
    jiff::Timestamp::from_second(t)
        .ok()
        .zip(jiff::tz::TimeZone::get(tz).ok())
        .map_or_else(String::new, |(t, z)| {
            t.to_zoned(z).strftime("%H:%M").to_string()
        })
}

/// What a tag set to the space shows (#336, owner 2026-12-13: "gebruik de bestaande layout"):
/// the space's name and its Open / Closed (crate::spaceapi), since when.
pub fn space_card(name: &str, open: Option<bool>, since: Option<i64>, tz: &str) -> Card {
    let (state, headline) = match open {
        Some(true) => ("OPEN", "Open"),
        Some(false) => ("CLOSED", "Closed"),
        None => ("NOT SET", "Not set"),
    };
    Card {
        name: name.to_owned(),
        state: state.to_owned(),
        running: false,
        headline: headline.to_owned(),
        by: None,
        file: None,
        detail: None,
        footer: since.map_or_else(String::new, |t| format!("since {}", hhmm(t, tz))),
    }
}

pub fn card(m: &crate::store::Machine, now: i64, tz: &str) -> Card {
    use maker_connect_protocol::{MachineKind, MachineState};
    let hhmm = |t: i64| hhmm(t, tz);
    let t = m.telemetry.as_ref().filter(|_| m.online);
    let state = match t.map(|t| t.state) {
        None | Some(MachineState::Disconnected) => "OFFLINE",
        Some(MachineState::Idle) => "IDLE",
        Some(MachineState::Busy) if m.kind == MachineKind::Laser => "BURNING",
        Some(MachineState::Busy) => "PRINTING",
        Some(MachineState::Paused) => "PAUSED",
        Some(MachineState::Attention) => "ATTENTION",
        Some(MachineState::Error) => "ERROR",
    };
    let progress = t.and_then(|t| t.job.as_ref());
    let headline = match (state, progress.and_then(|p| p.remaining_s)) {
        ("PRINTING" | "BURNING", Some(left)) => format!("ready {}", hhmm(now + left as i64)),
        ("ATTENTION" | "ERROR", _) => t
            .and_then(|t| t.problem.clone())
            .unwrap_or_else(|| state.to_lowercase()),
        _ => {
            let mut s = state.to_lowercase();
            s[..1].make_ascii_uppercase();
            s
        }
    };
    let running = progress.is_some();
    let job = m.job.as_ref().filter(|_| running);
    let temp = |c: Option<f32>, target: Option<f32>| {
        // a target of 0 is the heater off: the temperature alone
        c.map(|c| match target.filter(|t| *t > 0.0) {
            Some(t) => format!("{c:.0}/{t:.0}°"),
            None => format!("{c:.0}°"),
        })
    };
    let detail = t.filter(|_| m.kind == MachineKind::Fdm).and_then(|t| {
        let parts: Vec<_> = [
            temp(t.nozzle_c, t.nozzle_target_c),
            temp(t.bed_c, t.bed_target_c),
        ]
        .into_iter()
        .flatten()
        .collect();
        (!parts.is_empty()).then(|| parts.join("  "))
    });
    Card {
        name: m.name.clone(),
        state: state.to_owned(),
        running,
        headline,
        by: job.and_then(|j| j.by.clone()),
        file: job
            .map(|j| j.file_name.clone())
            .or_else(|| progress.map(|p| p.file.clone())),
        detail,
        footer: format!("updated {}", hhmm(now)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card() -> Card {
        Card {
            name: "Prusa i3 MK3S".into(),
            state: "PRINTING".into(),
            running: true,
            headline: "ready 16:06".into(),
            by: Some("Sam".into()),
            file: Some("benchy_0.2mm_PETG_MK3S_a_very_long_name.gcode".into()),
            detail: Some("230/230°  85/85°".into()),
            footer: "updated 14:52".into(),
        }
    }

    #[test]
    fn the_space_card_says_open_or_closed_and_a_change_is_a_new_picture() {
        let open = space_card("Irisbuurt", Some(true), Some(0), "UTC");
        let closed = space_card("Irisbuurt", Some(false), Some(0), "UTC");
        assert_eq!(
            (open.state.as_str(), open.headline.as_str()),
            ("OPEN", "Open")
        );
        assert_eq!(closed.footer, "since 00:00");
        assert_ne!(open.key(), closed.key());
        assert!(!draw(&open, 250, 122).is_empty());
    }

    /// The 2.13" tags here (0x58) show black and white: `"colors": 2` of 58.json's three.
    #[test]
    fn a_58_is_wide_and_has_no_red() {
        assert_eq!(tag_size(0x58), Some((256, 128)));
        assert_eq!(tag_size(0x57), Some((200, 200)));
        assert_eq!(tag_size(0x00), None);
        assert_eq!(tag_name(0x57).as_deref(), Some("TLSR BWR 1.54\""));
        let line = include_str!("oepl_tagtypes.tsv")
            .lines()
            .find(|l| l.starts_with("58\t"))
            .unwrap();
        assert!(line.ends_with("\twhite black"), "{line}");
    }

    /// The 1.54" here (0x57) shows red too: 57.json's colortable is white, black, red.
    #[test]
    fn a_57_is_square_in_white_black_red() {
        let line = include_str!("oepl_tagtypes.tsv")
            .lines()
            .find(|l| l.starts_with("57\t"))
            .unwrap();
        assert!(line.ends_with("\twhite black red"), "{line}");
        for (name, mut k) in [("square", card()), ("square-idle", card())] {
            if name == "square-idle" {
                k.state = "IDLE".into();
                k.running = false;
                k.headline = "Idle".into();
                k.by = None;
                k.file = None;
            }
            let png = draw(&k, 200, 200);
            if let Ok(dir) = std::env::var("ETAG_DUMP") {
                std::fs::write(format!("{dir}/{name}.png"), &png).unwrap();
            }
            let mut r = png::Decoder::new(png.as_slice()).read_info().unwrap();
            let mut buf = vec![0; r.output_buffer_size()];
            let info = r.next_frame(&mut buf).unwrap();
            assert_eq!((info.width, info.height), (200, 200));
            assert!(
                buf[..info.buffer_size()]
                    .chunks(3)
                    .all(|p| [BLACK, WHITE, RED].contains(&[p[0], p[1], p[2]]))
            );
        }
    }

    #[test]
    fn the_ready_time_and_footer_are_no_change() {
        let a = card();
        let mut b = a.clone();
        b.headline = "ready 16:08".into();
        b.footer = "updated 14:53".into();
        assert_eq!(a.key(), b.key());
        b.state = "ATTENTION".into();
        assert_ne!(a.key(), b.key());
    }

    #[test]
    fn a_wide_picture_is_a_png_at_the_tags_pixels_in_black_and_white() {
        let png = draw_wide(&card(), 256, 128);
        if let Ok(dir) = std::env::var("ETAG_DUMP") {
            std::fs::write(format!("{dir}/wide.png"), &png).unwrap();
        }
        let d = png::Decoder::new(png.as_slice());
        let mut r = d.read_info().unwrap();
        let mut buf = vec![0; r.output_buffer_size()];
        let info = r.next_frame(&mut buf).unwrap();
        assert_eq!((info.width, info.height), (256, 128));
        assert!(
            buf[..info.buffer_size()]
                .iter()
                .all(|b| *b == 0 || *b == 255)
        );
    }
}
