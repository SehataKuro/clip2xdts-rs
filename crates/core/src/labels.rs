//! 中割ラベル（CLIP STUDIO PAINT のトラックに付ける ○ / ● の印）と、それを
//! タイムシートへ載せる方法。載せ方は xdts クレートの p1 拡張:
//!
//! - ラベルの無いセルの切り替えは原画（`OPTION_KEYFRAME`）
//! - ラベルのあるセルの切り替えは中割参考（`OPTION_REFERENCEFRAME`）
//! - セルが切り替わらないコマのラベルは中割指示。そのコマに `SYMBOL_TICK_1`（○）
//!   か `SYMBOL_TICK_2`（●）を置き、前のセルはそのまま出し続ける
//!
//! ラベルは .clip の SQLite にあり、`Track.TrackLabelFirstIndex` から
//! `TimeLineLabel.LabelNextIndex` で連なる。`LabelType` は 1 が ○、2 が ●、
//! `LabelFrame` はタイムラインの頭からのコマ

use crate::sheet::{Sheet, Track};
use crate::sqlite::{Db, Row};
use std::collections::{BTreeMap, HashMap};
pub use xdts::{OPTION_KEYFRAME, OPTION_REFERENCEFRAME};

/// ラベルの 2 種類目（●）。1 種類目は ○
pub const REVERSE: u8 = 2;
/// 中割指示 ○
pub const TICK_1: &str = "SYMBOL_TICK_1";
/// 中割指示 ●
pub const TICK_2: &str = "SYMBOL_TICK_2";

/// 1 トラックぶんのラベル: コマ → 種類（1 ○、2 ●）
pub type Marks = BTreeMap<usize, u8>;
/// トラック（アニメーションフォルダの名前、つまりシートの列名）ごとのラベル
pub type Labels = HashMap<String, Marks>;

/// `TimeLineLabel` の行を MainId で引けるようにしたもの
pub(crate) struct Table<'a>(HashMap<i64, &'a Row>);

impl<'a> Table<'a> {
    pub(crate) fn new(rows: &'a [Row]) -> Self {
        Table(rows.iter().map(|r| (r.int("MainId"), r)).collect())
    }

    /// トラックの行に付いたラベル。`start` はタイムラインの StartFrame
    pub(crate) fn marks(&self, track: &Row, start: f64) -> Marks {
        let mut out = Marks::new();
        let mut label = track.int("TrackLabelFirstIndex");
        let mut seen = 0;
        while label != 0 && seen <= self.0.len() {
            seen += 1;
            let Some(row) = self.0.get(&label) else { break };
            let frame = (row.get("LabelFrame").as_f64().unwrap_or(-1.0) - start).round_ties_even();
            let kind = row.int("LabelType");
            if frame >= 0.0 && (kind == 1 || kind == i64::from(REVERSE)) {
                out.insert(frame as usize, kind as u8);
            }
            label = row.int("LabelNextIndex");
        }
        out
    }
}

/// .clip の SQLite にラベルの表があれば、その行
pub(crate) fn rows(db: &Db) -> Result<Vec<Row>, String> {
    if db.has_table("TimeLineLabel") {
        db.rows("TimeLineLabel")
    } else {
        Ok(Vec::new())
    }
}

/// シートの各列に、列名で引いたラベルを載せる（モジュールの説明のとおり）
pub fn annotate(sheet: &mut Sheet, labels: &Labels) {
    for table in &mut sheet.tables {
        let duration = table.duration;
        for (index, track) in table.tracks.iter_mut().enumerate() {
            let Some(name) = table.columns.get(index) else {
                continue;
            };
            if let Some(marks) = labels.get(name) {
                annotate_track(track, marks, duration);
            }
        }
    }
}

/// 1 列にラベルを載せる。セルの切り替えには原画 / 中割参考の印を付け、
/// 残りのラベルは前のセルが出ているコマにだけ中割指示として置く
pub fn annotate_track(track: &mut Track, marks: &Marks, duration: usize) {
    let mut marks = marks.clone();
    for (frame, cell) in &mut track.frames {
        if cell.value.starts_with("SYMBOL_") || cell.value.is_empty() {
            continue;
        }
        let option = if marks.remove(frame).is_some() {
            OPTION_REFERENCEFRAME
        } else {
            OPTION_KEYFRAME
        };
        if !cell.options.iter().any(|o| o == option) {
            cell.options.push(option.to_string());
        }
    }
    for (frame, kind) in marks {
        let held = track
            .value_at(frame)
            .is_some_and(|v| !v.starts_with("SYMBOL_NULL") && !v.is_empty());
        if frame >= duration || !held {
            continue;
        }
        let value = if kind == REVERSE { TICK_2 } else { TICK_1 };
        let at = track.frames.partition_point(|(f, _)| *f < frame);
        track.frames.insert(at, (frame, value.into()));
    }
}

/// そのコマで列に出ているセル。中割指示（○ ●）と `-` は前のセルのまま。
/// 最初のセルより前と × の後は `None`
pub fn shown_at(track: &Track, frame: usize) -> Option<&str> {
    track
        .frames
        .iter()
        .take_while(|(f, _)| *f <= frame)
        .map(|(_, c)| c.value.as_str())
        .filter(|v| !matches!(*v, TICK_1 | TICK_2 | "SYMBOL_HYPHEN"))
        .last()
        .filter(|v| !v.starts_with("SYMBOL_NULL") && !v.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_make_keys_references_and_in_between_marks() {
        let text = r#"exchangeDigitalTimeSheet Save Data
{"version":5,"header":{"cut":"1","scene":"1"},"timeTables":[{"name":"t","duration":24,"timeTableHeaders":[{"fieldId":0,"names":["A"]}],
"fields":[{"fieldId":0,"tracks":[{"trackNo":0,"frames":[{"frame":0,"data":[{"id":0,"values":["1"]}]},{"frame":8,"data":[{"id":0,"values":["2"]}]},{"frame":16,"data":[{"id":0,"values":["SYMBOL_NULL_CELL"]}]}]}]}]}]}
"#;
        let mut sheet = crate::sheet::from_str(text).unwrap();
        let labels: Labels = [(
            "A".to_string(),
            Marks::from([(8, 1), (4, 1), (12, REVERSE), (20, 1)]),
        )]
        .into();
        annotate(&mut sheet, &labels);
        let frames: Vec<(usize, &str, Vec<&str>)> = sheet.tables[0].tracks[0]
            .frames
            .iter()
            .map(|(f, c)| {
                (
                    *f,
                    c.value.as_str(),
                    c.options.iter().map(String::as_str).collect(),
                )
            })
            .collect();
        assert_eq!(
            frames,
            [
                (0, "1", vec![OPTION_KEYFRAME]),
                (4, TICK_1, vec![]),
                (8, "2", vec![OPTION_REFERENCEFRAME]),
                (12, TICK_2, vec![]),
                (16, "SYMBOL_NULL_CELL", vec![]),
            ],
            "× の後（20）のラベルには印を付けるセルが無い"
        );
        let track = &sheet.tables[0].tracks[0];
        assert_eq!(
            (shown_at(track, 5), shown_at(track, 13), shown_at(track, 17)),
            (Some("1"), Some("2"), None)
        );
        // XDTS（p1）を通っても残る
        let back = crate::sheet::from_str(&crate::sheet::to_xdts(&sheet)).unwrap();
        assert_eq!(
            back.tables[0].tracks[0].frames[2].1.options,
            [OPTION_REFERENCEFRAME]
        );
    }
}
