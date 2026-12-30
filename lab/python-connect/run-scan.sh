#!/usr/bin/env bash
# Lab case 6-scan: the open one scan from Python (examples/python-connect/scan_demo.py) against a real VTA and mediator, with
# a stand-in wallet. A fresh stack; torn down afterwards.
# Usage: STARTER=<openvti-starter checkout> VTA_KIT_BIN=<real vta-kit-connect> lab/python-connect/run-scan.sh
#   VTA_KIT_BIN: `cargo build --locked` in modules/connect-service, without the fake-vta feature.
#   Needs the kit built (`npm ci && npm run build`) and the starter's VTA and mediator images.
set -uo pipefail
umask 002
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
LAB="$(cd "$HERE/.." && pwd)"
export STARTER="${STARTER:?set STARTER to a checkout of openvti-starter}"
export VTA_KIT_BIN="${VTA_KIT_BIN:?set VTA_KIT_BIN to a real (no fake-vta) vta-kit-connect binary}"
export LAB_DIR="${LAB_DIR:-/tmp/hcplab-py-$(date +%F)}"
export OUT="${OUT:-$LAB_DIR/case6-scan.json}"
export VTA_IMAGE="${VTA_IMAGE:-$(node "$LAB/node/images.mjs" vta "$STARTER")}"
export MEDIATOR_IMAGE="${MEDIATOR_IMAGE:-$(node "$LAB/node/images.mjs" mediator "$STARTER")}"
mkdir -p "$LAB_DIR"
trap '"$LAB/stack.sh" down >/dev/null 2>&1; docker rm -f kitlab-connect >/dev/null 2>&1' EXIT
echo "images: $VTA_IMAGE $MEDIATOR_IMAGE"
# The row says "fail" until the driver writes what happened, so a run that stops early is never missing or stale.
node -e 'const fs=require("fs"),out=process.argv[1];const rows=(fs.existsSync(out)?JSON.parse(fs.readFileSync(out)):[]).filter(r=>r.id!=="6-scan");
rows.push({id:"6-scan",title:"the open one scan from Python against the real VTA, over TSP",status:"fail",detail:"did not finish: the stack did not start, or the driver was stopped",seconds:0});
fs.writeFileSync(out,JSON.stringify(rows,null,2));' "$OUT"
"$LAB/stack.sh" down >/dev/null 2>&1; rm -f "$LAB_DIR/admin.json" "$LAB_DIR/admin.env"
"$LAB/stack.sh" up || { echo "stack failed" >&2; exit 1; }
NODE_EXTRA_CA_CERTS="$LAB_DIR/ca/root.crt" timeout 900 node --import "$LAB/node/hook.mjs" "$HERE/case6-scan.mjs"
