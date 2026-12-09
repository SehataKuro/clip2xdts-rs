# clip2xdts

CLIP STUDIO PAINT の `.clip` から、タイムシート `.xdts` / `.tdts` をまとめて書き出します。
クリスタ本体は不要で、PRO 版のファイルでも変換できます。CLI と GUI の両方があります。

## ビルド

    cargo build --release

できるもの:

- `target/release/clip2xdts`（CLI）
- `target/release/clip2xdts-gui`（GUI）

GUI だけ要らない場合は `cargo build --release -p clip2xdts` で CLI だけ作れます。

Windows 向けの exe は GitHub Actions の `Release` でも作れます。手で走らせると
`clip2xdts-windows-x64.zip`（CLI・GUI・README）が成果物として置かれ、`v` から
始まるタグを push すると、そのタグの Release に同じ zip が貼られます。どちらも
テストを通してからビルドします。

push と pull request のたびに、GitHub Actions の `CI`（`.github/workflows/ci.yml`）が
Linux と Windows で `cargo test --workspace` を、`cargo clippy` を警告ゼロで走らせます。
edition 2024 なので、ビルドには Rust 1.85 以降が要ります。

## GUI

    clip2xdts-gui

`.clip` ファイルかフォルダを窓に落として、形式を選んで「変換」を押すだけです。
フォルダはサブフォルダまで辿ります。出力先は既定で `.clip` と同じ場所、
ボタンから別のフォルダも選べます。選べる項目は、形式（`.xdts`・`.tdts`・両方）、出力先、
「選択中のタイムラインだけ」「TDTS を 1 ファイルに」「紙のタイムシート」「中割ラベル」の 4 つの
チェックで、それぞれの意味は下の CLI の同じオプションと同じです。日本語の表示には OS に入っているフォント
（Windows なら游ゴシック→メイリオ→MS ゴシックの順）を使います。

## CLI

    clip2xdts カット/*.clip            # 各 .clip の隣に .xdts を作る
    clip2xdts -o xdts/ カット/          # フォルダ内（サブフォルダ含む）の .clip を一括変換
    clip2xdts -f tdts カット/*.clip     # 東映 DTS 形式 (.tdts) で書き出す
    clip2xdts -f both カット/*.clip     # 両方の形式を書き出す
    clip2xdts --current-timeline a.clip  # 選択中のタイムラインだけを書き出す（既定は全部）
    clip2xdts -f tdts --tdts-one-file a.clip  # 兼用カットを 1 つの .tdts にまとめる
    clip2xdts --paper a.clip           # 紙のタイムシート（PNG）も書き出す
    clip2xdts --labels a.clip          # 中割ラベルから原画・中割参考・中割指示を付ける（p1）
    clip2xdts -j 4 ...                 # 同時に処理するファイル数を指定（既定は CPU コア数）

すべてのオプションは `clip2xdts -h`、版は `clip2xdts -V` で表示します。`--tdts-one-file` は
`.tdts` を書くとき（`-f tdts` か `-f both`）だけ効きます。

## 出力形式

| 形式 | 中身 |
|---|---|
| `.xdts` | 汎用デジタルタイムシート version 5。CLIP STUDIO PAINT EX 5.1.5 の書き出しと同じ形（字下げなし・コロンの後に空白なし・末尾に改行なし） |
| `.tdts` | 東映アニメーション デジタルタイムシート version 10（字下げ 4 スペース・末尾に改行） |

どちらの形も共有クレート [xdts](https://crates.io/crates/xdts) が書き、そちらで CLIP STUDIO PAINT と
東映 DTS の実物とバイト単位で突き合わせています。ライブラリからは、書き出した `.xdts` / `.tdts` を
`clip2xdts_core::sheet::from_str` で読み返せます（兼用カットを 1 つにまとめた `.tdts` は
`xdts::cuts_from_str` で）。CLI と GUI に読み込みの機能はありません。

`--paper`（GUI では「紙のタイムシート」）を付けると、タイムシートの隣に紙のタイムシートの形の
PNG（A4・150dpi）も書き出します。セルの列が 5 本までは 1 枚 6 秒の A〜E、6 本以上は 1 枚 3 秒の
A〜J で、複数枚になると `a_1.png`・`a_2.png` … と分かれます。兼用カットがあるときは
タイムラインの連番の後に付きます（`a_sheet1.png`、複数枚なら `a_sheet1_1.png` …）。原画欄（ACTION）にはセルの切り替えを
丸囲みで、p1 の印があれば中割参考を三角囲みで、中割指示（`SYMBOL_TICK_1` / `_2`）を ・ と小さい ○ で
描きます。文字は OS の日本語フォントで描きます。

`--labels`（GUI では「中割ラベル」）を付けると、クリスタのトラックに付けた ○ ● のラベルから
xdts の p1 拡張の印を付けます。ラベルの無いセルの切り替えは原画（`OPTION_KEYFRAME`）、ラベルの
あるセルの切り替えは中割参考（`OPTION_REFERENCEFRAME`）、セルが切り替わらないコマのラベルは
中割指示（○ は `SYMBOL_TICK_1`、● は `SYMBOL_TICK_2`）になります。`.xdts` は `subversion: "p1"`
付きになるので、p1 を知らない読み手に渡すときは付けないでください。`--paper` と一緒に使うと、
紙のタイムシートの原画欄にもこれらが出ます。ライブラリからは `clip::Options { labels: true, .. }`、
ラベルの載せ方そのものは `clip2xdts_core::labels` にあります。

`.tdts` は `.xdts` と同系統の JSON（1 行目にマジック行）ですが、`.xdts` と違って字下げは 4 スペースで、全体を
`timeSheets[]` で包み、セルに `fontColorId` が付き、文字色表・作業伝票の枠を持ちます。
`.clip` には作業伝票・作業者名・話数の情報が無いので、そこは東映 DTS の既定値（空）で埋めます。
改行はどちらの形式も LF です。以前は `.tdts` を version 7・CRLF で書いていましたが、
これは仕様書からの推測でした。東映 DTS が実際に保存したシートが見つかり、version 10・LF・
字下げ 4 スペースだと分かったので、共有クレート側で直っています。

## 出力の仕様（CLIP STUDIO PAINT EX の標準書き出しに合わせています）

- 親フォルダも含めて表示中のアニメーションフォルダだけを、レイヤーパレットの順に並べる
- 対象は全タイムライン。クリスタでは兼用カットはタイムラインごとに分かれるので、兼用の数だけ
  タイムシートが出る。カット番号・シーン番号は各タイムラインのもの。
  選択中の 1 本だけにするには `--current-timeline`（GUI では「選択中のタイムラインだけ」）。
  以前の版の `--all-timelines` は今の既定なので、付けても何もしない
- タイムライン 1 本につき 1 ファイル。複数のときは `a_sheet1.xdts` `a_sheet2.xdts` … と連番を付け、
  1 本だけのときは `a.xdts` のまま
- ただし `--tdts-one-file`（GUI では「TDTS を 1 ファイルに」）を付けると、`.tdts` だけは兼用カットを
  1 つの `a.tdts` にまとめる。東映 DTS が兼用カットを保存する形で、カットごとに `timeSheets[]` の要素が
  1 つ、カット番号もカットごと。`.xdts` は形式が 1 ファイル 1 カットなので、カットごとのまま
- 最後のセルのあと、クリップの終端に空セル（SYMBOL_NULL_CELL）を置く

## 未対応

- 逆シートの記号、カメラフォルダ、サウンド欄（S0〜S9）。中割の記号は `--labels` で、中割ラベルから付けるときだけ
- `.tdts` の台詞欄（fieldId 3）・カメラ欄（fieldId 5）は空のまま出力する
- TDTS は公式仕様が非公開。共有クレートが東映 DTS の保存したシートに合わせて書く
- 途中に入る空セルの判定は推測による実装（未検証）
- `.clip` に無い項目（作業伝票・作業者名・話数・文字色）は東映 DTS の既定値で埋める
- FPS は書き出さない。`.xdts` にも `.tdts` にも FPS の欄が無く、どちらも 24fps として読まれる。
  コマの位置はタイムラインの FPS で数えるので、24fps でないタイムラインはそのコマ数のまま 24fps として読まれる

## 実ファイルでの確認

`.xdts` と `.tdts` の形（キーの順・字下げ・改行）は、共有クレート xdts が CLIP STUDIO PAINT EX 5.1.5 の
書き出しと東映 DTS の保存したシートを相手に、バイト単位で確かめています。本ツール自身の確認は、
xdts 0.1 を使っていたとき（2026-11）のもので、今の出力ではまだ確かめ直していません。

- 1 カット（タイムライン 1 本、セル欄 2 列）で、本ツールの `.xdts` が 5,393 バイトの `.xdts` と
  バイト単位で一致した。ただし、相手のファイルは後になって、CLIP STUDIO PAINT の書き出しではなく
  `.clip` から XDTS を組み立てるツールの出力だったと分かっている（xdts の issue #8）。
  今の `.xdts` は書き出しの形が CSP EX 5.1.5 に合わせて変わったので、このファイルとはもう一致しない
- `.tdts` は、同じカットを東映 DTS が保存したファイル（18,588 バイト）と、`cut` と `scene` の 2 か所以外
  すべて一致した。この 2 つは `.clip` から取った値（どちらも "1"）が入り、相手は空だった。
  頭 24 コマ・尻 48 コマのダミーコマも実機の値に合わせている。出力した `.tdts` は東映 DTS 実機で開けた

`.clip` と、それを CSP で書き出した `.xdts`・東映 DTS で保存した `.tdts` の組で、今の出力を確かめ直す
必要があります。

## 構成

4 つの crate のワークスペースです。変換の中身は `core` だけにあり、CLI と GUI は
その薄い皮です。XDTS / TDTS 自体の読み書きは共有クレート
[xdts](https://crates.io/crates/xdts)（[SehataKuro/xdts](https://github.com/SehataKuro/xdts)）
にあり、`core` の依存はこれ 1 つだけ
（xdts 側は依存ゼロなので、依存ツリーはこれで終わり）。GUI の依存（egui / rfd）は
`gui` の中だけに閉じています。

| crate | 内容 |
|---|---|
| `crates/core` | .clip の読み取りと XDTS / TDTS の組み立て。依存は `xdts` のみ |
| `crates/cli`  | `clip2xdts` コマンド |
| `crates/gui`  | `clip2xdts-gui`（egui / rfd） |
| `crates/paper` | タイムシート（`xdts::Sheet`）を紙のタイムシートの形の画像にする（image / ab_glyph）。CLI・GUI の `--paper` が使う。`core` は依存しない |

`crates/core` の中身:

| ファイル | 内容 |
|---|---|
| `clip.rs`    | .clip のチャンク読み取り、タイムラインから XDTS への変換 |
| `sqlite.rs`  | 読み取り専用の最小 SQLite リーダー |
| `inflate.rs` | zlib 展開 |
| `cmt.rs`     | TrackActionMixer（`cmt 0110 binc` 形式）のパーサー |
| `labels.rs`  | 中割ラベル（○ ●）から p1 の印（原画・中割参考・中割指示）を付ける |
| `sheet.rs`   | 共有クレート `xdts` への薄い皮（書き出し・読み込み）と形式のテスト |
| `job.rs`     | 入力の収集と、ファイル単位の並列変換（CLI と GUI が共用） |

## ライセンス

Apache License 2.0（[LICENSE](LICENSE)）。
