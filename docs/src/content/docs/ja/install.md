---
title: インストール
description: Windows、macOS、Linux 用の鏤刻をダウンロードするか、ソースからビルドします。
---

[リリースページ](https://github.com/Lyroxide/Ruqoku/releases)から、お使いのシステム用のファイルをダウンロードします。

| システム | ファイル |
|---|---|
| Windows 10・11（x64） | `ruqoku-<バージョン>-windows-x86_64-setup.exe` は、ログイン中のユーザーだけにインストールするもので、管理者権限は要りません。`.zip` は展開した場所でそのまま使えます。 |
| macOS 11以降（Appleシリコン・Intel） | `ruqoku-<バージョン>-macos-universal.dmg`。鏤刻を「アプリケーション」にドラッグします。 |
| Linux（x86-64） | `ruqoku-<バージョン>-linux-x86_64.AppImage` に実行権限を付けて起動します。`.tar.gz` の中の `install.sh` は `~/.local` にインストールします。`~/.local/bin` が `PATH` に含まれていなくても、アプリケーションメニューから起動できます。 |

各リリースの `SHA256SUMS.txt` に SHA-256 チェックサムがあります。

## 署名のないビルドを初めて開くとき

リリースには、有償のコード署名が付いていないことがあります。

- Windows で「WindowsによってPCが保護されました」と表示されたら、「詳細情報」を選び、「実行」を押します。
- macOS で悪質なソフトウェアかどうかを確認できないと表示されたら、「完了」を押してから「システム設定 > プライバシーとセキュリティ」を開き、鏤刻の「このまま開く」を押します。

## Linux で必要なもの

Wayland か X11 のセッション、動作する Vulkan ドライバ、`libxkbcommon-x11`（ほとんどのデスクトップに入っています）が必要です。AppImage は FUSE を使います。FUSE がない場合は `--appimage-extract-and-run` を付けて起動してください。

ファイル選択画面には `xdg-desktop-portal` と、ファイル選択機能を提供するバックエンドが必要です。お使いのデスクトップにこの機能がない場合は `xdg-desktop-portal-gtk` をインストールし、ログインし直してください。

## はじめかた

サンプル作品、画面の各部、覚えておきたいキーなど、最初に使うときの流れは「[はじめかた](../getting-started/)」で紹介しています。

## ソースからのビルド

Rust 1.100 以降と Python 3、Linux では xcb、xkbcommon、Wayland、fontconfig の開発用ファイルが必要です（Debian・Ubuntu では `libxcb1-dev libxcb-xkb-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libfontconfig-dev`）。

```sh
scripts/fetch-fonts.sh          # 同梱フォントをチェックサム付きで取得
cargo build --release --locked  # target/release/ruqoku
```

最初のビルドでは GPUI フレームワークもコンパイルするため、時間がかかります。リリース用のパッケージは `scripts/package-linux.sh`、`scripts/package-macos.sh`、`scripts/package-windows.sh` で作ります。バージョンタグを push すると CI がこれらを実行します（`.github/workflows/release.yml`）。詳しくは [CONTRIBUTING.md](https://github.com/Lyroxide/Ruqoku/blob/main/CONTRIBUTING.md) をご覧ください。
