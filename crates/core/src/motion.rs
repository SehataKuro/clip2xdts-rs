//! コマごとの絵の材料: 各アニメーションフォルダーがそのコマに出しているセルと、
//! 2D カメラの位置・拡大率・回転。タイムシートには載らないもの（LO の中の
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
}

/// 2D カメラ 1 台。カメラワークが動かすのは、このカメラフォルダーの中のレイヤーだけ
#[derive(Clone, Debug)]
pub struct Camera {
    /// カメラフォルダーのレイヤー UUID
    pub folder: String,
    pub name: String,
    center: [Curve; 2],
    position: [Curve; 2],
    scale: Curve,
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

impl Camera {
    /// `frame` コマ目（0 起点）のカメラ
    pub fn at(&self, frame: f64) -> Pose {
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
    let cameras = camera_folders(&clip)?;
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
        let mut found = Vec::new();
        for (uuid, name) in &cameras {
            if let Some(row) = tracks.get(uuid)
                && let Some(camera) = camera(&clip, row, uuid, name, fps, start)?
            {
                found.push(camera);
            }
        }
        out.push(Timeline {
            duration,
            cels,
            cameras: found,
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

/// 2D カメラフォルダー: (レイヤー UUID, 名前)
fn camera_folders(clip: &Clip) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    for r in clip.db.rows("Layer")? {
        if r.int("LayerType") & 512 != 0 && r.int("LayerFolder") & 1 != 0 {
            let uuid = r.get("LayerUuid");
            let Some(key) = uuid
                .as_bytes()
                .map(|b| uuid_key(b, uuid.as_str().is_some()))
            else {
                continue;
            };
            let name = r.get("LayerName").as_str().unwrap_or("").to_string();
            out.push((key, name));
        }
    }
    Ok(out)
}

/// カメラのトラックを読む。位置と中心のキーが無いカメラは `None`
fn camera(
    clip: &Clip,
    row: &Row,
    uuid: &str,
    name: &str,
    fps: f64,
    tl_start: f64,
) -> Result<Option<Camera>, String> {
    let mut raw = None;
    for col in ["TrackActionMixer2", "TrackActionMixer"] {
        if let Some(id) = row.get(col).as_bytes()
            && let Some(d) = clip.external(id)?
        {
            raw = Some(d);
            break;
        }
    }
    let Some(raw) = raw else {
        return Ok(None);
    };
    Ok(camera_from_mixer(&cmt::parse(&raw)?, fps, tl_start).map(
        |(center, position, scale, rotation)| Camera {
            folder: uuid.to_string(),
            name: name.to_string(),
            center,
            position,
            scale,
            rotation,
        },
    ))
}

type Curves = ([Curve; 2], [Curve; 2], Curve, Curve);

/// TrackActionMixer の木から、カメラの曲線（中心・位置・拡大率・回転）を組み立てる
fn camera_from_mixer(doc: &cmt::Node, fps: f64, tl_start: f64) -> Option<Curves> {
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
        .unwrap_or_else(|| Curve::constant(params.get("ImageScale").copied().unwrap_or(100.0)));
    let rotation = take("ImageRotation", "")
        .unwrap_or_else(|| Curve::constant(params.get("ImageRotation").copied().unwrap_or(0.0)));
    Some((center, position, scale, rotation))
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
        let (center, position, scale, rotation) = camera_from_mixer(&sample(), 24.0, 0.0).unwrap();
        Camera {
            folder: String::new(),
            name: String::new(),
            center,
            position,
            scale,
            rotation,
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
        assert!(camera_from_mixer(&doc, 24.0, 0.0).is_none());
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
}
