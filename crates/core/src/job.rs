//! 入力の収集と、ファイル単位の変換・並列実行。CLI と GUI が共用する。

use crate::{clip, sheet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// 書き出す形式
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    Xdts,
    Tdts,
    Both,
}

impl Format {
    /// 書き出す拡張子を順に返す
    pub fn exts(self) -> &'static [&'static str] {
        match self {
            Format::Xdts => &["xdts"],
            Format::Tdts => &["tdts"],
            Format::Both => &["xdts", "tdts"],
        }
    }

    /// `-f` に渡せる名前から読む
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "xdts" => Some(Format::Xdts),
            "tdts" => Some(Format::Tdts),
            "both" => Some(Format::Both),
            _ => None,
        }
    }
}

/// シート 1 枚ごとに呼ぶ追加の書き出し（紙のタイムシートなど）。
/// 引数はシートと、拡張子なしの書き出し先（`out/a` や `out/a_sheet2`）。
/// 書き出したファイルを返す
pub type Extra = dyn Fn(&sheet::Sheet, &Path) -> Result<Vec<PathBuf>, String> + Sync;

/// 一括変換の指定
pub struct Job<'a> {
    pub out_dir: Option<&'a Path>,
    pub format: Format,
    pub options: clip::Options,
    pub jobs: usize,
    /// タイムシートの横に書き出すもの（無ければ None）
    pub extra: Option<&'a Extra>,
    /// 兼用カット（タイムラインが複数）を 1 つの .tdts にまとめる。東映 DTS が
    /// 兼用カットを保存する形。.xdts はカットごとのまま
    pub tdts_one_file: bool,
}

/// ファイルなら自身、フォルダならサブフォルダまで辿って .clip を集める
pub fn collect_clips(p: &Path, out: &mut Vec<PathBuf>) {
    if p.is_dir() {
        let Ok(rd) = std::fs::read_dir(p) else { return };
        let mut ents: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
        ents.sort();
        for e in ents {
            if e.is_dir() {
                collect_clips(&e, out);
            } else if e
                .extension()
                .map(|x| x.eq_ignore_ascii_case("clip"))
                .unwrap_or(false)
            {
                out.push(e);
            }
        }
    } else {
        out.push(p.to_path_buf());
    }
}

/// 1 ファイルを変換し、書き出した先を返す
pub fn convert_one(src: &Path, job: &Job) -> Result<Vec<PathBuf>, String> {
    let data = std::fs::read(src).map_err(|e| format!("読み込めません: {}", e))?;
    let sheets = clip::convert(&data, &job.options)?;
    let stem = src
        .file_stem()
        .map(|s| s.to_os_string())
        .unwrap_or_else(|| "out".into());
    let dir = match job.out_dir {
        Some(d) => d.to_path_buf(),
        None => src
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from(".")),
    };
    write_sheets(&sheets, &stem, &dir, job)
}

/// シート（タイムライン 1 本につき 1 枚）を `dir` に書き出し、書き出した先を返す。
/// 1 枚につき 1 ファイルで、[`Job::tdts_one_file`] なら .tdts だけは全部を
/// 1 ファイルにまとめる
fn write_sheets(
    sheets: &[sheet::Sheet],
    stem: &std::ffi::OsStr,
    dir: &Path,
    job: &Job,
) -> Result<Vec<PathBuf>, String> {
    let write = |dst: &Path, body: String| {
        std::fs::write(dst, body).map_err(|e| format!("書き込めません: {}", e))
    };
    let one_tdts = job.tdts_one_file && sheets.len() > 1;
    let mut dsts = Vec::new();
    for (i, sheet) in sheets.iter().enumerate() {
        for ext in job.format.exts() {
            let body = match *ext {
                "tdts" if one_tdts => continue,
                "tdts" => sheet::to_tdts(sheet),
                _ => sheet::to_xdts(sheet),
            };
            let dst = dir.join(sheet_name(stem, i, sheets.len(), ext));
            write(&dst, body)?;
            dsts.push(dst);
        }
        if let Some(extra) = job.extra {
            dsts.extend(extra(sheet, &dir.join(sheet_base(stem, i, sheets.len())))?);
        }
    }
    if one_tdts && job.format.exts().contains(&"tdts") {
        let dst = dir.join(sheet_name(stem, 0, 1, "tdts"));
        write(&dst, sheet::to_tdts_cuts(sheets))?;
        dsts.push(dst);
    }
    Ok(dsts)
}

/// 書き出すファイル名。シートが 1 枚なら `a.xdts`、
/// 複数なら `a_sheet1.xdts` `a_sheet2.xdts` … と連番を付ける
fn sheet_name(stem: &std::ffi::OsStr, i: usize, total: usize, ext: &str) -> std::ffi::OsString {
    let mut name = sheet_base(stem, i, total);
    name.push(".");
    name.push(ext);
    name
}

/// [`sheet_name`] の拡張子の前まで
fn sheet_base(stem: &std::ffi::OsStr, i: usize, total: usize) -> std::ffi::OsString {
    let mut name = stem.to_os_string();
    if total > 1 {
        name.push(format!("_sheet{}", i + 1));
    }
    name
}

/// 1 ファイルの変換の結果: 書き出した先か、失敗の理由
type Converted = Result<Vec<PathBuf>, String>;

/// ファイル単位で並列に変換する。結果は入力と同じ順で返る。
/// `done` は 1 ファイル終わるたびに呼ばれる（進捗表示用。呼ばれる順は不定）
pub fn run_batch(
    files: &[PathBuf],
    job: &Job,
    done: impl Fn() + Sync,
) -> Vec<Result<Vec<PathBuf>, String>> {
    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<Option<Converted>>> =
        Mutex::new((0..files.len()).map(|_| None).collect());
    std::thread::scope(|s| {
        for _ in 0..job.jobs.max(1).min(files.len().max(1)) {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    if i >= files.len() {
                        break;
                    }
                    let r = convert_one(&files[i], job);
                    results.lock().unwrap()[i] = Some(r);
                    done();
                }
            });
        }
    });
    results
        .into_inner()
        .unwrap()
        .into_iter()
        .map(|r| r.unwrap_or_else(|| Err("処理されませんでした".into())))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{sheet_name, write_sheets};
    use crate::sheet::{Sheet, TimeTable};
    use crate::{Format, Job, clip};
    use std::ffi::OsStr;

    /// 兼用カット 2 つ（カット 12・13）
    fn two_cuts() -> Vec<Sheet> {
        ["12", "13"]
            .iter()
            .map(|cut| Sheet {
                cut: cut.to_string(),
                tables: vec![TimeTable { duration: 24, ..TimeTable::default() }],
                ..Sheet::default()
            })
            .collect()
    }

    /// 書き出したファイルの名前（並び順）と、書き出しに使ったフォルダ
    fn written(sheets: &[Sheet], format: Format, tdts_one_file: bool) -> (Vec<String>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "clip2xdts-test-{}-{:?}-{}",
            std::process::id(),
            format,
            tdts_one_file
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let job = Job {
            out_dir: Some(&dir),
            format,
            options: clip::Options::default(),
            jobs: 1,
            extra: None,
            tdts_one_file,
        };
        let dsts = write_sheets(sheets, OsStr::new("a"), &dir, &job).unwrap();
        let names = dsts
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        (names, dir)
    }

    /// 既定では兼用カットごとに 1 ファイル。まとめると .tdts だけ 1 つになり、
    /// その中にカットごとのカット番号が残る。.xdts はカットごとのまま
    #[test]
    fn shared_cuts_are_one_file_each_or_one_tdts() {
        let (names, dir) = written(&two_cuts(), Format::Both, false);
        assert_eq!(names, ["a_sheet1.xdts", "a_sheet1.tdts", "a_sheet2.xdts", "a_sheet2.tdts"]);
        let _ = std::fs::remove_dir_all(dir);

        let (names, dir) = written(&two_cuts(), Format::Both, true);
        assert_eq!(names, ["a_sheet1.xdts", "a_sheet2.xdts", "a.tdts"]);
        let text = std::fs::read_to_string(dir.join("a.tdts")).unwrap();
        let cuts = xdts::cuts_from_str(&text).unwrap();
        let numbers: Vec<&str> = cuts.iter().map(|c| c.cut.as_str()).collect();
        assert_eq!(numbers, ["12", "13"]);
        let _ = std::fs::remove_dir_all(dir);

        // カットが 1 つなら、まとめても今までと同じ a.tdts
        let (names, dir) = written(&two_cuts()[..1], Format::Tdts, true);
        assert_eq!(names, ["a.tdts"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn single_sheet_keeps_the_plain_name() {
        assert_eq!(
            sheet_name(OsStr::new("a"), 0, 1, "xdts"),
            OsStr::new("a.xdts")
        );
        assert_eq!(
            sheet_name(OsStr::new("カット001"), 0, 1, "tdts"),
            OsStr::new("カット001.tdts")
        );
    }

    #[test]
    fn several_sheets_get_a_number() {
        assert_eq!(
            sheet_name(OsStr::new("a"), 0, 3, "xdts"),
            OsStr::new("a_sheet1.xdts")
        );
        assert_eq!(
            sheet_name(OsStr::new("a"), 1, 3, "xdts"),
            OsStr::new("a_sheet2.xdts")
        );
        assert_eq!(
            sheet_name(OsStr::new("a"), 2, 3, "tdts"),
            OsStr::new("a_sheet3.tdts")
        );
    }

    #[test]
    fn a_dot_in_the_name_is_left_alone() {
        assert_eq!(
            sheet_name(OsStr::new("c.01"), 1, 2, "xdts"),
            OsStr::new("c.01_sheet2.xdts")
        );
    }
}
