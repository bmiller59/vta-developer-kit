#!/bin/sh
# First boot: phase 1 (mint the setup did:key), wait for its grant at the VTA (lab/stack.sh writes it), phase 2 (vtc setup --from,
# a NEW community at key assurance level $VTC_KEY_ASSURANCE, default 2), then serve. Later boots just serve. DEV ONLY (plaintext secrets).
set -eu
DIR=/var/lib/vtc; CONFIG=$DIR/config.toml; KEY=$DIR/setup-key.json
: "${VTA_DID:?VTA_DID not set}" "${MEDIATOR_DID:?MEDIATOR_DID not set}" "${VTC_BASE_URL:?}"
if [ ! -f "$CONFIG" ]; then
  [ -f "$KEY" ] || vtc setup --setup-key-out "$KEY" --context "$VTC_CONTEXT" 2>&1 | tee "$DIR/phase1.out"
  cat > /tmp/vtc-setup.toml <<TOML
config_path    = "$CONFIG"
base_url       = "$VTC_BASE_URL"
vta_did        = "$VTA_DID"
context        = "$VTC_CONTEXT"
setup_key_file = "$KEY"
key_assurance_level = $VTC_KEY_ASSURANCE

[messaging]
mediator_did = "$MEDIATOR_DID"
transports   = ["tsp", "didcomm"]

[secrets]
backend = "plaintext"
TOML
  echo "waiting for the VTA grant of the setup DID; retrying phase 2 every 10s (output kept in $DIR/phase2.out)" >&2
  n=0; until vtc setup --from /tmp/vtc-setup.toml > "$DIR/phase2.out" 2>&1; do cat "$DIR/phase2.out" >&2; n=$((n+1)); [ "$n" -lt 40 ] || { echo "phase 2 did not succeed in 40 tries" >&2; exit 1; }; sleep 10; done
  cat "$DIR/phase2.out" >&2
fi
exec vtc --config "$CONFIG"
