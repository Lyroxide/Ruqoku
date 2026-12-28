---
title: インストール
description: Windows・macOS・Linux 向けのダウンロードと、ソースからのビルド手順。
---

[リリースページ](https://github.com/Lyroxide/Ruqoku/releases)から OS に合うファイルをダウンロードします。SHA-256 チェックサムは `SHA256SUMS.txt` にあります。

| OS | パッケージ |
|---|---|
| Windows 10・11（x64） | `ruqoku-<バージョン>-windows-x86_64-setup.exe`（ユーザー単位で導入、管理者権限不要）または展開して使う `.zip` |
| macOS 11 以降（Apple シリコン／Intel） | `ruqoku-<バージョン>-macos-universal.dmg`（アプリケーションフォルダへドラッグ） |
| Linux（x86-64） | `ruqoku-<バージョン>-linux-x86_64.AppImage`（実行権限を付けて起動）または `.tar.gz`（`install.sh` で `~/.local` に導入。`PATH` になくてもアプリ一覧から起動可能） |

## 署名のないビルドを開くとき

有償のコード署名が付いていない場合、初回起動時に OS の警告が出ます。

- **Windows：**「Windows によって PC が保護されました」で「**詳細情報**」→「**実行**」。
- **macOS：**「**完了**」のあと、「**システム設定 > プライバシーとセキュリティ**」で鏤刻の「**このまま開く**」。

## Linux の動作要件

- Wayland または X11 セッション、動作する Vulkan ドライバ、`libxkbcommon-x11`。
- AppImage には FUSE が必要です。ない場合は `--appimage-extract-and-run` を付けて起動します。
- ファイル選択画面には `xdg-desktop-portal` とファイル選択バックエンドが必要です。開かない場合は `xdg-desktop-portal-gtk` を導入し、ログインし直してください。

## ソースからのビルド

Rust 1.100 以降と Python 3、Linux では xcb・xkbcommon・Wayland・fontconfig の開発用ファイルが必要です（Debian・Ubuntu：`libxcb1-dev libxcb-xkb-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libfontconfig-dev`）。

```sh
scripts/fetch-fonts.sh          # 同梱フォントをチェックサム付きで取得
cargo build --release --locked  # target/release/ruqoku
```

パッケージ生成スクリプト（`scripts/package-linux.sh`、`package-macos.sh`、`package-windows.sh`）などの詳細は [CONTRIBUTING.md](https://github.com/Lyroxide/Ruqoku/blob/main/CONTRIBUTING.md) を参照してください。導入後の基本操作は「[はじめかた](../getting-started/)」へ。
