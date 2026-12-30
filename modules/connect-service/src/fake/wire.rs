//! The service's end of the fake VTA: a wire over HTTP, and a clock the fake keeps.

use std::sync::Arc;

use serde_json::{Value, json};
use vta_hcp_client::connect_scan::{AnswerInbox, DidDocuments};
use vta_hcp_client::vta_sdk::error::VtaError;
use vta_hcp_client::{HcpWire, OpenOffer};

use super::http::{get_json, send_async};
use crate::clock::Clock;
use crate::connector::{Inbox, WireFactory};

/// The documents of one client, exchanged with the fake VTA at `base` (`http://127.0.0.1:port`).
pub struct HttpWire {
    base: String,
    /// The DID of the client (or site) it delivers to.
    did: String,
}

impl HttpWire {
    /// A wire to the fake VTA at `base`.
    pub fn new(base: &str, did: &str) -> Self {
        Self {
            base: base.trim_end_matches('/').to_owned(),
            did: did.to_owned(),
        }
    }
}

fn down(why: impl std::fmt::Display) -> VtaError {
    VtaError::DidcommTransport(format!("the fake VTA is not reachable: {why}"))
}

#[async_trait::async_trait]
impl HcpWire for HttpWire {
    async fn exchange(&self, document: Value) -> Result<Value, VtaError> {
        let (status, body) = send_async("POST", &format!("{}/wire/exchange", self.base), Some(&document))
            .await
            .map_err(down)?;
        if status == 200 {
            Ok(body)
        } else {
            Err(down(format!("status {status}")))
        }
    }

    async fn send(&self, document: Value) -> Result<(), VtaError> {
        let (status, _) = send_async("POST", &format!("{}/wire/send", self.base), Some(&document))
            .await
            .map_err(down)?;
        if status == 200 {
            Ok(())
        } else {
            Err(down(format!("status {status}")))
        }
    }

    async fn next_inbound(&self, timeout_secs: u64) -> Result<Option<Value>, VtaError> {
        // A short wait, so a stopped client is not held up by a long poll.
        let secs = timeout_secs.clamp(1, 2);
        let (status, body) = send_async(
            "GET",
            &format!("{}/wire/inbound?wait={secs}&to={}", self.base, self.did),
            None,
        )
        .await
        .map_err(down)?;
        match status {
            200 => Ok(body.get("document").filter(|d| !d.is_null()).cloned()),
            _ => {
                tokio::time::sleep(std::time::Duration::from_millis(300)).await;
                Ok(None)
            }
        }
    }

    fn transport(&self) -> &'static str {
        "fake"
    }
}

/// A factory of wires to the fake VTA at `base`, for every VTA the service is asked about.
pub fn http_wires(base: &str) -> WireFactory {
    let base = base.to_owned();
    Arc::new(move |_vta, did| Some(Arc::new(HttpWire::new(&base, did)) as Arc<dyn HcpWire>))
}

/// A scan site's inbox over the fake VTA.
pub(crate) struct FakeInbox(pub(crate) Arc<dyn HcpWire>);

#[async_trait::async_trait]
impl AnswerInbox for FakeInbox {
    async fn next_document(&self, timeout_secs: u64) -> Option<Value> {
        self.0.next_inbound(timeout_secs).await.ok().flatten()
    }
}

#[async_trait::async_trait]
impl Inbox for FakeInbox {}

/// What the host rules read in the test build: a VTA that advertises TSP through a mediator that names no URL.
pub(crate) struct FakeDocuments;

#[async_trait::async_trait]
impl DidDocuments for FakeDocuments {
    async fn document(&self, did: &str) -> Option<Value> {
        Some(if did.starts_with("did:key:") {
            json!({ "service": [{ "type": "TSPTransport", "serviceEndpoint": "did:web:mediator.example.org" }] })
        } else {
            json!({ "service": [] })
        })
    }
}

/// An offer on a wire given to it does not listen: its host does. This is that host, for the test build.
pub(crate) fn pump_offer(offer: &Arc<OpenOffer>, wire: Arc<dyn HcpWire>) {
    let weak = Arc::downgrade(offer);
    tokio::spawn(async move {
        loop {
            let doc = wire.next_inbound(2).await;
            let Some(offer) = weak.upgrade() else { break };
            match doc {
                Ok(Some(doc)) => offer.handle_inbound(doc).await,
                Ok(None) => {}
                Err(_) => tokio::time::sleep(std::time::Duration::from_millis(300)).await,
            }
        }
    });
}

/// The fake VTA's clock: real time and what a test has advanced it by.
pub struct RemoteClock {
    base: String,
}

impl RemoteClock {
    /// A clock read from the fake VTA at `base`.
    pub fn new(base: &str) -> Self {
        Self {
            base: base.trim_end_matches('/').to_owned(),
        }
    }
}

impl Clock for RemoteClock {
    fn now_ms(&self) -> u64 {
        // A blocking read of a loopback answer, only in the test build.
        match get_json(&format!("{}/clock", self.base)) {
            Ok((200, v)) => v["nowMs"].as_u64().unwrap_or_default(),
            _ => crate::clock::SystemClock.now_ms(),
        }
    }
}
