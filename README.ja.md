<p align="center"><img src="docs/src/assets/logo.svg" width="80" alt="鏤刻の印"></p>

<h1 align="center">鏤刻 Ruqoku</h1>

<p align="center">日本語の物語を書くための静かな場所<br><a href="https://lyroxide.github.io/Ruqoku/ja/">ドキュメント</a> · <a href="README.md">English</a></p>

鏤刻（るこく）は、日本語で小説を書くためのデスクトップエディタです。縦書きと横書きで、禁則処理をした本文を組み、ルビや傍点も書いたその場で表示します。章と場面のツリー、カード、アウトライン、目標文字数、スナップショットで、長い原稿も見通しよく整理できます。

プロジェクトはUTF-8のテキストファイルを収めたフォルダです。本文はカクヨムや小説家になろうと同じ記法で保存されるので、鏤刻がなくても読めます。原稿が外部に送られることはありません。

![縦書きのサンプル作品。左にプロジェクトのツリー、右に場面のあらすじとメモ](docs/src/assets/screenshot.png)

## できること

- **日本語の組版**　縦書きと横書き、ルビ（`｜漢字《かんじ》`）、傍点（`《《傍点》》`）、禁則処理、日本語入力。本文は300%まで拡大できます。
- **構成**　どんな長さの文書もツリーにまとめ、ドラッグで並べ替えられます。章を一続きの本文として読む、カード（グリッド・レーン・自由配置）で構想する、アウトラインで見渡す、の三通りの見方があります。画面は最大4分割。
- **構想**　場面ごとのあらすじとメモ、ラベル、ステータス、キーワード、独自の項目。場面を動かさずに集めるコレクション。
- **推敲**　いまの原稿と比較できるスナップショット、検索と置換、ひらがなとカタカナの違いを無視したり読みで探したりできるプロジェクト検索。
- **進捗**　原稿全体・文書・執筆セッションごとの目標文字数、締め切り、統計、毎日の執筆履歴、集中モード。
- **資料**　テキストのメモ、画像、オフラインで読めるように保存したWebページ。
- **投稿**　カクヨムや小説家になろうの記法でのコピー、プレーンテキストでの書き出し。
- **プライバシーとオフライン**　アカウント登録、利用状況の送信、自動更新はありません。インターネットに接続するのは、Webページの保存を指示したときだけです。
- 英語と日本語の画面表示。日本語フォント8書体を同梱。パソコンに入っているフォントや手持ちのフォントも使えます。

## インストール

[リリースページ](https://github.com/Lyroxide/Ruqoku/releases)から、お使いのシステム用のファイルをダウンロードします。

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

最初の画面で「**サンプルを試す**」を選ぶと、短編『潮待駅』のコピーができます。ルビや傍点、あらすじ、メモが入っているので、自由に試せます。**F1** を押すと、いつでも使い方ガイドが開きます。ガイドは[日本語](https://lyroxide.github.io/Ruqoku/ja/guide/)と[英語](https://lyroxide.github.io/Ruqoku/guide/)でWebでも読めます。

変更はプロジェクトフォルダに自動で保存されます。バックアップや移動の際は、プロジェクトを閉じてからフォルダごとコピーしてください。

## 0.1 の制限

- 書き出せるのはプレーンテキストだけです。EPUB、PDF、DOCX は今後対応予定です。
- スクリーンリーダーは画面表示と文書の本文を読み上げられますが、縦書きの行単位の移動とルビの読み上げには対応していません。詳しくは[アクセシビリティの資料](https://lyroxide.github.io/Ruqoku/ja/accessibility/)（英語）をご覧ください。
- macOS版とWindows版はCIでビルドしたもので、Linux版ほど実際に使い込まれていません。

不具合は[Issue](https://github.com/Lyroxide/Ruqoku/issues)でお知らせください。鏤刻のバージョン、OS、日本語入力システムを書き添え、ご自身の原稿は短い架空の例文に置き換えてください。

## ソースからのビルド

Rust 1.100 以降と Python 3、Linux では xcb、xkbcommon、Wayland、fontconfig の開発用ファイルが必要です（Debian・Ubuntu では `libxcb1-dev libxcb-xkb-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libfontconfig-dev`）。

```sh
scripts/fetch-fonts.sh          # 同梱フォントをチェックサム付きで取得
cargo build --release --locked  # target/release/ruqoku
```

最初のビルドでは GPUI フレームワークもコンパイルするため、時間がかかります。リリース用のパッケージは `scripts/package-linux.sh`、`scripts/package-macos.sh`、`scripts/package-windows.sh` で作ります。バージョンタグを push すると CI がこれらを実行します（`.github/workflows/release.yml`）。詳しくは [CONTRIBUTING.md](CONTRIBUTING.md) を、設計は[ドキュメントサイトの設計書](https://lyroxide.github.io/Ruqoku/ja/design/)（英語）をご覧ください。

## ライセンス

鏤刻はフリーソフトウェアです。[GNU一般公衆利用許諾書 第3版](LICENSE)、またはそれ以降の版（選択は自由）の条件のもとで、再配布や改変ができます。

同梱フォントのライセンスは SIL Open Font License 1.1 で、各フォントのライセンス文は `assets/fonts` の各フォルダにあります。鏤刻が利用している Rust クレートのライセンスは、各パッケージの `THIRD-PARTY-NOTICES.txt` にまとめてあります（`scripts/licenses.py` で生成）。
