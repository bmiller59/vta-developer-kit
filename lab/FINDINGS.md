# Lab findings (2026-12-20)

No bug in the kit's packages was found by the cases that ran (first round: 9 pass, 0 fail; second round, see RESULTS.md), so nothing was fixed in
`packages/`. VTI `hcp-14` and `hcp-int` were not modified. Findings below are about the stack, the starter and gaps in what
the library provides. F-L8 is a real kit gap found by the second round (the scan cases).

**F-L1. The mediator refuses a did:webvh whose host resolves to a private address.** Mediator 0.57.0 (`f00e34d5`) answered
the VTA's DIDComm authentication with 403: "did:webvh resolution refused by host policy: BlockedHost: vta.hcplab.test
resolves to a non-public address (HostPolicy::PublicOnly)". `VTA_ALLOW_PRIVATE_ENDPOINTS=1` set on the mediator did not
change it (it reaches the did:web resolver only; the VTA's own log shows the AllowPrivate warning for did:webs). Workaround
in `lab/stack/docker-compose.yml`: the lab network uses an isolated routable-looking subnet (11.77.0.0/24) inside the Docker
bridge, so the traffic never leaves the host. Proposed upstream fix (mediator repo): honour the same variable for did:webvh,
or add a config key for the host policy.

**F-L2. How the starter's local mode names hosts, and the switch.** Local mode (`MODE=local`) is REST only: the VTA's
`public_url` is `http://localhost:8100`, `[messaging] kind = "skip"`, `didcomm = false`, `tsp = false`, no mediator
(`vta-entrypoint.sh`). So the kit cannot use it: the kit's client speaks DIDComm or TSP through a mediator, and its host
rules (VTI-LNK-060, `packages/hcp/src/hostRules.ts`) refuse `localhost`, IPs, ports and one-label names. The starter's
other route is tunnel mode, which needs public Cloudflare quick tunnels (not local; not used). The lab keeps the starter's
images and entrypoint scripts and does what tunnel mode does with names of its own: `PUBLIC_HOST=vta.hcplab.test` and
`MEDIATOR_DID` (read from the mediator's `mediator.toml`) with a Caddy front giving both names TLS from its own CA. `.test`
passes the kit's rules (only `localhost`, `local`, `home.arpa` are special-cased). There is no `HCP_SITE_ALLOW_INSECURE`
in the kit's packages (that variable is the school sites' switch in openvti-starter's `examples/hcp-schools`). The
kit's equivalent is the `netPolicy` option of `didcommConnector` (`{ allowInsecure, allowPrivate, allowHosts }`, from
`@openvtc/vti-didcomm-js`); the lab passes `{ allowPrivate: true }`. Not tested: whether the run works without it.

**F-L3. The starter's VTA entrypoint is older than the 0.100.0 image.** `vta setup --from` refuses a plaintext seed with
"hardened.enabled = true needs a secret-store backend ...; for local development only set
`VTA_HARDENED_ALLOW_INSECURE_SEED_BACKEND=1`". The lab sets it in its own compose file; the starter was not edited. Also:
the starter checkout's `pins.json` names VTA 0.97.0 (`6d37d169`) while `/srv/dev/CLAUDE.md` and the local images say
0.100.0 (`0faeda7d`); the lab uses `vta:0.100.0-0faeda7d` and `mediator:0.57.0-f00e34d5`, both already local.

**F-L4. The pinned VTA image predates part of what the kit sends.** The 0.100.0 binary serves
`hcp/grants/fetch-request/0.1` only; `fetch-request/0.2` came with VTI #3261 (after `0faeda7d`). The kit's `OpenOffer`
accepts both, but plan steps 10c/10d (Keyring sending 0.2) cannot be shown on this image. Every task the number, entry,
restart, revoke and persistent cases use (`grants/request` 0.3, `entries/create` 0.2, `elect`, `revoke`, `read-own`) is
served and worked. Advancing the pin is the starter's job (docs/PINS.md); not done.

**F-L5. Library gaps that blocked the scan cases: closed in the lab driver, not in the package.** The library has no
mediator inbox for the site's `did:peer` and no TSP carrier over a mediator. `lab/node/site.mjs` now provides both, on
`@openvtc/vti-didcomm-js` `MediatorSession` (it already has `onTspFrame` and `sendBinary`) and `@openvtc/vti-tsp-js`
(`packRouted`, `packInvite`, `packAccept`): `SiteSession` logs in to the mediator as the did:peer (`<did>#key-1`), gives an
`AnswerInbox` (connect scan) and an `OfferInbox` (one scan), a `DidcommLink`, and a `TspCarrier` that routes frames through
the mediator and accepts the VTA's relationship invite. With them 2a, 2c-didcomm, 2c-tsp and Q1 to Q3 ran and passed
(RESULTS.md). Proposed next step: move `SiteSession` into `packages/hcp` behind the `AnswerInbox`/`OfferInbox`/`TspCarrier`
interfaces (F-L8 is closed). It was not moved here: it is about 150 lines and ties the package to `vti-tsp-js` directly.

**F-L8. A DIDComm reply from the site could not carry the request's thread: CLOSED (fix/didcomm-reply-thid, merged here).** For
leg B the VTA sends the fetch over DIDComm and waits for the reply on that message's `thid`. The kit's link could not set
one, so the VTA timed out after 30 s ("a site's grant request was not fetched ... request timed out after 30s").
Fix, test first (`packages/hcp/test/replyThid.test.ts`, red commit then green): `DidcommLink.reply(type, body, thid)`
(optional); `DidcommWire` remembers the thread each inbound document arrived on and sends a `#response` document on it
(`inboundThread`, also used by `send`); the connector's `linkOf` implements `reply` with the same pack and forward as
`sendAndWait`, minus the wait; and, because the one-scan fetch arrives through the site's inbox before any wire exists,
`OfferInbox.onDocument` hands an optional `thread` to the offer, which passes it to the wire (`HcpWire.inboundThread`,
optional). A first version that only changed the wire was not enough against the real VTA (2c-didcomm still timed out): the
fetch never passed through the wire. The shared `interface` package is unchanged. Proof: 2c-didcomm passes against the real
VTA with the lab's own thread workaround removed (the lab's link is now the kit's `linkOf`). hcp 178, interface 58,
signin 58, demo-site 7 tests pass; typecheck clean.

**F-L9. The connect scan in this run used Keyring's unsigned legacy answer** (`keyring/hcp/vta-answer/1.0`, accepted by
default). The signed `hcp/grants/vta-answer/0.1` is not in the 0.100.0 image and was not exercised.

**F-L6. Rootless Docker cannot publish port 443** (`ip_unprivileged_port_start` is 1024), and a did:webvh host may carry
no port. The driver therefore remaps `*.hcplab.test:443` to `127.0.0.1:18443` in a preload (`lab/node/hook.mjs`, a
`tls.connect` wrapper that keeps the SNI and certificate name). A Rust process cannot be given that, so the connect service
(case 6) needs to run inside the lab network or on a host with the sysctl set.

**F-L7. No clock hook for persistent renewal.** The VTA image has no clock override; `[hcp]` has `renewal_horizon_days`
(whole days) and `election_window_secs` only. The 24-hour token life cannot be waited out or shortened, so renewal is not
run (case 5b).

## Level 2 (2026-12-21; stack and results in RESULTS-level2.md)

**F-L2-1. No tagged image carries a level-2 VTC; both were built from VTI main `1a3bad5f2`.** The starter pins (vta 0.100.0, vtc 0.47.0, ref
`0faeda7d`) have no `vtc setup --key-assurance`, no `pnm did-mgmt dids upgrade` and no `vtc-key-roles`. Built here as `vta:l2-1a3bad5f`
(57 min cold, 18g builder, one cargo job) and `vtc:l2-1a3bad5f` (47 min), plus `pnm` 0.89.0 (31 min). The starter's build recipe worked on main, with the Rust base set to main's `1.100.1` (the starter's `docker/vtc.Dockerfile` defaults to 1.100.0; used as a copy). The starter's pins and tags were not touched.

**F-L2-2. `vta setup` writes an empty `[crypto]` table, so appending a second `[crypto]` fails.** The key is `[crypto] posture = "hybrid"`
(vti-common `CryptoPolicyConfig`; docs/02-vta/did-webvh-update.md). The lab wrapper (`lab/stack/vta-l2-entrypoint.sh`) puts the line under the existing table. With it
set at first boot the VTA runs and its own level-1 DID stays as it was (no ML-KEM key appears): the setting applies to what is created or updated afterwards.

**F-L2-3. A level-2 VTC on a level-1 VTA: it works; what Glenn may have seen is start-up order and ACL.** Nothing blocked setup or running. Observed, each recoverable:
(a) phase 2 fails on its first try until the setup key is granted ("could not confirm that this VTA serves vta/dids/attest/0.1 (trust-task-discovery: forbidden:
DID not in ACL ...)"), the lab retries after the grant; (b) the level-2 grant must be the super-admin form (`pnm acl create --role admin --expires 1h --handoff`, no `--contexts`);
(c) at every VTC start `vta_link_unreachable` and `status_list_publication_failed` ("VTC messaging is not running yet") are logged as `security_alert`, then `vta_link_recovered` about 5 s later;
(d) docs say "The VTC does not support a level-2 VTA yet", but F-L2-4 shows it linking after the VTA was raised. No refusal of a level-1 VTA was seen. Not seen is not tested: no credential or invitation was issued.

**F-L2-4. Raising the VTA's own DID with pnm: it publishes, but the VTA drops off the mediator until the mediator restarts, and pnm does not return.** `pnm did-mgmt dids upgrade
--did <vta-did> --yes --approve` wrote log entry 2 (`keyAssurance` 2, new keys) and the VTA ended its mediator session as designed ("own keys were replaced"). The reconnect then failed
every minute with a 403 from the mediator 0.57.0: "authcrypt requires the public key of sender ...#<new key-agreement key>", so the mediator holds the old document. The VTA's REST side stayed
healthy. `docker restart` of the mediator fixed it at once, and the level-2 VTC's TSP request then reached the VTA (200). The pnm run (inside `timeout 150`) never printed its result, so its step-up
answer path did not complete over the dropped session (exit 143 from the timeout). Also: the apply needs a tty for the "Publish?" prompt (`docker run -t`), a dry run is "answer no"
and there is no flag for it, and `dids posture --did <own did> hybrid` is refused with `vta/dids:ownIdentityPostureUnsupported` (use `[crypto] posture`). Mediator 0.57.0 predates the 0.64 hybrid-envelope work; whether a newer mediator avoids the stale-document 403 was not tested.

**F-L2-5. The first admin of a VTA is its HCP management client; setting up the lab with pnm makes it ambiguous.** pnm's own did:key had to be the first admin, so the wallet
was the second and every HCP case failed with `managementClientNotConfigured` ("reason": "ambiguous"; first run, kept in the notes). `pnm hcp management-client set <wallet did>`
fixes it and is now in `lab/stack.sh` for level 2. Level 1 is unchanged.

**F-L2-6. The existing cases pass unchanged against main's VTA with `posture = "hybrid"` and a level-2 VTC beside it** (15 pass, 5 not run; the same as level 1). The claim 0.2 / prove 0.3 /
grant 0.3 refusals expected for a level-2 service do not apply to these cases: they are exchanges of the OIDC provider's `vti-oob-server`, not of the VTA's `hcp/*` tasks. They belong in a provider lab.

**F-L2-7. Mediator.** Main's `Cargo.lock` has `affinidi-messaging-mediator` 0.68.0 as a library; the standalone mediator image stayed `0.57.0-f00e34d5` and nothing in these runs required more.
The only mediator-side problem seen is F-L2-4's stale DID document.

## Level 2, re-run on VTI main 62fbf618 with mediator v0.71.1 (2026-12-22/23)

**F-L2-4 update. The stale DID document 403 is the mediator's, and a current mediator does not show it; pnm was waiting, not hung.** With mediator v0.71.1 (`f4bb0d92`, which has
`did_refresh.rs`: it re-resolves a sender's DID once when the sender key is absent from the cached document) the raise of the VTA's own DID returns in about 2 s, the VTA reconnects
at once and delivers the reply it held (#3451). With the old mediator 0.57.0 on the same VTA and pnm images the VTA gets 403 ("authcrypt requires the public key of sender") for about
5.5 min, then connects by itself; pnm waits on its own mediator session for the held reply (all threads idle) and prints success when it arrives. `await_apply` bounds the wait at
450 s with a "check pnm health / get-log" message; the first run's "never returned" was a `timeout 150` plus a mediator restart. Nothing to file against pnm. The starter's mediator pin (0.57.0) will still show it.
`dids posture <own DID> hybrid` is no longer `ownIdentityPostureUnsupported`: refused with `postureUnsupported` before the raise, accepted after it. `--yes` skips the "Publish?" prompt (the only TTY
point); there is still no dry-run flag. F-L2-2 (empty `[crypto]` table) is unchanged.

**F-L2-7 update. A current mediator.** The mediator image is now built from upstream tag v0.71.1 (VTI's own Cargo.lock has the 0.71.x test mediator since #3475; the starter pin is 0.57.0).
Its build is heavy: 4 cargo jobs were OOM-killed at an 18 GB cap (1 job: 20 min). The starter's entrypoint works unchanged with it. Level-2 cases: no difference from 0.57.0 except the 403 above.

**F-L2-8. After the VTA's own DID is raised to level 2, the kit's TSP one-scan case (2c-tsp) failed: a lab bug, fixed (2026-12-23).** The stand-in site's `keyOf` (lab/node/site.mjs) took the *first* ed25519
verification method of the VTA's document as its TSP signing key. A level-1 document has one; the level-2 document (raise to 2, `previousKeys: keep`) has the attestation key first and the `authentication` key second
(the retired keys are gone from the document), so the site checked the VTA's TSP frames against the attestation key, could not read the VTA's fetch, and the VTA's fetch timed out at 30 s
("a site's grant request was not fetched ... no answer within 30s"; the site's side showed "mediator-transport: timeout waiting for response"). The VTA's "push could not be confirmed on any transport the recipient offers"
for the did:peer was a different, ordinary push (the 2c-didcomm grant, last_via=didcomm) timing out its receipt window and is not the cause. Not a VTI bug: VTI signs TSP with the document's authentication key and keeps no stale key.
Fix: `keyOf` takes ed25519 from `authentication` and x25519 from `keyAgreement`, first-of-kind as the fallback. After it, 2c-tsp and Q1-Q3 pass on the same raised stack. Not separately re-run with `posture hybrid`; the same code path.
