//! The time sheet drawn as the common paper sheet: A4 portrait, 6 seconds a
//! page in two columns of 72 frames, ACTION・セリフ・CELL・CAMERA columns and
//! the 話数・TITLE・SCENE・CUT・SECOND・NAME・シート header (3-second sheets,
//! one column a page of A–J, when a cut has more cel columns than eight). The printed
//! letters A, B, C … stay; the tracks’ names are written on the row below
//! (on the 原画 side only when the 動画 columns are blank).
//! 終了より下の行は薄く敷いて、どこまでが生きているかがひと目で分かる
//! ようにします。終了より後に原画が来ることはあるので、そこは切らずに
//! 描き、はみ出すぶんの紙も足します。
//! The ACTION (原画) and CELL (動画) columns are the same width. 原画: keys
//! ringed, 中割参考 in a triangle, 中割指示 ○ ● (the p1 marks), × , a line while
//! held and a wave after ×. 動画: the number of each drawing (in-betweens at
//! ○ ● get numbers of their own), a line while held, × and a wave.
//!
//! Text uses a Japanese font: [`Header::font`] if given, else one that comes
//! with the system (Windows, macOS, Linux with Noto CJK).
//!
//! ```no_run
//! # let sheet = xdts::Sheet::default();
//! let header = clip2xdts_paper::Header { cut: "c013".into(), fps: 24, hold: 6, ..Default::default() };
//! let files = clip2xdts_paper::write_pages(&sheet, &header, std::path::Path::new("out/c013")).unwrap();
//! ```

use ab_glyph::{Font, FontVec, PxScale, ScaleFont, point};
use image::{Rgba, RgbaImage};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use xdts::{NULL_CELL, Sheet, TimeTable, Track};

pub mod form;

type Result<T> = std::result::Result<T, String>;

fn safety(message: impl Into<String>) -> String {
    message.into()
}

/// Frames on one page: two columns of 3 seconds at 24 fps.
pub const FRAMES_PER_PAGE: usize = 144;
const HALF: usize = FRAMES_PER_PAGE / 2;

/// What goes in the header.
#[derive(Debug, Clone, Default)]
pub struct Header {
    pub title: String,
    pub episode: String,
    pub scene: String,
    pub cut: String,
    pub fps: u32,
    /// Only the 原画 (ACTION) columns; the 動画 (CELL) ones are left blank,
    /// their written-in names with them (the printed letters stay).
    pub action_only: bool,
    /// A hold line only for a drawing held this many frames or more (0: always).
    /// ○ ● are drawings of their own, so they break a hold in both columns.
    pub hold: usize,
    pub colors: Colors,
    /// Where the columns and rows go (a studio's own paper).
    pub layout: Layout,
    /// What is printed over the columns and in the header.
    pub labels: Labels,
    /// A font file (TTF / OTF / TTC) to write with, instead of a system one.
    pub font: Option<PathBuf>,
}

impl Header {
    /// The header a sheet says itself (cut, scene, episode), at 24 fps, hold
    /// lines from 6 frames, green paper.
    pub fn for_sheet(sheet: &Sheet) -> Header {
        Header {
            cut: sheet.cut.clone(),
            scene: sheet.scene.clone(),
            episode: sheet.episode.clone(),
            fps: 24,
            hold: 6,
            ..Header::default()
        }
    }
}

/// Pages a sheet of `duration` frames and `tracks` cel columns takes (see [`layout`]).
pub fn pages(duration: usize, tracks: usize) -> usize {
    layout(duration, tracks).0
}

// A4 at 150 dpi (a 3-second sheet is one column of it wide).
const M: i32 = 40;
/// Under the last row, to the foot of the page (A4 at the default row).
const FOOT: i32 = 82;
/// The paper's colours: the paper, the printed ink, and the pen written with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Colors {
    pub paper: [u8; 3],
    pub ink: [u8; 3],
    pub pen: [u8; 3],
}

impl Default for Colors {
    /// Green paper, green ink, a black pen.
    fn default() -> Self {
        Colors {
            paper: [198, 236, 184],
            ink: [52, 98, 62],
            pen: [20, 24, 20],
        }
    }
}

/// Which paper a cut goes on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SheetKind {
    /// 6 seconds a page, or 3 when the cut has more cel columns than
    /// [`Layout::most_on_six`].
    #[default]
    Auto,
    /// Always 6 seconds a page (two columns of 3 seconds).
    Six,
    /// Always 3 seconds a page (one column, the page wide).
    Three,
}

/// Where the columns and rows go, so the sheet can be made to match the paper
/// a studio prints. Sizes are pixels of the page at 150 dpi; the default is
/// the paper this crate has always drawn. Out-of-range values are brought in
/// (see [`Layout::clamped`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub sheet: SheetKind,
    /// The A, B, C … columns printed in each group on a 6-second sheet.
    pub six_columns: usize,
    /// The most cel columns a 6-second sheet takes before a cut goes on the
    /// 3-second one ([`SheetKind::Auto`]).
    pub most_on_six: usize,
    /// The A, B, C … columns printed in each group on a 3-second sheet.
    pub three_columns: usize,
    /// One frame's row.
    pub row: i32,
    /// The frame numbers.
    pub frame_col: i32,
    /// The seconds beside them.
    pub second_col: i32,
    /// セリフ (0: none).
    pub speech_col: i32,
    /// CAMERA (0: none).
    pub camera_col: i32,
    /// One 3-second column of a 6-second sheet (the page is two of them wide).
    pub block_width: i32,
}

impl Default for Layout {
    fn default() -> Self {
        Layout {
            sheet: SheetKind::Auto,
            six_columns: 5,
            most_on_six: COLUMNS_6,
            three_columns: 10,
            row: 19,
            frame_col: 34,
            second_col: 16,
            speech_col: 40,
            camera_col: 70,
            block_width: BLOCK_W,
        }
    }
}

impl Layout {
    /// The layout with every size in a range the paper can be drawn at.
    pub fn clamped(self) -> Layout {
        let block_width = self.block_width.clamp(400, 900);
        // Leave the A, B, C … columns at least half the block.
        let fixed = block_width / 2;
        let frame_col = self.frame_col.clamp(20, 80);
        let second_col = self.second_col.clamp(0, 40);
        let speech_col = self.speech_col.clamp(0, 200);
        let camera_col = self.camera_col.clamp(0, 200);
        let over = (frame_col + second_col + speech_col + camera_col - fixed).max(0);
        // Too wide altogether: take it from CAMERA, then セリフ.
        let camera_cut = over.min(camera_col);
        let speech_cut = (over - camera_cut).min(speech_col);
        Layout {
            sheet: self.sheet,
            six_columns: self.six_columns.clamp(1, 26),
            most_on_six: self.most_on_six.clamp(1, 26),
            three_columns: self.three_columns.clamp(1, 26),
            row: self.row.clamp(12, 40),
            frame_col,
            second_col,
            speech_col: speech_col - speech_cut,
            camera_col: camera_col - camera_cut,
            block_width,
        }
    }

    /// Pages, and frames on each, for a sheet of `duration` frames and `tracks`
    /// cel columns.
    pub fn pages(&self, duration: usize, tracks: usize) -> (usize, usize) {
        let three = match self.sheet {
            SheetKind::Auto => tracks > self.most_on_six,
            SheetKind::Six => false,
            SheetKind::Three => true,
        };
        if three {
            (duration.div_ceil(HALF).max(1), HALF)
        } else {
            (duration.div_ceil(FRAMES_PER_PAGE).max(1), FRAMES_PER_PAGE)
        }
    }

    fn grid(&self, row: i32) -> i32 {
        BLOCK_TOP + 3 * HEAD_ROW + row * self.row
    }

    fn page_width(&self) -> i32 {
        2 * M + 2 * self.block_width + BLOCK_GAP
    }

    /// The page ends a little under the last row, as A4 does at the default.
    fn page_height(&self) -> u32 {
        (self.grid(HALF as i32) + FOOT) as u32
    }

    /// The fixed columns of a block, ACTION's left edge to CELL's.
    fn middle(&self) -> i32 {
        self.frame_col + self.second_col + self.speech_col
    }
}

/// What is printed over the columns and in the header boxes. A studio's sheet
/// may call them otherwise (台詞 for セリフ, 秒数 for SECOND …).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Labels {
    pub action: String,
    pub speech: String,
    pub cell: String,
    pub camera: String,
    /// The header boxes, left to right: 話数, TITLE, SCENE, CUT, SECOND, NAME,
    /// シート (the last one is split for 「N 枚 ／ n 枚目」).
    pub header: [String; 7],
}

impl Default for Labels {
    fn default() -> Self {
        Labels {
            action: "ACTION".into(),
            speech: "セリフ".into(),
            cell: "CELL".into(),
            camera: "CAMERA".into(),
            header: ["話数", "TITLE", "SCENE", "CUT", "SECOND", "NAME", "シート"].map(String::from),
        }
    }
}

/// `#rrggbb`, if it is one.
pub fn hex_color(text: &str) -> Option<[u8; 3]> {
    let hex = text.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let at = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some([at(0)?, at(2)?, at(4)?])
}

// The two frame columns.
const BLOCK_TOP: i32 = 250;
const BLOCK_W: i32 = 560;
/// The band under the end of the cut: two rows deep, and not quite solid so
/// it reads as part of the sheet rather than a printing fault.
/// Rows deep.
const END_BAND: i32 = 2;
const END_BAND_ALPHA: f32 = 0.8;

/// Written in the memo of a 3-second sheet, right of the printed MEMO.
const THREE_SECONDS: &str = "3秒シート";
const MEMO_X: f32 = 100.0;

/// The most cel columns a 6-second sheet takes before the 3-second one (A–H).
const COLUMNS_6: usize = 8;

/// How far down the sheet has to go: the cut's length, or past it when a track
/// still has something written there (a 原画 after the end happens, and is
/// not for this crate to throw away).
fn extent(table: &TimeTable) -> usize {
    let last = table
        .tracks
        .iter()
        .flat_map(|t| &t.frames)
        .map(|(f, _)| *f + 1)
        .max()
        .unwrap_or(0);
    table.duration.max(last)
}
const BLOCK_GAP: i32 = 40;
const HEAD_ROW: i32 = 18;

fn font(given: Option<&Path>) -> Result<FontVec> {
    let mut candidates: Vec<PathBuf> = given.map(Path::to_path_buf).into_iter().collect();
    let windows = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    for name in [
        "BIZ-UDGothicR.ttc",
        "YuGothM.ttc",
        "meiryo.ttc",
        "msgothic.ttc",
    ] {
        candidates.push(Path::new(&windows).join("Fonts").join(name));
    }
    for path in [
        "/System/Library/Fonts/ヒラギノ角ゴシック W3.ttc",
        "/System/Library/Fonts/Hiragino Sans GB.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
    ] {
        candidates.push(PathBuf::from(path));
    }
    for path in candidates {
        if let Ok(bytes) = std::fs::read(&path)
            && let Ok(font) = FontVec::try_from_vec_and_index(bytes, 0)
        {
            return Ok(font);
        }
    }
    Err(safety(
        "紙のタイムシートに使う日本語フォントが見つかりません（Header::font で指定できます）。",
    ))
}

#[derive(Clone, Copy)]
enum Align {
    Left,
    Center,
    Right,
}

struct Page<'a> {
    img: RgbaImage,
    font: &'a FontVec,
    ink: [u8; 3],
    /// The ink at half strength, for the lines between frames and columns.
    faint: [u8; 3],
    paper: [u8; 3],
    pen: [u8; 3],
}

impl Page<'_> {
    fn blend(&mut self, x: i32, y: i32, color: [u8; 3], a: f32) {
        if x < 0
            || y < 0
            || x >= self.img.width() as i32
            || y >= self.img.height() as i32
            || a <= 0.0
        {
            return;
        }
        let p = self.img.get_pixel_mut(x as u32, y as u32);
        let a = a.min(1.0);
        for c in 0..3 {
            p[c] = (p[c] as f32 * (1.0 - a) + color[c] as f32 * a).round() as u8;
        }
    }

    fn fill(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, color: [u8; 3]) {
        for y in y0.max(0)..y1.min(self.img.height() as i32) {
            for x in x0.max(0)..x1.min(self.img.width() as i32) {
                self.blend(x, y, color, 1.0);
            }
        }
    }

    /// A horizontal line `weight` px thick, its top at `y`.
    fn hline(&mut self, x0: i32, x1: i32, y: i32, weight: i32, color: [u8; 3]) {
        self.fill(x0, y, x1, y + weight, color);
    }

    /// A light tint over the rows a cut has already ended on. Faint enough to
    /// read and to write on, and it goes down before the lines and the marks,
    /// so nothing drawn there is hidden by it.
    fn wash(&mut self, x0: i32, y0: i32, x1: i32, y1: i32) {
        self.tint(x0, y0, x1, y1, self.ink, 0.18);
    }

    /// A rectangle of `color` laid over what is already there.
    fn tint(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, color: [u8; 3], alpha: f32) {
        for y in y0.max(0)..y1.min(self.img.height() as i32) {
            for x in x0.max(0)..x1.min(self.img.width() as i32) {
                self.blend(x, y, color, alpha);
            }
        }
    }

    /// A band of `color` that whatever is already there is knocked out of:
    /// where the paper was clean the band is solid, and the lines, numbers and
    /// marks under it come back in the colour of the paper, as reversed-out
    /// printing. Half-dark edges stay half, so the type keeps its shape.
    fn snapshot(&self, x0: i32, y0: i32, x1: i32, y1: i32) -> Vec<[u8; 3]> {
        let mut out = Vec::new();
        for y in y0.max(0)..y1.min(self.img.height() as i32) {
            for x in x0.max(0)..x1.min(self.img.width() as i32) {
                let p = self.img.get_pixel(x as u32, y as u32);
                out.push([p[0], p[1], p[2]]);
            }
        }
        out
    }

    /// Whatever has been drawn over the rectangle since `before` was taken
    /// comes back in the colour of the paper, as reversed-out printing: only
    /// the hand's own marks, since the printed grid was already there when the
    /// snapshot was taken. Half-dark edges stay half, so type keeps its shape.
    fn reverse_out(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, before: &[[u8; 3]]) {
        let lum = |c: [u8; 3]| 0.299 * c[0] as f32 + 0.587 * c[1] as f32 + 0.114 * c[2] as f32;
        let mut i = 0;
        for y in y0.max(0)..y1.min(self.img.height() as i32) {
            for x in x0.max(0)..x1.min(self.img.width() as i32) {
                let was = before[i];
                i += 1;
                let p = self.img.get_pixel_mut(x as u32, y as u32);
                let now = [p[0], p[1], p[2]];
                let span = lum(was) - lum(self.pen);
                if span <= 0.0 {
                    continue;
                }
                let drawn = ((lum(was) - lum(now)) / span).clamp(0.0, 1.0);
                for c in 0..3 {
                    p[c] = (was[c] as f32 * (1.0 - drawn) + self.paper[c] as f32 * drawn).round()
                        as u8;
                }
            }
        }
    }

    fn vline(&mut self, x: i32, y0: i32, y1: i32, weight: i32, color: [u8; 3]) {
        self.fill(x, y0, x + weight, y1, color);
    }

    /// A wavy vertical line around `x`; its phase follows `y` on the page, so
    /// waves drawn row by row join up.
    fn wave(&mut self, x: i32, y0: i32, y1: i32, color: [u8; 3], u: f32) {
        let (period, amplitude) = (18.0 * u, 3.0 * u);
        let thick = u.round().max(1.0) as i32;
        let at =
            |y: i32| (amplitude * (y as f32 * std::f32::consts::TAU / period).sin()).round() as i32;
        for y in y0..y1 {
            // Join to the row above so the steep parts have no gaps.
            let (a, b) = (at(y - 1), at(y));
            self.fill(x + a.min(b) - thick, y, x + a.max(b) + thick, y + 1, color);
        }
    }

    fn rect(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, weight: i32, color: [u8; 3]) {
        self.hline(x0, x1, y0, weight, color);
        self.hline(x0, x1, y1 - weight, weight, color);
        self.vline(x0, y0, y1, weight, color);
        self.vline(x1 - weight, y0, y1, weight, color);
    }

    fn width_of(&self, text: &str, px: f32) -> f32 {
        let font = self.font.as_scaled(PxScale::from(px));
        let mut width = 0.0;
        let mut prev = None;
        for c in text.chars() {
            let id = font.glyph_id(c);
            if let Some(p) = prev {
                width += font.kern(p, id);
            }
            width += font.h_advance(id);
            prev = Some(id);
        }
        width
    }

    /// Text centred on `mid` vertically; shrunk to fit `fit` px wide if given.
    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        text: &str,
        x: f32,
        mid: f32,
        px: f32,
        align: Align,
        color: [u8; 3],
        fit: Option<f32>,
    ) {
        let mut px = px;
        if let Some(fit) = fit {
            let width = self.width_of(text, px);
            if width > fit && width > 0.0 {
                px = (px * fit / width).max(6.0);
            }
        }
        let scale = PxScale::from(px);
        let width = self.width_of(text, px);
        let font = self.font.as_scaled(scale);
        let baseline = mid + (font.ascent() + font.descent()) / 2.0;
        let mut caret = match align {
            Align::Left => x,
            Align::Center => x - width / 2.0,
            Align::Right => x - width,
        };
        let mut prev = None;
        for c in text.chars() {
            let id = font.glyph_id(c);
            if let Some(p) = prev {
                caret += font.kern(p, id);
            }
            let glyph = id.with_scale_and_position(scale, point(caret, baseline));
            if let Some(outline) = self.font.outline_glyph(glyph) {
                let bounds = outline.px_bounds();
                let mut marks = Vec::new();
                outline.draw(|gx, gy, cover| {
                    marks.push((
                        bounds.min.x as i32 + gx as i32,
                        bounds.min.y as i32 + gy as i32,
                        cover,
                    ))
                });
                for (gx, gy, cover) in marks {
                    self.blend(gx, gy, color, cover);
                }
            }
            caret += font.h_advance(id);
            prev = Some(id);
        }
    }
}

/// What a cel column shows where its cel changes.
fn mark(value: &str) -> Option<String> {
    match value {
        NULL_CELL => Some("×".into()),
        "SYMBOL_HYPHEN" | "" => None,
        other => Some(other.to_string()),
    }
}

const TICK_1: &str = "SYMBOL_TICK_1";
const TICK_2: &str = "SYMBOL_TICK_2";
const REFERENCEFRAME: &str = "OPTION_REFERENCEFRAME";

fn is_tick(value: &str) -> bool {
    matches!(value, TICK_1 | TICK_2 | "SYMBOL_HYPHEN")
}

/// The cel (or ×) a track holds at `frame`, ○ ● and `-` keeping the one before.
fn real_at(track: &Track, frame: usize) -> Option<&str> {
    track
        .frames
        .iter()
        .take_while(|(f, _)| *f <= frame)
        .map(|(_, c)| c.value.as_str())
        .filter(|v| !is_tick(v))
        .last()
}

/// Pages, and frames on each: 6-second sheets of A–E, or 3-second sheets of
/// A–J when there are more cel columns than eight.
///
/// 6 枚までの紙が倍になるより、欄が細いほうが読める、というのが現場の答え。
/// A–H までは 6 秒の紙を広げて使い、それを超えたら 3 秒の紙に移ります。
pub fn layout(duration: usize, tracks: usize) -> (usize, usize) {
    Layout::default().pages(duration, tracks)
}

fn draw_header(
    page: &mut Page,
    header: &Header,
    duration: usize,
    fps: usize,
    index: usize,
    count: usize,
) {
    let (top, label, value) = (M, 22, 44);
    let right = page.img.width() as i32 - M;
    // Widths for a 6-second sheet, scaled to the page.
    let scale = (right - M) as f32 / 1160.0;
    let names = &header.labels.header;
    let columns: [(&str, f32, String); 7] = [
        (&names[0], 90.0, header.episode.clone()),
        (&names[1], 330.0, header.title.clone()),
        (&names[2], 90.0, header.scene.clone()),
        (&names[3], 110.0, header.cut.clone()),
        (
            &names[4],
            190.0,
            format!("{}  +  {}", duration / fps, duration % fps),
        ),
        (&names[5], 170.0, String::new()),
        (&names[6], 180.0, String::new()),
    ];
    page.rect(M, top, right, top + label + value, 2, page.ink);
    page.hline(M, right, top + label, 1, page.ink);
    let mut x = M;
    for (i, (name, base, text)) in columns.iter().enumerate() {
        let width = if i == columns.len() - 1 {
            right - x
        } else {
            (base * scale).round() as i32
        };
        if i > 0 {
            page.vline(x, top, top + label + value, 1, page.ink);
        }
        let mid = x as f32 + width as f32 / 2.0;
        page.text(
            name,
            mid,
            (top + label / 2) as f32,
            12.0,
            Align::Center,
            page.ink,
            Some(width as f32 - 4.0),
        );
        if !text.is_empty() {
            page.text(
                text,
                mid,
                (top + label + value / 2) as f32,
                20.0,
                Align::Center,
                page.pen,
                Some(width as f32 - 12.0),
            );
        }
        if i == columns.len() - 1 {
            // 「N 枚 ／ n 枚目」 split by a diagonal.
            let (x0, y0, y1) = (x, top + label, top + label + value);
            for t in 0..width {
                page.blend(x0 + t, y1 - (t * value) / width.max(1), page.ink, 1.0);
            }
            page.text(
                &format!("{count} 枚"),
                x0 as f32 + width as f32 * 0.3,
                (y0 + 14) as f32,
                15.0,
                Align::Center,
                page.pen,
                None,
            );
            page.text(
                &format!("{} 枚目", index + 1),
                x0 as f32 + width as f32 * 0.72,
                (y1 - 13) as f32,
                15.0,
                Align::Center,
                page.pen,
                None,
            );
        }
        x += width;
    }
}

/// A ring (原画) or a triangle (中割参考) around a number in the ACTION column.
fn keyed(page: &mut Page, cx: i32, mid: i32, number: &str, triangle: bool, u: f32) {
    let (fx, fy) = (cx as f32, mid as f32);
    if triangle {
        let corners = [
            (fx, fy - 9.0 * u),
            (fx - 9.5 * u, fy + 7.0 * u),
            (fx + 9.5 * u, fy + 7.0 * u),
        ];
        let steps = (40.0 * u).ceil() as i32;
        for k in 0..3 {
            let ((x0, y0), (x1, y1)) = (corners[k], corners[(k + 1) % 3]);
            for s in 0..=steps {
                let t = s as f32 / steps as f32;
                page.blend(
                    (x0 + (x1 - x0) * t).round() as i32,
                    (y0 + (y1 - y0) * t).round() as i32,
                    page.pen,
                    1.0,
                );
            }
        }
        page.text(
            number,
            fx,
            fy + 2.0 * u,
            8.0 * u,
            Align::Center,
            page.pen,
            Some(10.0 * u),
        );
    } else {
        ring(page, cx, mid, 8.5 * u, false);
        page.text(
            number,
            fx,
            fy,
            9.0 * u,
            Align::Center,
            page.pen,
            Some(13.0 * u),
        );
    }
}

/// A circle outline, or a filled one (●).
fn ring(page: &mut Page, cx: i32, cy: i32, radius: f32, filled: bool) {
    let r = radius.ceil() as i32 + 1;
    for y in -r..=r {
        for x in -r..=r {
            let d = ((x * x + y * y) as f32).sqrt();
            let cover = if filled {
                (radius + 0.5 - d).clamp(0.0, 1.0)
            } else {
                (1.0 - (d - radius).abs()).clamp(0.0, 1.0)
            };
            page.blend(cx + x, cy + y, page.pen, cover);
        }
    }
}

/// Where a block's A, B, C … columns are: the width of one, and the left edge
/// of the ACTION (原画) and CELL (動画) groups. Both groups are the same width.
struct BlockColumns {
    col: i32,
    action_x: i32,
    cell_x: i32,
}

impl BlockColumns {
    fn of(x: i32, width: i32, n: i32, layout: &Layout) -> BlockColumns {
        let col = ((width - layout.middle() - layout.camera_col) / (2 * n)).max(4);
        BlockColumns {
            col,
            action_x: x,
            cell_x: x + n * col + layout.middle(),
        }
    }
}

/// The two groups of cel columns on the sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Column {
    /// 原画 (ACTION).
    Action,
    /// 動画 (CELL).
    Cell,
}

/// A box on a page, in pixels of the image [`render`] draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.x + self.width && y >= self.y && y < self.y + self.height
    }
}

/// One cel column at one frame, and the page it is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spot {
    pub page: usize,
    pub column: Column,
    pub track: usize,
    pub frame: usize,
}

/// Where everything is on the pages [`render`] draws, so that a screen showing
/// them can tell which frame and column was clicked, or mark the frame being
/// shown. The same sums the drawing uses, so the two always agree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Geometry {
    /// Pages.
    pub count: usize,
    /// Frames on a page (144 on a 6-second sheet, 72 on a 3-second one).
    pub per_page: usize,
    blocks: i32,
    block_w: i32,
    /// The A, B, C … columns printed in each group.
    pub columns: usize,
    layout: Layout,
}

impl Geometry {
    /// The pages for a sheet `frames` long (the cut, or as far as anything is
    /// written) with `tracks` cel columns.
    pub fn new(frames: usize, tracks: usize) -> Geometry {
        Geometry::with_layout(frames, tracks, Layout::default())
    }

    /// The pages for a sheet laid out as `layout` says.
    pub fn with_layout(frames: usize, tracks: usize, layout: Layout) -> Geometry {
        let layout = layout.clamped();
        let (count, per_page) = layout.pages(frames, tracks);
        // A 6-second sheet: two blocks of A–E, widened to A–H when the cut needs
        // it. A 3-second sheet: one block, the page wide, of A–J.
        let (blocks, columns) = if per_page == FRAMES_PER_PAGE {
            (2, layout.six_columns)
        } else {
            (1, layout.three_columns)
        };
        let width = layout.page_width();
        Geometry {
            count,
            per_page,
            blocks,
            block_w: (width - 2 * M - (blocks - 1) * BLOCK_GAP) / blocks,
            columns: columns.max(tracks),
            layout,
        }
    }

    /// The pages [`render`] draws for `sheet` (its first time table).
    pub fn of(sheet: &Sheet) -> Option<Geometry> {
        Geometry::of_with(sheet, Layout::default())
    }

    /// The pages [`render`] draws for `sheet` with [`Header::layout`] `layout`.
    pub fn of_with(sheet: &Sheet, layout: Layout) -> Option<Geometry> {
        sheet.tables.first().map(|t| Geometry::of_table(t, layout))
    }

    // Pages cover the cut and anything drawn after it: a 原画 past the end is
    // a real thing, so it gets a page rather than falling off the sheet.
    fn of_table(table: &TimeTable, layout: Layout) -> Geometry {
        Geometry::with_layout(extent(table), table.columns.len(), layout)
    }

    /// The size of every page, in pixels.
    pub fn page_size(&self) -> (u32, u32) {
        (self.layout.page_width() as u32, self.layout.page_height())
    }

    fn block_of(&self, frame: usize) -> (usize, i32, BlockColumns, i32) {
        let page = frame / self.per_page;
        let on_page = frame % self.per_page;
        let block = (on_page / HALF) as i32;
        let row = (on_page % HALF) as i32;
        let x = M + block * (self.block_w + BLOCK_GAP);
        (
            page,
            x,
            BlockColumns::of(x, self.block_w, self.columns as i32, &self.layout),
            row,
        )
    }

    fn grid(&self, row: i32) -> i32 {
        self.layout.grid(row)
    }

    /// The box of one cel column at `frame`, and the page it is on. `None` past
    /// the columns printed.
    pub fn cell(&self, column: Column, track: usize, frame: usize) -> Option<(usize, Rect)> {
        if track >= self.columns {
            return None;
        }
        let (page, _, c, row) = self.block_of(frame);
        let left = match column {
            Column::Action => c.action_x,
            Column::Cell => c.cell_x,
        };
        Some((
            page,
            Rect {
                x: left + track as i32 * c.col,
                y: self.grid(row),
                width: c.col,
                height: self.layout.row,
            },
        ))
    }

    /// The row of `frame` across its whole block (ACTION to CAMERA), and its page.
    pub fn row(&self, frame: usize) -> (usize, Rect) {
        let (page, x, _, row) = self.block_of(frame);
        (
            page,
            Rect {
                x,
                y: self.grid(row),
                width: self.block_w,
                height: self.layout.row,
            },
        )
    }

    /// The cel column and frame under a point of page `page`, if any.
    pub fn hit(&self, page: usize, x: i32, y: i32) -> Option<Spot> {
        if page >= self.count {
            return None;
        }
        let grid = self.grid(0);
        if y < grid || y >= self.grid(HALF as i32) {
            return None;
        }
        let row = ((y - grid) / self.layout.row) as usize;
        for block in 0..self.blocks {
            let bx = M + block * (self.block_w + BLOCK_GAP);
            let c = BlockColumns::of(bx, self.block_w, self.columns as i32, &self.layout);
            let frame = page * self.per_page + block as usize * HALF + row;
            for (column, left) in [(Column::Action, c.action_x), (Column::Cell, c.cell_x)] {
                let group = Rect {
                    x: left,
                    y: grid,
                    width: c.col * self.columns as i32,
                    height: HALF as i32 * self.layout.row,
                };
                if group.contains(x, y) {
                    let track = ((x - left) / c.col) as usize;
                    return Some(Spot {
                        page,
                        column,
                        track,
                        frame,
                    });
                }
            }
        }
        None
    }
}

/// Every page of the sheet, in order.
pub fn render(sheet: &Sheet, header: &Header) -> Result<Vec<RgbaImage>> {
    let table = sheet
        .tables
        .first()
        .ok_or_else(|| safety("タイムシートが空です。"))?;
    let font = font(header.font.as_deref())?;
    let geometry = Geometry::of_table(table, header.layout);
    let Geometry {
        count,
        per_page,
        blocks,
        block_w,
        columns,
        layout,
    } = geometry;
    let (width, height) = geometry.page_size();
    let fps = header.fps.max(1) as usize;
    let douga: Vec<Douga> = table.tracks.iter().map(Douga::of).collect();
    let style = Style {
        dot: dot_of(table),
        action_only: header.action_only,
        hold: header.hold,
        layout,
        labels: &header.labels,
    };
    let mut out = Vec::with_capacity(count);
    for index in 0..count {
        let c = header.colors;
        let faint = [0, 1, 2].map(|i| ((c.ink[i] as u16 + c.paper[i] as u16) / 2) as u8);
        let paper = Rgba([c.paper[0], c.paper[1], c.paper[2], 255]);
        let mut page = Page {
            img: RgbaImage::from_pixel(width, height, paper),
            font: &font,
            ink: c.ink,
            faint,
            paper: c.paper,
            pen: c.pen,
        };
        draw_header(&mut page, header, table.duration, fps, index, count);
        page.text("MEMO", M as f32, 130.0, 13.0, Align::Left, page.ink, None);
        if per_page == HALF {
            // Say it is a 3-second sheet, so nobody reads it as a 6-second one.
            page.text(
                THREE_SECONDS,
                MEMO_X,
                130.0,
                26.0,
                Align::Left,
                page.pen,
                None,
            );
        }
        for block in 0..blocks {
            let x = M + block * (block_w + BLOCK_GAP);
            let at = Block {
                x,
                width: block_w,
                columns: columns as i32,
                first: index * per_page + block as usize * HALF,
            };
            draw_block(&mut page, &at, table, &douga, &style, fps);
        }
        out.push(page.img);
    }
    Ok(out)
}

/// Of the two 中割 marks, the one used more is drawn ・, the other a small ○.
fn dot_of(table: &TimeTable) -> &'static str {
    let used = |kind: &str| {
        let cells = table.tracks.iter().flat_map(|t| &t.frames);
        cells.filter(|(_, c)| c.value == kind).count()
    };
    if used(TICK_1) >= used(TICK_2) {
        TICK_1
    } else {
        TICK_2
    }
}

/// How the marks are drawn on every page.
struct Style<'a> {
    /// The 中割 mark drawn ・ (the other is a small ○).
    dot: &'static str,
    action_only: bool,
    hold: usize,
    layout: Layout,
    labels: &'a Labels,
}

/// How long the drawing shown at `frame` is held: from the change it starts at
/// to the next one (○ ● count as changes when `ticks`), or the end of the cut.
fn held_for(track: &Track, frame: usize, ticks: bool, duration: usize) -> usize {
    let counts = |v: &str| ticks || !is_tick(v);
    let start = track
        .frames
        .iter()
        .rev()
        .find(|(f, c)| *f <= frame && counts(&c.value))
        .map(|(f, _)| *f)
        .unwrap_or(0);
    let end = track
        .frames
        .iter()
        .find(|(f, c)| *f > frame && counts(&c.value))
        .map(|(f, _)| *f)
        .unwrap_or(duration);
    end.saturating_sub(start)
}

/// Where one 72-frame block goes and how many A, B, C … columns it has.
struct Block {
    x: i32,
    width: i32,
    columns: i32,
    first: usize,
}

/// The 動画 numbers of a track whose 中割 marks call for in-betweens: every
/// drawing numbered in order of appearance (a key again keeps its number,
/// each ○ / ● is a new in-between). `None`: no marks, the numbers as they are.
struct Douga(Option<HashMap<usize, String>>);

impl Douga {
    fn of(track: &Track) -> Douga {
        if !track
            .frames
            .iter()
            .any(|(_, c)| matches!(c.value.as_str(), TICK_1 | TICK_2))
        {
            return Douga(None);
        }
        let mut keys: HashMap<&str, usize> = HashMap::new();
        let mut next = 0;
        let mut at = HashMap::new();
        for (frame, cell) in &track.frames {
            let value = cell.value.as_str();
            let number = match value {
                TICK_1 | TICK_2 => {
                    next += 1;
                    next
                }
                v if v.starts_with("SYMBOL_") || v.is_empty() => continue,
                v => *keys.entry(v).or_insert_with(|| {
                    next += 1;
                    next
                }),
            };
            at.insert(*frame, number.to_string());
        }
        Douga(Some(at))
    }
}

fn draw_block(
    page: &mut Page,
    b: &Block,
    table: &TimeTable,
    douga: &[Douga],
    style: &Style,
    fps: usize,
) {
    let n = b.columns;
    let layout = &style.layout;
    let row_h = layout.row;
    let BlockColumns {
        col,
        action_x,
        cell_x,
    } = BlockColumns::of(b.x, b.width, n, layout);
    let frame_x = action_x + n * col;
    let second_x = frame_x + layout.frame_col;
    let camera_x = cell_x + n * col;
    let right = b.x + b.width;
    let top = BLOCK_TOP;
    let first = b.first;
    // Group names, the printed letters, and the column names (written in).
    let letters_y = top + HEAD_ROW;
    let names_y = top + 2 * HEAD_ROW;
    let grid = top + 3 * HEAD_ROW;
    let bottom = grid + HALF as i32 * row_h;
    // 終了より下は死んでいる行。罫線を引く前に薄く敷いておきます。線 1 本
    // では 1 秒ごとの太い罫線と見分けがつかないので、どこまでが生きている
    // かはひと目で分かるようにします。
    let live = table.duration.saturating_sub(first).min(HALF) as i32;
    if live < HALF as i32 {
        page.wash(action_x, grid + live * row_h, right, bottom);
    }

    page.hline(action_x, frame_x, letters_y, 1, page.ink);
    page.hline(cell_x, camera_x, letters_y, 1, page.ink);
    page.hline(action_x, frame_x, names_y, 1, page.faint);
    page.hline(cell_x, camera_x, names_y, 1, page.faint);
    // Each name over its column, shrunk to fit; none over a column too narrow.
    let labels = style.labels;
    for (name, x0, x1, y, px) in [
        (&labels.action, action_x, frame_x, top + HEAD_ROW / 2, 10.0),
        (
            &labels.speech,
            second_x,
            cell_x,
            top + HEAD_ROW * 3 / 2,
            11.0,
        ),
        (&labels.cell, cell_x, camera_x, top + HEAD_ROW / 2, 10.0),
        (
            &labels.camera,
            camera_x,
            right,
            top + HEAD_ROW * 3 / 2,
            10.0,
        ),
    ] {
        if x1 - x0 >= 12 && !name.is_empty() {
            page.text(
                name,
                (x0 + x1) as f32 / 2.0,
                y as f32,
                px,
                Align::Center,
                page.ink,
                Some((x1 - x0 - 4) as f32),
            );
        }
    }
    let letter = |i: i32| char::from(b'A' + (i % 26) as u8).to_string();
    for i in 0..n {
        for x0 in [action_x, cell_x] {
            let cx = (x0 + i * col + col / 2) as f32;
            page.text(
                &letter(i),
                cx,
                (letters_y + HEAD_ROW / 2) as f32,
                10.0,
                Align::Center,
                page.ink,
                None,
            );
            // The names are written in by hand on paper: with the 動画 columns
            // left blank, they belong to the 原画 side only.
            let blank = style.action_only && x0 == cell_x;
            if let Some(name) = table.columns.get(i as usize).filter(|_| !blank) {
                page.text(
                    name,
                    cx,
                    (names_y + HEAD_ROW / 2) as f32,
                    10.0,
                    Align::Center,
                    page.pen,
                    Some(col as f32 - 4.0),
                );
            }
        }
    }

    // Rows: a faint line each frame, darker each 6, heavy each second.
    for row in 0..=HALF as i32 {
        let frame = first + row as usize; // frames above this line
        let y = grid + row * row_h;
        let (weight, color) = if frame.is_multiple_of(fps) {
            (2, page.ink)
        } else if frame.is_multiple_of(6) {
            (1, page.ink)
        } else {
            (1, page.faint)
        };
        // セリフ (with the seconds strip beside it) has no lines across, but
        // for the one under the heading.
        if row == 0 {
            page.hline(action_x, right, y, weight, color);
        } else {
            page.hline(action_x, second_x, y, weight, color);
            page.hline(cell_x, right, y, weight, color);
        }
    }
    // Columns: faint inside a group, ink between groups, heavy outside.
    for i in 1..n {
        page.vline(action_x + i * col, letters_y, bottom, 1, page.faint);
        page.vline(cell_x + i * col, letters_y, bottom, 1, page.faint);
    }
    // No line between the seconds strip and セリフ: one column.
    for edge in [frame_x, second_x, cell_x, camera_x] {
        page.vline(edge, top, bottom, 1, page.ink);
    }
    page.rect(action_x, top, right, bottom, 2, page.ink);

    // Frame numbers every 2, seconds each second, ▸ each half second.
    for row in 0..HALF {
        let frame = first + row + 1;
        let mid = (grid + row as i32 * row_h + row_h / 2) as f32;
        if frame.is_multiple_of(2) {
            page.text(
                &frame.to_string(),
                (second_x - 3) as f32,
                mid,
                11.0,
                Align::Right,
                page.ink,
                None,
            );
        }
        if frame.is_multiple_of(fps) && layout.second_col > 0 {
            page.text(
                &(frame / fps).to_string(),
                (second_x + layout.second_col / 2) as f32,
                mid,
                11.0,
                Align::Center,
                page.ink,
                None,
            );
        } else if frame.is_multiple_of((fps / 2).max(1)) {
            // ▸ right-aligned, its tip on the セリフ｜CELL line, centred on the
            // line between this frame and the next. (Drawn: not every font has it.)
            let ty = grid + (row as i32 + 1) * row_h;
            for dx in 0..6 {
                page.vline(
                    cell_x - 6 + dx,
                    ty - (5 - dx),
                    ty + (5 - dx) + 1,
                    1,
                    page.ink,
                );
            }
        }
    }

    let grid = Grid {
        rows: (0..=HALF as i32).map(|row| grid + row * row_h).collect(),
        action: (0..=n).map(|i| action_x + i * col).collect(),
        cell: (0..=n).map(|i| cell_x + i * col).collect(),
        left: action_x,
        right,
        first,
        skip: 0,
        unit: 1.0,
    };
    write_block(page, &grid, table, douga, style);
}

/// Where the rows and columns of one block are, whoever printed it.
struct Grid {
    /// The line above each row, and the one under the last.
    rows: Vec<i32>,
    /// The edges of the 原画 and 動画 columns (one more than the columns;
    /// empty: the paper has no such group).
    action: Vec<i32>,
    cell: Vec<i32>,
    /// The whole block, CAMERA and all.
    left: i32,
    right: i32,
    /// The frame of the first row, and the cel column the first one holds.
    first: usize,
    skip: usize,
    /// The size of the marks: 1 on this crate's own paper.
    unit: f32,
}

/// Write the cels, and the end of the cut, on a block that is printed already.
fn write_block(page: &mut Page, b: &Grid, table: &TimeTable, douga: &[Douga], style: &Style) {
    let (first, u) = (b.first, b.unit);
    let count = b.rows.len().saturating_sub(1);
    let px = |v: f32| (v * u).round().max(1.0) as i32;
    let middle = |edges: &[i32], i: usize| match edges.get(i..i + 2) {
        Some([a, b]) => Some(((a + b) / 2, b - a)),
        _ => None,
    };
    // The end of the cut, across the whole block. Drawn on the block the cut
    // ends *in*, the bottom row included: a cut of exactly 72 or 144 frames
    // used to fall between two blocks and get no line at all. It goes down
    // here, over the printed grid and under the marks: the sheet's own rules
    // and frame numbers are covered by it, and only what the shoot has to
    // read — cel numbers, ×, hold lines — is reversed out of it afterwards.
    let band = (first < table.duration && table.duration <= first + count).then(|| {
        let y = b.rows[table.duration - first];
        // Two rows deep, past the last row too.
        let end = y + END_BAND * (b.rows[count] - b.rows[0]) / count as i32;
        page.hline(b.left, b.right, y - px(1.0), px(3.0), page.pen);
        let pen = page.pen;
        page.tint(b.left, y, b.right, end, pen, END_BAND_ALPHA);
        (y, end, page.snapshot(b.left, y, b.right, end))
    });

    for (i, track) in table.tracks.iter().enumerate().skip(b.skip) {
        let action = middle(&b.action, i - b.skip);
        let cell = middle(&b.cell, i - b.skip);
        let numbers = douga.get(i).and_then(|d| d.0.as_ref());
        // 終了より後に原画が来ることはあります。あっていいものなので、
        // 切らずにそのまま描きます（敷いた薄い色の上に乗ります）。欄が
        // 空になったところで止めるので、止め線が紙の下まで伸びることは
        // ありません。
        let last = track.frames.iter().map(|(f, _)| *f).max().unwrap_or(0);
        let limit = table.duration.max(last + 1);
        for row in 0..count {
            let frame = first + row;
            if frame >= limit {
                break;
            }
            let y = b.rows[row];
            let row_h = b.rows[row + 1] - y;
            let mid = y + row_h / 2;
            let here = track
                .frames
                .iter()
                .find(|(f, _)| *f == frame)
                .map(|(_, c)| c);
            let Some(value) = real_at(track, frame) else {
                continue;
            };
            let tick = here.filter(|c| matches!(c.value.as_str(), TICK_1 | TICK_2));
            let starts = row == 0 || here.is_some_and(|c| !is_tick(&c.value));

            // 原画: ringed keys, 中割参考 in a triangle, ○ ●, ×, a line while
            // held and a wave after ×. ○ ● are drawings of their own, so they break
            // the hold here as they do in the 動画 column: a key with in-betweens
            // under it is not held, however far the next key is.
            let (ax, col) = action.unwrap_or_default();
            let long = |ticks: bool| held_for(track, frame, ticks, table.duration) >= style.hold;
            if action.is_none() {
                // No 原画 column for it on this paper.
            } else if let Some(t) = tick {
                if t.value == style.dot {
                    ring(page, ax, mid, 2.2 * u, true);
                } else {
                    ring(page, ax, mid, 3.2 * u, false);
                }
            } else if starts && value == NULL_CELL {
                page.text(
                    "×",
                    ax as f32,
                    mid as f32,
                    14.0 * u,
                    Align::Center,
                    page.pen,
                    None,
                );
            } else if starts && mark(value).is_some() {
                match here {
                    Some(cell) => keyed(
                        page,
                        ax,
                        mid,
                        value,
                        cell.options.iter().any(|o| o == REFERENCEFRAME),
                        u,
                    ),
                    // Held from the block before: the number again, not a new key.
                    None => page.text(
                        value,
                        ax as f32,
                        mid as f32,
                        12.0 * u,
                        Align::Center,
                        page.pen,
                        Some(col as f32 - 4.0),
                    ),
                }
            } else if value == NULL_CELL || long(true) {
                hold(page, ax, y, row_h, value, u);
            }
            let Some((cx, col)) = cell.filter(|_| !style.action_only) else {
                continue;
            };

            // 動画: the number where a drawing starts (an in-between too), a
            // line while held, × and a wave.
            let number = match numbers {
                Some(map) if value != NULL_CELL => map.get(&frame).cloned().or_else(|| {
                    if row == 0 {
                        last_number(map, frame)
                    } else {
                        None
                    }
                }),
                _ if starts => mark(value),
                _ => None,
            };
            match number {
                Some(text) => page.text(
                    &text,
                    cx as f32,
                    mid as f32,
                    14.0 * u,
                    Align::Center,
                    page.pen,
                    Some(col as f32 - 4.0),
                ),
                // The wave after × at any length; a hold line only for a long hold.
                None if value == NULL_CELL || long(numbers.is_some()) => {
                    hold(page, cx, y, row_h, value, u)
                }
                None => {}
            }
        }
    }
    if let Some((y, end, before)) = band {
        page.reverse_out(b.left, y, b.right, end, &before);
    }
}

/// A held cel: a line down the middle; after ×, a wavy one.
fn hold(page: &mut Page, cx: i32, y: i32, row: i32, value: &str, u: f32) {
    let weight = (2.0 * u).round().max(1.0) as i32;
    if value == NULL_CELL {
        page.wave(cx + 1, y, y + row + 1, page.pen, u);
    } else {
        page.vline(cx - (weight - 1) / 2, y, y + row + 1, weight, page.pen);
    }
}

/// The 動画 number in effect at `frame` (for the top of a block).
fn last_number(map: &HashMap<usize, String>, frame: usize) -> Option<String> {
    map.iter()
        .filter(|(f, _)| **f <= frame)
        .max_by_key(|(f, _)| **f)
        .map(|(_, n)| n.clone())
}

/// Draw the sheet and write its pages as PNG: `<base>.png` for one page,
/// `<base>_1.png`, `<base>_2.png` … for more. Returns the files written.
pub fn write_pages(sheet: &Sheet, header: &Header, base: &Path) -> Result<Vec<PathBuf>> {
    let pages = render(sheet, header)?;
    let stem = base
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "sheet".into());
    let mut out = Vec::new();
    for (i, page) in pages.iter().enumerate() {
        let name = if pages.len() == 1 {
            format!("{stem}.png")
        } else {
            format!("{stem}_{}.png", i + 1)
        };
        let path = base.with_file_name(name);
        page.save_with_format(&path, image::ImageFormat::Png)
            .map_err(|e| format!("書き込めません: {e}"))?;
        out.push(path);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// コマ・列から出した箱の真ん中を押すと、同じコマ・列が返ります（6 秒の紙と 3 秒の紙）。
    #[test]
    fn geometry_hits_the_cell_it_gives() {
        for (frames, tracks) in [(160, 2), (300, 12)] {
            let g = Geometry::new(frames, tracks);
            for frame in [0, 1, 71, 72, 143, 144, frames - 1] {
                for track in [0, tracks - 1] {
                    for column in [Column::Action, Column::Cell] {
                        let (page, r) = g.cell(column, track, frame).unwrap();
                        let spot = g.hit(page, r.x + r.width / 2, r.y + r.height / 2).unwrap();
                        assert_eq!(
                            spot,
                            Spot {
                                page,
                                column,
                                track,
                                frame
                            },
                            "{frames} {tracks}"
                        );
                        assert_eq!(g.row(frame).0, page);
                    }
                }
            }
            assert!(g.cell(Column::Cell, g.columns, 0).is_none());
            assert!(g.hit(0, 0, 0).is_none());
        }
    }

    /// 描いた紙と同じ数・同じ大きさ。
    #[test]
    fn geometry_matches_the_pages_drawn() {
        let sheet = xdts::from_str(SHEET).unwrap();
        let g = Geometry::of(&sheet).unwrap();
        let Ok(pages) = render(&sheet, &Header::for_sheet(&sheet)) else {
            return; // フォントの無い環境
        };
        assert_eq!(pages.len(), g.count);
        assert_eq!(pages[0].dimensions(), g.page_size());
    }

    const SHEET: &str = r#"exchangeDigitalTimeSheet Save Data
{"version":5,"header":{"cut":"1","scene":"1"},"timeTables":[{"name":"t","duration":160,"timeTableHeaders":[{"fieldId":0,"names":["A","BGhi"]}],
"fields":[{"fieldId":0,"tracks":[
{"trackNo":0,"frames":[{"frame":0,"data":[{"id":0,"values":["1"]}]},{"frame":6,"data":[{"id":0,"values":["2"]}]},{"frame":30,"data":[{"id":0,"values":["SYMBOL_NULL_CELL"]}]}]},
{"trackNo":1,"frames":[{"frame":0,"data":[{"id":0,"values":["1"]}]}]}]}]}]}
"#;

    /// 72コマ・144コマちょうどで終わる時、終了はブロックの一番下の行に来ます。
    /// 行が残らず薄く敷けないので、枠のすぐ外の帯が、どちらのブロックで
    /// 終わったのかを言います。
    #[test]
    fn a_cut_ending_on_the_last_row_gets_a_band() {
        // 帯は枠の下、grid + 72行 + 隙間 のところに来ます。
        let row = Layout::default().row;
        let band = BLOCK_TOP + 3 * HEAD_ROW + HALF as i32 * row + END_BAND * row - 1;
        let dark = |img: &RgbaImage, x0: u32, x1: u32| {
            (x0..x1)
                .filter(|&x| img.get_pixel(x, band as u32).0[1] < 100)
                .count()
        };
        for (duration, left, right) in [(72, true, false), (144, false, true)] {
            let text = format!(
                r#"exchangeDigitalTimeSheet Save Data
{{"version":5,"header":{{"cut":"1","scene":"1"}},"timeTables":[{{"name":"t","duration":{duration},"timeTableHeaders":[{{"fieldId":0,"names":["A"]}}],
"fields":[{{"fieldId":0,"tracks":[
{{"trackNo":0,"frames":[{{"frame":0,"data":[{{"id":0,"values":["1"]}}]}}]}}]}}]}}]}}
"#
            );
            let sheet = xdts::from_str(&text).unwrap();
            let img = match render(&sheet, &Header::default()) {
                Ok(mut pages) => pages.remove(0),
                Err(e) if e.to_string().contains("フォント") => return, // no Windows fonts here
                Err(e) => panic!("{e}"),
            };
            let mid = (M + BLOCK_W) as u32;
            assert_eq!(dark(&img, M as u32, mid) > 0, left, "{duration}コマ: 左");
            assert_eq!(
                dark(&img, mid + BLOCK_GAP as u32, img.width() - M as u32) > 0,
                right,
                "{duration}コマ: 右"
            );
        }
    }

    /// 終了より後に原画が来ることはあります。切らずに描き、紙も足ります。
    #[test]
    fn a_drawing_after_the_end_is_kept() {
        let text = r#"exchangeDigitalTimeSheet Save Data
{"version":5,"header":{"cut":"1","scene":"1"},"timeTables":[{"name":"t","duration":120,"timeTableHeaders":[{"fieldId":0,"names":["A"]}],
"fields":[{"fieldId":0,"tracks":[
{"trackNo":0,"frames":[{"frame":0,"data":[{"id":0,"values":["1"]}]},{"frame":150,"data":[{"id":0,"values":["2"]}]}]}]}]}]}
"#;
        let sheet = xdts::from_str(text).unwrap();
        let table = &sheet.tables[0];
        // The cut is 120 frames, but something is written at 150.
        assert_eq!((table.duration, extent(table)), (120, 151));
        // So the sheet is two 6-second pages, not one: the 2 would have fallen
        // off the end of a sheet cut to the cut's own length.
        assert_eq!(layout(extent(table), table.columns.len()).0, 2);
        assert_eq!(layout(table.duration, table.columns.len()).0, 1);
    }

    /// A sheet of `tracks` cel columns, each with a 1 on the first frame.
    fn with_columns(tracks: usize) -> String {
        let tracks: Vec<String> = (0..tracks)
            .map(|i| {
                format!(r#"{{"trackNo":{i},"frames":[{{"frame":0,"data":[{{"id":0,"values":["1"]}}]}}]}}"#)
            })
            .collect();
        let names: Vec<String> = (0..tracks.len()).map(|i| format!(r#""C{i}""#)).collect();
        format!(
            "exchangeDigitalTimeSheet Save Data
{{\"header\":{{\"cut\":\"1\",\"scene\":\"1\"}},             \"timeTables\":[{{\"duration\":48,\"name\":\"t\",             \"fields\":[{{\"fieldId\":0,\"tracks\":[{}]}}],             \"timeTableHeaders\":[{{\"fieldId\":0,\"names\":[{}]}}]}}],\"version\":5}}",
            tracks.join(","),
            names.join(",")
        )
    }

    /// Pen in the memo, right of the printed MEMO (None: no font here).
    fn memo_pen(tracks: usize) -> Option<usize> {
        let sheet = xdts::from_str(&with_columns(tracks)).unwrap();
        let images = render(&sheet, &Header::default()).ok()?;
        let paper = Colors::default().paper;
        Some(
            images[0]
                .enumerate_pixels()
                .filter(|(x, y, p)| {
                    (90..600).contains(x) && (106..250).contains(y) && p.0[..3] != paper
                })
                .count(),
        )
    }

    #[test]
    fn a_3_second_sheet_says_so_in_the_memo() {
        let (Some(six), Some(three)) = (memo_pen(8), memo_pen(9)) else {
            return; // no font on this machine
        };
        assert_eq!(six, 0, "a 6-second sheet leaves the memo blank");
        assert!(three > 100, "{three}");
    }

    #[test]
    fn a_sheet_becomes_paper_pages() {
        assert_eq!((pages(1, 2), pages(144, 2), pages(145, 2)), (1, 1, 2));
        // A–H still fit a 6-second sheet; past that, 3-second sheets of A–J.
        assert_eq!(
            (layout(144 * 10, 5), layout(145, 8), layout(145, 9)),
            ((10, 144), (2, 144), (3, 72)),
            "by cel columns, not length"
        );
        let header = Header {
            title: "YMM".into(),
            episode: "3".into(),
            cut: "c013".into(),
            fps: 24,
            ..Header::default()
        };
        let sheet = xdts::from_str(SHEET).unwrap();
        let images = match render(&sheet, &header) {
            Ok(images) => images,
            Err(e) if e.to_string().contains("フォント") => return, // no Windows fonts here
            Err(e) => panic!("{e}"),
        };
        assert_eq!(images.len(), 2, "160 frames: two pages");
        assert_eq!(images[0].dimensions(), (1240, 1754), "A4 at 150 dpi");
        // Something was written on the paper (lines, numbers).
        let inked = images[0].pixels().filter(|p| p[1] < 120).count();
        assert!(inked > 10_000, "{inked}");
    }

    /// A studio's own layout: the page follows the sizes, a box from the
    /// geometry still hits its own frame and column, and the paper is drawn
    /// at that size.
    #[test]
    fn a_layout_of_its_own_moves_the_columns_and_rows() {
        let layout = Layout {
            row: 24,
            speech_col: 0,
            camera_col: 120,
            block_width: 600,
            six_columns: 6,
            ..Layout::default()
        };
        let g = Geometry::with_layout(160, 2, layout);
        assert_eq!(g.columns, 6);
        assert_eq!(g.page_size(), (1320, (250 + 54 + 72 * 24 + 82) as u32));
        for frame in [0, 71, 72, 159] {
            for column in [Column::Action, Column::Cell] {
                let (page, r) = g.cell(column, 5, frame).unwrap();
                assert_eq!(r.height, 24);
                let spot = g.hit(page, r.x + r.width / 2, r.y + r.height / 2).unwrap();
                assert_eq!((spot.column, spot.track, spot.frame), (column, 5, frame));
            }
        }
        // 3 seconds a page whatever the columns.
        let three = Layout {
            sheet: SheetKind::Three,
            ..Layout::default()
        };
        assert_eq!(Geometry::with_layout(160, 2, three).per_page, HALF);
        assert_eq!(Geometry::with_layout(160, 2, three).columns, 10);
        // Too wide fixed columns are taken back so the cel columns keep room.
        let wide = Layout {
            speech_col: 200,
            camera_col: 200,
            ..Layout::default()
        }
        .clamped();
        assert!(wide.middle() + wide.camera_col <= wide.block_width / 2);

        let header = Header {
            layout,
            labels: Labels {
                speech: "台詞".into(),
                ..Labels::default()
            },
            ..Header::default()
        };
        let sheet = xdts::from_str(SHEET).unwrap();
        match render(&sheet, &header) {
            Ok(images) => assert_eq!(images[0].dimensions(), g.page_size()),
            Err(e) if e.to_string().contains("フォント") => {}
            Err(e) => panic!("{e}"),
        }
    }

    /// A track of A: a key, in-betweens (○) every other frame, the next key
    /// `apart` frames on, twice over.
    fn with_in_betweens(apart: usize, ticks: bool) -> String {
        let mut frames = Vec::new();
        for key in 0..2 {
            let at = key * apart;
            frames.push(format!(
                r#"{{"frame":{at},"data":[{{"id":0,"values":["{}"]}}]}}"#,
                key + 1
            ));
            if ticks {
                for step in (2..apart).step_by(2) {
                    frames.push(format!(
                        r#"{{"frame":{},"data":[{{"id":0,"values":["SYMBOL_TICK_1"]}}]}}"#,
                        at + step
                    ));
                }
            }
        }
        format!(
            concat!(
                "exchangeDigitalTimeSheet Save Data\n",
                r#"{{"version":5,"header":{{"cut":"1","scene":"1"}},"timeTables":[{{"name":"t","duration":{},"#,
                r#""timeTableHeaders":[{{"fieldId":0,"names":["A"]}}],"#,
                r#""fields":[{{"fieldId":0,"tracks":[{{"trackNo":0,"frames":[{}]}}]}}]}}]}}"#,
                "\n"
            ),
            apart * 2,
            frames.join(",")
        )
    }

    /// What is drawn on the 原画 columns, as a count of inked pixels.
    /// `None`: no font on this machine, so nothing to compare.
    fn action_ink(text: &str, hold: usize) -> Option<usize> {
        let header = Header {
            cut: "c006".into(),
            fps: 24,
            hold,
            action_only: true,
            ..Header::default()
        };
        let sheet = xdts::from_str(text).unwrap();
        match render(&sheet, &header) {
            Ok(images) => Some(
                images
                    .iter()
                    .flat_map(|i| i.pixels())
                    .filter(|p| p[1] < 120)
                    .count(),
            ),
            Err(e) if e.to_string().contains("フォント") => None,
            Err(e) => panic!("{e}"),
        }
    }

    #[test]
    fn in_betweens_break_the_hold_in_the_action_columns() {
        // 9 frames from key to key, a new drawing every other frame.
        let drawn = with_in_betweens(9, true);
        // A hold longer than the cut: the same sheet with no hold line at all.
        let Some(none) = action_ink(&drawn, 9999) else {
            return;
        };
        // Each drawing is held 2 frames, so a hold of 6 draws no line …
        assert_eq!(
            action_ink(&drawn, 6),
            Some(none),
            "中割の上に棒線は引きません"
        );
        // … and a hold of 2 draws them.
        assert!(action_ink(&drawn, 2) > Some(none), "2コマ以上なら引きます");

        // The same 9 frames with nothing under the key: a hold, lines and all.
        let held = with_in_betweens(9, false);
        let none = action_ink(&held, 9999).unwrap();
        assert!(
            action_ink(&held, 6) > Some(none),
            "中割のない9コマの止めには棒線が要ります"
        );
    }

    /// The ink the written-in column names take on a sheet: the same sheet
    /// with and without a name, so everything else falls away.
    fn name_ink(action_only: bool) -> Option<usize> {
        let ink = |name: &str| {
            let text = with_in_betweens(9, false)
                .replace(r#""names":["A"]"#, &format!(r#""names":["{name}"]"#));
            let sheet = xdts::from_str(&text).unwrap();
            let header = Header {
                cut: "c006".into(),
                fps: 24,
                action_only,
                ..Header::default()
            };
            render(&sheet, &header).ok().map(|images| {
                images
                    .iter()
                    .flat_map(|i| i.pixels())
                    .filter(|p| p[1] < 120)
                    .count()
            })
        };
        Some(ink("WAWAWA")?.saturating_sub(ink("")?))
    }

    #[test]
    fn with_the_cell_columns_blank_the_names_are_written_on_the_action_side_only() {
        let (Some(both), Some(action)) = (name_ink(false), name_ink(true)) else {
            return; // no font on this machine
        };
        assert!(action > 0, "the 原画 columns keep their names");
        // Both sides write the name; the 原画 side alone writes it once.
        let twice = (action * 2) as f64;
        assert!(
            (both as f64 - twice).abs() < twice * 0.1,
            "names on both sides ({both}) ≈ twice the 原画 side alone ({action})"
        );
    }
}
