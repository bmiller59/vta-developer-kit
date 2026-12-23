#!/usr/bin/env bash
# Bring the lab's real stack up or down: front (Caddy, own CA), redis, the starter's mediator and VTA images.
# Level 2 (LAB_LEVEL=2, lab/run.sh --level 2): images built from VTI main (vta:l2-<ref8>, vtc:l2-<ref8>), the VTA with
# [crypto] posture = "hybrid", and a VTC set up as a NEW level-2 community (docs/RESULTS-level2 and FINDINGS F-L2-n).
# Usage: lab/stack.sh up|down|status|logs <svc>
set -euo pipefail
umask 002
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
export LAB_DIR="${LAB_DIR:-/var/tmp/dev-hcplab-2026-12-20}"
export STARTER="${STARTER:-/srv/dev/code/openvti/openvti-starter}"
export LAB_LEVEL="${LAB_LEVEL:-1}"
L2_REF8="${L2_REF8:-62fbf618}"
if [ "$LAB_LEVEL" = 2 ]; then
  export VTA_IMAGE="${VTA_IMAGE:-vta:l2-$L2_REF8}" VTC_IMAGE="${VTC_IMAGE:-vtc:l2-$L2_REF8}"
  export LAB_CRYPTO_POSTURE="${LAB_CRYPTO_POSTURE:-hybrid}" VTA_ENTRYPOINT=/lab-vta-l2-entrypoint.sh
  export FRONT_CADDYFILE=Caddyfile.l2 VTC_HOST="${VTC_HOST:-vtc.hcplab.test}"; export VTC_HOST_ALIAS="$VTC_HOST"
  export PNM_BIN="${PNM_BIN:-/srv/dev/scratch/2026-12-22-bam-level2-rerun-evidence/pnm-0.90.0-62fbf618}"   # pnm built from the same VTI main (cargo crate pnm-cli)
  export COMPOSE_PROFILES=l2
  export MEDIATOR_IMAGE="${MEDIATOR_IMAGE:-mediator:l2-$L2_REF8}"   # a current mediator (upstream v0.71.1), built with the same build
fi
export VTA_IMAGE="${VTA_IMAGE:-vta:0.100.0-0faeda7d}"
export MEDIATOR_IMAGE="${MEDIATOR_IMAGE:-mediator:0.57.0-f00e34d5}"
export REDIS_IMAGE="${REDIS_IMAGE:-redis:7.4.6-alpine}"
export FRONT_IMAGE="${FRONT_IMAGE:-caddy@sha256:0c994536bddb66445885237f1a5dcc1916bccea922661c76b4e9fc24061f9b52}"
export VTA_HOST="${VTA_HOST:-vta.hcplab.test}"
export MEDIATOR_HOST="${MEDIATOR_HOST:-mediator.hcplab.test}"
export FRONT_PORT="${FRONT_PORT:-18443}" VTA_PORT="${VTA_PORT:-18100}"
export ADMIN_ENV="$LAB_DIR/admin.env"
DC=(docker compose -f "$HERE/stack/docker-compose.yml" --project-directory "$HERE/stack")
export MEDIATOR_DID="${MEDIATOR_DID:-}"
mkdir -p "$LAB_DIR/ca"
# pnm (level 2 only) runs in a one-shot container on the lab network, so it resolves the lab's names and trusts its CA.
pnmx() { docker run --rm -i --user 0:0 --network hcplab_lab --entrypoint /usr/local/bin/pnm -e PNM_HOME=/pnm -e SSL_CERT_FILE=/lab-ca/root.crt \
  -e VTA_ALLOW_PRIVATE_ENDPOINTS=1 -v hcplab_pnm-home:/pnm -v "$LAB_DIR/ca:/lab-ca:ro" -v "$PNM_BIN:/usr/local/bin/pnm:ro" "$VTA_IMAGE" "$@"; }
cmd="${1:-status}"; shift || true
wait_url() { # url, seconds
  local end=$((SECONDS + $2)); until curl -fsS --cacert "$LAB_DIR/ca/root.crt" --resolve "${1#https://}:$FRONT_PORT:127.0.0.1" "${1/\//\/}:$FRONT_PORT/${3:-.well-known/did.jsonl}" >/dev/null 2>&1; do
    [ $SECONDS -lt $end ] || return 1; sleep 2; done
}
case "$cmd" in
  up)
    for img in "$VTA_IMAGE" "$MEDIATOR_IMAGE" "$REDIS_IMAGE" "$FRONT_IMAGE" $([ "$LAB_LEVEL" = 2 ] && echo "$VTC_IMAGE"); do docker image inspect "$img" >/dev/null || { echo "image missing: $img (the starter: npm run images:pull; this script never builds or pulls)" >&2; exit 2; }; done
    [ "$LAB_LEVEL" = 2 ] && { [ -x "$PNM_BIN" ] || { echo "level 2 needs pnm built from VTI main at PNM_BIN=$PNM_BIN" >&2; exit 2; }; }
    [ -f "$ADMIN_ENV" ] || { node "$HERE/node/keys.mjs" > "$LAB_DIR/admin.json"; echo "ADMIN_DID=$(node -p "require('$LAB_DIR/admin.json').did")" > "$ADMIN_ENV"; chmod 600 "$LAB_DIR/admin.json" "$ADMIN_ENV"; }
    export MEDIATOR_DID=placeholder
    "${DC[@]}" up -d front
    # the front's CA: the VTA and the mediator trust it (SSL_CERT_FILE), the driver does too (NODE_EXTRA_CA_CERTS)
    for _ in $(seq 30); do docker compose -f "$HERE/stack/docker-compose.yml" --project-directory "$HERE/stack" cp front:/data/caddy/pki/authorities/local/root.crt "$LAB_DIR/ca/root.crt" 2>/dev/null && break; sleep 1; done
    [ -s "$LAB_DIR/ca/root.crt" ] || { echo "no CA from the front" >&2; exit 1; }
    chmod 755 "$LAB_DIR/ca"; chmod 644 "$LAB_DIR/ca/root.crt"
    "${DC[@]}" up -d redis mediator
    for _ in $(seq 60); do md="$("${DC[@]}" exec -T mediator grep -m1 '^mediator_did' /conf/mediator.toml 2>/dev/null | sed -E 's/.*"(did:\/\/)?(did:[^"]+)".*/\2/' || true)"; [ -n "$md" ] && break; sleep 2; done
    [ -n "${md:-}" ] || { echo "no mediator DID" >&2; "${DC[@]}" logs --tail 40 mediator; exit 1; }
    export MEDIATOR_DID="$md"; echo "$md" > "$LAB_DIR/mediator.did"
    WALLET_DID="$(node -p "require('$LAB_DIR/admin.json').did")"
    if [ "$LAB_LEVEL" = 2 ]; then
      # pnm's own did:key is the VTA's first admin (pnm setup phase 1); the stand-in wallet is added as a second admin below.
      docker volume rm -f hcplab_pnm-home >/dev/null 2>&1 || true
      pnmx setup --name lab-l2 --overwrite > "$LAB_DIR/pnm-setup1.out" 2>&1 || { cat "$LAB_DIR/pnm-setup1.out" >&2; echo "pnm setup failed" >&2; exit 1; }
      PNM_DID="$(grep -o 'did:key:z[A-Za-z0-9]*' "$LAB_DIR/pnm-setup1.out" | head -1)"; [ -n "$PNM_DID" ] || { cat "$LAB_DIR/pnm-setup1.out" >&2; echo "no pnm did:key" >&2; exit 1; }
      echo "ADMIN_DID=$PNM_DID" > "$ADMIN_ENV"; echo "$PNM_DID" > "$LAB_DIR/pnm.did"
    fi
    "${DC[@]}" up -d vta
    echo "waiting for the VTA's and the mediator's DID logs through the front (60 s)"
    for h in "$MEDIATOR_HOST" "$VTA_HOST"; do
      end=$((SECONDS + 90)); until curl -fsS --cacert "$LAB_DIR/ca/root.crt" --resolve "$h:$FRONT_PORT:127.0.0.1" "https://$h:$FRONT_PORT/.well-known/did.jsonl" -o "$LAB_DIR/$h.did.jsonl" 2>/dev/null; do
        [ $SECONDS -lt $end ] || { echo "no DID log for $h" >&2; "${DC[@]}" logs --tail 15 vta mediator 2>&1 | cut -c1-300; exit 1; }; sleep 2; done
    done
    if [ "$LAB_LEVEL" = 2 ]; then
      export VTA_DID="$(node -p "JSON.parse(require('fs').readFileSync('$LAB_DIR/$VTA_HOST.did.jsonl','utf8').trim().split('\n')[0]).state.id")"; echo "$VTA_DID" > "$LAB_DIR/vta.did"
      pnmx setup continue lab-l2 --vta-did "$VTA_DID" > "$LAB_DIR/pnm-setup2.out" 2>&1 || { cat "$LAB_DIR/pnm-setup2.out" >&2; echo "pnm setup continue failed" >&2; exit 1; }
      pnmx acl create --did "$WALLET_DID" --role admin --label lab-wallet > "$LAB_DIR/pnm-acl-wallet.out" 2>&1 || { cat "$LAB_DIR/pnm-acl-wallet.out" >&2; echo "wallet ACL failed" >&2; exit 1; }
      # the first admin (pnm's) would be the HCP management client; the cases expect the stand-in wallet to be it (FINDINGS F-L2-5)
      pnmx hcp management-client set "$WALLET_DID" > "$LAB_DIR/pnm-mgmt-client.out" 2>&1 || { cat "$LAB_DIR/pnm-mgmt-client.out" >&2; echo "management-client set failed" >&2; exit 1; }
      pnmx contexts create --id "${VTC_CONTEXT:-vtc}" --name VTC > "$LAB_DIR/pnm-context.out" 2>&1 || { cat "$LAB_DIR/pnm-context.out" >&2; echo "context create failed" >&2; exit 1; }
      export VTC_CONTEXT="${VTC_CONTEXT:-vtc}"
      "${DC[@]}" up -d vtc
      echo "waiting for the VTC's setup key"
      for _ in $(seq 60); do sk="$("${DC[@]}" exec -T vtc cat /var/lib/vtc/setup-key.json 2>/dev/null || true)"; [ -n "$sk" ] && break; sleep 2; done
      SETUP_DID="$(printf '%s' "$sk" | grep -o 'did:key:z[A-Za-z0-9]*' | head -1)"; [ -n "$SETUP_DID" ] || { "${DC[@]}" logs --tail 30 vtc; echo "no VTC setup key" >&2; exit 1; }
      echo "$SETUP_DID" > "$LAB_DIR/vtc-setup.did"
      # level 2 provisioning needs a super-admin grant (no --contexts) with the one-time hand-off (docs/03-vtc/non-interactive-setup.md)
      pnmx acl create --did "$SETUP_DID" --role admin --expires 1h --handoff > "$LAB_DIR/pnm-acl-setup.out" 2>&1 || { cat "$LAB_DIR/pnm-acl-setup.out" >&2; echo "setup-key grant failed" >&2; exit 1; }
      echo "waiting for the VTC's DID log through the front (up to 300 s)"
      end=$((SECONDS + 300)); until curl -fsS --cacert "$LAB_DIR/ca/root.crt" --resolve "$VTC_HOST:$FRONT_PORT:127.0.0.1" "https://$VTC_HOST:$FRONT_PORT/.well-known/did.jsonl" -o "$LAB_DIR/$VTC_HOST.did.jsonl" 2>/dev/null; do
        [ $SECONDS -lt $end ] || { echo "no DID log for the VTC" >&2; "${DC[@]}" logs --tail 40 vtc 2>&1 | cut -c1-300; exit 1; }; sleep 3; done
      echo "up: level 2: VTC $(node -p "JSON.parse(require('fs').readFileSync('$LAB_DIR/$VTC_HOST.did.jsonl','utf8').trim().split('\n')[0]).state.id")"
    fi
    echo "up: mediator $md"; ;;
  down) export MEDIATOR_DID=x; "${DC[@]}" down -v --remove-orphans; docker volume rm -f hcplab_pnm-home >/dev/null 2>&1 || true ;;
  status) export MEDIATOR_DID=x; "${DC[@]}" ps ;;
  logs) export MEDIATOR_DID=x; "${DC[@]}" logs --tail 80 "$@" ;;
  restart-vta) export MEDIATOR_DID="$(cat "$LAB_DIR/mediator.did")"; "${DC[@]}" restart vta ;;
  *) echo "usage: $0 up|down|status|logs|restart-vta" >&2; exit 2 ;;
esac
