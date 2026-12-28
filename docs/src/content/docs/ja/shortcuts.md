---
title: ショートカット
description: 範囲別の既定ショートカット、macOS での違い、カスタマイズ方法、keymap.toml の書式。
---

以下は Windows・Linux 向けの表記です。macOS では別記がない限り **Ctrl** → **Command**、**Alt** → **Option** と読み替えてください（**Enter** = Return、**Backspace** = Delete、**Delete** = Fn+Delete）。

ショートカットは範囲（**全体**、**プロジェクト画面**、**エディタ**、**エディタ（横書き）**、**エディタ（縦書き）**、**ツリー**、**カード**、**アウトライン**、**一覧**、**設定**、**ルビ・メモの入力欄**、**比較表示**）ごとに決まり、内側の範囲が優先されます。IME 変換中はエディタのショートカットは働きません。既定キーのないコマンドはメニューまたはコマンドパレット（**Ctrl+Shift+P**）から実行します。

## 全体・プロジェクト画面

| 範囲／メニュー | コマンド | ショートカット | macOS での違い |
|---|---|---|---|
| 全体 | プロジェクトを開く／終了／設定／ガイド | **Ctrl+O**／**Ctrl+Q**／**Ctrl+,**／**F1** | |
| 全体 | 集中モード | **Ctrl+Shift+Enter**、**F11** | **Command+Shift+Enter** |
| ファイル | 今すぐ保存／新規文書／新規フォルダ | **Ctrl+S**／**Ctrl+N**／**Ctrl+Shift+N** | |
| ファイル | 投稿用にコピー…／印刷プレビュー／書き出し… | **Ctrl+Shift+C**／**F8**／**Ctrl+Shift+E** | |
| ファイル | スナップショットを撮る | **Ctrl+Shift+S** | |
| 編集 | 検索／置換／プロジェクトを検索 | **Ctrl+F**／**Ctrl+H**／**Ctrl+Shift+F** | 置換：**Command+Option+F** |
| 編集 | 次を検索／前を検索 | **F3**／**Shift+F3** | **Command+G**／**Command+Shift+G** も可 |
| 表示 | 縦書き／横書きを切り替え | **Ctrl+Shift+T** | |
| 表示 | 背のパネル／インスペクタ／推敲 | **Ctrl+Shift+L**／**Ctrl+Shift+I**／**F7** | |
| 表示 | エディタ⇔連続／カード／アウトライン | **Ctrl+1**／**Ctrl+2**／**Ctrl+3** | |
| 表示 | 右に分割／下に分割／ペインを閉じる | **Ctrl+\\**／**Ctrl+Shift+\\**／**Ctrl+W** | |
| 表示 | クイックオープン／コマンドパレット | **Ctrl+P**／**Ctrl+Shift+P** | |
| 文書 | カーソル位置で分割／選択を題に分割／結合 | **Ctrl+K**／**Ctrl+Shift+K**／**Ctrl+Shift+M** | |
| ウィンドウ | 隣ペインへ移動／隣ペインと入替 | **Ctrl+Alt+矢印**／**Ctrl+Alt+Shift+矢印** | |
| ウィンドウ | ペイン履歴を戻る／進む | **Alt+←**／**Alt+→** | **Command+[**／**Command+]** |
| ウィンドウ | 前の文書／次の文書 | **Alt+Page Up**／**Alt+Page Down** | |

## エディタ

下の移動キーに **Shift** を足すと選択範囲を広げます。

| 移動 | 横書き | 縦書き | macOS（横書き／縦書き） |
|---|---|---|---|
| 前後文字 | **←**／**→** | **↑**／**↓** | 同じ |
| 前後行 | **↑**／**↓** | **→**／**←** | 同じ |
| 前後単語 | **Ctrl+←**／**→** | **Ctrl+↑**／**↓** | **Option+←**／**→**・**Option+↑**／**↓** |
| 前後段落 | **Ctrl+↑**／**↓** | **Ctrl+→**／**←** | **Option+↑**／**↓**・**Option+→**／**←** |
| 行頭／行末 | **Home**／**End** | **Home**／**End** | **Command+←**／**→**・**Command+↑**／**↓** も可 |
| 文書先頭／末尾 | **Ctrl+Home**／**End** | **Ctrl+Home**／**End** | **Command+↑**／**↓**・**Command+→**／**←** |
| 1 画面戻る／進む | **Page Up**／**Page Down** | **Page Up**／**Page Down** | 同じ |

編集・名前・リンク・拡大縮小（拡大縮小は画像・PDF・Web ページ表示でも有効）：

| コマンド | ショートカット | macOS での違い |
|---|---|---|
| 前後単語を削除 | **Ctrl+Backspace**／**Ctrl+Delete** | **Option+Backspace**／**Option+Delete** |
| 元に戻す／やり直す | **Ctrl+Z**／**Ctrl+Shift+Z**、**Ctrl+Y** | やり直す：**Command+Shift+Z** |
| 入力補助なしで貼り付け | **Ctrl+Shift+V** | |
| ルビ／傍点 | **Ctrl+R**／**Ctrl+B**、**Ctrl+Shift+R** | |
| コメントを付ける…／警告を修正 | **Ctrl+Alt+M**／**Ctrl+.** | |
| 名前・リンクを見る／開く | **Ctrl+I**／**Ctrl+Enter** | |
| 名前を挿入／リンク先を選ぶ… | **Ctrl+J**／**Ctrl+L** | |
| 拡大／縮小／リセット | **Ctrl+=**、**Ctrl++**／**Ctrl+-**／**Ctrl+0** | |
| 絵文字と記号 | — | **Control+Command+Space** |

標準編集キー（**Ctrl+A**、**Ctrl+C/X/V**、**Backspace**、**Shift+Backspace**、**Delete**、**Enter**、**Shift+Enter**、**Tab**、検索バーやカードを閉じる **Esc**）は通常どおり機能します。

## その他の画面とダイアログ

| 範囲 | キー |
|---|---|
| **ツリー** | 矢印／**Shift+↑↓**、**←**／**→** 折りたたみ・展開、**Enter** 開く、**F2** 改名、**Delete**（macOS **Command+Backspace**）ごみ箱、**Ctrl+矢印** 移動・階層変更、**Ctrl+V** 貼付、**Ctrl+Z**／**Ctrl+Shift+Z**（**Ctrl+Y**）取消・やり直し。**Shift+F10** はコンテキストメニュー（システムキー、変更不可）。背のタブでも **↑**／**↓**、**Enter**、**F2**、**Ctrl+↑↓**、取消・やり直しが有効。 |
| **カード** | 矢印／**Shift+矢印**、**Enter** 新規カード、**Ctrl+Enter** 開く、**F2** 改名、**Delete**（macOS **Command+Backspace**）ごみ箱、**Ctrl+A**、**Esc** 矢印選択解除、取消・やり直し。自由配置パン：**Space+ドラッグ**。 |
| **アウトライン** | 矢印／**Shift+↑↓**、**←**／**→** 展開・折りたたみ、**Enter** 開く、**F2** 改名、**Shift+F2** あらすじ編集、**Delete**（macOS **Command+Backspace**）ごみ箱、**Ctrl+A**、取消・やり直し。 |
| **一覧**（パレット・クイックオープン等） | **↑**／**↓**、**Enter** 決定、**Alt+Enter** 隣ペインで開く、**Esc** 閉じる。 |
| **設定・使い方ガイド** | **設定を検索**（**Ctrl+F**）、**次／前の設定タブ**（**Ctrl+Tab**／**Ctrl+Page Down**、**Ctrl+Shift+Tab**／**Ctrl+Page Up**。macOS も Control）、**設定を閉じる**（**Esc**）。タブ選択時は **←**／**→**／**Home**／**End**（ガイドでは **↑**／**↓** でページ切替、本文フォーカス時は矢印／**Page Up**／**Page Down**／**Home**／**End** でスクロール）。 |
| **ルビ・メモの入力欄** | **Esc** キャンセル、**Tab**／**Shift+Tab** メモ種別切替。 |
| **比較表示・伏線をたどる** | **F7** 次、**Shift+F7** 前、**F6** もう一方の版／ページ、**Esc** 終了（伏線をたどる画面では **Enter** で本文へ移動）。 |
| **印刷プレビュー／書き出し**（固定） | **←**／**Page Down** 次ページ、**→**／**Page Up** 前ページ、**Home**／**End**（PDF のみ）、**↑**／**↓** 用紙切替（PDF・DOCX）、**Ctrl+Tab**／**Ctrl+Shift+Tab** 形式切替、**F8**／**Esc** 閉じる。 |
| **帯・メモ付箋**（固定、**Tab** で移動） | 帯：矢印、**Home**／**End**、**Enter**／**Esc**。付箋バー：矢印で移動、**Shift+矢印** でリサイズ、**Enter** で編集、**Esc** で戻る。 |

## カスタマイズと keymap.toml

「**ヘルプ > キーボードショートカット**」（「**設定 > キーボード**」）で変更します。日本語・英語のコマンド名、または「**キーで検索**」で絞り込めます。

- 行末の `+` で追加、キー横の `×` で削除、**キー列の手前にある矢印**で既定へ戻し、上部の「**すべて初期設定に戻す**」で一括初期化します。
- 重なる範囲（同一範囲、「全体」、エディタと縦／横。前置キー重複も含む）で競合すると「**割り当て直す**」か「**キャンセル**」を確認します。

変更分のみ `<設定フォルダ>/keymap.toml`（「[プロジェクトフォルダ](../project-files/)」参照）に保存されます。`secondary` は Windows・Linux で Ctrl、macOS で Command、空配列 `[]` は無効化、連続キーは空白区切りです。

```toml
[editor]
"rq_editor::Ruby" = ["secondary-shift-y"]
"rq_editor::Emphasis" = []
```

有効なセクション名：`global`、`workspace`、`editor`、`editor-horizontal`、`editor-vertical`、`tree`、`cards`、`outline`、`chooser`、`settings`、`ruby-popover`、`compare`。無効な記述は「**keymap.toml から適用されなかった項目**」に表示され、ファイル全体が読めない間は編集できません（修正または削除して再起動）。
