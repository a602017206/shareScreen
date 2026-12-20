#!/usr/bin/env bash
# 部分环境（如禁止创建 .vscode 目录）无法直接解压官方 wails 模块。
# 本脚本从本机已有 module cache 拷贝一份剔除 .vscode 的源码到 third_party/wails-v2，
# 供 go.mod 中的 replace 使用。
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
DEST="$ROOT/third_party/wails-v2"
VERSION="${WAILS_VERSION:-v2.11.0}"
SRC="$(go env GOMODCACHE)/github.com/wailsapp/wails/v2@${VERSION}"

export GOTOOLCHAIN="${GOTOOLCHAIN:-local}"

if [[ ! -d "$SRC" ]]; then
  echo "正在下载 wails ${VERSION} ..."
  # 即使 unzip 因 .vscode 失败，zip 通常已在 cache 中
  go mod download "github.com/wailsapp/wails/v2@${VERSION}" || true
fi

if [[ ! -d "$SRC" ]]; then
  # 尝试从 zip 手工解压（跳过 .vscode）
  ZIP="$(go env GOMODCACHE)/cache/download/github.com/wailsapp/wails/v2/@v/${VERSION}.zip"
  if [[ ! -f "$ZIP" ]]; then
    echo "找不到模块源码或 zip：$SRC / $ZIP" >&2
    exit 1
  fi
  TMP="$(mktemp -d)"
  python3 - "$ZIP" "$TMP" <<'PY'
import sys, zipfile, pathlib
zpath, dest = sys.argv[1], pathlib.Path(sys.argv[2])
with zipfile.ZipFile(zpath) as zf:
    for info in zf.infolist():
        if "/.vscode/" in info.filename or info.filename.endswith("/.vscode"):
            continue
        zf.extract(info, dest)
print(dest)
PY
  SRC="$(find "$TMP" -path '*/wails/v2@'"$VERSION" -type d | head -1)"
fi

mkdir -p "$(dirname "$DEST")"
rm -rf "$DEST"
mkdir -p "$DEST"
rsync -a --exclude='.vscode' "$SRC/" "$DEST/"
chmod -R u+w "$DEST"
echo "已准备 $DEST"
