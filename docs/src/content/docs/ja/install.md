---
title: インストール
description: Windows、macOS、Linux 用の鏤刻をダウンロードするか、ソースからビルドします。
---

[リリースページ](https://github.com/Lyroxide/Ruqoku/releases)から、お使いのシステム用のファイルをダウンロードします。

| システム | ファイル |
|---|---|
| Windows 10・11（x64） | `ruqoku-<バージョン>-windows-x86_64-setup.exe` は、ログイン中のユーザーだけにインストールするもので、管理者権限は要りません。`.zip` は展開した場所でそのまま使えます。 |
| macOS 11以降（Appleシリコン・Intel） | `ruqoku-<バージョン>-macos-universal.dmg`。鏤刻を「アプリケーション」にドラッグします。 |
| Linux（x86-64） | `ruqoku-<バージョン>-linux-x86_64.AppImage` に実行権限を付けて起動します。`.tar.gz` の中の `install.sh` は `~/.local` にインストールします。Arch Linux では AUR の [`ruqoku`](https://aur.archlinux.org/packages/ruqoku) か [`ruqoku-bin`](https://aur.archlinux.org/packages/ruqoku-bin) を使えます。 |

各リリースの `SHA256SUMS.txt` に SHA-256 チェックサムがあります。

## 署名のないビルドを初めて開くとき

リリースには、まだ有償のコード署名が付いていないことがあります。

- Windows で「WindowsによってPCが保護されました」と表示されたら、「詳細情報」を選び、「実行」を押します。
- macOS で悪質なソフトウェアかどうかを確認できないと表示されたら、「完了」を押してから「システム設定 ▸ プライバシーとセキュリティ」を開き、鏤刻の「このまま開く」を押します。

## Linux で必要なもの

Wayland か X11 のセッション、動作する Vulkan ドライバ、`libxkbcommon-x11`（ほとんどのデスクトップに入っています）が必要です。AppImage は FUSE を使います。FUSE がない場合は `--appimage-extract-and-run` を付けて起動してください。

## はじめかた

最初の画面で「**サンプルを試す**」を選ぶと、短編『潮待駅』のコピーができます。ルビや傍点、あらすじ、メモが入っているので、自由に試せます。**F1** を押すと、いつでも[使い方ガイド](/ja/guide/)が開きます。ガイドはアプリに入っています。

変更はプロジェクトフォルダに自動で保存されます。バックアップや移動の際は、プロジェクトを閉じてからフォルダごとコピーしてください。

## ソースからのビルド

Rust 1.100 以降と Python 3、Linux では xcb、xkbcommon、Wayland、fontconfig の開発用ファイルが必要です（Debian・Ubuntu では `libxcb1-dev libxcb-xkb-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libfontconfig-dev`）。

```sh
scripts/fetch-fonts.sh          # 同梱フォントをチェックサム付きで取得
cargo build --release --locked  # target/release/ruqoku
```

最初のビルドでは GPUI フレームワークもコンパイルするため、時間がかかります。リリース用のパッケージは `scripts/package-linux.sh`、`scripts/package-macos.sh`、`scripts/package-windows.sh` で作ります。バージョンタグを push すると CI がこれらを実行します（`.github/workflows/release.yml`）。詳しくは [CONTRIBUTING.md](https://github.com/Lyroxide/Ruqoku/blob/main/CONTRIBUTING.md) を、設計は[設計書](/ja/design/)（英語）をご覧ください。
