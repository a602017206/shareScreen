#!/usr/bin/env bash
# 不依赖 wails CLI 的桌面构建（适用于 wails doctor / GetInfo 失败的环境）。
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

export GOTOOLCHAIN="${GOTOOLCHAIN:-local}"
export CGO_ENABLED=1

if [[ ! -d third_party/wails-v2 && -f go.mod ]] && grep -q 'replace github.com/wailsapp/wails/v2' go.mod; then
  ./scripts/bootstrap-wails-module.sh
fi

if [[ ! -d frontend/node_modules ]]; then
  (cd frontend && npm install)
fi
(cd frontend && npm run build)

mkdir -p build/bin
OUT="${1:-build/bin/shareScreen}"
go build -buildvcs=false -tags desktop,production -ldflags "-w -s" -o "$OUT" .
echo "已生成: $OUT"
