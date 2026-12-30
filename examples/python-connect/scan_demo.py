#!/usr/bin/env python3
"""Connect a visitor's VTA from a code, without knowing which VTA is theirs. Standard library only.

    VTA_CONNECT_URL=http://127.0.0.1:7878 VTA_CONNECT_SECRET=... python3 scan_demo.py open
    ... python3 scan_demo.py connect

The service must run with `--scan-mediator <mediator DID>`. `open` (one scan, one approval) is the one to use;
`connect` waits for the VTA's signed answer, which no published VTA sends yet.

The code is printed as a link. With the optional `qrcode` package installed it is also drawn as a QR code in the
terminal. Nothing that arrives is used until the visitor confirms it; answering no gives the connection up.
"""

import json
import sys

from vta_connect import ConnectClient, ConnectError

PURPOSE = "https://purposes.example/travel-booking"
CATEGORY = "travel_preferences"
LABEL = "Trip planner"


def show_code(link: str, out=print) -> None:
    """The link, and a QR code of it when `qrcode` is installed."""
    out("Scan this with your wallet, or open the link:")
    out("")
    out("  " + link)
    out("")
    try:
        import qrcode  # optional: the client itself needs only the standard library
    except ImportError:
        out("(Install `qrcode` to see it as a QR code here.)")
        return
    code = qrcode.QRCode(border=2)
    code.add_data(link)
    code.print_ascii(invert=True)


def connect(client: ConnectClient, kind: str = "open", out=print, on_code=None, wait_seconds: int = 10) -> dict:
    """Show a code and follow it to a granted connection. `on_code(scan)` is called once the code is shown.

    Returns the connection, granted and not yet confirmed; raises `SystemExit` with what happened otherwise."""
    start = client.start_open_offer if kind == "open" else client.start_connect_scan
    scan = start(LABEL, [CATEGORY], [PURPOSE], ["read"])
    show_code(scan["link"], out)
    if on_code:
        on_code(scan)
    told = False
    while scan["state"] in ("waiting", "unfetched") or scan.get("grant") == "offered":
        if scan["state"] == "bound" and not told:
            told = True
            out(f"Your VTA ({scan['vta']}) has the request. Approve it in your wallet.")
        scan = client.wait_for_scan(scan["scan"], wait_seconds)
    if "connection" not in scan:
        raise SystemExit(f"not connected: {scan.get('endedReason') or scan['state']}")
    if scan["state"] == "answered":
        out(f"Your VTA ({scan['vta']}) has the request. If your wallet asks for a number, it is {scan['number']}.")
        conn = client.wait_for_grant(scan["connection"], wait_seconds)
        while conn["state"] == "pending":
            conn = client.wait_for_grant(scan["connection"], wait_seconds)
        return conn
    return next(c for c in client.connections() if c["id"] == scan["connection"])


def review(client: ConnectClient, conn: dict, ask=input, out=print) -> bool:
    """Show what arrived, for display only, and use it only if the visitor says yes."""
    out(f"Connected to {conn['vta']}. What you allowed:")
    out(json.dumps(client.read_grant(conn["id"]), indent=1))
    result = client.query(conn["id"], PURPOSE)
    out("What arrived (shown, not yet used):")
    out(json.dumps(result["entries"], indent=1))
    try:
        answer = ask("Use it? [y/N] ")
    except EOFError:
        answer = ""
    if answer.strip().lower() not in ("y", "yes"):
        client.relinquish(conn["id"])
        out("Not used. The connection is given up.")
        return False
    client.confirm(conn["id"])
    out(f"Confirmed. Connection: {conn['id']}")
    return True


def main(argv: list) -> int:
    kind = argv[0] if argv else "open"
    if len(argv) > 1 or kind not in ("open", "connect"):
        print(__doc__)
        return 2
    client = ConnectClient.from_env()
    try:
        conn = connect(client, kind)
        review(client, conn)
    except ConnectError as e:
        print(f"{e.code}: {e.message}")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
