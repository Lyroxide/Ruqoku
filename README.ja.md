<p align="center"><img src="docs/src/assets/logo.svg" width="80" alt="鏤刻の印"></p>

<h1 align="center">鏤刻 Ruqoku</h1>

<p align="center">日本語の物語を書くためのデスクトップエディタ<br><a href="https://lyroxide.github.io/Ruqoku/ja/">使い方ガイド</a> · <a href="README.md">English</a></p>

<p align="center">
  <a href="https://github.com/Lyroxide/Ruqoku/releases/latest"><img src="https://img.shields.io/github/v/release/Lyroxide/Ruqoku?style=flat-square&amp;labelColor=343434&amp;color=c8372d" alt="最新リリース"></a>
  <a href="#インストール"><img src="https://img.shields.io/badge/OS-Windows%20%C2%B7%20macOS%20%C2%B7%20Linux-546579?style=flat-square&amp;labelColor=343434" alt="Windows・macOS・Linux へのインストール"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/licence-GPL--3.0--or--later-586e63?style=flat-square&amp;labelColor=343434" alt="ライセンス：GPL-3.0-or-later"></a>
  <a href="https://github.com/Lyroxide/Ruqoku/releases"><img src="https://img.shields.io/github/downloads/Lyroxide/Ruqoku/total?style=flat-square&amp;labelColor=343434&amp;color=63616a" alt="全リリースの累計ダウンロード数"></a>
</p>

縦書き・横書きと禁則処理に対応し、ルビ（`｜漢字《かんじ》`）や傍点（`《《傍点》》`）を書きながら表示する日本語小説向けエディタです。プロジェクトはカクヨム・小説家になろう互換の UTF-8 テキストファイルとフォルダで構成されるため、鏤刻がなくてもそのまま読めます。アカウント登録、利用状況の送信、自動更新はありません。

<table>
  <tr>
    <td colspan="2"><img src="docs/src/assets/screenshot.png" alt="エディタ：ルビと頭注のある縦書きの本文、右のツリーと背、下端の原稿帯"></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/src/assets/screenshot-start.png" alt="スタート画面：青海波のカバーに鏤刻の印、帯には書きかけの物語"></td>
    <td width="50%"><img src="docs/src/assets/screenshot-cards.png" alt="自由配置のカード（暗いテーマ）：場面と手描きの地図をラベル付きの矢印でつないだところ"></td>
  </tr>
</table>

## 主な機能

- **日本語組版：** 縦書き・横書き、ルビ、傍点、縦中横、禁則処理、IME 変換、最大 300% 拡大。日本語フォント 8 書体を同梱し、システムフォントや手持ちフォントも利用可能。
- **構成と画面：** ドラッグで並べ替えるツリー、連続表示、カード（グリッド・レーン・自由配置＋矢印）、アウトライン、最大 4 ペイン（別ウィンドウ分離可）、レイアウト保存、集中モード。
- **構想と資料：** あらすじ、ページ上に置けるメモ付箋、ラベル・ステータス・キーワード・カスタム項目、条件コレクション、人物・地名の自動認識、画像・PDF・Web ページのオフライン保存。
- **推敲：** スナップショットと比較（インライン／並列）、正規表現や仮名無視に対応したプロジェクト検索・置換、ローカル推敲（表記ゆれ、繰り返し、文末連続、地の文／会話文の漢字率）。
- **進捗管理：** 原稿・文書・セッションごとの目標文字数、締切、統計、執筆履歴（CSV 出力可）、任意の Discord Rich Presence 連携。
- **取り込みと書き出し：** テキスト取り込み（カクヨム／なろう記法・自動分割）、縦書き印刷プレビュー、PDF・EPUB 3・DOCX・テキスト書き出し、9 つの小説投稿サイト向けコピー。

## インストール

[リリースページ](https://github.com/Lyroxide/Ruqoku/releases)からダウンロードします（チェックサムは `SHA256SUMS.txt`）。

| OS | パッケージ |
|---|---|
| Windows 10・11（x64） | `ruqoku-<バージョン>-windows-x86_64-setup.exe`（管理者権限不要）または `.zip` |
| macOS 11 以降（Universal） | `ruqoku-<バージョン>-macos-universal.dmg`（アプリケーションへドラッグ） |
| Linux（x86-64） | `ruqoku-<バージョン>-linux-x86_64.AppImage` または `.tar.gz`（`install.sh` で `~/.local` へ導入） |

署名のないビルドを初めて開くとき：
- **Windows：**「詳細情報」→「実行」。
- **macOS：**「完了」のあと、「システム設定 > プライバシーとセキュリティ」で「このまま開く」。

**Linux の動作要件：** Wayland または X11、動作する Vulkan ドライバ、`libxkbcommon-x11`、ファイル選択対応の `xdg-desktop-portal`（例：`xdg-desktop-portal-gtk`）。FUSE がない環境では AppImage に `--appimage-extract-and-run` を付けて起動します。

起動後は **F1** でオフラインガイドが開きます。スタート画面の「**サンプルを試す**」で短編『鷺坂の白地図』のコピーを作成し、動作を試せます。

## ソースからのビルド

Rust 1.100 以降と Python 3、Linux では xcb・xkbcommon・Wayland・fontconfig の開発パッケージが必要です（Debian・Ubuntu：`libxcb1-dev libxcb-xkb-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libfontconfig-dev`）。

```sh
scripts/fetch-fonts.sh          # 同梱フォントを取得（チェックサム検証付き）
cargo build --release --locked  # target/release/ruqoku
```

クレート構成、テスト、パッケージ作成は [CONTRIBUTING.md](CONTRIBUTING.md) を参照してください。

## ライセンス

GPL-3.0-or-later（[LICENSE](LICENSE)）。同梱フォントは SIL OFL 1.1（`assets/fonts/`）。利用クレートのライセンス一覧は `scripts/licenses.py` が各パッケージの `THIRD-PARTY-NOTICES.txt` に生成します。
