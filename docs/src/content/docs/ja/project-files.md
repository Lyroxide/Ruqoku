---
title: プロジェクトフォルダ
description: フォルダ構成、project.toml・comments.toml、非 UTF-8 ファイル、.ruqoku の中身、同期・Git、設定保存場所。
---

プロジェクトはツリーと同じ構造の UTF-8 `.txt` ファイル群です。フォルダまたは `project.toml` から開き、コマンドライン引数で複数同時起動もできます（`ruqoku "第1巻" "第2巻/project.toml"`）。本文のルビ・傍点記法は「[日本語で書く](../writing/)」を参照してください。

## ファイルとフォルダの対応

- 子文書を持つ文書や本文を持つフォルダは、自身の本文をフォルダ内の `本文.txt` に格納します（最後の子を外すと単体 `.txt` に戻ります）。ごみ箱へ移すと `ごみ箱/` 配下へ移動します。
- ファイル名に日本語と空白を保持し、OS の禁止文字は `_` 置換、長名短縮、重複時は ` (2)` 等を付与します（ツリー表示名は変わりません）。リンク画像は `.link`、Web ページは `.url` になります。
- 設定で作品タイトルを変更しても外側のプロジェクトフォルダ名は変わらないため、必要ならプロジェクトを閉じて変更してください。

## project.toml と comments.toml

`project.toml` はプロジェクト設定、ラベル・ステータス・キーワード・カスタム項目、目標、コレクション、`created`（本の番号の基になるため変更不可）、`[[items]]`（`id`・`kind`・`title`・`path`・`parent`・`order`・`root_role`・`recognise_names`・`[items.names]`）を保持します。`id` は手で書き換えないでください。

メモ・伏線・リンク・挿絵配置は `.ruqoku/data/attachments/<id>/comments.toml` の `[[comments]]` に保存されます。

| キー | 内容 |
|---|---|
| `id` | リンク先から参照される固定 ID |
| `start_para`, `start_off`, `end_para`, `end_off` | 0 始まりの段落番号と UTF-8 バイト位置 |
| `quote`, `body`, `created` | 対象語句（外部編集後の再照合に使用）、本文／代替テキスト（リンクは `""`）、作成日時 |
| `kind` | `"revision"`／`"foreshadowing"`／`"link"`／`"illustration"` |
| `resolved` | 解決済・回収済のとき `true`（未完了は省略） |
| `target`, `target_note` | リンク先・挿絵画像の項目 ID（伏線へのリンクは対象メモ ID も保持） |

必須キー（`kind`・`quote`・`body`、リンク／挿絵は `target` も）の欠損や不正値は「コメント」タブで読み込みエラーになります。未知の追加キーは保持されます。

## 文字コードと非 UTF-8 ファイル

保存は全 OS 共通で UTF-8（BOM なし）・LF です（CRLF／CR／BOM も読込可）。Shift_JIS など有効な UTF-8 でない `.txt` は「**読み取り専用**」で開くため、表示を確認して「**読み取り専用 > UTF-8 で保存し直す**」で変換します（元ファイルは `.ruqoku/originals/` へ退避）。非 UTF-8 のあらすじ・メモは初回編集時に UTF-8 化されます。

## .ruqoku/ の中身

**`.ruqoku/data/` は必ず作品と一緒に保管・同期・コミットしてください。** レイアウト初期化のために `.ruqoku/` ごと消さないでください。

| パス | 内容 |
|---|---|
| `data/attachments/<id>/` | `synopsis.txt`、`notes.txt`（`<!-- memo -->` 区切り）、`comments.toml`、`snapshots/`（`.txt`＋`.toml`）、保存 Web ページ（`page.html`＋`assets/`） |
| `data/memo-images/` | メモ画像・コレクション表紙・エディタ背景画像 |
| `data/history/` | 月別の執筆履歴 |
| `data/layouts.json` | 名前付き[ペインレイアウト](../panes/) |
| `originals/` | UTF-8 変換・競合解決・復旧の退避ファイル（ZIP バックアップ除外。確認後削除可） |
| `workspace.json` | 前回ウィンドウ・ペイン・カーソル・展開状態・入出力設定・[推敲](../proofreading/)設定とリスト・メモ付箋配置 |
| `lock`, `journal/`, `recovery/` | 排他ロック・中断操作ジャーナル・クラッシュ退避 |
| `files.json`, `cache/` | 移動検知用情報とサムネイルキャッシュ |

## 同期・Git・手動編集

- **同期と Git：** プロジェクトを閉じた状態で、可視フォルダ・`project.toml`・`.ruqoku/data/` をまとめて同期します。macOS の濁点分離ファイル名（NFD）も自動照合します。自動生成 `.gitignore` はローカル状態だけ除外し `.ruqoku/data/` を残します。コピー時は更新日時を保つと更新日表示が崩れません。
- **手動編集：** ツリー内に置いた新規フォルダ・`.txt`（「原稿」外では対応画像・PDF も）は自動認識されます。無関係ファイルのみのフォルダとシンボリックリンクはスキップします。同期中に消えたファイルは `project.toml` に `missing = true` で残り、元の場所へ戻せばメモやスナップショットが復帰します。移動や改名はツリー上で行い、`.tmp`／`.next` 一時ファイルには触れないでください。

## アプリ設定と状態の保存先

アプリ単位のデータはパソコンごとに保存され、プロジェクトフォルダとは別に管理されます。

| データ | Linux | macOS | Windows |
|---|---|---|---|
| 設定（`settings.toml`, `keymap.toml`, `fonts/`, `focus/`, `project-templates/`） | `~/.config/ruqoku`（または `$XDG_CONFIG_HOME/ruqoku`） | `~/Library/Application Support/Ruqoku` | `%APPDATA%\Ruqoku` |
| 状態（`recent.json`、Linux/Windows の `logs/`） | `~/.local/state/ruqoku`（または `$XDG_STATE_HOME/ruqoku`） | `~/Library/Application Support/Ruqoku` | `%LOCALAPPDATA%\Ruqoku` |

環境変数 `RUQOKU_CONFIG_DIR`・`RUQOKU_STATE_DIR` で変更できます（macOS のログ出力先は `RUQOKU_STATE_DIR` に関係なく `~/Library/Logs/Ruqoku` 固定。「[トラブルシューティング](../troubleshooting/)」参照）。
