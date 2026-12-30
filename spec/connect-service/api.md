# The connect service's local API (version 0.1, draft)

Normative for the connect service (`modules/connect-service`) and for any client of it. Source: design note
`native-hcp-developer.md` section 3.6 (the note wins). The service offers the SDK interface (`spec/interface.md`) as JSON
over loopback, for a language with no native library. **A supported language is one that has a native library** (note
section 3.1, rule 7): until the Python Trust Tasks library exists, Python applications use this service
(`examples/python-connect`), and when it exists they move to the native client.

**Proof stops at the service.** The service talks to the person's VTA over TSP or DIDComm and holds the client identity,
the grant handles and the access tokens. The application trusts what the service says; nothing the VTA signed reaches it.
**A person's keys stay in their VTA.**

## Transport and authentication

- `POST /v1/<operation>`, one per operation of `spec/operations.json`, plus `onEvent`. JSON object in (an empty body is
  `{}`), JSON object out, `Content-Type: application/json`. Bodies are at most 64 KiB.
- **Loopback only.** The service refuses to start on an address that is not loopback (`127.0.0.0/8`, `::1`; not
  `0.0.0.0`), and refuses a request whose `Host` is not a loopback name or address (a browser page that rebinds a name).
- **Every call carries `Authorization: Bearer <secret>`**, the secret the operator configured (at least 24 characters). A
  missing or wrong secret is `401` with `{"error": {"code": "unauthorized", ...}}`, the same answer whichever it was. The
  secret is compared in constant time and is never logged.
- The application's name comes from the service's configuration (`--app-name`): it is what the service reports in
  `discover`, and the source it gives to what the application writes. A connection's `label` is the caller's, as in the
  interface (a request with no `label` is `malformed-request`); the library keeps no label with a grant, so a connection
  restored after a restart carries the configured name as its `label`.

## Operations

The body is the interface's input with the connection named in `connection` (the `id` of a `ConnectionInfo`):

| Operation | Body | Result |
|---|---|---|
| `requestAccess` | `AccessRequest` (`target.vta`, `label`, `categories`, `purposes`, `actions`) | `ConnectionInfo` |
| `requestAccessPersistent` | as `requestAccess` (`grantType` absent or `persistent`) | `ConnectionInfo` |
| `waitForGrant` | `connection`, `timeoutSeconds?` (default 30, at most 120) | `ConnectionInfo` |
| `query` | `connection`, `category?`, `purpose` | `QueryResult` |
| `getEntry` | `connection`, `ref`, `purpose` | `EntryResult` |
| `createEntry` | `connection`, `category`, `value`, `purpose`, `idempotencyKey` | `Entry` |
| `reviseEntry` | `connection`, `ref`, `value`, `purpose`, `expectedVersion` | `Entry` |
| `withdrawEntry` | `connection`, `ref`, `purpose` | `{}` |
| `readGrant` | `connection` | `GrantInfo` |
| `relinquish` | `connection` | `{}` |
| `reportSharing` | `connection`, `entryRef`, `recipient`, `purpose` | `{}` |
| `confirm` | `connection` | `ConnectionInfo` |
| `connections` | `{}` | `{"connections": [ConnectionInfo]}` |
| `startConnectScan` | `label`, `categories`, `purposes`, `actions`, `lifetimeSeconds?` (1 to 600, default 600) | `Scan` |
| `startOpenOffer` | as `startConnectScan` | `Scan` |
| `waitForScan` | `scan`, `timeoutSeconds?` (default 30, at most 120) | `Scan` |
| `cancelScan` | `scan` | `Scan` |
| `discover` | `{}` | what the service is, its operations, and `proofStopsAt: "service"` (note section 3.1, rule 6) |
| `onEvent` | `after?`, `waitSeconds?` (at most 30) | `{"events": [Event], "cursor": n}` |

The rules of `spec/interface.md` hold as written: a new connection is unconfirmed, and until `confirm` reads are display
only and writes fail `not-connected` (reason `unconfirmed`) with nothing sent to the VTA; errors carry one fixed message;
a request outside the grant is `scope-denied` whatever the reason.

**Grants to keep.** `requestAccess` is temporary only, as in the interface: `grantType: "persistent"` there is
`not-supported`. `requestAccessPersistent` is one operation beside the interface, as the TypeScript client's
`requestAccessPersistent`. The person decides separately whether to keep the grant. A kept one has `persistent: true` on
its `ConnectionInfo`, no `expiresAt` unless the grant names an end (neither has `readGrant`'s result), and its token is
renewed by the service with the client's key, with a `renewed` event. One they did not keep is an ordinary temporary
grant.

**Events.** `onEvent` is a cursor, not a callback. With no `after`, it starts a subscription: `{"events": [], "cursor": n}`.
With `after: n` it answers the events after `n` (waiting up to `waitSeconds` for one) and the cursor to ask from next. An
event is `{type, connection, directive?}` with `connection` the id. The service keeps the last 1000. A connection has one
terminal event (`revoked` or `expired`).

**Errors.** A failure is `{"error": {"code", "message", "reason"?, "retryAfter"?}}` with the interface's code and its fixed
message. The HTTP status is a convenience: `400` malformed-request, `403` scope-denied, `409` conflict codes and
not-connected, `410` ended connections (declined, expired, revoked) and invalid-token, `429` rate-limited, `501`
not-supported and unsupported-version, `502` unreachable, `503` the rest. A caller reads the `code`.

**No token.** No response and no log line holds an access token, a client key or the secret. The service logs the
operation name and the outcome, never a body.

## Restarts

The service keeps each client identity and each granted connection sealed in its state directory, written before a grant
is reported as granted. After a restart a kept connection is back under the **same id**, with its confirmed state. Before
it is served from, the service asks the VTA about it (`read-own`), so a revocation made while it was down ends the
connection. A request still undecided when the service stopped is not kept: the application asks again. A grant past its
end reads as `expired`.

## Connecting from a code

For an application that does not know the person's VTA. The two starting operations take **no `target`** (one is
`malformed-request`); the VTA is the one that answers. They are offered only by a service started with
`--scan-mediator <DID>`, its own mediator, where the code's `did:peer` is reached; without it they are `not-supported`, and
`discover` lists neither them nor `scans`. A scan asks for a temporary grant only (`grantType: "persistent"` is
`not-supported`). Each scan has its own client identity and sealed grant store.

A `Scan` is `{"scan", "kind", "link", "expiresAt", "state", "vta"?, "connection"?, "number"?, "grant"?, "endedReason"?}`.
The application shows `link` as a QR code or a link. `expiresAt` is in seconds since the epoch.

**The connect scan** (`startConnectScan`, `kind: "connect"`). `state`: `waiting`, `answered`, `expired`, `cancelled`.
The VTA answers with its identity (`hcp/grants/vta-answer/0.1`, signed by it; the library checks it, and ignores what it
cannot prove), and the service sends the grant request to that VTA. An `answered` scan has `vta`, `connection` (an ordinary
pending connection: `waitForGrant` it) and `number`, the four-digit match number of the links specification, to show to a
person whose wallet asks for it. A "no" reads `declined`, whether the person declined or typed a wrong number: the library
carries only the VTA's refusal code. **No published VTA sends the signed answer yet** (`docs/KNOWN-LIMITS.md`).

**The open one scan** (`startOpenOffer`, `kind: "open"`). `state`: `unfetched`, `bound`, `expired`, `cancelled`. The VTA
fetches the request from the code, the person approves once, and the VTA pushes the grant. A `bound` scan has `vta` and
`grant`: `offered` (not approved yet), `granted` (with `connection`) or `ended` (with `endedReason`: `no-push`, `expired`,
`declined` or `revoked`). A VTA that pushes nothing for a "no" leaves the grant `offered` until the service ends it as
`expired`, `--hold-seconds` plus 60 seconds after the fetch.

Call `waitForScan` again while the state is `waiting` or `unfetched`, or `bound` with the grant `offered`. The connection
that comes of a scan is **unconfirmed**, like every other: reads are for display only and writes are refused until
`confirm`. `relinquish` ends it. `cancelScan` withdraws a code, fetched or not, and changes nothing once a connect scan's
request is being sent or a connection is made. A person who approves a withdrawn (or ended) open scan leaves a grant at
their VTA that reaches nobody, until it ends or they revoke it. At most 8 codes are open at once (`subject-unavailable` beyond that). A code not yet used
does not survive a restart of the service; a granted connection does.

## What is not here

- A wrong match number is not told apart from a "no" (`declined`): the Rust library does not carry the VTA's reason.
- `rate-limited`'s `retryAfter` is not reported: the Rust library does not carry the VTA's value through its error
  (`docs/assumptions.md`, S13-6).
