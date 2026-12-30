# Lab case 6: the connect service and the Python example

```sh
(cd modules/connect-service && cargo build --locked)          # the real build: no fake-vta feature
npm ci && npm run build
STARTER=<openvti-starter checkout> VTA_KIT_BIN=<…>/vta-kit-connect lab/python-connect/run.sh
```

A fresh stack per transport (TSP, then DIDComm with the VTA's TSP service off), the service and the Python programs in
containers that share one network namespace (the service listens on loopback only), and the lab's stand-in wallet. It
checks: request and approve, which transport carried it, confirm, query, restart of the service, revoke, decline,
create (twice with one idempotency key) and revise, and a revocation made while the service was down.

`lab/run.sh` runs it as case 6 when `VTA_KIT_BIN` is set.

The containers default to `ubuntu:24.04` for the service (`SERVICE_IMAGE`; its glibc must be at least the build host's)
and `python:3.11-slim` (`PYTHON_IMAGE`). The result of the last run is in `lab/RESULTS.md`; a container log of the
service per transport is left under `LAB_DIR`.

## Case 6-scan: the open one scan

```sh
STARTER=<openvti-starter checkout> VTA_KIT_BIN=<…>/vta-kit-connect lab/python-connect/run-scan.sh
```

The service is started with the lab's mediator as `--scan-mediator` and is never told the VTA's DID.
`examples/python-connect/scan_demo.py` prints a link, the stand-in wallet reads it, has its VTA fetch the site's request
(`hcp/grants/fetch-request/0.1`) and approves. It checks: connect and confirm, that the code's did:peer offers TSP only, query, restart,
revocation (after a restart, while the offer listens, while the service is down), the visitor answering no, the person
declining, and that a connect scan's code opens at the real mediator and can be cancelled. A connect scan is not completed:
no published VTA sends the signed answer. `lab/run.sh` runs it after case 6, when `VTA_KIT_BIN` is set.
