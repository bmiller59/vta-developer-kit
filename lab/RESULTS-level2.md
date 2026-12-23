# Lab results, level 2 (VTI main 1a3bad5f2)

Run: 2026-12-21T23:43:46.814Z. Stack: LEVEL 2: vta:l2-1a3bad5f sha256:2b1580a04d59 and vtc:l2-1a3bad5f sha256:42b66163b25b built locally from VTI origin/main (not the starter pins; unpublished), mediator:0.57.0-f00e34d5 sha256:e5cda0400eed; VTA with [crypto] posture = hybrid; a new level-2 VTC; names vta/mediator/vtc.hcplab.test behind a Caddy front with its own CA. One Linux host, one run, a stand-in wallet (the VTA admin did:key and HCP management client), cases unchanged from the level-1 lab (task versions not updated). No phone.

**15 pass, 0 fail, 5 not run.** Every row is from this run's output; a not-run row says why.

| Id | Check | Result | Output or reason |
|---|---|---|---|
| L00 | stack: the stand-in wallet is the VTA's HCP management client and the VTA serves HCP | pass | VTA did:webvh:QmNbQZtMmtpAzPaDhuovZjbFqAHNYk..., readiness ready |
| L01 | wallet sets the person's HCP context (context-sources/set) | pass | context general set |
| 1a | connect by number: request, wallet approves, grant arrives (DIDComm, real mediator) | pass | granted, access {"categories":["preferences"],"purposes":["https://registry.trustoverip.org/dtg/purpose/task-execution/1"],"actions":["read","write"]} |
| 1b | connect by number: the wallet declines | pass | error declined |
| 4a | create entry, same idempotency key twice: one entry | pass | entry 421ebe326b50e98d8d8a2bfade670037174d5bef4e485f70; second call answered the same entry; query shows 1 |
| 4b | create entry, a different key: a second entry | pass | entries now 2 |
| 3a | confirm, then drop the client and restart on the sealed store: same grant, no new request | pass | restored 1 grant, confirmed=true, query 2 entries, files sessions.json, store sealed |
| 3b | revoke while the client is down: the next start reports the grant ended | pass | [{"state":"ended","reason":"revoked"}] |
| 5a | persistent grant: approve (no grant yet), wallet elects persistent, grant arrives with no end | pass | persistent grant, expiresAt=none, query 2 entries |
| 5b | persistent grant: token renewal at the 24-hour horizon | not-run | No VTA clock hook: the image has no clock override, and the only [hcp] knobs are renewal_horizon_days (whole days) and election_window_secs (the election window). The client renews a token when under 60 s of life remain, and the VTA's access-token life is fixed at 24 h, so renewal cannot be reached in a run. Covered only by the fake-VTA tests (VirtualClock) in packages/hcp/test/persistent.test.ts. |
| 2a | connect scan: the site's code names its did:peer, the wallet answers it through the mediator, the grant follows | pass | answer arrived at the did:peer via the real mediator; four-digit number 7498; grant granted; site log: didcomm in: https://didcomm.org/messagepickup/3.0/status from did:webvh:QmahQN6wJhurf6DtgrUy \| didcomm in: https://keyring/hcp/vta-answer/1.0 from did:key:z6MkhvSx2bPmcBSDexxPt1 |
| 2c-didcomm | open one scan (10b, TS OpenOffer), fetch-request 0.1, the site's document offers DIDComm only | pass | bound to the VTA on its leg; grant arrived, confirmed, query 2 entries; site log: didcomm in: https://didcomm.org/messagepickup/3.0/status from did:webvh:QmahQN6wJhurf6DtgrUy \| didcomm in: https://trusttasks.org/binding/didcomm/0.1/envelope from did:webvh:QmNbQZtMmtpAzPaDhuov \| didcomm in: https://didcomm.org/messagepickup/3.0/status from did:webvh:QmahQN6wJhurf6DtgrUy \| didcomm in: https://trusttasks.org/binding/didcomm/0.1/envelope from did:webvh:QmNbQZtMmtpAzPaDhuov \| didcomm in: https://trusttasks.org/binding/didcomm/0.1/envelope from did:webvh:QmNbQZtMmtpAzPaDhuov \| didcomm in: https://didcomm.org/messagepickup/3.0/status from did:webvh:QmahQN6wJhurf6DtgrUy \| didcomm in: https://d |
| 2c-tsp | open one scan (10b, TS OpenOffer), fetch-request 0.1, the site's document offers TSP and DIDComm | pass | bound to the VTA on its leg; grant arrived, confirmed, query 2 entries; site log: didcomm in: https://didcomm.org/messagepickup/3.0/status from did:webvh:QmahQN6wJhurf6DtgrUy \| tsp frame in from did:webvh:QmNbQZtMmtpAzPaDhuov \| tsp frame in from did:webvh:QmNbQZtMmtpAzPaDhuov \| tsp: relationship INVITE from the VTA to the did:peer; replying accept \| tsp document: https://trusttasks.org/spec/hcp/grants/fetch-request/0.1 \| didcomm in: https://didcomm.org/messagepickup/3.0/status from did:webvh:QmahQN6wJhurf6DtgrUy \| didcomm in: https://didcomm.org/messagepickup/3.0/status from did:webvh:QmahQN6wJhurf6DtgrUy \| tsp frame in from did:webvh:QmNbQZtMmtpAzPaDhuov \| tsp document: https://trus |
| Q1 | open question 1: does the mediator accept a TSP sign-in from a did:peer, and carry its TSP frames both ways? | pass | yes: the did:peer authenticated to the mediator (DIDComm auth challenge with its #key-1), opened the socket, received the VTA's TSP frames routed by the mediator, and sent TSP frames back (routed, via packRouted). Evidence is the 2c-tsp site log. |
| Q2 | open question 2: does TSP accept the VTA's relationship invite to a did:peer? | pass | yes: the VTA sent a relationship invite to the did:peer over TSP, the site's carrier answered with an accept, and the fetch-request then arrived over TSP (2c-tsp site log). |
| Q3 | open question 3: does the VTA resolve did:peer:2 for TSP and for proofs? | pass | yes: the VTA resolved the site's did:peer:2 to reach it (TSP and DIDComm legs both used) and verified the site's signed answer and request (the held request reached the wallet; the VTA then pushed the grant to the did:peer). |
| 2b | known-VTA one scan (plan step 10a) | not-run | The TypeScript library has no known-VTA variant: step 10d built only the open offer (docs/assumptions.md, step 10d); 10a is the Rust `offer_by_code` with `mint_site_for(vta_did)`. The open offer (2c) runs the same fetch and hand-over without the address question. Not run in TypeScript. |
| 2c-v02 | open one scan with fetch-request 0.2 (VTI #3261, 4,096-character DIDs) | not-run | The pinned image serves fetch-request 0.1 only (F-L4); the 0.1 path is what 2c-didcomm and 2c-tsp ran. The 0.2 path needs a VTA newer than 0faeda7d. |
| 6 | the connect service and the Python example against the real VTA | not-run | Not run, bounded effort stopped at design. (1) The service is not built on this machine; a release build through the heavy queue is about ten minutes once the queue is free (the queue was held by another session for most of this work). (2) The service refuses any non-loopback listen address (modules/connect-service/README.md), so inside a container its port cannot be published to the host: the Python example would have to run in the same network namespace (docker run --network container:<service>), and the local debian image has no Python. (3) The host build may not run in that image (glibc). (4) The Rust client has no private-name switch (F-L2) and its host rules, CA trust and egress policy |
| 7 | Rust vta-hcp-client e2e (hcp_e2e, VTI hcp-14): TSP and DIDComm, hold, approve, query, revoke notice, persistent, restart | not-run | not run: skipped (--skip-rust), or no hcp-14 worktree. It is a long cargo build of vta-mcp; the shared heavy-run queue can hold it for a long time. Run lab/run.sh without --skip-rust when the queue is free. |

Phone-only checks left for a person: see docs/assumptions.md, "Lab".

## The level-2 stack and what was checked by hand (2026-12-21)

Images, built locally from VTI `origin/main` `1a3bad5f204004c449356aba7a0a0a25ce0e902f` with the openvti-starter recipe (not its
pins; nothing of the starter was touched): `vta:l2-1a3bad5f` (vta-service 0.110.0, features `setup,rest,didcomm,tsp,cli-synthesis,aws-secrets,webvh,hcp`,
57 min), `vtc:l2-1a3bad5f` (vtc-service 0.57.0, 47 min), and `pnm` 0.89.0 (cargo `pnm-cli`, built with `config-session`, run in a
container on the lab network). Mediator unchanged (`mediator:0.57.0-f00e34d5`); main needed no other one for these checks (see F-L2-7).

| Check | Result | Evidence |
|---|---|---|
| New VTC from main, `vtc setup` default | level 2 | phase 2 printed `key_assurance_level=2`, `attestation_grant=written` |
| VTC DID document | pass | `keyAssurance {"level":2}`; `keyRoles` attestation 2 (Ed25519 + ML-DSA-44), operational 1, messaging 1; `assertionMethod` lists only the 2 attestation keys, `authentication` the operational key, `keyAgreement` the messaging key; services TSPTransport, DIDCommMessaging, VTCRest, VTCStatusList, TrustTaskHTTPS, SignInPortal |
| `pnm vta tasks --check vta/dids/attest/0.1` | served | listed with version 0.1 |
| `pnm did-mgmt dids list` | VTC listed as level 2, VTA-held | `"level": 2, "method": "webvh"`; the VTC's setup admin did:key is level 1 |
| Level-2 VTC on a level-1 VTA (hybrid in config) | works | setup, status lists signed through the VTA, TSP/DIDComm link up; see F-L2-3 for the start-up noise |
| `pnm did-mgmt dids upgrade --did <VTA DID>` dry run | plan shown | `retireKey` x3 (old keys become `operational`), `addKey` attestation Ed25519 + ML-DSA-44, messaging X25519, operational Ed25519, `rotateUpdateKey`, `commitUpdateKey`, `declareAssuranceLevel 2`; warnings roleKeysInBackups, noWitnesses, singleKeyRole, selfPublish; then "not a terminal" (the confirmation needs a tty; there is no `--dry-run` flag) |
| same, applied (`--yes --approve`) on the VTA's own DID | log entry 2, `keyAssurance` 2 | but see F-L2-4: pnm did not return, and the VTA lost its mediator session until the mediator restarted |
| `pnm did-mgmt dids posture --did <VTA DID> hybrid` | refused `vta/dids:ownIdentityPostureUnsupported` | "the own identity's posture is set with [crypto] posture" |
| Level-2 VTC against the raised (level-2) VTA, after a mediator restart | link works | the VTA dispatched the VTC's TSP trust task, status 200 |
| Existing 20 lab cases against the level-2 stack | 15 pass, 5 not run (this table above) | task versions NOT changed, as asked |
| Level-1 lab, `lab/run.sh --skip-rust`, same session | 15 pass, 5 not run, unchanged | same result as RESULTS.md (its Rust row skipped) |

The expected refusals of claim 0.2 / prove 0.3 / grant 0.3 did not occur here: those task versions belong to the OIDC
provider's exchange (`vti-oob-server`, #3417), which this kit lab does not drive. The kit's cases talk to the VTA's `hcp/*` tasks, which
the main VTA serves at the same versions they use. `2c-v02` (fetch-request 0.2) is still not run: its not-run text says the pinned image lacked it; main's
VTA probably serves it but the case was not changed or run.

Not run: issuing a credential or invitation through the VTC at level 2 (needs a claimed VTC admin), a second VTC set up against the
level-2 VTA, a mediator newer than 0.57.0, phone checks.

## Re-run on VTI main 62fbf618 with a current mediator (2026-12-22/23)

Stack: vta:l2-62fbf618 (vta-service 0.111.0), vtc:l2-62fbf618 (vtc-service 0.58.0), pnm 0.90.0, all from VTI `origin/main` `62fbf618c825c7021ec242962bd5ce3db45c80c9`, and
mediator:l2-62fbf618 built from upstream affinidi-messaging-mediator v0.71.1 (`f4bb0d9230e9ba2505a081adde81d442b56b669c`). Same one-host lab, same cases (task versions not updated).

**15 pass, 0 fail, 5 not run: the same as the table above, case by case** (2c-tsp, Q1-Q3 pass; 5b, 2b, 2c-v02, 6 not run for the same reasons; the Rust row is skipped at level 2).
VTC start-up still logs the `vta_link` / `status_list` security alerts for about 5 s, then recovers (FINDINGS F-L2-3 c).

The same cases run after the VTA's own DID was raised to level 2 (fresh stack, `pnm did-mgmt dids upgrade --yes --approve`), with and without `posture hybrid`: everything
passes except **2c-tsp** ("mediator-transport: timeout waiting for response") and so Q1 to Q3. Not root-caused (see FINDINGS F-L2-8).

pnm checks against this stack (details in FINDINGS F-L2-4 update):

| Check | Result |
|---|---|
| `pnm did-mgmt dids upgrade --did <VTA DID> --level 2 --yes --approve` against mediator 0.71.1 | returns in about 2 s, exit 0; no 403; the VTA reconnects at once (the mediator logs `did_refresh: sender key ... is not in the cached DID document; evicting ... and resolving it again`). Not reproduced. |
| same against mediator 0.57.0-f00e34d5 (control) | 403 "authcrypt requires the public key of sender" for about 5.5 min, then self-heals; pnm waits (bounded, 450 s) and then succeeds. Reproduced, but it is a wait. |
| `dids posture <VTA DID> hybrid` | before the raise: refused `vta/dids:postureUnsupported` (raise first); after the raise: accepted and applied. Changed. |
| dry run / TTY | no `--dry-run`; `--yes` skips the one "Publish?" prompt; without a TTY and without `--yes` the preview prints and pnm exits 1 with "not a terminal". |
| `[crypto]` in the setup output | still an empty `[crypto]` table. Reproduced. |
