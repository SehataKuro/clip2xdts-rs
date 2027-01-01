//! コマごとの絵の材料: 各アニメーションフォルダーがそのコマに出しているセルと、
//! 2D カメラとレイヤーの位置・拡大率・回転。タイムシートには載らないもの（LO の中の
//! アニメーションフォルダー、カメラワーク）まで、動画に描くためのもの

use crate::clip::{
    Between, Clip, anim_folders, export_frames, f64s, frame_coordinate, num, open, round_frame,
    timeline_tracks, timelines as timeline_rows, track_keys, uuid_key,
};
use crate::cmt;
use crate::sheet::NULL_CELL;
use crate::sqlite::Row;
use std::collections::HashMap;

/// タイムライン 1 本ぶん
#[derive(Clone, Debug, Default)]
pub struct Timeline {
    /// 尺（コマ数）
    pub duration: usize,
    /// アニメーションフォルダーのレイヤー UUID（小文字 16 進 32 桁）→ 0 コマ目から
    /// 尺までの各コマに出ているセルの名前（空セルは `None`）。表示していない
    /// フォルダーも含む。このタイムラインにトラックが無いフォルダーは入らない
    pub cels: HashMap<String, Vec<Option<String>>>,
    /// このタイムラインでキーを持つ 2D カメラ
    pub cameras: Vec<Camera>,
    /// このタイムラインで位置のキーを持つ、カメラ以外のレイヤーとフォルダー。
    /// 表示していないものも含む。キーフレームを無効にしているものは入らない
    pub moves: Vec<Move>,
}

/// 2D カメラ 1 台。カメラワークが動かすのは、このカメラフォルダーの中のレイヤーだけ
#[derive(Clone, Debug)]
pub struct Camera {
    /// カメラフォルダーのレイヤー UUID
    pub folder: String,
    pub name: String,
    curves: Curves,
}

/// キーフレームで動くレイヤー 1 枚（フォルダーなら中身ごと動く）
#[derive(Clone, Debug)]
pub struct Move {
    /// レイヤー UUID
    pub layer: String,
    pub name: String,
    /// CLIP に入っている絵が、もう用紙に置いて描いたものなら、その置き方。画像の
    /// レイヤーにあり、どのコマの位置とも別。ほかは動かす前のまま（`None`）
    pub drawn: Option<Placement>,
    curves: Curves,
}

#[derive(Clone, Debug)]
struct Curves {
    center: [Curve; 2],
    position: [Curve; 2],
    scale: Curve,
    /// 縦の拡大率（横と別のとき）。画像のレイヤーにある
    scale_y: Option<Curve>,
    rotation: Curve,
}

/// あるコマのカメラ。フレーム（出力の絵）の `center` の点が、用紙の `position` に来る。
/// フレームは `scale` 倍の大きさで用紙を写し（120% なら 1.2 倍の範囲が入る）、
/// 用紙の上で `rotation` 度（下向きの y 軸で時計回り）回っている
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// 用紙の座標（ピクセル）
    pub position: (f64, f64),
    /// フレームの座標（ピクセル）
    pub center: (f64, f64),
    /// パーセント
    pub scale: f64,
    /// 度
    pub rotation: f64,
}

impl Pose {
    /// フレームの点 (x, y) が写す用紙の点
    pub fn paper_point(&self, x: f64, y: f64) -> (f64, f64) {
        let s = self.scale / 100.0;
        let (dx, dy) = ((x - self.center.0) * s, (y - self.center.1) * s);
        let (sin, cos) = self.rotation.to_radians().sin_cos();
        (
            self.position.0 + dx * cos - dy * sin,
            self.position.1 + dx * sin + dy * cos,
        )
    }
}

/// あるコマのレイヤー。レイヤーの絵の `center` の点が、用紙の `position` に来る。
/// 絵は `center` のまわりで `scale` 倍（横, 縦）になり、`rotation` 度（下向きの y 軸で
/// 時計回り）回っている
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// 用紙の座標（ピクセル）
    pub position: (f64, f64),
    /// 動かす前のレイヤーの座標（ピクセル）
    pub center: (f64, f64),
    /// パーセント（横, 縦）
    pub scale: (f64, f64),
    /// 度
    pub rotation: f64,
}

impl Placement {
    /// 用紙の点 (x, y) に見えている、動かす前のレイヤーの点。拡大率が 0 なら
    /// 有限の値にならない
    pub fn layer_point(&self, x: f64, y: f64) -> (f64, f64) {
        let (dx, dy) = (x - self.position.0, y - self.position.1);
        let (sin, cos) = self.rotation.to_radians().sin_cos();
        (
            self.center.0 + (dx * cos + dy * sin) / (self.scale.0 / 100.0),
            self.center.1 + (dy * cos - dx * sin) / (self.scale.1 / 100.0),
        )
    }

    /// 動かす前のレイヤーの点 (x, y) が来る用紙の点（`layer_point` の逆）
    pub fn paper_point(&self, x: f64, y: f64) -> (f64, f64) {
        let dx = (x - self.center.0) * self.scale.0 / 100.0;
        let dy = (y - self.center.1) * self.scale.1 / 100.0;
        let (sin, cos) = self.rotation.to_radians().sin_cos();
        (
            self.position.0 + dx * cos - dy * sin,
            self.position.1 + dx * sin + dy * cos,
        )
    }
}

impl Camera {
    /// `frame` コマ目（0 起点）のカメラ
    pub fn at(&self, frame: f64) -> Pose {
        self.curves.at(frame)
    }
}

impl Move {
    /// `frame` コマ目（0 起点）のレイヤー
    pub fn at(&self, frame: f64) -> Placement {
        self.curves.placement(frame)
    }
}

impl Curves {
    fn placement(&self, frame: f64) -> Placement {
        let Pose {
            position,
            center,
            scale,
            rotation,
        } = self.at(frame);
        let scale_y = self.scale_y.as_ref().map_or(scale, |c| c.at(frame));
        Placement {
            position,
            center,
            scale: (scale, scale_y),
            rotation,
        }
    }

    fn at(&self, frame: f64) -> Pose {
        Pose {
            position: (self.position[0].at(frame), self.position[1].at(frame)),
            center: (self.center[0].at(frame), self.center[1].at(frame)),
            scale: self.scale.at(frame),
            rotation: self.rotation.at(frame),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Interp {
    /// 次のキーまで値を保つ
    Constant,
    Linear,
    /// 両端で緩やか（傾き 0 のエルミート）。CSP の既定。カメラの曲線は補間の名前を
    /// 持たず、CSP が書き出した途中のコマの値がこれと小数 1 桁まで一致した
    Smooth,
}

/// (コマ, 値, そこから次のキーまでの補間)
type Key = (f64, f64, Interp);

#[derive(Clone, Debug, Default)]
struct Curve {
    /// (コマ, 値, そこから次のキーまでの補間)。コマの昇順
    keys: Vec<Key>,
}

impl Curve {
    fn constant(value: f64) -> Self {
        Curve {
            keys: vec![(0.0, value, Interp::Constant)],
        }
    }

    fn at(&self, frame: f64) -> f64 {
        let Some(first) = self.keys.first() else {
            return 0.0;
        };
        if frame <= first.0 {
            return first.1;
        }
        for w in self.keys.windows(2) {
            let ((f0, v0, how), (f1, v1, _)) = (w[0], w[1]);
            if frame < f1 {
                let u = ((frame - f0) / (f1 - f0)).clamp(0.0, 1.0);
                let u = match how {
                    Interp::Constant => 0.0,
                    Interp::Linear => u,
                    Interp::Smooth => u * u * (3.0 - 2.0 * u),
                };
                return v0 + (v1 - v0) * u;
            }
        }
        self.keys.last().map_or(0.0, |k| k.1)
    }
}

/// CLIP のタイムラインを並び順にすべて（兼用カットの数だけ）
pub fn timelines(file: &[u8]) -> Result<Vec<Timeline>, String> {
    let clip = open(file)?;
    let db = &clip.db;
    let (tls, _) = timeline_rows(db)?;
    let folders = anim_folders(db, true)?;
    let layers = moving_layers(&clip)?;
    let track_rows = db.rows("Track")?;
    let mut out = Vec::new();
    for tl in &tls {
        let fps = tl.get("FrameRate").as_f64().unwrap_or(24.0);
        let start = tl.get("StartFrame").as_f64().unwrap_or(0.0);
        let end = tl.get("EndFrame").as_f64().unwrap_or(0.0);
        let duration = round_frame(end - start).max(0) as usize;
        let tracks = timeline_tracks(tl, &track_rows);
        let mut cels = HashMap::new();
        for (_, uuid) in &folders {
            let Some(row) = tracks.get(uuid) else {
                continue;
            };
            let (keys, end_frame) = track_keys(&clip, row, fps, start, end, Between::NextFrame)?;
            let Some(frames) = export_frames(keys, end_frame, duration) else {
                continue;
            };
            cels.insert(uuid.clone(), per_frame(&frames, duration));
        }
        let (mut cameras, mut moves) = (Vec::new(), Vec::new());
        for (uuid, name, kind, drawn) in &layers {
            let Some(row) = tracks.get(uuid) else {
                continue;
            };
            // 読めないレイヤーのトラックは飛ばす。カメラは今までどおりエラーにする
            let curves = match curves(&clip, row, fps, start) {
                Err(_) if *kind != Kind::Camera => continue,
                read => read?,
            };
            let Some(curves) = curves else { continue };
            let (id, name) = (uuid.clone(), name.clone());
            if *kind == Kind::Camera {
                cameras.push(Camera {
                    folder: id,
                    name,
                    curves,
                });
            } else {
                moves.push(Move {
                    layer: id,
                    name,
                    drawn: *drawn,
                    curves,
                });
            }
        }
        out.push(Timeline {
            duration,
            cels,
            cameras,
            moves,
        });
    }
    Ok(out)
}

/// 変化点を、コマごとのセルに広げる
fn per_frame(frames: &[(usize, String)], duration: usize) -> Vec<Option<String>> {
    let mut out = vec![None; duration];
    for (i, (f, v)) in frames.iter().enumerate() {
        let until = frames.get(i + 1).map_or(duration, |n| n.0).min(duration);
        let cel = (!v.is_empty() && v != NULL_CELL).then(|| v.clone());
        for slot in out.iter_mut().take(until).skip(*f) {
            *slot = cel.clone();
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    /// 2D カメラフォルダー
    Camera,
    Other,
}

/// 動くかもしれないレイヤー: (レイヤー UUID, 名前, 種類, 絵の置き方)
type Moving = (String, String, Kind, Option<Placement>);

/// 画像のレイヤーの `ResizableImageInfo` が言う、絵の置き方。元の画像の大きさと、
/// 四隅（左上・右上・左下・右下）が来る用紙の点が入っている
fn drawn_at(info: &[u8]) -> Option<Placement> {
    let word = |at: usize| Some(u32::from_be_bytes(info.get(at..at + 4)?.try_into().ok()?));
    let corners = word(0)? as usize;
    let number = |i: usize| {
        let at = corners.checked_add(i * 8)?;
        let bytes = info.get(at..at.checked_add(8)?)?.try_into().ok()?;
        Some(f64::from_be_bytes(bytes)).filter(|v| v.is_finite())
    };
    let corner = |i: usize| Some((number(i * 2)?, number(i * 2 + 1)?));
    let (width, height) = (f64::from(word(32)?), f64::from(word(36)?));
    let (a, b, c, d) = (corner(0)?, corner(1)?, corner(2)?, corner(3)?);
    let across = (b.0 - a.0, b.1 - a.1);
    let down = (c.0 - a.0, c.1 - a.1);
    // 裏返しは縦の拡大率が負
    let side = (across.0 * down.1 - across.1 * down.0).signum();
    let scale = (
        across.0.hypot(across.1) / width * 100.0,
        down.0.hypot(down.1) / height * 100.0 * side,
    );
    let usable = |v: f64| v.is_finite() && v != 0.0;
    (usable(scale.0) && usable(scale.1)).then(|| Placement {
        position: ((a.0 + b.0 + c.0 + d.0) / 4.0, (a.1 + b.1 + c.1 + d.1) / 4.0),
        center: (width / 2.0, height / 2.0),
        scale,
        rotation: across.1.atan2(across.0).to_degrees(),
    })
}

/// レイヤーを下の絵にどう重ねるか
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Laying {
    /// 不透明度（0〜1）
    pub opacity: f64,
    /// 合成モードの番号（0 = 通常、2 = 乗算、30 = 通過）
    pub composite: i64,
    /// 下のレイヤーでクリッピング
    pub clip: bool,
}

/// 全レイヤーの重ね方。レイヤー UUID（小文字 16 進 32 桁）で引く
pub fn layings(file: &[u8]) -> Result<HashMap<String, Laying>, String> {
    let mut out = HashMap::new();
    for r in open(file)?.db.rows("Layer")? {
        let uuid = r.get("LayerUuid");
        let Some(id) = uuid
            .as_bytes()
            .map(|b| uuid_key(b, uuid.as_str().is_some()))
        else {
            continue;
        };
        let opacity = r.get("LayerOpacity").as_f64().unwrap_or(256.0) / 256.0;
        out.insert(
            id,
            Laying {
                opacity: opacity.clamp(0.0, 1.0),
                composite: r.int("LayerComposite"),
                clip: r.int("LayerClip") != 0,
            },
        );
    }
    Ok(out)
}

fn moving_layers(clip: &Clip) -> Result<Vec<Moving>, String> {
    let mut out = Vec::new();
    for r in clip.db.rows("Layer")? {
        let uuid = r.get("LayerUuid");
        let Some(key) = uuid
            .as_bytes()
            .map(|b| uuid_key(b, uuid.as_str().is_some()))
        else {
            continue;
        };
        let kind = match r.int("LayerFolder") & 1 != 0 {
            true if r.int("LayerType") & 512 != 0 => Kind::Camera,
            _ => Kind::Other,
        };
        // キーが残っていても、「キーフレームを有効化」を切ったレイヤーは動かない
        if kind != Kind::Camera && r.int("TimeLineLayerKeyFrameEnabled") == 0 {
            continue;
        }
        let name = r.get("LayerName").as_str().unwrap_or("").to_string();
        let drawn = r.get("ResizableImageInfo").as_bytes().and_then(drawn_at);
        out.push((key, name, kind, drawn));
    }
    Ok(out)
}

/// トラックの位置・拡大率・回転を読む。位置と中心のキーが無ければ `None`
fn curves(clip: &Clip, row: &Row, fps: f64, tl_start: f64) -> Result<Option<Curves>, String> {
    for col in ["TrackActionMixer2", "TrackActionMixer"] {
        if let Some(id) = row.get(col).as_bytes()
            && let Some(raw) = clip.external(id)?
        {
            return Ok(curves_from_mixer(&cmt::parse(&raw)?, fps, tl_start));
        }
    }
    Ok(None)
}

/// TrackActionMixer の木から、カメラやレイヤーの曲線（中心・位置・拡大率・回転）を組み立てる
fn curves_from_mixer(doc: &cmt::Node, fps: f64, tl_start: f64) -> Option<Curves> {
    let mut nodes = Vec::new();
    doc.find_all("ActionNodeClip", &mut nodes);
    // (種類, 軸) → キー。クリップが複数あれば、どれのキーも同じ曲線に並べる
    let mut keys: HashMap<(String, String), Vec<Key>> = HashMap::new();
    let mut params: HashMap<String, f64> = HashMap::new();
    for c in nodes {
        let Some(anim) = c.child("AnimInfo") else {
            continue;
        };
        let (Some(time), Some(motion), Some(info)) = (
            c.child("TimeClip"),
            c.child("MotionClip"),
            c.child("TimeInfo"),
        ) else {
            continue;
        };
        let (Ok(tr), Ok(mr), Ok(cr)) = (num(time, "Rate"), num(motion, "Rate"), num(info, "Rate"))
        else {
            continue;
        };
        if !(tr > 0.0 && mr > 0.0 && cr > 0.0) {
            continue;
        }
        let (Ok(ts), Ok(te), Ok(ms), Ok(me)) = (
            num(time, "Start"),
            num(time, "End"),
            num(motion, "Start"),
            num(motion, "End"),
        ) else {
            continue;
        };
        let (ts, te, ms, me) = (ts / tr, te / tr, ms / mr, me / mr);
        if !(te > ts && me > ms) {
            continue;
        }
        for n in &anim.kids {
            if n.name == "Param"
                && let (Some(name), Some(v)) = (n.attr("Name"), n.f64())
            {
                params.insert(name.to_string(), v);
            }
            if n.name != "FCurve" {
                continue;
            }
            let Some(kind) = n.attr("Type") else { continue };
            let axis = n.attr("Axis").unwrap_or("").to_string();
            let frames = f64s(n.child("Frame")).unwrap_or_default();
            let Some(values) = f64s(n.child("Value")) else {
                continue;
            };
            if values.len() != frames.len() {
                continue;
            }
            let interps = match n.child("Interp").map(|i| &i.val) {
                Some(cmt::Val::Strs(v)) if v.len() == frames.len() => v.clone(),
                _ => vec![String::new(); frames.len()],
            };
            let list = keys.entry((kind.to_string(), axis)).or_default();
            for ((tick, value), how) in frames.iter().zip(&values).zip(&interps) {
                if !(tick.is_finite() && value.is_finite()) {
                    continue;
                }
                let local = tick / cr;
                let f = frame_coordinate((ts + (local - ms) * (te - ts) / (me - ms)) * fps);
                let how = match how.as_str() {
                    "Constant" => Interp::Constant,
                    "Linear" => Interp::Linear,
                    _ => Interp::Smooth,
                };
                list.push((f - tl_start, *value, how));
            }
        }
    }
    let mut take = |kind: &str, axis: &str| {
        keys.remove(&(kind.to_string(), axis.to_string()))
            .filter(|k| !k.is_empty())
            .map(|mut k| {
                k.sort_by(|a, b| a.0.total_cmp(&b.0));
                Curve { keys: k }
            })
    };
    let center = [take("ImageCenter", "X")?, take("ImageCenter", "Y")?];
    let position = [take("ImagePosition", "X")?, take("ImagePosition", "Y")?];
    let scale = take("ImageScale", "")
        .or_else(|| take("ImageAspectScale", "X"))
        .unwrap_or_else(|| Curve::constant(params.get("ImageScale").copied().unwrap_or(100.0)));
    let scale_y = take("ImageAspectScale", "Y");
    let rotation = take("ImageRotation", "")
        .unwrap_or_else(|| Curve::constant(params.get("ImageRotation").copied().unwrap_or(0.0)));
    Some(Curves {
        center,
        position,
        scale,
        scale_y,
        rotation,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cmt::{Node, Val};

    fn node(name: &str, val: Val, attrs: &[(&str, &str)], kids: Vec<Node>) -> Node {
        Node {
            name: name.into(),
            val,
            attrs: attrs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            kids,
        }
    }

    fn range(name: &str, start: f64, end: f64, rate: f64) -> Node {
        let leaf = |n: &str, v: f64| node(n, Val::F64(v), &[], vec![]);
        node(
            name,
            Val::None,
            &[],
            vec![leaf("Start", start), leaf("End", end), leaf("Rate", rate)],
        )
    }

    fn curve(kind: &str, axis: Option<&str>, keys: &[(f64, f64)]) -> Node {
        let mut attrs = vec![("Type", kind)];
        if let Some(a) = axis {
            attrs.push(("Axis", a));
        }
        node(
            "FCurve",
            Val::None,
            &attrs,
            vec![
                node(
                    "Frame",
                    Val::F64s(keys.iter().map(|k| k.0).collect()),
                    &[],
                    vec![],
                ),
                node(
                    "Value",
                    Val::F64s(keys.iter().map(|k| k.1).collect()),
                    &[],
                    vec![],
                ),
            ],
        )
    }

    /// CSP 2.1 で作ったカメラ（320×240 のフレーム、464×348 の用紙）と同じ曲線:
    /// 0 コマ目 X232 Y174 100% 0°、12 コマ目 X260 Y174 120% 15°（60 単位で 0 と 30）
    fn sample() -> Node {
        node(
            "General",
            Val::None,
            &[],
            vec![node(
                "ActionNodeClip",
                Val::None,
                &[],
                vec![
                    range("TimeClip", 0.0, 60.0, 60.0),
                    range("MotionClip", 0.0, 60.0, 60.0),
                    node(
                        "TimeInfo",
                        Val::None,
                        &[],
                        vec![node("Rate", Val::F64(60.0), &[], vec![])],
                    ),
                    node(
                        "AnimInfo",
                        Val::None,
                        &[],
                        vec![
                            curve("ImageCenter", Some("X"), &[(0.0, 160.0), (30.0, 160.0)]),
                            curve("ImageCenter", Some("Y"), &[(0.0, 120.0), (30.0, 120.0)]),
                            curve("ImagePosition", Some("X"), &[(0.0, 232.0), (30.0, 260.0)]),
                            curve("ImagePosition", Some("Y"), &[(0.0, 174.0), (30.0, 174.0)]),
                            node(
                                "Param",
                                Val::F64(15.0),
                                &[("Name", "ImageRotation")],
                                vec![],
                            ),
                            curve("ImageRotation", None, &[(0.0, 0.0), (30.0, 15.0)]),
                            curve("ImageScale", None, &[(0.0, 100.0), (30.0, 120.0)]),
                        ],
                    ),
                ],
            )],
        )
    }

    fn sample_camera() -> Camera {
        Camera {
            folder: String::new(),
            name: String::new(),
            curves: curves_from_mixer(&sample(), 24.0, 0.0).unwrap(),
        }
    }

    /// 途中のコマの値は、同じカメラを CSP が XDTS に書き出した値（小数 1 桁）と一致する
    #[test]
    fn a_camera_eases_between_keys_as_csp_does() {
        // CSP 5.1.5 の書き出し（xdts の incoming/csp/xdts_sample_camera2.xdts）: X・拡大率・回転
        let csp = [
            (0, 232.0, 100.0, 0.0),
            (1, 232.6, 100.4, 0.3),
            (2, 234.1, 101.5, 1.1),
            (3, 236.4, 103.1, 2.3),
            (4, 239.3, 105.2, 3.9),
            (5, 242.5, 107.5, 5.6),
            (6, 246.0, 110.0, 7.5),
            (7, 249.5, 112.5, 9.4),
            (8, 252.7, 114.8, 11.1),
            (9, 255.6, 116.9, 12.7),
            (10, 257.9, 118.5, 13.9),
            (11, 259.4, 119.6, 14.7),
            (12, 260.0, 120.0, 15.0),
            (17, 260.0, 120.0, 15.0),
        ];
        let camera = sample_camera();
        let one = |v: f64| (v * 10.0).round() / 10.0;
        for (frame, x, scale, rotation) in csp {
            let pose = camera.at(frame as f64);
            assert_eq!(
                (
                    one(pose.position.0),
                    one(pose.position.1),
                    one(pose.scale),
                    one(pose.rotation)
                ),
                (x, 174.0, scale, rotation),
                "{frame} コマ目"
            );
            assert_eq!(pose.center, (160.0, 120.0));
        }
    }

    /// 12 コマ目のフレームの四隅は、CSP が保存した四隅（Camera2DResizableImageInfo）と同じ
    #[test]
    fn the_frame_lands_on_the_paper_where_csp_puts_it() {
        let pose = sample_camera().at(12.0);
        let corners = [(0.0, 0.0), (320.0, 0.0), (0.0, 240.0), (320.0, 240.0)];
        let csp = [
            (111.812, -14.787),
            (482.728, 84.600),
            (37.272, 263.400),
            (408.188, 362.787),
        ];
        for ((x, y), (cx, cy)) in corners.into_iter().zip(csp) {
            let (px, py) = pose.paper_point(x, y);
            assert!(
                (px - cx).abs() < 0.01 && (py - cy).abs() < 0.01,
                "{px},{py}"
            );
        }
        // 0 コマ目（100%・0°）はフレームそのもの: 用紙の真ん中の 320×240
        let pose = sample_camera().at(0.0);
        assert_eq!(pose.paper_point(0.0, 0.0), (72.0, 54.0));
    }

    /// レイヤーはカメラと逆向き: 右へ動かせば絵が右へ行き、拡大率が上がれば大きくなる
    #[test]
    fn a_layer_moves_its_picture() {
        let still = Placement {
            position: (50.0, 40.0),
            center: (50.0, 40.0),
            scale: (100.0, 100.0),
            rotation: 0.0,
        };
        assert_eq!(still.layer_point(7.0, 9.0), (7.0, 9.0));
        let moved = Placement {
            position: (60.0, 45.0),
            ..still
        };
        assert_eq!(moved.layer_point(17.0, 14.0), (7.0, 9.0));
        let larger = Placement {
            scale: (200.0, 100.0),
            ..still
        };
        assert_eq!(larger.layer_point(70.0, 50.0), (60.0, 50.0));
        assert_eq!(larger.paper_point(60.0, 50.0), (70.0, 50.0));
        // 右の点は、時計回りに 90 度で下に来る
        let turned = Placement {
            rotation: 90.0,
            ..still
        };
        let (x, y) = turned.layer_point(50.0, 50.0);
        assert!((x - 60.0).abs() < 1e-9 && (y - 40.0).abs() < 1e-9);

        let layer = Move {
            layer: String::new(),
            name: String::new(),
            drawn: None,
            curves: curves_from_mixer(&sample(), 24.0, 0.0).unwrap(),
        };
        let at = layer.at(12.0);
        assert_eq!(
            (at.position, at.center),
            ((260.0, 174.0), (160.0, 120.0))
        );
        assert_eq!((at.scale, at.rotation), ((120.0, 120.0), 15.0));
        let (x, y) = at.paper_point(3.0, 4.0);
        let (x, y) = at.layer_point(x, y);
        assert!((x - 3.0).abs() < 1e-9 && (y - 4.0).abs() < 1e-9);
    }

    #[test]
    fn a_camera_without_position_keys_is_none() {
        let doc = node(
            "General",
            Val::None,
            &[],
            vec![node(
                "ActionNodeClip",
                Val::None,
                &[],
                vec![
                    range("TimeClip", 0.0, 60.0, 60.0),
                    range("MotionClip", 0.0, 60.0, 60.0),
                    node(
                        "TimeInfo",
                        Val::None,
                        &[],
                        vec![node("Rate", Val::F64(60.0), &[], vec![])],
                    ),
                    node(
                        "AnimInfo",
                        Val::None,
                        &[],
                        vec![curve("ImageScale", None, &[(0.0, 100.0)])],
                    ),
                ],
            )],
        );
        assert!(curves_from_mixer(&doc, 24.0, 0.0).is_none());
    }

    #[test]
    fn linear_and_constant_keys() {
        let c = Curve {
            keys: vec![
                (0.0, 0.0, Interp::Linear),
                (10.0, 10.0, Interp::Constant),
                (20.0, 0.0, Interp::Smooth),
            ],
        };
        assert_eq!(c.at(-5.0), 0.0);
        assert_eq!(c.at(5.0), 5.0);
        assert_eq!(c.at(15.0), 10.0);
        assert_eq!(c.at(25.0), 0.0);
    }

    #[test]
    fn change_points_spread_over_the_frames() {
        let frames = vec![
            (0, "1".to_string()),
            (2, NULL_CELL.to_string()),
            (3, "2".to_string()),
            (5, NULL_CELL.to_string()),
        ];
        let one = |s: &str| Some(s.to_string());
        assert_eq!(
            per_frame(&frames, 5),
            [one("1"), one("1"), None, one("2"), one("2")]
        );
    }

    /// CLIP の画像のレイヤーにあった値
    #[test]
    fn a_picture_says_where_it_was_drawn() {
        let mut info = vec![0; 120];
        info[..4].copy_from_slice(&120u32.to_be_bytes());
        info[32..36].copy_from_slice(&4324u32.to_be_bytes());
        info[36..40].copy_from_slice(&2295u32.to_be_bytes());
        let corners: [f64; 8] = [-1002.0, -407.5, 3322.0, -407.5, -1002.0, 1887.5, 3322.0, 1887.5];
        info.extend(corners.iter().flat_map(|v| v.to_be_bytes()));
        let at = drawn_at(&info).unwrap();
        assert_eq!((at.position, at.center), ((1160.0, 740.0), (2162.0, 1147.5)));
        assert_eq!((at.scale, at.rotation), ((100.0, 100.0), 0.0));
        assert_eq!(drawn_at(&info[..180]), None);
        // 90 度回して半分にした画像
        let corners: [f64; 8] = [2295.0, 0.0, 2295.0, 2162.0, 1147.5, 0.0, 1147.5, 2162.0];
        info.truncate(120);
        info.extend(corners.iter().flat_map(|v| v.to_be_bytes()));
        let at = drawn_at(&info).unwrap();
        assert_eq!((at.scale, at.rotation), ((50.0, 50.0), 90.0));
        let (x, y) = at.paper_point(4324.0, 0.0);
        assert!((x - 2295.0).abs() < 1e-9 && (y - 2162.0).abs() < 1e-9);
    }
}
