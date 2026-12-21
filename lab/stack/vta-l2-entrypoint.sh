#!/bin/sh
# Lab wrapper for the starter's VTA entrypoint (not edited): the same script, except that its last line (`exec vta ...`) is
# replaced by one that first appends [crypto] posture = "$LAB_CRYPTO_POSTURE" to the generated config.toml (once), then runs the VTA.
# Used only by `lab/stack.sh up --level 2`.
set -eu
head -n -1 /vta-entrypoint.sh > /tmp/starter-entrypoint.sh
tail -n 1 /vta-entrypoint.sh | grep -q '^exec vta --config' || { echo "the starter's entrypoint no longer ends with 'exec vta --config'; update this wrapper" >&2; exit 1; }
cat >> /tmp/starter-entrypoint.sh <<'EOS'
if [ -n "${LAB_CRYPTO_POSTURE:-}" ] && ! grep -q '^\[crypto\]' "$CONFIG"; then
  printf '\n[crypto]\nposture = "%s"\n' "$LAB_CRYPTO_POSTURE" >> "$CONFIG"
  echo "lab: appended [crypto] posture = \"$LAB_CRYPTO_POSTURE\" to $CONFIG" >&2
fi
exec vta --config "$CONFIG"
EOS
exec sh /tmp/starter-entrypoint.sh
