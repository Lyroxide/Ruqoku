<p align="center"><img src="docs/src/assets/logo.svg" width="80" alt="鏤刻の印"></p>

<h1 align="center">鏤刻 Ruqoku</h1>

<p align="center">日本語の物語を書くための静かな場所<br><a href="https://lyroxide.github.io/Ruqoku/ja/">ドキュメント</a> · <a href="README.md">English</a></p>

鏤刻（るこく）は、日本語で小説を書くためのデスクトップエディタです。縦書きと横書きで、禁則処理をした本文を組み、ルビや傍点も書いたその場で表示します。章と場面のツリー、カード、アウトライン、目標文字数、スナップショットで、長い原稿も見通しよく整理できます。

プロジェクトのツリーと同じ構成で、フォルダとUTF-8のテキストファイルが並びます。本文はカクヨムや小説家になろうと同じ記法で保存されるので、鏤刻がなくても読めます。原稿が外部に送られることはありません。

![縦書きのサンプル作品。左にプロジェクトのツリー、右に場面のあらすじとメモ](docs/src/assets/screenshot.png)

## できること

- **日本語の組版**　縦書きと横書き、ルビ（`｜漢字《かんじ》`）、傍点（`《《傍点》》`）、禁則処理、日本語入力。本文は300%まで拡大できます。
- **構成**　どんな長さの文書もツリーにまとめ、ドラッグで並べ替えられます。章を一続きの本文として読む、カード（グリッド・レーン・自由配置）で構想する、アウトラインで見渡す、の三通りの見方があります。画面は最大4分割。
- **構想**　場面ごとのあらすじとメモ、ラベル、ステータス、キーワード、独自の項目。場面を動かさずに集めるコレクション。
- **推敲**　いまの原稿と比較できるスナップショット、検索と置換、ひらがなとカタカナの違いを無視したり読みで探したりできるプロジェクト検索。
- **進捗**　原稿全体・文書・執筆セッションごとの目標文字数、締め切り、統計、毎日の執筆履歴、集中モード。原稿の進捗を Discord で共有することもできます。
- **資料**　テキストのメモ、画像、PDF、オフラインで読めるように保存したWebページ。原稿の隣で資料を開き、文字を検索・コピーできます。
- **投稿**　カクヨム・小説家になろう・pixiv小説など9サイトの記法やプレーンテキストでのコピーと書き出し。
- **プライバシーとオフライン**　アカウント登録、利用状況の送信、自動更新はありません。Webページの保存、アップデートの確認、進捗の共有は任意です。
- 英語と日本語の画面表示。日本語フォント8書体を同梱。パソコンに入っているフォントや手持ちのフォントも使えます。

## インストール

[リリースページ](https://github.com/Lyroxide/Ruqoku/releases)から、お使いのシステム用のファイルをダウンロードします。

**0.1.0 から更新する方へ**　すべての端末でプロジェクトを閉じ、先にフォルダ全体のコピーを取ってください。0.1.1 で初めて開くと、変更するファイルをバックアップしてから、[同じフォルダ内でプロジェクトを変換します](https://lyroxide.github.io/Ruqoku/ja/project-files/)。変換後のプロジェクトは 0.1.0 では開けません。

| システム | ファイル |
|---|---|
| Windows 10・11（x64） | `ruqoku-<バージョン>-windows-x86_64-setup.exe` は、ログイン中のユーザーだけにインストールするもので、管理者権限は要りません。`.zip` は展開した場所でそのまま使えます。 |
| macOS 11以降（Appleシリコン・Intel） | `ruqoku-<バージョン>-macos-universal.dmg`。鏤刻を「アプリケーション」にドラッグします。 |
| Linux（x86-64） | `ruqoku-<バージョン>-linux-x86_64.AppImage` に実行権限を付けて起動します。`.tar.gz` の中の `install.sh` は `~/.local` にインストールします。Arch Linux では AUR の [`ruqoku`](https://aur.archlinux.org/packages/ruqoku) か [`ruqoku-bin`](https://aur.archlinux.org/packages/ruqoku-bin) を使えます。 |

**署名のないビルドを初めて開くとき**　リリースには、まだ有償のコード署名が付いていないことがあります。
- Windows で「WindowsによってPCが保護されました」と表示されたら、「詳細情報」を選び、「実行」を押します。
- macOS で悪質なソフトウェアかどうかを確認できないと表示されたら、「完了」を押してから「システム設定 ▸ プライバシーとセキュリティ」を開き、鏤刻の「このまま開く」を押します。

**Linux では** Wayland か X11 のセッション、動作する Vulkan ドライバ、`libxkbcommon-x11`（ほとんどのデスクトップに入っています）が必要です。AppImage は FUSE を使います。FUSE がない場合は `--appimage-extract-and-run` を付けて起動してください。

各リリースの `SHA256SUMS.txt` に SHA-256 チェックサムがあります。

## はじめかた

最初の画面で「**サンプルを試す**」を選ぶと、短編『鷺坂の白地図』のコピーができます。ルビや傍点、あらすじ、メモが入っているので、自由に試せます。**F1** を押すと、いつでも使い方ガイドが開きます。ガイドは[日本語](https://lyroxide.github.io/Ruqoku/ja/getting-started/)と[英語](https://lyroxide.github.io/Ruqoku/getting-started/)でWebでも読めます。

変更はプロジェクトフォルダに自動で保存されます。ZIPの自動バックアップは、プロジェクトを開いて「**設定 > 一般 > このプロジェクトのバックアップ**」で設定します。移動の際は、プロジェクトを閉じてフォルダごとコピーしてください。

不具合は[Issue](https://github.com/Lyroxide/Ruqoku/issues)でお知らせください。鏤刻のバージョン、OS、日本語入力システムを書き添え、ご自身の原稿は短い架空の例文に置き換えてください。

## ソースからのビルド

Rust 1.100 以降と Python 3、Linux では xcb、xkbcommon、Wayland、fontconfig の開発用ファイルが必要です（Debian・Ubuntu では `libxcb1-dev libxcb-xkb-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libfontconfig-dev`）。

```sh
scripts/fetch-fonts.sh          # 同梱フォントをチェックサム付きで取得
cargo build --release --locked  # target/release/ruqoku
```

最初のビルドでは GPUI フレームワークもコンパイルするため、時間がかかります。リリース用のパッケージは `scripts/package-linux.sh`、`scripts/package-macos.sh`、`scripts/package-windows.sh` で作ります。バージョンタグを push すると CI がこれらを実行します（`.github/workflows/release.yml`）。詳しくは [CONTRIBUTING.md](CONTRIBUTING.md) をご覧ください。

## ライセンス

鏤刻はフリーソフトウェアです。[GNU一般公衆利用許諾書 第3版](LICENSE)、またはそれ以降の版（選択は自由）の条件のもとで、再配布や改変ができます。

同梱フォントのライセンスは SIL Open Font License 1.1 で、各フォントのライセンス文は `assets/fonts` の各フォルダにあります。鏤刻が利用している Rust クレートのライセンスは、各パッケージの `THIRD-PARTY-NOTICES.txt` にまとめてあります（`scripts/licenses.py` で生成）。
