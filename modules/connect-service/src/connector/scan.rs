//! Connections that start with a code, for an application that does not know the person's VTA: the **connect scan**
//! (`vta_hcp_client::ConnectScan`, the VTA's signed answer comes to the site's `did:peer`, then the grant request goes
//! to that VTA) and the **open one scan** (`vta_hcp_client::OpenOffer`, the VTA fetches the request from the site and
//! pushes the grant). The names and states follow the kit's TypeScript `startConnectScan` and `startOpenOffer`.
//!
//! Every check on what arrives is the library's. A scan needs a mediator of the service's own (`--scan-mediator`), and
//! each scan has its own client identity and its own sealed grant store, so one never reads another's grants.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};
use tokio::sync::Notify;
use tokio::task::JoinHandle;
use vta_hcp_client::connect_scan::{AnswerInbox, DidDocuments, MediatorInbox, ResolverDocuments, Verdict};
use vta_hcp_client::vta_sdk::did_secrets::DidSecretsBundle;
use vta_hcp_client::vta_sdk::trust_task_proof::TrustTaskVmResolver;
use vta_hcp_client::{
    ClientSecrets, ConnectScan, GrantStatus, GrantStore, HcpConfig, OpenHost, OpenOffer, OpenRequest, OpenStatus,
    host_rules,
};
use vta_kit_interface::{AccessRequest, ErrorCode, GrantType, HcpError, Reason};

use super::{
    Connector, Ended, Meta, Sink, check_access, end_of, grant_request, lib_to_kit, malformed, need, parse, str_of,
    unavailable,
};

const SCAN_INDEX: &str = "connect-service:scans";
/// How many codes may be open at once: each holds a session at the mediator.
const MAX_LIVE: usize = 8;
/// How many finished scans are remembered.
const MAX_REMEMBERED: usize = 200;
/// The longest a code stays open (the links specification).
const MAX_LIFETIME: u64 = 600;
/// What an open scan waits past the hold for a grant the person approved at its end.
const PUSH_GRACE_MS: u64 = 60_000;
const STEP: Duration = Duration::from_secs(2);

/// What a scan needs that a named VTA does not.
#[derive(Clone)]
pub struct ScanSettings {
    /// The service's own mediator (a DID): where a scan's site is reached. None: no new scan is started.
    pub mediator: Option<String>,
    /// Where each scan's grants are kept, a directory for each.
    pub dir: PathBuf,
    /// The key that seals them.
    pub seal: [u8; 32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Connect,
    Open,
}

enum Phase {
    /// The code is shown and nothing acceptable has arrived.
    Waiting,
    /// The connect scan's answer was taken and the request is on its way.
    Answering,
    /// The connect scan's request was sent: the connection is pending, or as the VTA answered it.
    Answered {
        vta: String,
        connection: String,
    },
    /// The open scan's code was fetched. No grant and no reason: the person has not approved yet.
    Bound {
        vta: String,
        since_ms: u64,
        connection: Option<String>,
        ended: Option<&'static str>,
    },
    Failed(HcpError),
    Expired,
    Cancelled,
}

impl Phase {
    /// Still holding, or about to hold, something open.
    fn live(&self) -> bool {
        matches!(
            self,
            Self::Waiting
                | Self::Answering
                | Self::Bound {
                    connection: None,
                    ended: None,
                    ..
                }
        )
    }
}

/// One of the `MAX_LIVE` places, held while a scan is set up; given back when dropped.
struct Slot<'a>(&'a AtomicUsize);

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

pub(super) struct Scan {
    id: String,
    kind: Kind,
    link: String,
    number: Option<String>,
    expires_at: u64,
    started_ms: u64,
    phase: Mutex<Phase>,
    changed: Notify,
    task: Mutex<Option<JoinHandle<()>>>,
    /// An open scan's offer. It reads what the VTA sends for as long as the connection lives.
    offer: Mutex<Option<Arc<OpenOffer>>>,
}

impl Scan {
    fn phase(&self) -> std::sync::MutexGuard<'_, Phase> {
        self.phase.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn offer(&self) -> Option<Arc<OpenOffer>> {
        self.offer.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Move on from a phase that is still live; false when something else ended it first.
    fn settle(&self, next: Phase) -> bool {
        let mut phase = self.phase();
        if !phase.live() {
            return false;
        }
        *phase = next;
        drop(phase);
        self.changed.notify_waiters();
        true
    }

    /// What the caller is told, by the names of the TypeScript `ScanState` and `OpenStatus`.
    fn view(&self) -> Value {
        let kind = match self.kind {
            Kind::Connect => "connect",
            Kind::Open => "open",
        };
        let mut out = json!({ "scan": self.id, "kind": kind, "link": self.link, "expiresAt": self.expires_at });
        let phase = self.phase();
        out["state"] = json!(match &*phase {
            Phase::Waiting if self.kind == Kind::Open => "unfetched",
            Phase::Waiting | Phase::Answering => "waiting",
            Phase::Answered { .. } => "answered",
            Phase::Bound { .. } => "bound",
            Phase::Expired => "expired",
            Phase::Cancelled | Phase::Failed(_) => "cancelled",
        });
        match &*phase {
            Phase::Answered { vta, connection } => {
                out["vta"] = json!(vta);
                out["connection"] = json!(connection);
                // Shown once the request is out: the person may be asked to type it.
                out["number"] = json!(self.number);
            }
            Phase::Bound {
                vta, connection, ended, ..
            } => {
                out["vta"] = json!(vta);
                out["grant"] = json!(match (connection, ended) {
                    (Some(_), _) => "granted",
                    (None, Some(_)) => "ended",
                    (None, None) => "offered",
                });
                if let Some(c) = connection {
                    out["connection"] = json!(c);
                }
                if let Some(why) = ended {
                    out["endedReason"] = json!(why);
                }
            }
            _ => {}
        }
        out
    }
}

/// What the application asks, from a scan's body: as `requestAccess`, with no target (the VTA is the one that answers).
fn scan_request(body: &Value) -> Result<(AccessRequest, u64), HcpError> {
    let mut object = body.as_object().cloned().ok_or_else(malformed)?;
    if object.contains_key("target") {
        return Err(malformed());
    }
    let lifetime = match object.remove("lifetimeSeconds") {
        None => MAX_LIFETIME,
        Some(v) => v
            .as_u64()
            .filter(|s| (1..=MAX_LIFETIME).contains(s))
            .ok_or_else(malformed)?,
    };
    object.insert("target".into(), json!({ "vta": "-" }));
    let request: AccessRequest = parse(&Value::Object(object))?;
    check_access(&request)?;
    if request.grant_type == Some(GrantType::Persistent) {
        return Err(HcpError::new(ErrorCode::NotSupported));
    }
    Ok((request, lifetime))
}

fn new_scan_id() -> String {
    format!("scan-{}", &uuid::Uuid::new_v4().simple().to_string()[..16])
}

fn scan_key(id: &str) -> String {
    format!("scan:{id}")
}

impl Connector {
    /// Keep scans in `settings`, and start them when it names a mediator.
    pub fn with_scans(self: Arc<Self>, settings: ScanSettings) -> Arc<Self> {
        match Arc::try_unwrap(self) {
            Ok(mut me) => {
                me.scan_settings = Some(settings);
                Arc::new(me)
            }
            Err(_) => panic!("with_scans is called before the connector is shared"),
        }
    }

    /// Whether a new scan can be started.
    pub fn scans_offered(&self) -> bool {
        self.scan_mediator().is_some()
    }

    fn scan_mediator(&self) -> Option<&str> {
        self.scan_settings.as_ref().and_then(|s| s.mediator.as_deref())
    }

    fn scan_records(&self, id: &str) -> Result<Arc<vta_hcp_client::vta_sdk::session::RecordStore>, HcpError> {
        let settings = self.scan_settings.as_ref().ok_or_else(unavailable)?;
        Ok(Arc::new(Self::records(settings.dir.join(id), settings.seal)))
    }

    #[cfg(feature = "fake-vta")]
    fn fake_wire(&self, did: &str) -> Option<Arc<dyn vta_hcp_client::HcpWire>> {
        self.wires.as_ref().and_then(|f| f("", did))
    }

    fn scan_index(&self) -> Vec<String> {
        self.records
            .get(SCAN_INDEX)
            .ok()
            .flatten()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    fn write_scan_index(&self, ids: &[String]) -> bool {
        serde_json::to_vec(ids).is_ok_and(|b| self.records.put(SCAN_INDEX, &b).is_ok())
    }

    /// Keep a scan's own identity, sealed, so its grant is used again after a restart.
    fn keep_scan(&self, id: &str, vta: &str, secrets: &Value) -> bool {
        let mut record = secrets.clone();
        record["vta"] = json!(vta);
        let kept = serde_json::to_vec(&record)
            .is_ok_and(|b| self.records.put(&format!("connect-service:scan:{id}"), &b).is_ok());
        let _index = self.scan_index_lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut ids = self.scan_index();
        if !ids.iter().any(|x| x == id) {
            ids.push(id.to_owned());
        }
        kept && self.write_scan_index(&ids)
    }

    fn forget_scan(&self, id: &str) {
        self.records.remove(&format!("connect-service:scan:{id}"));
        {
            let _index = self.scan_index_lock.lock().unwrap_or_else(|e| e.into_inner());
            let mut ids = self.scan_index();
            ids.retain(|x| x != id);
            let _ = self.write_scan_index(&ids);
        }
        if let Some(s) = &self.scan_settings {
            let _ = std::fs::remove_dir_all(s.dir.join(id));
        }
    }

    fn scan_record(&self, id: &str) -> Option<Value> {
        let bytes = self.records.get(&format!("connect-service:scan:{id}")).ok().flatten()?;
        serde_json::from_slice(&bytes).ok()
    }

    /// The configuration of a kept scan's client.
    pub(super) fn scan_config(&self, id: &str) -> Result<HcpConfig, HcpError> {
        let record = self.scan_record(id).ok_or_else(unavailable)?;
        let vta = str_of(&record, "vta").ok_or_else(unavailable)?;
        let secrets = match record.get("bundle") {
            Some(b) => {
                ClientSecrets::Bundle(serde_json::from_value::<DidSecretsBundle>(b.clone()).map_err(|_| unavailable())?)
            }
            None => ClientSecrets::did_key(
                str_of(&record, "did").ok_or_else(unavailable)?,
                str_of(&record, "key").ok_or_else(unavailable)?,
            ),
        };
        Ok(HcpConfig::new(secrets, vta)
            .with_observer(Arc::new(Sink(self.events.clone())))
            .with_grant_store(GrantStore::new(self.scan_records(id)?, vta)))
    }

    /// Take back the grants of earlier runs' scans. One with no grant left is forgotten with its keys.
    pub(super) async fn restore_scans(&self) {
        for id in self.scan_index() {
            let vta = self.scan_record(&id).and_then(|r| str_of(&r, "vta").map(str::to_owned));
            let (Some(vta), Ok(records)) = (vta, self.scan_records(&id)) else {
                continue;
            };
            if GrantStore::new(records.clone(), vta.as_str()).load_all().is_empty() {
                self.forget_scan(&id);
                continue;
            }
            let key = scan_key(&id);
            if let Ok(client) = self.client_for(&key).await {
                self.take_back(&key, &vta, &client, records).await;
            }
        }
    }

    fn scan(&self, id: &str) -> Result<Arc<Scan>, HcpError> {
        self.scans
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .cloned()
            .ok_or_else(|| HcpError::not_connected(Reason::UnknownConnection))
    }

    /// Room for one more code, forgetting the oldest finished scans.
    fn make_room(&self) -> Result<Slot<'_>, HcpError> {
        let mut scans = self.scans.lock().unwrap_or_else(|e| e.into_inner());
        let live = scans.values().filter(|s| s.phase().live()).count();
        if live + self.scans_starting.load(Ordering::SeqCst) >= MAX_LIVE {
            return Err(unavailable());
        }
        while scans.len() >= MAX_REMEMBERED {
            // A granted open scan stays while its offer is what reads the VTA's notices.
            let oldest = scans
                .values()
                .filter(|s| {
                    !s.phase().live()
                        && !(matches!(
                            &*s.phase(),
                            Phase::Bound {
                                connection: Some(_),
                                ..
                            }
                        ) && s.offer().is_some())
                })
                .min_by_key(|s| s.started_ms)
                .map(|s| s.id.clone());
            let Some(id) = oldest else { break };
            scans.remove(&id);
        }
        self.scans_starting.fetch_add(1, Ordering::SeqCst);
        Ok(Slot(&self.scans_starting))
    }

    /// The scan takes over the place `slot` held, under the one lock, so it is never counted twice or not at all.
    fn add_scan(&self, scan: Arc<Scan>, slot: Slot<'_>) {
        let mut scans = self.scans.lock().unwrap_or_else(|e| e.into_inner());
        scans.insert(scan.id.clone(), scan);
        drop(slot);
    }

    // ── The connect scan ────────────────────────────────────────────────────

    pub(super) async fn start_connect_scan(self: &Arc<Self>, body: &Value) -> Result<Value, HcpError> {
        let mediator = self
            .scan_mediator()
            .ok_or_else(|| HcpError::new(ErrorCode::NotSupported))?
            .to_owned();
        let (request, lifetime) = scan_request(body)?;
        let slot = self.make_room()?;
        let site = ClientSecrets::mint_site(&mediator).map_err(|e| lib_to_kit(&e))?;
        let scan = ConnectScan::new(
            site.did(),
            &request.label,
            SystemTime::now(),
            Duration::from_secs(lifetime),
        )
        .map_err(|e| lib_to_kit(&e))?
        .shown_on_site();
        let link = scan.vta_ask_link().map_err(|e| lib_to_kit(&e))?;
        let (inbox, docs, resolver) = self.listen(&site, &mediator).await?;
        let entry = Arc::new(Scan {
            id: new_scan_id(),
            kind: Kind::Connect,
            link,
            number: Some(scan.match_number()),
            expires_at: self.clock.now_ms() / 1000 + lifetime,
            started_ms: self.clock.now_ms(),
            phase: Mutex::new(Phase::Waiting),
            changed: Notify::new(),
            task: Mutex::default(),
            offer: Mutex::default(),
        });
        self.add_scan(entry.clone(), slot);
        let task = tokio::spawn(run_connect(
            self.clone(),
            entry.clone(),
            scan,
            inbox,
            docs,
            resolver,
            request,
        ));
        *entry.task.lock().unwrap_or_else(|e| e.into_inner()) = Some(task);
        Ok(entry.view())
    }

    /// The site's inbox at its mediator, and what reads an answer's documents and proof.
    async fn listen(
        &self,
        site: &ClientSecrets,
        mediator: &str,
    ) -> Result<(Box<dyn Inbox>, Arc<dyn DidDocuments>, TrustTaskVmResolver), HcpError> {
        #[cfg(feature = "fake-vta")]
        if let Some(wire) = self.fake_wire(site.did()) {
            return Ok((
                Box::new(crate::fake::FakeInbox(wire)),
                Arc::new(crate::fake::FakeDocuments),
                TrustTaskVmResolver::did_key_only(),
            ));
        }
        let inbox = MediatorInbox::connect(site, mediator)
            .await
            .map_err(|_| HcpError::new(ErrorCode::Unreachable))?;
        let resolver = vta_hcp_client::vta_sdk::resolver::shared_did_resolver_from_env()
            .await
            .map_err(|_| unavailable())?;
        Ok((
            Box::new(inbox),
            Arc::new(ResolverDocuments(Some(resolver.clone()))),
            TrustTaskVmResolver::from_optional(Some(resolver)),
        ))
    }

    /// Send the grant request to the VTA that answered, on the scan's thread, as the scan's grant client.
    async fn request_after_answer(
        self: &Arc<Self>,
        entry: &Scan,
        scan: &ConnectScan,
        vta: &str,
        request: &AccessRequest,
    ) -> Result<String, HcpError> {
        let mut config = scan.config_for(vta);
        let ClientSecrets::DidKey { did, key_multibase } = &config.client else {
            return Err(unavailable());
        };
        if !self.keep_scan(&entry.id, vta, &json!({ "did": did, "key": key_multibase })) {
            tracing::error!("the client identity could not be kept");
            return Err(unavailable());
        }
        config.observer = Some(Arc::new(Sink(self.events.clone())));
        config.grant_store = Some(GrantStore::new(self.scan_records(&entry.id)?, vta));
        let key = scan_key(&entry.id);
        let client = self.new_client(config)?;
        self.clients.lock().await.insert(key.clone(), client.clone());
        let requested_ms = self.clock.now_ms();
        let status = scan
            .request_access_via(&client, grant_request(request))
            .await
            .map_err(|e| lib_to_kit(&e))?;
        let id = status.handle().to_owned();
        self.metas.lock().unwrap_or_else(|e| e.into_inner()).insert(
            id.clone(),
            Meta {
                vta: vta.to_owned(),
                key,
                label: request.label.clone(),
                requested_ms,
                end_ms: None,
                ended: matches!(status, GrantStatus::Ended { .. }).then_some(Ended::Denied),
                seen_directives: Default::default(),
            },
        );
        Ok(id)
    }

    // ── The open one scan ───────────────────────────────────────────────────

    pub(super) async fn start_open_offer(self: &Arc<Self>, body: &Value) -> Result<Value, HcpError> {
        let mediator = self
            .scan_mediator()
            .ok_or_else(|| HcpError::new(ErrorCode::NotSupported))?
            .to_owned();
        let (request, lifetime) = scan_request(body)?;
        let slot = self.make_room()?;
        let site = ClientSecrets::mint_site(&mediator).map_err(|e| lib_to_kit(&e))?;
        let ClientSecrets::Bundle(bundle) = &site else {
            return Err(unavailable());
        };
        let secrets = json!({ "bundle": serde_json::to_value(bundle).map_err(|_| unavailable())? });
        let id = new_scan_id();
        let records = self.scan_records(&id)?;
        // Called once, when a fetch names the VTA: the identity is kept before any grant can be.
        let host = {
            let (me, id) = (Arc::downgrade(self), id.clone());
            OpenHost::new()
                .with_observer(Arc::new(Sink(self.events.clone())))
                .with_grant_store(move |vta| {
                    if let Some(me) = me.upgrade()
                        && !me.keep_scan(&id, vta, &secrets)
                    {
                        tracing::warn!(
                            "a scan's identity could not be kept; after a restart the person connects again"
                        );
                    }
                    GrantStore::new(records.clone(), vta)
                })
        };
        let open = OpenRequest::new(
            request.label.clone(),
            grant_request(&request),
            Duration::from_secs(lifetime),
        );
        let offer = self.open_offer(site, &mediator, open, host).await?;
        let link = offer.code().link().map_err(|e| lib_to_kit(&e))?;
        let entry = Arc::new(Scan {
            id,
            kind: Kind::Open,
            link,
            number: None,
            expires_at: self.clock.now_ms() / 1000 + lifetime,
            started_ms: self.clock.now_ms(),
            phase: Mutex::new(Phase::Waiting),
            changed: Notify::new(),
            task: Mutex::default(),
            offer: Mutex::new(Some(offer.clone())),
        });
        self.add_scan(entry.clone(), slot);
        let task = tokio::spawn(run_open(self.clone(), entry.clone(), offer, request.label));
        *entry.task.lock().unwrap_or_else(|e| e.into_inner()) = Some(task);
        Ok(entry.view())
    }

    async fn open_offer(
        &self,
        site: ClientSecrets,
        mediator: &str,
        request: OpenRequest,
        host: OpenHost,
    ) -> Result<Arc<OpenOffer>, HcpError> {
        #[cfg(feature = "fake-vta")]
        if let Some(wire) = self.fake_wire(site.did()) {
            let offer = OpenOffer::with_wire(
                site,
                wire.clone(),
                request,
                TrustTaskVmResolver::did_key_only(),
                Arc::new(crate::fake::FakeDocuments),
                host,
            )
            .map_err(|e| lib_to_kit(&e))?;
            crate::fake::pump_offer(&offer, wire);
            return Ok(offer);
        }
        OpenOffer::connect(site, mediator, request, None, host)
            .await
            .map_err(|e| match lib_to_kit(&e) {
                e if e.code == ErrorCode::MalformedRequest => e,
                _ => HcpError::new(ErrorCode::Unreachable),
            })
    }

    /// The pushed grant as a connection: unconfirmed, like every other. The library hands over its client once the
    /// offer is marked confirmed; the interface's rule (reads for display only, no writes, until `confirm`) is this
    /// service's, held on the client's own confirmed flag, which is still false.
    async fn take_grant(&self, entry: &Scan, offer: &OpenOffer, vta: &str, label: &str) -> Result<String, HcpError> {
        offer.confirm().await.map_err(|e| lib_to_kit(&e))?;
        let (client, handle) = offer.confirmed().await.map_err(|e| lib_to_kit(&e))?;
        let key = scan_key(&entry.id);
        self.clients.lock().await.insert(key.clone(), client);
        self.metas.lock().unwrap_or_else(|e| e.into_inner()).insert(
            handle.clone(),
            Meta {
                vta: vta.to_owned(),
                key,
                label: label.to_owned(),
                requested_ms: self.clock.now_ms(),
                end_ms: None,
                ended: None,
                seen_directives: Default::default(),
            },
        );
        Ok(handle)
    }

    // ── Waiting and ending ──────────────────────────────────────────────────

    /// End a code whose time is up, or an approval that did not come within the hold.
    fn expire(&self, scan: &Scan) {
        let now = self.clock.now_ms();
        let mut phase = scan.phase();
        match &mut *phase {
            Phase::Waiting if now / 1000 >= scan.expires_at => *phase = Phase::Expired,
            Phase::Bound {
                since_ms,
                connection: None,
                ended: ended @ None,
                ..
            } if now.saturating_sub(*since_ms) >= self.hold_ms + PUSH_GRACE_MS => *ended = Some("expired"),
            _ => return,
        }
        drop(phase);
        scan.changed.notify_waiters();
    }

    pub(super) async fn sweep_scans(&self) {
        let all: Vec<Arc<Scan>> = self
            .scans
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .cloned()
            .collect();
        for scan in all {
            self.expire(&scan);
            self.close_spent_offer(&scan).await;
        }
    }

    /// Stop listening for an open scan whose connection is over (given up, revoked or expired): nothing more can come.
    async fn close_spent_offer(&self, scan: &Scan) {
        let connection = match &*scan.phase() {
            Phase::Bound {
                connection: Some(c), ..
            } => c.clone(),
            _ => return,
        };
        let over = self
            .metas
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&connection)
            .is_some_and(|m| m.ended.is_some());
        if !over {
            return;
        }
        let offer = scan.offer.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(offer) = offer {
            offer.shutdown().await;
        }
    }

    pub(super) async fn wait_for_scan(&self, body: &Value) -> Result<Value, HcpError> {
        let scan = self.scan(need(body, "scan")?)?;
        let timeout = body
            .get("timeoutSeconds")
            .and_then(Value::as_u64)
            .unwrap_or(30)
            .min(120);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(timeout);
        loop {
            let changed = scan.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            self.expire(&scan);
            let moving = match &*scan.phase() {
                Phase::Failed(e) => return Err(e.clone()),
                p => p.live(),
            };
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            if !moving || left.is_zero() {
                return Ok(scan.view());
            }
            let _ = tokio::time::timeout(left.min(Duration::from_secs(1)), changed).await;
        }
    }

    /// Withdraw a code, fetched or not: an approval given after that reaches nobody. One already answered or granted is a
    /// connection, and is ended with `relinquish`.
    pub(super) async fn cancel_scan(&self, body: &Value) -> Result<Value, HcpError> {
        let scan = self.scan(need(body, "scan")?)?;
        if !matches!(&*scan.phase(), Phase::Answering) {
            scan.settle(Phase::Cancelled);
        }
        Ok(scan.view())
    }

    /// Close every code's session. A kept grant stays kept.
    pub(super) async fn stop_scans(&self) {
        let all: Vec<Arc<Scan>> = self
            .scans
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .cloned()
            .collect();
        for scan in all {
            if let Some(task) = scan.task.lock().unwrap_or_else(|e| e.into_inner()).take() {
                task.abort();
            }
            if let Some(offer) = scan.offer() {
                offer.shutdown().await;
            }
        }
    }
}

/// An inbox the task can close when it is done with it.
#[async_trait::async_trait]
pub(crate) trait Inbox: AnswerInbox {
    async fn close(&self) {}
}

#[async_trait::async_trait]
impl Inbox for MediatorInbox {
    async fn close(&self) {
        self.shutdown().await;
    }
}

/// Read the site's inbox until the first acceptable answer, then send the request to that VTA.
async fn run_connect(
    me: Arc<Connector>,
    entry: Arc<Scan>,
    scan: ConnectScan,
    inbox: Box<dyn Inbox>,
    docs: Arc<dyn DidDocuments>,
    resolver: TrustTaskVmResolver,
    request: AccessRequest,
) {
    let vta = loop {
        if !matches!(&*entry.phase(), Phase::Waiting) {
            break None;
        }
        if scan.expired_at(SystemTime::now()) {
            entry.settle(Phase::Expired);
            break None;
        }
        let asked = tokio::time::Instant::now();
        match inbox.next_document(STEP.as_secs()).await {
            Some(doc) => match scan.accept(&doc, SystemTime::now(), &resolver, docs.as_ref()).await {
                Verdict::Accepted { vta_did } => break Some(vta_did),
                Verdict::Ignored(why) => tracing::info!(why, "a connect scan ignored an answer"),
                _ => {}
            },
            // A session that fails at once is not asked again at once.
            None if asked.elapsed() < Duration::from_millis(200) => {
                tokio::time::sleep(Duration::from_millis(500)).await
            }
            None => {}
        }
    };
    inbox.close().await;
    let Some(vta) = vta else { return };
    {
        let mut phase = entry.phase();
        if !matches!(&*phase, Phase::Waiting) {
            return;
        }
        *phase = Phase::Answering;
    }
    match me.request_after_answer(&entry, &scan, &vta, &request).await {
        Ok(connection) => {
            entry.settle(Phase::Answered { vta, connection });
        }
        Err(e) => {
            if let Some(client) = me.clients.lock().await.remove(&scan_key(&entry.id)) {
                client.shutdown().await;
            }
            me.forget_scan(&entry.id);
            entry.settle(Phase::Failed(e));
        }
    }
}

/// Follow an open offer until its grant arrives or it ends.
async fn run_open(me: Arc<Connector>, entry: Arc<Scan>, offer: Arc<OpenOffer>, label: String) {
    while entry.phase().live() {
        match offer.wait(STEP).await {
            Ok(OpenStatus::Unfetched { .. }) => {}
            Ok(OpenStatus::Expired) => {
                entry.settle(Phase::Expired);
            }
            Ok(OpenStatus::Bound { vta_did, status }) => {
                let since_ms = match &*entry.phase() {
                    Phase::Bound { since_ms, .. } => *since_ms,
                    _ => me.clock.now_ms(),
                };
                let bound = |connection, ended| Phase::Bound {
                    vta: vta_did.clone(),
                    since_ms,
                    connection,
                    ended,
                };
                match status {
                    GrantStatus::Granted(_) => {
                        // Cancelled, or expired, while the push was on its way: the grant is not taken up.
                        if !entry.phase().live() {
                            break;
                        }
                        match me.take_grant(&entry, &offer, &vta_did, &label).await {
                            Ok(connection) => {
                                if entry.settle(bound(Some(connection.clone()), None)) {
                                    return;
                                }
                                // Cancelled as the grant arrived: give it up.
                                if let Err(e) = me.relinquish(&json!({ "connection": connection })).await {
                                    tracing::warn!(code = e.code.as_str(), "a cancelled scan's grant was not given up");
                                }
                            }
                            Err(e) => {
                                entry.settle(Phase::Failed(e));
                            }
                        }
                    }
                    GrantStatus::Ended { reason, .. } => {
                        let why = match reason {
                            vta_hcp_client::EndReason::NoPush => "no-push",
                            other => end_of(&other).as_str(),
                        };
                        entry.settle(bound(None, Some(why)));
                    }
                    _ => {
                        entry.settle(bound(None, None));
                    }
                }
            }
            Ok(_) => {}
            Err(e) => {
                entry.settle(Phase::Failed(lib_to_kit(&e)));
            }
        }
    }
    offer.shutdown().await;
    me.forget_scan(&entry.id);
}

/// Whether `did` may be the service's scan mediator.
pub(crate) fn mediator_is_allowed(did: &str) -> bool {
    did.starts_with("did:") && host_rules::did_is_allowed(did)
}
