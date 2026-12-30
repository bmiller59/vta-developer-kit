// Lab case 6-scan (lab/python-connect/run-scan.sh): the open one scan from Python against the lab's real VTA and mediator.
// The connect service (a real build) and scan_demo.py each run in a container on the lab network; the stand-in wallet
// reads the code the demo prints, has its VTA fetch the request, and approves, denies or revokes.
// The service is never told the VTA's DID: nothing passes `s.vtaDid` to it or to the demo.
import { execFileSync, spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import * as lab from "../node/lab.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const KIT = resolve(HERE, "../..");
const LAB_DIR = process.env.LAB_DIR;
const RUN = join(LAB_DIR, "case6-scan");
const BIN = resolve(process.env.VTA_KIT_BIN);
const SERVICE_IMAGE = process.env.SERVICE_IMAGE ?? "ubuntu:24.04";
const PYTHON_IMAGE = process.env.PYTHON_IMAGE ?? "python:3.11-slim";
const PURPOSE = "https://purposes.example/travel-booking";
const CATEGORY = "travel_preferences";
const HOLD = 30;
const TT = (p) => `https://trusttasks.org/spec/${p}`;
const isConsent = (m) => (m?.body?.type ?? m?.type) === TT("task-consent/request/0.1");
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

rmSync(RUN, { recursive: true, force: true });
for (const d of ["state", "app"]) mkdirSync(join(RUN, d), { recursive: true });
const secret = randomBytes(32).toString("base64");
const env = { ...process.env, VTA_KIT_CONNECT_SECRET: secret, VTA_CONNECT_SECRET: secret };
const docker = (...a) => execFileSync("docker", a, { env, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] });
const plain = (t) => t.replace(/\x1b\[[0-9;]*m/g, "");
const serviceLog = () => plain(execFileSync("sh", ["-c", "docker logs kitlab-connect 2>&1"], { encoding: "utf8" }));
async function serviceUp(starts) {
  for (let i = 0; i < 80; i++) {
    if (serviceLog().split("listening on").length - 1 >= starts) return;
    await wait(250);
  }
  throw new Error(`the service did not start: ${serviceLog().slice(-800)}`);
}
const asMe = `${process.getuid()}:${process.getgid()}`;

/** A Python program of the application, in the service's network namespace (the service is loopback only). */
function python(args) {
  const p = spawn("docker", ["run", "--rm", "-i", "--network", "container:kitlab-connect", "-v", `${KIT}/examples/python-connect:/ex:ro`,
    "-v", `${RUN}/app:/app`, "-w", "/app", "-e", "VTA_CONNECT_URL=http://127.0.0.1:7878", "-e", "VTA_CONNECT_SECRET",
    "-e", "PYTHONPATH=/ex", "-e", "PYTHONDONTWRITEBYTECODE=1", "-e", "PYTHONUNBUFFERED=1", PYTHON_IMAGE,
    "timeout", "200", "python3", ...args], { env });
  const run = { out: "", p };
  p.stdout.on("data", (d) => (run.out += d));
  p.stderr.on("data", (d) => (run.out += d));
  run.done = new Promise((done) => p.on("close", (code) => done({ code, out: run.out.trim() })));
  run.seen = async (re, seconds = 60) => {
    for (let i = 0; i < seconds * 10; i++) {
      const m = run.out.match(re);
      if (m) return m;
      if (p.exitCode !== null) break;
      await wait(100);
    }
    throw new Error(`the program never printed ${re}: ${run.out.slice(-600)}`);
  };
  return run;
}
const py = (code) => python(["-c", `from vta_connect import ConnectClient, ConnectError\nimport json\nc = ConnectClient.from_env()\n${code}`]).done;

/** What the application reads through a connection, by its id. */
const show = (id) => py(`
try:
    r = c.query(${JSON.stringify(id)}, ${JSON.stringify(PURPOSE)})
    print(json.dumps({"displayOnly": r["displayOnly"], "entries": [e["value"] for e in r["entries"]]}))
except ConnectError as e:
    print(e.code)`);

const steps = [];
const step = (name, ok, what) => {
  steps.push({ name, ok, what });
  console.log(`${ok ? "PASS" : "FAIL"} 6-scan ${name}: ${what}`);
  if (!ok) throw new Error(`${name} failed`);
};

const s = lab.stack();
let wallet;
/** The wallet reads the code and has its VTA fetch the site's request; then it answers the consent request. */
async function scanAndDecide(run, decision) {
  const link = (await run.seen(/https:\/\/link\.trustoverip\.org\/t#\S+/))[0];
  const code = new URLSearchParams(link.slice(link.indexOf("#") + 1));
  const fr = await wallet.task(TT("hcp/grants/fetch-request/0.1"), { requestId: code.get("_id"), sitePeerDid: code.get("_from") });
  if (fr?.payload?.code) throw new Error(`fetch refused: ${fr.payload.code}; service: ${serviceLog().slice(-600)}`);
  const m = await wallet.next(isConsent, 45);
  if (!m) throw new Error(`no consent request: ${run.out}`);
  const c = (m.body ?? m).payload;
  const r = await wallet.task(TT("task-consent/decision/0.2"), { challenge: c.challenge, payloadDigest: c.payloadDigest, decision }, "assertionMethod");
  if (r?.payload?.code) throw new Error(`decision refused: ${r.payload.code}`);
  return link;
}
/** A whole connection through the demo: scan, approve, answer its question. Returns [its output, the id]. */
async function connect(answer = "y") {
  const run = python(["/ex/scan_demo.py", "open"]);
  await scanAndDecide(run, "approve");
  await run.seen(/Use it\? \[y\/N\] /);
  const before = run.out;
  run.p.stdin.write(`${answer}\n`);
  const r = await run.done;
  return [r, r.out.match(/Confirmed\. Connection: (\S+)/)?.[1], before];
}
const grants = async () => (await wallet.task(TT("hcp/grants/list/0.1"), {})).payload?.grants ?? [];
const revokeAll = async () => {
  let n = 0;
  for (const g of await grants()) {
    const r = await wallet.task(TT("hcp/grants/revoke/0.1"), { grantId: g.grantId ?? g.id });
    if (!r?.payload?.code) n++;
  }
  return n;
};

const started = Date.now();
try {
  wallet = await lab.Wallet.open();
  const context = await wallet.task(TT("vta/contexts/create/1.0"), { id: "general", name: "General" });
  if (context?.payload?.code) throw new Error(`context: ${context.payload.code}`);
  const sources = await wallet.task(TT("hcp/context-sources/set/0.1"), { sources: [{ contextId: "general", prefixes: [], defaultCategory: "general_preferences" }] });
  if (sources?.payload?.code) throw new Error(`context sources: ${sources.payload.code}`);
  const seeder = lab.newClient();
  const h = await seeder.requestAccess({ label: "Seeder", categories: [CATEGORY], purposes: [PURPOSE], actions: ["read", "write"], target: { vta: s.vtaDid } });
  const m = await wallet.next(isConsent, 45);
  const c = (m.body ?? m).payload;
  await wallet.task(TT("task-consent/decision/0.2"), { challenge: c.challenge, payloadDigest: c.payloadDigest, decision: "approve" }, "assertionMethod");
  await seeder.waitForGrant(h.id, { timeoutSeconds: 40 });
  seeder.confirm(h.id);
  await seeder.createEntry(h.id, { category: CATEGORY, value: "Prefers aisle seats", purpose: PURPOSE, idempotencyKey: "seed1" });
  await seeder.relinquish(h.id);
  seeder.close();

  docker("run", "-d", "--name", "kitlab-connect", "--user", asMe, "--network", "hcplab_lab", "-v", `${dirname(BIN)}:/bin-kit:ro`,
    "-v", `${RUN}/state:/state`, "-v", `${LAB_DIR}/ca:/lab-ca:ro`, "-e", "SSL_CERT_FILE=/lab-ca/root.crt", "-e", "VTA_KIT_CONNECT_SECRET",
    "-e", "RUST_LOG=info", SERVICE_IMAGE, `/bin-kit/${BIN.split("/").pop()}`, "--app-name", "Trip planner", "--state-dir", "/state",
    "--scan-mediator", s.mediatorDid, "--hold-seconds", String(HOLD));
  await serviceUp(1);

  let [r, id, before] = await connect("y");
  step("one scan, approve, confirm", r.code === 0 && Boolean(id) && before.includes("Prefers aisle seats") && before.includes(s.vtaDid),
    r.code === 0 ? `connected with no VTA named; connection ${id}` : r.out.slice(-500));
  // The leg is not logged by the offer, but the site's did:peer says what it can be reached by.
  const site = new URLSearchParams(before.match(/https:\/\/link\.trustoverip\.org\/t#(\S+)/)[1]).get("_from");
  const services = site.split(".").filter((p) => p.startsWith("S")).flatMap((p) => JSON.parse(Buffer.from(p.slice(1), "base64url"))).map((x) => x.t);
  step("the site is reached over TSP only", services.length === 1 && /^(tsp|TSPTransport)$/.test(services[0]), `the services of the code's did:peer: ${services.join(", ")}`);
  r = await show(id);
  step("query", r.out.includes("Prefers aisle seats") && r.out.includes('"displayOnly": false'), r.out.slice(0, 200));
  docker("restart", "kitlab-connect");
  await serviceUp(2);
  r = await show(id);
  step("restart", r.out.includes("Prefers aisle seats") && r.out.includes('"displayOnly": false'), r.out.slice(0, 200));
  let n = await revokeAll();
  await wait(5000);
  r = await show(id);
  step("revoke after a restart", n === 1 && r.out === "revoked", `revoked ${n}; ${r.out.slice(0, 200)}`);

  [r, id] = await connect("y");
  n = await revokeAll();
  await wait(5000);
  r = await show(id);
  step("revoke while the offer listens", n === 1 && r.out === "revoked", `revoked ${n}; ${r.out.slice(0, 200)}`);

  [r, id] = await connect("y");
  docker("stop", "kitlab-connect");
  n = await revokeAll();
  docker("start", "kitlab-connect");
  await serviceUp(3);
  await wait(3000);
  r = await show(id);
  step("revoke while the service is down", n === 1 && r.out === "revoked", `revoked ${n}; ${r.out.slice(0, 200)}`);

  [r, id] = await connect("n");
  await wait(2000);
  n = await revokeAll();
  step("the visitor says no", r.code === 0 && !id && r.out.includes("given up") && n === 0,
    `grants still revocable at the VTA: ${n}; ${r.out.slice(-120)}`);

  const run = python(["/ex/scan_demo.py", "open"]);
  await scanAndDecide(run, "deny");
  const t = Date.now();
  r = await run.done;
  step("the person declines", r.code === 1 && /not connected: /.test(r.out), `after ${Math.round((Date.now() - t) / 1000)} s: ${r.out.split("\n").pop()}`);

  r = await py(`
s = c.start_connect_scan("Trip planner", [${JSON.stringify(CATEGORY)}], [${JSON.stringify(PURPOSE)}])
w = c.wait_for_scan(s["scan"], 5)
x = c.cancel_scan(s["scan"])
print(w["state"], x["state"], s["link"][:40])`);
  step("a connect scan opens at the real mediator and cancels", r.code === 0 && r.out.startsWith("waiting cancelled "), r.out.slice(0, 200));
} catch (e) {
  if (!steps.some((x) => !x.ok)) {
    steps.push({ name: "stopped", ok: false, what: String(e?.message ?? e).slice(0, 900) });
    console.log(`FAIL 6-scan stopped: ${String(e?.message ?? e).slice(0, 900)}`);
  }
} finally {
  try {
    writeFileSync(join(RUN, "service.log"), serviceLog());
    docker("rm", "-f", "kitlab-connect");
  } catch {}
  wallet?.close();
}

const failed = steps.filter((x) => !x.ok);
const row = {
  id: "6-scan",
  title: "the open one scan from Python against the real VTA, over TSP",
  status: failed.length || !steps.length ? "fail" : "pass",
  detail: steps.map((x) => `${x.name}: ${x.ok ? "pass" : "FAIL " + x.what}`).join("; "),
  seconds: Math.round((Date.now() - started) / 100) / 10,
};
const out = process.env.OUT;
const rows = existsSync(out) ? JSON.parse(readFileSync(out, "utf8")).filter((x) => x.id !== row.id) : [];
writeFileSync(out, JSON.stringify([...rows, row], null, 2));
process.exit(row.status === "pass" ? 0 : 1);
