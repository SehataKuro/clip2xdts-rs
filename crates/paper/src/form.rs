//! よその会社の用紙（画像）に書き込みます。紙・罫線・見出しは画像のものを
//! そのまま使い、手で書くもの（原画・動画・セル名・話数など）だけを乗せます。
//!
//! Any studio's printed sheet: an image, and where its grid and header boxes
//! are ([`Form`]). [`detect`] finds the grid by its ruled lines; what it gets
//! wrong is corrected by hand, loosely, as the rows and columns are snapped to
//! the lines actually printed when the sheet is drawn.

use crate::{
    Align, Douga, Grid, HALF, Header, Page, Rect, Result, Style, dot_of, font, is_tick, mark,
    safety, write_block,
};
use image::{Rgba, RgbaImage};
use std::collections::HashSet;
use xdts::{NULL_CELL, Sheet, TimeTable, Track};

/// Where to write on a printed sheet, in pixels of its image. No blocks: a
/// page with only boxes to fill in (the back of a sheet, a cut envelope).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Form {
    /// The time blocks (段), in the order the frames go through them.
    pub blocks: Vec<FormBlock>,
    pub fields: Vec<FormField>,
    /// 枚数: how many drawings each cel has, filled in from the sheet.
    pub counts: Vec<CountTable>,
}

/// A column of boxes, one per cel going down (A, B, C …).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CountTable {
    /// Count the 原画 (keys) rather than the 動画 (in-betweens and all).
    pub keys: bool,
    pub cells: Vec<Rect>,
    /// The last box is the sum (計).
    pub total: bool,
}

/// One block of frames going down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FormBlock {
    /// The line over the first frame and the one under the last.
    pub top: i32,
    pub bottom: i32,
    pub rows: usize,
    pub action: Option<Group>,
    pub cell: Option<Group>,
    /// The row the cel names are written in (its top and bottom).
    pub names: Option<(i32, i32)>,
    /// How far the end-of-cut line goes across.
    pub left: i32,
    pub right: i32,
}

/// The 原画 or 動画 columns of a block: its edges and how many columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Group {
    pub x0: i32,
    pub x1: i32,
    pub columns: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FormField {
    pub kind: FieldKind,
    pub rect: Rect,
}

/// What is written in a box of the header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    Title,
    Episode,
    Scene,
    Cut,
    /// 秒＋コマ in one box, either side of the + (written unless printed).
    Time,
    Seconds,
    Frames,
    /// 枚目 and 枚 in one box, either side of a printed diagonal.
    Sheet,
    Page,
    Pages,
}

impl FieldKind {
    pub const ALL: [(FieldKind, &'static str); 10] = [
        (FieldKind::Episode, "episode"),
        (FieldKind::Title, "title"),
        (FieldKind::Scene, "scene"),
        (FieldKind::Cut, "cut"),
        (FieldKind::Time, "time"),
        (FieldKind::Seconds, "seconds"),
        (FieldKind::Frames, "frames"),
        (FieldKind::Sheet, "sheet"),
        (FieldKind::Page, "page"),
        (FieldKind::Pages, "pages"),
    ];

    pub fn name(self) -> &'static str {
        Self::ALL.iter().find(|(k, _)| *k == self).unwrap().1
    }

    pub fn from_name(name: &str) -> Option<FieldKind> {
        Self::ALL.iter().find(|(_, n)| *n == name).map(|(k, _)| *k)
    }
}

impl Form {
    /// Frames on one page.
    fn per_page(&self) -> usize {
        self.blocks.iter().map(|b| b.rows).sum()
    }

    /// Cel columns on one page: what every group written in has room for.
    fn columns(&self, action_only: bool) -> usize {
        let groups = self.blocks.iter().flat_map(|b| {
            let cell = b.cell.filter(|_| !action_only || b.action.is_none());
            [b.action, cell]
        });
        groups.flatten().map(|g| g.columns).min().unwrap_or(0)
    }

    /// Pages `sheet` takes: more when it is longer than a page, and more again
    /// when it has more cels than the page has columns.
    pub fn pages(&self, sheet: &Sheet, action_only: bool) -> usize {
        let Some(table) = sheet.tables.first() else {
            return 0;
        };
        let (frames, columns) = (self.per_page(), self.columns(action_only));
        if frames == 0 || columns == 0 {
            return 1;
        }
        written(table).div_ceil(frames).max(1) * table.columns.len().div_ceil(columns).max(1)
    }
}

/// How far down there is anything to write: the cut, or past it for a drawing
/// after its end. A × out there says nothing, and is not worth another page.
fn written(table: &TimeTable) -> usize {
    let drawings = table.tracks.iter().flat_map(|t| &t.frames);
    let last = drawings
        .filter(|(_, c)| mark(&c.value).is_some() && c.value != NULL_CELL && !is_tick(&c.value))
        .map(|(f, _)| *f + 1)
        .max();
    table.duration.max(last.unwrap_or(0))
}

/// How many drawings each column has within the cut, a repeated one once.
fn drawings(table: &TimeTable, keys: bool) -> Vec<(String, usize)> {
    let count = |track: &Track| {
        let numbers = Douga::of(track).0.filter(|_| !keys);
        let within = track.frames.iter().filter(|(f, _)| *f < table.duration);
        let seen: HashSet<String> = match numbers {
            Some(map) => within.filter_map(|(f, _)| map.get(f).cloned()).collect(),
            None => within
                .filter(|(_, c)| !is_tick(&c.value) && c.value != NULL_CELL)
                .filter_map(|(_, c)| mark(&c.value))
                .collect(),
        };
        // An in-betweened track's × is numbered by nobody.
        seen.iter().filter(|v| *v != "×").count()
    };
    // Backgrounds are not drawn as cels.
    let background = |name: &str| {
        let name = name.trim().to_ascii_uppercase();
        name.starts_with("BG") || name.starts_with("BOOK")
    };
    let all = table.columns.iter().zip(&table.tracks);
    all.filter(|(name, _)| !background(name))
        .map(|(name, track)| (name.clone(), count(track)))
        .collect()
}

/// What goes in each box of a table: a cel called by a letter in that letter's
/// row; any other in a row left over, with its name, as the letter printed
/// there is not its own.
fn count_rows(drawn: &[(String, usize)], cells: usize, total: bool) -> Vec<String> {
    let rows = cells - usize::from(total && cells > 0);
    let mut out = vec![String::new(); rows];
    let mut others = Vec::new();
    for (name, n) in drawn.iter().filter(|(_, n)| *n > 0) {
        let mut letters = name.trim().chars();
        let row = match (letters.next(), letters.next()) {
            (Some(c), None) if c.is_ascii_alphabetic() => {
                Some((c.to_ascii_uppercase() as u8 - b'A') as usize)
            }
            _ => None,
        };
        match row.filter(|&r| r < rows && out[r].is_empty()) {
            Some(r) => out[r] = n.to_string(),
            None => others.push((name.trim(), *n)),
        }
    }
    // Under the lettered ones first, then between them.
    let after = out.iter().rposition(|t| !t.is_empty()).map_or(0, |i| i + 1);
    let free: Vec<usize> = (after..rows)
        .chain((0..after).filter(|&i| out[i].is_empty()))
        .collect();
    for (i, &row) in free.iter().enumerate().take(others.len()) {
        let rest = &others[i..];
        if i + 1 == free.len() && rest.len() > 1 {
            out[row] = format!("他 {}", rest.iter().map(|(_, n)| n).sum::<usize>());
        } else {
            out[row] = format!("{} {}", rest[0].0, rest[0].1);
        }
    }
    if rows < cells {
        out.push(drawn.iter().map(|(_, n)| n).sum::<usize>().to_string());
    }
    out
}

/// Every page of `sheet` written on `paper`. `total`: the sheets of the cut,
/// when this is a page apart from them (a back, an envelope), which then has no
/// number of its own.
pub fn render(
    sheet: &Sheet,
    header: &Header,
    paper: &RgbaImage,
    form: &Form,
    total: Option<usize>,
) -> Result<Vec<RgbaImage>> {
    let table = sheet
        .tables
        .first()
        .ok_or_else(|| safety("タイムシートが空です。"))?;
    let font = font(header.font.as_deref())?;
    let ink = Ink::of(paper);
    let count = form.pages(sheet, header.action_only);
    let columns = form.columns(header.action_only).max(1);
    let sets = table.columns.len().div_ceil(columns).max(1);
    let douga: Vec<Douga> = table.tracks.iter().map(Douga::of).collect();
    let style = Style {
        dot: dot_of(table),
        action_only: header.action_only,
        hold: header.hold,
        layout: header.layout,
        labels: &header.labels,
    };
    // The lines are the same on every page.
    let printed: Vec<_> = form.blocks.iter().map(|b| ink.lines(b)).collect();
    let fps = header.fps.max(1) as usize;
    // The boxes filled in the same on every page.
    let mut boxed: Vec<(Rect, String)> = Vec::new();
    for c in &form.counts {
        let texts = count_rows(&drawings(table, c.keys), c.cells.len(), c.total);
        boxed.extend(c.cells.iter().copied().zip(texts));
    }
    let mut out = Vec::with_capacity(count);
    for index in 0..count {
        let mut page = Page {
            img: paper.clone(),
            font: &font,
            ink: header.colors.ink,
            faint: header.colors.ink,
            paper: ink.paper,
            pen: header.colors.pen,
        };
        let number = total.is_none().then_some(index + 1);
        for field in &form.fields {
            let count = total.unwrap_or(count);
            write_field(
                &mut page,
                &ink,
                field,
                header,
                table.duration,
                fps,
                number,
                count,
            );
        }
        for (r, text) in boxed.iter().filter(|(_, text)| !text.is_empty()) {
            let (w, h) = (r.width as f32, r.height as f32);
            let px = (h * 0.68).min(page.img.width() as f32 / 40.0);
            let (x, y) = (r.x as f32 + w / 2.0, r.y as f32 + h / 2.0);
            page.text(text, x, y, px, Align::Center, page.pen, Some(w * 0.92));
        }
        let skip = (index % sets) * columns;
        let mut first = index / sets * form.per_page();
        for (b, (rows, action, cell)) in form.blocks.iter().zip(&printed) {
            let pitch = (b.bottom - b.top) as f32 / b.rows.max(1) as f32;
            let narrow = [b.action, b.cell]
                .into_iter()
                .flatten()
                .map(|g| (g.x1 - g.x0) as f32 / g.columns.max(1) as f32)
                .fold(f32::MAX, f32::min);
            // Columns past the ones every group has are left empty.
            let used = |edges: &[i32]| edges[..edges.len().min(columns + 1)].to_vec();
            let grid = Grid {
                rows: rows.clone(),
                action: used(action),
                cell: used(cell),
                left: b.left,
                right: b.right,
                first,
                skip,
                unit: (pitch / 19.0).min(narrow / 21.0).max(0.4),
            };
            if let Some((y0, y1)) = b.names {
                let mid = (y0 + y1) as f32 / 2.0;
                let px = ((y1 - y0) as f32 * 0.72).min(13.0 * pitch / 19.0);
                // With the 動画 columns left blank, their names are too.
                let cell: &[i32] = if header.action_only && !action.is_empty() {
                    &[]
                } else {
                    &grid.cell
                };
                for edges in [&grid.action, cell] {
                    for (x, name) in edges.windows(2).zip(table.columns.iter().skip(skip)) {
                        let (cx, fit) = ((x[0] + x[1]) as f32 / 2.0, (x[1] - x[0] - 4) as f32);
                        page.text(name, cx, mid, px, Align::Center, page.pen, Some(fit));
                    }
                }
            }
            write_block(&mut page, &grid, table, &douga, &style);
            first += b.rows;
        }
        out.push(page.img);
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn write_field(
    page: &mut Page,
    ink: &Ink,
    field: &FormField,
    header: &Header,
    duration: usize,
    fps: usize,
    number: Option<usize>,
    count: usize,
) {
    let r = field.rect;
    let (w, h) = (r.width as f32, r.height as f32);
    let most = page.img.width() as f32 / 40.0;
    let pen = page.pen;
    // `x`, `y`: where in the box, 0 to 1; `room`: how much of it is free.
    let mut write = |text: &str, x: f32, y: f32, room: f32, tall: f32| {
        let px = (h * tall).min(most).max(6.0);
        let (x, y) = (r.x as f32 + w * x, r.y as f32 + h * y);
        page.text(
            text,
            x,
            y,
            px,
            Align::Center,
            pen,
            Some((w * room).max(4.0)),
        );
    };
    let mut whole = |text: &str| write(text, 0.5, 0.5, 0.9, 0.62);
    let (seconds, frames) = (duration / fps, duration % fps);
    let number_text = number.map(|n| n.to_string()).unwrap_or_default();
    match field.kind {
        FieldKind::Title => whole(&header.title),
        FieldKind::Episode => whole(&header.episode),
        FieldKind::Scene => whole(&header.scene),
        FieldKind::Cut => whole(&header.cut),
        FieldKind::Seconds => whole(&seconds.to_string()),
        FieldKind::Frames => whole(&frames.to_string()),
        FieldKind::Page => whole(&number_text),
        FieldKind::Pages => whole(&count.to_string()),
        FieldKind::Time => {
            let printed = ink.plus(&r);
            write(&seconds.to_string(), 0.25, 0.5, 0.4, 0.62);
            write(&frames.to_string(), 0.75, 0.5, 0.4, 0.62);
            if !printed {
                write("+", 0.5, 0.5, 0.2, 0.5);
            }
        }
        FieldKind::Sheet => {
            if ink.diagonal(&r) {
                write(&number_text, 0.4, 0.27, 0.3, 0.38);
                write(&count.to_string(), 0.7, 0.75, 0.3, 0.38);
            } else if number.is_some() {
                write(&format!("{number_text} / {count}"), 0.5, 0.5, 0.9, 0.55);
            } else {
                write(&count.to_string(), 0.5, 0.5, 0.9, 0.55);
            }
        }
    }
}

/// How dark each pixel is beside the paper around it, 0 (paper) to 255.
struct Ink {
    width: i32,
    height: i32,
    dark: Vec<u8>,
    paper: [u8; 3],
}

/// Darker than this is printed; a scan's grain and a JPEG's fringes are not.
const PRINTED: u8 = 20;

fn luma(p: &Rgba<u8>) -> u8 {
    let c = |i: usize| p[i] as u32;
    ((299 * c(0) + 587 * c(1) + 114 * c(2)) / 1000) as u8
}

impl Ink {
    fn of(img: &RgbaImage) -> Ink {
        let (w, h) = (img.width() as usize, img.height() as usize);
        let lum: Vec<u8> = img.pixels().map(luma).collect();
        // The paper's own shade, tile by tile: a scan is rarely even. Mostly
        // paper, so a high percentile of each tile, and the middle one of the
        // tiles around it in case a tile is solid print.
        const TILE: usize = 48;
        let (tw, th) = (w.div_ceil(TILE), h.div_ceil(TILE));
        let mut tiles = vec![255u8; tw * th];
        for ty in 0..th {
            for tx in 0..tw {
                let mut seen = [0usize; 256];
                let mut n = 0;
                for y in ty * TILE..((ty + 1) * TILE).min(h) {
                    for x in tx * TILE..((tx + 1) * TILE).min(w) {
                        seen[lum[y * w + x] as usize] += 1;
                        n += 1;
                    }
                }
                let mut left = n * 7 / 10;
                let at = seen.iter().position(|&c| {
                    if left < c {
                        return true;
                    }
                    left -= c;
                    false
                });
                tiles[ty * tw + tx] = at.unwrap_or(255) as u8;
            }
        }
        let shade = |tx: usize, ty: usize| {
            let mut near = Vec::with_capacity(9);
            for y in ty.saturating_sub(1)..=(ty + 1).min(th - 1) {
                for x in tx.saturating_sub(1)..=(tx + 1).min(tw - 1) {
                    near.push(tiles[y * tw + x]);
                }
            }
            near.sort_unstable();
            near[near.len() / 2]
        };
        let even: Vec<u8> = (0..th)
            .flat_map(|ty| (0..tw).map(move |tx| (tx, ty)))
            .map(|(tx, ty)| shade(tx, ty))
            .collect();
        let dark = (0..w * h)
            .map(|i| even[i / w / TILE * tw + i % w / TILE].saturating_sub(lum[i]))
            .collect();
        // The commonest light colour is the paper.
        let mut seen = std::collections::HashMap::new();
        for p in img.pixels().step_by(7) {
            let key = [p[0] >> 3, p[1] >> 3, p[2] >> 3];
            let e = seen.entry(key).or_insert((0u32, [0u8; 3]));
            e.0 += 1;
            e.1 = [p[0], p[1], p[2]];
        }
        let paper = seen.values().max_by_key(|(n, _)| *n).map(|(_, c)| *c);
        Ink {
            width: w as i32,
            height: h as i32,
            dark,
            paper: paper.unwrap_or([255; 3]),
        }
    }

    fn at(&self, x: i32, y: i32) -> u8 {
        if x < 0 || y < 0 || x >= self.width || y >= self.height {
            return 0;
        }
        self.dark[(y * self.width + x) as usize]
    }

    /// The share of the rectangle that is printed on.
    fn share(&self, x0: i32, y0: i32, x1: i32, y1: i32) -> f32 {
        let all = ((x1 - x0).max(0) * (y1 - y0).max(0)) as f32;
        let on = (y0..y1)
            .flat_map(|y| (x0..x1).map(move |x| (x, y)))
            .filter(|&(x, y)| self.at(x, y) > PRINTED)
            .count();
        if all > 0.0 { on as f32 / all } else { 0.0 }
    }

    /// A + (or anything) printed in the middle of the box.
    fn plus(&self, r: &Rect) -> bool {
        self.share(
            r.x + r.width * 2 / 5,
            r.y + r.height / 4,
            r.x + r.width * 3 / 5,
            r.y + r.height * 3 / 4,
        ) > 0.005
    }

    /// A line from the box's bottom left to its top right.
    fn diagonal(&self, r: &Rect) -> bool {
        let steps = r.width.max(1);
        let on = (0..steps).filter(|&i| {
            let y = r.y + r.height - r.height * i / steps;
            let reach = r.height / 12 + 2;
            (y - reach..=y + reach).any(|y| self.at(r.x + i, y) > PRINTED)
        });
        on.count() as i32 * 10 > steps * 8
    }

    /// The rows, 原画 and 動画 edges of a block, on the lines printed there.
    fn lines(&self, b: &FormBlock) -> (Vec<i32>, Vec<i32>, Vec<i32>) {
        let groups: Vec<Group> = [b.action, b.cell].into_iter().flatten().collect();
        let across: Vec<f32> = (0..self.height)
            .map(|y| {
                let (mut sum, mut n) = (0.0, 0);
                for g in &groups {
                    for x in g.x0.max(0)..g.x1.min(self.width) {
                        sum += self.at(x, y) as f32;
                        n += 1;
                    }
                }
                sum / n.max(1) as f32
            })
            .collect();
        let down = |g: Option<Group>| {
            let Some(g) = g else { return Vec::new() };
            let pitch = (g.x1 - g.x0) / g.columns.max(1) as i32;
            let profile: Vec<f32> = (0..self.width)
                .map(|x| {
                    if x < g.x0 - pitch || x > g.x1 + pitch {
                        return 0.0;
                    }
                    let sum: f32 = (b.top..b.bottom).map(|y| self.at(x, y) as f32).sum();
                    sum / (b.bottom - b.top).max(1) as f32
                })
                .collect();
            snap(&profile, g.x0, g.x1, g.columns)
        };
        (
            snap(&across, b.top, b.bottom, b.rows),
            down(b.action),
            down(b.cell),
        )
    }
}

/// `count` even steps from `from` to `to`, each edge moved onto the line of
/// `profile` it is meant for. Printed rows are not quite even (a heavy line
/// takes its width), so the steps follow the lines; where none is printed they
/// stay even.
fn snap(profile: &[f32], from: i32, to: i32, count: usize) -> Vec<i32> {
    if count == 0 || to <= from {
        return Vec::new();
    }
    let pitch = (to - from) as f32 / count as f32;
    let reach = (pitch * 0.45) as i32;
    let at = |v: i32| profile.get(v.max(0) as usize).copied().unwrap_or(0.0);
    let expected = |i: usize| (from as f32 + pitch * i as f32).round() as i32;
    let highest = |i: usize| {
        (-reach..=reach)
            .map(|d| at(expected(i) + d))
            .fold(0.0, f32::max)
    };
    // What a line looks like here: the middle one, so a heavy one counts no more.
    let mut peaks: Vec<f32> = (0..=count).map(highest).collect();
    peaks.sort_unstable_by(f32::total_cmp);
    let line = peaks[peaks.len() / 2].max(4.0);
    let wide = (2 * reach + 1) as usize;
    let gain = |v: i32| {
        // The middle of a thick line, by what is on both sides of it.
        let near = (at(v - 1) + at(v) + at(v + 1)) / 3.0;
        (at(v) / line).min(1.0) + 0.1 * (near / line).min(2.0)
    };
    let mut best = vec![0.0f32; wide];
    let mut from_which = vec![vec![0usize; wide]; count + 1];
    for (i, back) in from_which.iter_mut().enumerate() {
        let mut next = vec![f32::MIN; wide];
        for (k, slot) in next.iter_mut().enumerate() {
            let here = expected(i) + k as i32 - reach;
            let mut score = f32::MIN;
            if i == 0 {
                score = 0.0;
            } else {
                for (j, before) in best.iter().enumerate() {
                    let gap = (here - (expected(i - 1) + j as i32 - reach)) as f32;
                    let off = (gap - pitch) / pitch;
                    let s = before - 6.0 * off * off;
                    if s > score {
                        score = s;
                        back[k] = j;
                    }
                }
            }
            // A little for staying put, which only matters with no line there.
            let moved = (k as i32 - reach) as f32 / pitch;
            *slot = score + gain(here) - 0.02 * moved * moved;
        }
        best = next;
    }
    let mut k = (0..wide)
        .max_by(|&a, &b| best[a].total_cmp(&best[b]))
        .unwrap_or(0);
    let mut out = vec![0; count + 1];
    for i in (0..=count).rev() {
        out[i] = expected(i) + k as i32 - reach;
        k = from_which[i][k];
    }
    out
}

/// A scan put straight, when it is a little turned (up to 3°).
pub fn straighten(img: RgbaImage) -> RgbaImage {
    let ink = Ink::of(&img);
    // Long ruled lines fall on one row only when they are level.
    let step = (ink.width / 900).max(1);
    let marks: Vec<(f32, f32)> = (0..ink.height)
        .flat_map(|y| (0..ink.width).step_by(step as usize).map(move |x| (x, y)))
        .filter(|&(x, y)| ink.at(x, y) > PRINTED)
        .map(|(x, y)| (x as f32, y as f32))
        .collect();
    let score = |degrees: f32| {
        let slope = degrees.to_radians().tan();
        let margin = ink.width as f32 * 0.06;
        let mut rows = vec![0u32; (ink.height as f32 + 2.0 * margin) as usize + 2];
        for (x, y) in &marks {
            rows[(y - x * slope + margin) as usize] += 1;
        }
        rows.iter().map(|&n| n as f64 * n as f64).sum::<f64>()
    };
    let level = score(0.0);
    let mut best = (0.0f32, level);
    for (reach, by) in [(3.0f32, 0.1f32), (0.1, 0.02)] {
        let middle = best.0;
        let steps = (reach / by).round() as i32;
        for i in -steps..=steps {
            let a = middle + i as f32 * by;
            let s = score(a);
            if s > best.1 {
                best = (a, s);
            }
        }
    }
    // Level already, or nothing much gained by turning it.
    if best.0.abs() < 0.03 || best.1 < level * 1.05 {
        return img;
    }
    let (sin, cos) = best.0.to_radians().sin_cos();
    let (cx, cy) = (ink.width as f32 / 2.0, ink.height as f32 / 2.0);
    let paper = Rgba([ink.paper[0], ink.paper[1], ink.paper[2], 255]);
    RgbaImage::from_fn(img.width(), img.height(), |x, y| {
        let (dx, dy) = (x as f32 - cx, y as f32 - cy);
        let (sx, sy) = (cx + dx * cos - dy * sin, cy + dx * sin + dy * cos);
        let (x0, y0) = (sx.floor(), sy.floor());
        let (fx, fy) = (sx - x0, sy - y0);
        let get = |x: f32, y: f32| {
            if x < 0.0 || y < 0.0 || x >= img.width() as f32 || y >= img.height() as f32 {
                paper
            } else {
                *img.get_pixel(x as u32, y as u32)
            }
        };
        let (a, b) = (get(x0, y0), get(x0 + 1.0, y0));
        let (c, d) = (get(x0, y0 + 1.0), get(x0 + 1.0, y0 + 1.0));
        Rgba([0, 1, 2, 3].map(|i| {
            let top = a[i] as f32 * (1.0 - fx) + b[i] as f32 * fx;
            let low = c[i] as f32 * (1.0 - fx) + d[i] as f32 * fx;
            (top * (1.0 - fy) + low * fy).round() as u8
        }))
    })
}

/// A long line: its middle, and how heavy it is.
#[derive(Debug, Clone, Copy)]
struct Ruled {
    at: i32,
    weight: f32,
    from: i32,
    to: i32,
}

/// Lines down the page longer than `least`.
fn verticals(ink: &Ink, least: i32) -> Vec<Ruled> {
    let gap = ink.height / 250 + 1;
    // The longest run down each column (small breaks allowed).
    let run = |x: i32| {
        let (mut best, mut start, mut last) = ((0, 0), None, 0);
        for y in 0..ink.height {
            if ink.at(x, y).max(ink.at(x + 1, y)) > PRINTED {
                let from = *start.get_or_insert(y);
                last = y;
                if last - from > best.1 - best.0 {
                    best = (from, last);
                }
            } else if y - last > gap {
                start = None;
            }
        }
        best
    };
    let mut out: Vec<Ruled> = Vec::new();
    let mut open: Vec<(i32, (i32, i32))> = Vec::new();
    for x in 0..=ink.width {
        let r = if x < ink.width { run(x) } else { (0, 0) };
        if r.1 - r.0 >= least {
            open.push((x, r));
            continue;
        }
        if open.is_empty() {
            continue;
        }
        let (from, to) = open
            .iter()
            .map(|(_, r)| *r)
            .max_by_key(|r| r.1 - r.0)
            .unwrap();
        // Weighed by its ink, the neighbours' soft edges and all.
        let (mut weight, mut mean) = (0.0, 0.0);
        for x in open[0].0 - 1..=open[open.len() - 1].0 + 2 {
            let w = (from..to).map(|y| ink.at(x, y) as f32).sum::<f32>() / (to - from) as f32;
            weight += w;
            mean += w * x as f32;
        }
        out.push(Ruled {
            at: (mean / weight.max(0.001)).round() as i32,
            weight,
            from,
            to,
        });
        open.clear();
    }
    out
}

/// Lines across `x0..x1` between `y0` and `y1`.
fn across(ink: &Ink, x0: i32, x1: i32, y0: i32, y1: i32) -> Vec<i32> {
    let inset = ((x1 - x0) / 8).max(2);
    let (x0, x1) = (x0 + inset, x1 - inset);
    let mut out = Vec::new();
    let mut open: Option<(i32, i32)> = None;
    for y in y0..=y1 + 1 {
        // Two rows together: a line a hair off level steps from one to the next.
        let on = (x0..x1)
            .filter(|&x| ink.at(x, y).max(ink.at(x, y + 1)) > PRINTED)
            .count() as i32;
        if y <= y1 && x1 > x0 && on * 10 >= (x1 - x0) * 8 {
            open = Some((open.map_or(y, |o| o.0), y));
        } else if let Some((a, b)) = open.take() {
            out.push((a + b + 1) / 2);
        }
    }
    out
}

fn median(values: &[i32]) -> i32 {
    let mut v = values.to_vec();
    v.sort_unstable();
    v.get(v.len() / 2).copied().unwrap_or(0)
}

/// The longest stretch of evenly spaced lines, as its first and last, with the
/// usual step: the frames of a strip, if it has any.
fn frames_of(lines: &[i32]) -> Option<(usize, usize, i32)> {
    let gaps: Vec<i32> = lines.windows(2).map(|w| w[1] - w[0]).collect();
    let pitch = median(&gaps);
    if pitch < 5 {
        return None;
    }
    let even = |g: i32| (g - pitch).abs() * 10 <= pitch * 2 + 10;
    let mut best = (0, 0);
    let mut start = 0;
    for (i, &g) in gaps.iter().enumerate() {
        if !even(g) {
            start = i + 1;
        } else if i + 1 - start > best.1 - best.0 {
            best = (start, i + 1);
        }
    }
    (best.1 - best.0 >= 24).then_some((best.0, best.1, pitch))
}

/// Find the time blocks of a printed sheet by its lines. What the header boxes
/// are for is not guessed: see [`boxes`].
pub fn detect(img: &RgbaImage) -> Form {
    let ink = Ink::of(img);
    let downs = verticals(&ink, ink.height / 4);
    struct Strip {
        x0: i32,
        x1: i32,
        /// The weight of the line on its left.
        heavy: f32,
        lines: Vec<i32>,
        frames: (usize, usize, i32),
    }
    let mut strips: Vec<Option<Strip>> = Vec::new();
    for pair in downs.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let lines = across(&ink, a.at, b.at, a.from.max(b.from) - 2, a.to.min(b.to) + 2);
        strips.push(frames_of(&lines).map(|frames| Strip {
            x0: a.at,
            x1: b.at,
            heavy: a.weight,
            lines,
            frames,
        }));
    }
    let found: Vec<&Strip> = strips.iter().flatten().collect();
    if found.is_empty() {
        return Form::default();
    }
    let pitch = median(&found.iter().map(|s| s.frames.2).collect::<Vec<_>>());
    let usual = {
        let mut w: Vec<f32> = found.iter().map(|s| s.heavy).collect();
        w.sort_unstable_by(f32::total_cmp);
        w[w.len() / 2]
    };
    // Columns side by side, alike and with no heavy line between, are a group.
    struct Found {
        group: Group,
        top: i32,
        bottom: i32,
        rows: usize,
        /// What each of its columns says of the three above.
        each: Vec<(usize, i32, i32)>,
    }
    let mut groups: Vec<Found> = Vec::new();
    let mut joined = false;
    for strip in &strips {
        let Some(s) = strip
            .as_ref()
            .filter(|s| (s.frames.2 - pitch).abs() * 5 <= pitch)
        else {
            joined = false;
            continue;
        };
        // Whole half-quarters of a second: a heading spaced like a frame is above.
        let rows = s.frames.1 - s.frames.0;
        let rows = if rows >= 36 {
            rows / 12 * 12
        } else {
            rows / 6 * 6
        };
        let (bottom, top) = (s.lines[s.frames.1], s.lines[s.frames.1 - rows]);
        let width = s.x1 - s.x0;
        // The frame numbers are printed in theirs; a cel's column is empty.
        let numbered = {
            let (dx, dy) = ((width / 6).max(3), (pitch / 5).max(3));
            let cells = s.lines[s.frames.0..=s.frames.1].windows(2);
            let share: f32 = cells
                .map(|w| ink.share(s.x0 + dx, w[0] + dy, s.x1 - dx, w[1] - dy))
                .sum();
            share / (s.frames.1 - s.frames.0) as f32 > 0.03
        };
        if let Some(last) = groups.last_mut().filter(|_| joined && !numbered) {
            let mean = (last.group.x1 - last.group.x0) / last.group.columns as i32;
            if s.heavy < usual * 1.8 && (width - mean).abs() * 6 <= mean.max(12) {
                last.group.x1 = s.x1;
                last.group.columns += 1;
                last.each.push((rows, top, bottom));
                continue;
            }
        }
        joined = !numbered;
        groups.push(Found {
            group: Group {
                x0: s.x0,
                x1: s.x1,
                columns: 1,
            },
            top,
            bottom,
            rows,
            each: vec![(rows, top, bottom)],
        });
    }
    // A column with a break in its lines is outvoted by the others.
    for g in &mut groups {
        let votes = |rows: usize| g.each.iter().filter(|e| e.0 == rows).count();
        let best = g.each.iter().max_by_key(|e| (votes(e.0), e.0)).copied();
        (g.rows, g.top, g.bottom) = best.unwrap_or((g.rows, g.top, g.bottom));
    }
    // The same groups over again are the next block of frames.
    let many = |g: &Found| g.group.columns >= 3;
    let repeats = |n: usize| {
        let each = groups.len() / n;
        groups.len().is_multiple_of(n)
            && groups[..each].iter().filter(|g| many(g)).count() >= 2
            && groups.iter().enumerate().all(|(i, g)| {
                let first = &groups[i % each];
                g.group.columns == first.group.columns && g.rows == first.rows
            })
    };
    let n = [4, 3, 2].into_iter().find(|&n| repeats(n)).unwrap_or(1);
    let blocks = groups
        .chunks(groups.len().div_ceil(n).max(1))
        .filter_map(|part| {
            let mut wide = part.iter().filter(|g| many(g));
            let first = wide.next()?;
            let (action, cell) = match wide.next() {
                Some(second) => (Some(first.group), Some(second.group)),
                None => (None, Some(first.group)),
            };
            Some(FormBlock {
                top: first.top,
                bottom: first.bottom,
                rows: first.rows,
                action,
                cell,
                names: names_row(&ink, &first.group, first.top, pitch),
                left: part[0].group.x0,
                right: part[part.len() - 1].group.x1,
            })
        })
        .collect();
    Form {
        blocks,
        ..Form::default()
    }
}

/// The empty row over the columns, where the cel names are written in.
fn names_row(ink: &Ink, g: &Group, top: i32, pitch: i32) -> Option<(i32, i32)> {
    let mut lines = across(ink, g.x0, g.x1, (top - 7 * pitch).max(0), top);
    if lines.last().is_none_or(|l| top - l > pitch / 3) {
        lines.push(top);
    }
    let col = (g.x1 - g.x0) / g.columns.max(1) as i32;
    let rows = lines.windows(2).rev().map(|w| (w[0], w[1]));
    rows.into_iter()
        .filter(|(a, b)| (b - a) * 2 >= pitch && b - a <= 4 * pitch)
        .find(|&(a, b)| {
            (0..g.columns as i32).all(|i| {
                let x = g.x0 + (g.x1 - g.x0) * i / g.columns as i32;
                let (dx, dy) = ((col / 5).max(3), ((b - a) / 6).max(3));
                ink.share(x + dx, a + dy, x + col - dx, b - dy) < 0.01
            })
        })
}

/// The boxes printed on the page (each closed in by lines), smallest first, so
/// that pointing into one is enough to choose it.
pub fn boxes(img: &RgbaImage) -> Vec<Rect> {
    let ink = Ink::of(img);
    let (w, h) = (ink.width, ink.height);
    let mut seen: Vec<bool> = ink.dark.iter().map(|&d| d > PRINTED).collect();
    let mut out: Vec<Rect> = Vec::new();
    let mut queue = Vec::new();
    let (least_w, least_h) = ((w / 70).max(8), (h / 130).max(8));
    for start in 0..seen.len() {
        if seen[start] {
            continue;
        }
        seen[start] = true;
        queue.push(start);
        let (mut x0, mut y0, mut x1, mut y1) = (w, h, -1, -1);
        let mut area = 0i64;
        while let Some(i) = queue.pop() {
            let (x, y) = (i as i32 % w, i as i32 / w);
            area += 1;
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
            for (nx, ny) in [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)] {
                if nx >= 0 && ny >= 0 && nx < w && ny < h {
                    let j = (ny * w + nx) as usize;
                    if !seen[j] {
                        seen[j] = true;
                        queue.push(j);
                    }
                }
            }
        }
        let (bw, bh) = (x1 + 1 - x0, y1 + 1 - y0);
        let all = bw as i64 * bh as i64;
        // Not the page itself, nor the inside of a letter, nor an odd shape
        // (a triangle, half a box cut by a diagonal, is still one).
        let whole = x0 == 0 || y0 == 0 || x1 == w - 1 || y1 == h - 1;
        if whole || bw < least_w || bh < least_h || area * 100 < all * 40 {
            continue;
        }
        let rect = Rect {
            x: x0,
            y: y0,
            width: bw,
            height: bh,
        };
        let same = |r: &Rect| {
            let near = |a: i32, b: i32| (a - b).abs() <= 6;
            near(r.x, x0) && near(r.y, y0) && near(r.width, bw) && near(r.height, bh)
        };
        if !out.iter().rev().take(64).any(same) {
            out.push(rect);
        }
    }
    out.sort_by_key(|r| r.width as i64 * r.height as i64);
    out
}

/// A cut that writes in every kind of place, to try a form with: as many cels
/// as it has columns, ending a little before the page does.
pub fn sample(form: &Form) -> String {
    let rows = form.per_page().max(HALF);
    let duration = rows - rows / 12;
    let columns = form.columns(false).clamp(1, 26);
    let names: Vec<String> = (0..columns)
        .map(|i| format!("\"{}\"", char::from(b'A' + i as u8)))
        .collect();
    let tracks: Vec<String> = (0..columns)
        .map(|t| {
            let mut frames = Vec::new();
            let step = 4 + 3 * (t % 4);
            for (n, f) in (0..duration).step_by(step).enumerate() {
                let value = if n % 9 == 8 {
                    "SYMBOL_NULL_CELL".to_string()
                } else {
                    (n + 1).to_string()
                };
                // Long holds too, for the lines and waves.
                if n % 9 < 5 || n % 9 == 8 {
                    frames.push(format!(
                        r#"{{"frame":{f},"data":[{{"id":0,"values":["{value}"]}}]}}"#
                    ));
                }
            }
            format!(r#"{{"trackNo":{t},"frames":[{}]}}"#, frames.join(","))
        })
        .collect();
    format!(
        "exchangeDigitalTimeSheet Save Data\n{{\"version\":5,\"header\":{{\"cut\":\"1\",\"scene\":\"1\"}},\"timeTables\":[{{\"name\":\"t\",\"duration\":{duration},\"timeTableHeaders\":[{{\"fieldId\":0,\"names\":[{}]}}],\"fields\":[{{\"fieldId\":0,\"tracks\":[{}]}}]}}]}}\n",
        names.join(","),
        tracks.join(",")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Colors, Column, Geometry, Layout, SheetKind};

    fn empty(tracks: usize, frames: usize) -> Sheet {
        let names: Vec<String> = (0..tracks).map(|i| format!("\"c{i}\"")).collect();
        let list: Vec<String> = (0..tracks)
            .map(|i| format!(r#"{{"trackNo":{i},"frames":[]}}"#))
            .collect();
        xdts::from_str(&format!(
            "exchangeDigitalTimeSheet Save Data\n{{\"version\":5,\"header\":{{\"cut\":\"1\",\"scene\":\"1\"}},\"timeTables\":[{{\"name\":\"t\",\"duration\":{frames},\"timeTableHeaders\":[{{\"fieldId\":0,\"names\":[{}]}}],\"fields\":[{{\"fieldId\":0,\"tracks\":[{}]}}]}}]}}\n",
            names.join(","),
            list.join(",")
        ))
        .unwrap()
    }

    /// A blank sheet of this crate's own, standing in for somebody else's.
    fn printed(layout: Layout, ink: [u8; 3]) -> Option<(RgbaImage, Geometry)> {
        let header = Header {
            layout,
            fps: 24,
            colors: Colors {
                paper: [250, 250, 244],
                ink,
                pen: [0; 3],
            },
            ..Header::default()
        };
        // Full to the last page, so no row is shaded as past the end.
        let sheet = empty(0, 576);
        let g = Geometry::of_with(&sheet, layout)?;
        Some((crate::render(&sheet, &header).ok()?.remove(0), g))
    }

    fn close(a: i32, b: i32) -> bool {
        (a - b).abs() <= 2
    }

    fn check(form: &Form, g: &Geometry, blocks: usize, columns: usize, what: &str) {
        assert_eq!(form.blocks.len(), blocks, "{what}");
        for (i, b) in form.blocks.iter().enumerate() {
            assert_eq!(b.rows, 72, "{what}");
            let first = g.cell(Column::Action, 0, i * 72).unwrap().1;
            let last = g.cell(Column::Cell, columns - 1, i * 72 + 71).unwrap().1;
            let (a, c) = (b.action.unwrap(), b.cell.unwrap());
            assert_eq!((a.columns, c.columns), (columns, columns), "{what}");
            assert!(
                close(a.x0, first.x) && close(b.top, first.y),
                "{what} {b:?} {first:?}"
            );
            assert!(close(c.x1, last.x + last.width), "{what} {b:?} {last:?}");
            assert!(close(b.bottom, last.y + last.height), "{what} {b:?}");
            assert!(b.names.is_some(), "{what}");
        }
    }

    #[test]
    fn finds_the_grid_of_other_sheets() {
        let six = Layout {
            sheet: SheetKind::Six,
            ..Layout::default()
        };
        let three = Layout {
            sheet: SheetKind::Three,
            ..Layout::default()
        };
        let wide = Layout {
            six_columns: 7,
            row: 27,
            camera_col: 120,
            ..six
        };
        for (what, layout, blocks, columns) in [
            ("6s", six, 2, 5),
            ("3s", three, 1, 10),
            ("wide", wide, 2, 7),
        ] {
            // Black, and a pale blue that hardly shows.
            for ink in [[20, 20, 20], [150, 190, 215]] {
                let Some((img, g)) = printed(layout, ink) else {
                    return; // フォントの無い環境
                };
                check(
                    &detect(&img),
                    &g,
                    blocks,
                    columns,
                    &format!("{what} {ink:?}"),
                );
            }
        }
    }

    /// 少し傾いて、ざらつきと濃淡のあるスキャン。
    #[test]
    fn straightens_a_scan() {
        let layout = Layout {
            sheet: SheetKind::Six,
            ..Layout::default()
        };
        let Some((img, g)) = printed(layout, [40, 90, 60]) else {
            return;
        };
        let (w, h) = img.dimensions();
        for degrees in [0.8f32, -1.6] {
            let (sin, cos) = degrees.to_radians().sin_cos();
            let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
            let mut noise = 7u32;
            let scan = RgbaImage::from_fn(w, h, |x, y| {
                let (dx, dy) = (x as f32 - cx, y as f32 - cy);
                let (sx, sy) = (cx + dx * cos - dy * sin, cy + dx * sin + dy * cos);
                let p = if sx < 0.0 || sy < 0.0 || sx >= w as f32 || sy >= h as f32 {
                    Rgba([250, 250, 244, 255])
                } else {
                    *img.get_pixel(sx as u32, sy as u32)
                };
                noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let grain = (noise >> 24) as i32 % 13 - 6 - (x * 40 / w) as i32;
                let c = |i: usize| (p[i] as i32 + grain).clamp(0, 255) as u8;
                Rgba([c(0), c(1), c(2), 255])
            });
            let back = straighten(scan);
            check(&detect(&back), &g, 2, 5, &format!("{degrees}"));
        }
    }

    #[test]
    fn a_sheet_with_no_grid_is_one_page() {
        let img = RgbaImage::from_pixel(600, 800, Rgba([255; 4]));
        let form = detect(&img);
        assert!(form.blocks.is_empty());
        assert!(boxes(&img).is_empty());
        assert_eq!(form.pages(&empty(3, 500), false), 1);
    }

    /// 長いカットは次の紙へ、セルが多いカットも次の紙へ。
    #[test]
    fn pages_grow_by_frames_and_by_cels() {
        let group = |x0| {
            Some(Group {
                x0,
                x1: x0 + 80,
                columns: 8,
            })
        };
        let block = FormBlock {
            top: 0,
            bottom: 720,
            rows: 72,
            action: group(0),
            cell: group(100),
            names: None,
            left: 0,
            right: 200,
        };
        let form = Form {
            blocks: vec![block, block],
            ..Form::default()
        };
        for (frames, tracks, pages) in [(144, 8, 1), (145, 8, 2), (144, 9, 2), (300, 17, 9)] {
            assert_eq!(
                form.pages(&empty(tracks, frames), false),
                pages,
                "{frames} {tracks}"
            );
        }
        // Past the end: a drawing gets its page, a × does not.
        for (value, pages) in [("SYMBOL_NULL_CELL", 1), ("7", 2)] {
            let mut sheet = empty(1, 140);
            let cell = xdts::Cell {
                value: value.into(),
                options: Vec::new(),
                font_color: 0,
            };
            sheet.tables[0].tracks[0].frames = vec![(150, cell)];
            assert_eq!(form.pages(&sheet, false), pages, "{value}");
        }
    }

    /// 罫線の間隔がそろっていなくても、線の上に来ます。
    #[test]
    fn rows_follow_uneven_lines() {
        let mut profile = vec![0.0; 400];
        let mut lines = vec![10];
        for i in 1..=12 {
            lines.push(lines[i - 1] + if i % 3 == 0 { 31 } else { 27 });
        }
        for &l in &lines {
            profile[l as usize] = 80.0;
        }
        assert_eq!(snap(&profile, 12, lines[12] - 3, 12), lines);
        // No lines at all: even steps.
        assert_eq!(snap(&vec![0.0; 400], 0, 100, 4), [0, 25, 50, 75, 100]);
    }

    /// 枚数: 中割も数え、同じ絵は 1 枚、× と終了後は数えません。
    #[test]
    fn counts_the_drawings_of_each_cel() {
        let mut sheet = empty(4, 20);
        let cell = |value: &str| xdts::Cell {
            value: value.into(),
            options: Vec::new(),
            font_color: 0,
        };
        let table = &mut sheet.tables[0];
        table.columns = ["A", " b", "Amask", "BG"].map(String::from).to_vec();
        let write = |values: &[(usize, &str)]| values.iter().map(|(f, v)| (*f, cell(v))).collect();
        let tick = "SYMBOL_TICK_1";
        table.tracks[0].frames = write(&[(0, "1"), (3, tick), (6, "2"), (9, "1"), (30, "3")]);
        table.tracks[1].frames = write(&[(0, "1"), (5, "2"), (8, NULL_CELL), (9, "1")]);
        table.tracks[2].frames = write(&[(0, "1")]);
        table.tracks[3].frames = write(&[(0, "1")]);
        let counts =
            |keys| -> Vec<usize> { drawings(table, keys).into_iter().map(|d| d.1).collect() };
        assert_eq!(
            (counts(false), counts(true)),
            (vec![3, 2, 1], vec![2, 2, 1])
        );
        let drawn = drawings(table, false);
        assert_eq!(count_rows(&drawn, 5, true), ["3", "2", "Amask 1", "", "6"]);
        assert_eq!(count_rows(&drawn, 2, false), ["3", "2"]);
        // More others than rows: the last one takes the rest together.
        let many: Vec<(String, usize)> =
            ["A", "x1", "x2", "x3"].map(|n| (n.to_string(), 2)).to_vec();
        assert_eq!(count_rows(&many, 4, true), ["2", "x1 2", "他 4", "8"]);
        assert!(count_rows(&many, 0, true).is_empty());
    }
}
