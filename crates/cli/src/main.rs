//! clip2xdts — CLIP STUDIO PAINT (.clip) からタイムシートを一括書き出し
//!
//!   clip2xdts *.clip               各 .clip の隣に .xdts を作成
//!   clip2xdts -o out/ カット/       フォルダ内の .clip をまとめて変換
//!   clip2xdts -f tdts ...          東映 DTS 形式 (.tdts) で書き出す
//!   clip2xdts --current-timeline ... 選択中のタイムラインだけを書き出す（既定は全部）
//!   clip2xdts -f tdts --tdts-one-file ... 兼用カットを 1 つの .tdts にまとめる
//!   clip2xdts --paper ...          紙のタイムシート（PNG）も書き出す
//!   clip2xdts --labels ...         中割ラベルから原画・中割参考・中割指示を付ける（p1）

use clip2xdts_core::{clip, collect_clips, run_batch, sheet::Sheet, Format, Job};
use std::path::{Path, PathBuf};

const USAGE: &str = "\
使い方: clip2xdts [オプション] <.clip ファイル または フォルダ>...

オプション:
  -o, --out <フォルダ>   出力先（省略時は .clip と同じ場所）
  -f, --format <形式>    xdts / tdts / both（省略時は xdts）
      --current-timeline 選択中のタイムラインだけを書き出す（省略時は全タイムライン。
                        兼用カットはタイムラインごとなので、兼用の数だけファイルが出る）
      --tdts-one-file   兼用カット（タイムラインが複数）を 1 つの .tdts にまとめる
                        （東映 DTS が兼用カットを保存する形。.xdts はカットごとのまま）
      --paper           紙のタイムシート（A4 の PNG、6 秒を超えると _1, _2 …）も書き出す
      --labels          中割ラベル（○ ●）から原画・中割参考・中割指示を付ける（.xdts は p1 拡張になる）
  -j, --jobs <数>        同時に処理するファイル数（省略時は CPU コア数）
  -h, --help            このヘルプを表示
  -V, --version         バージョンを表示";

fn main() {
    let mut args = std::env::args().skip(1);
    let mut inputs = Vec::new();
    let mut out_dir: Option<PathBuf> = None;
    let mut options = clip::Options::default();
    let mut format = Format::Xdts;
    let mut jobs = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    let mut paper = false;
    let mut tdts_one_file = false;
    while let Some(a) = args.next() {
        match a.as_str() {
            "-h" | "--help" => {
                println!("{}", USAGE);
                return;
            }
            "-V" | "--version" => {
                println!("clip2xdts {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            "-o" | "--out" => out_dir = args.next().map(PathBuf::from),
            "-f" | "--format" => {
                let v = args.next().unwrap_or_default();
                match Format::parse(&v) {
                    Some(f) => format = f,
                    None => {
                        eprintln!("形式は xdts / tdts / both のどれかです: {}", v);
                        std::process::exit(2);
                    }
                }
            }
            "-j" | "--jobs" => {
                jobs = args.next().and_then(|v| v.parse().ok()).unwrap_or(jobs).max(1)
            }
            "--current-timeline" => options.current_timeline_only = true,
            // 以前の版のオプション。今は全タイムラインが既定なので何もしない
            "--all-timelines" => {}
            "--tdts-one-file" => tdts_one_file = true,
            "--paper" => paper = true,
            "--labels" => options.labels = true,
            s if s.starts_with('-') && s.len() > 1 => {
                eprintln!("不明なオプション: {}\n\n{}", s, USAGE);
                std::process::exit(2);
            }
            _ => inputs.push(PathBuf::from(a)),
        }
    }
    if inputs.is_empty() {
        eprintln!("{}", USAGE);
        std::process::exit(2);
    }
    if let Some(d) = &out_dir {
        if let Err(e) = std::fs::create_dir_all(d) {
            eprintln!("出力フォルダを作れません: {}", e);
            std::process::exit(1);
        }
    }
    let mut files = Vec::new();
    for i in &inputs {
        collect_clips(i, &mut files);
    }
    let draw = |sheet: &Sheet, base: &Path| {
        clip2xdts_paper::write_pages(sheet, &clip2xdts_paper::Header::for_sheet(sheet), base)
    };
    let job = Job {
        out_dir: out_dir.as_deref(),
        format,
        options,
        jobs,
        extra: if paper { Some(&draw) } else { None },
        tdts_one_file,
    };
    let results = run_batch(&files, &job, || {});

    let (mut ok, mut ng) = (0, 0);
    for (f, r) in files.iter().zip(results) {
        match r {
            Ok(dsts) => {
                for dst in &dsts {
                    println!("OK  {} -> {}", f.display(), dst.display());
                }
                ok += 1;
            }
            Err(e) => {
                eprintln!("NG  {}: {}", f.display(), e);
                ng += 1;
            }
        }
    }
    println!("完了: 成功 {} / 失敗 {}", ok, ng);
    if ng > 0 {
        std::process::exit(1);
    }
}
