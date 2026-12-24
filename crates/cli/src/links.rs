//! Upload links for many blobs in few requests. Each upload task, once it has read and encoded its blob (so its
//! encoding and stored size are known), asks [`LinkBatcher::link`]; requests that arrive close together go to the
//! server as one batch (`POST /releases/{id}/upload-links`, up to [`LINKS_BATCH`]). Against a server without that
//! endpoint every blob falls back to the per-blob request, and the batcher stops trying.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, Result};
use tokio::sync::{mpsc, oneshot};

use crate::api::{Api, LinkAnswer, LinkItem, Refused, LINKS_BATCH};

/// How long a batch waits for more requests after the last one arrived. Upload tasks finish encoding close together,
/// so this is short next to a round trip.
pub const BATCH_WAIT: Duration = Duration::from_millis(15);

/// A failed batch, for each blob in it: the message, and whether it is the server's sentence for the user
/// ([`Refused`], printed as it is).
#[derive(Debug, Clone)]
struct Failed {
    msg: String,
    refused: bool,
}

type Reply = oneshot::Sender<Result<LinkAnswer, Failed>>;

/// Collects link requests into batches. Cheap to clone.
#[derive(Clone)]
pub struct LinkBatcher {
    tx: mpsc::UnboundedSender<(LinkItem, Reply)>,
}

impl LinkBatcher {
    /// Starts the batcher for the draft `release_id`; it ends when every clone is dropped.
    pub fn start(api: Api, release_id: String) -> LinkBatcher {
        let (tx, rx) = mpsc::unbounded_channel();
        tokio::spawn(run(api, release_id, rx));
        LinkBatcher { tx }
    }

    /// The link for one blob. [`LinkAnswer::UseSingle`] also when the server has no batch endpoint.
    pub async fn link(&self, item: LinkItem) -> Result<LinkAnswer> {
        let (reply, answer) = oneshot::channel();
        self.tx
            .send((item, reply))
            .map_err(|_| anyhow!("the upload link requests stopped"))?;
        answer
            .await
            .map_err(|_| anyhow!("the upload link requests stopped"))?
            .map_err(|f| {
                if f.refused {
                    anyhow!(Refused(f.msg))
                } else {
                    anyhow!(f.msg)
                }
            })
    }
}

async fn run(api: Api, release_id: String, mut rx: mpsc::UnboundedReceiver<(LinkItem, Reply)>) {
    let supported = Arc::new(AtomicBool::new(true));
    while let Some(first) = rx.recv().await {
        let mut batch = vec![first];
        while batch.len() < LINKS_BATCH {
            match tokio::time::timeout(BATCH_WAIT, rx.recv()).await {
                Ok(Some(next)) => batch.push(next),
                _ => break,
            }
        }
        if !supported.load(Ordering::Relaxed) {
            for (_, reply) in batch {
                let _ = reply.send(Ok(LinkAnswer::UseSingle));
            }
            continue;
        }
        // Batches overlap: a slow answer doesn't hold up the next batch.
        let (api, release_id, supported) = (api.clone(), release_id.clone(), supported.clone());
        tokio::spawn(async move { send(&api, &release_id, batch, &supported).await });
    }
}

async fn send(api: &Api, release_id: &str, batch: Vec<(LinkItem, Reply)>, supported: &AtomicBool) {
    let items: Vec<LinkItem> = batch.iter().map(|(i, _)| i.clone()).collect();
    match api.request_upload_links(release_id, &items).await {
        Ok(Some(answers)) => {
            let mut answers: std::collections::HashMap<String, LinkAnswer> =
                answers.into_iter().collect();
            for (item, reply) in batch {
                let a = answers.remove(&item.sha256).ok_or_else(|| Failed {
                    msg: format!("the server gave no upload link for {}", item.sha256),
                    refused: false,
                });
                let _ = reply.send(a);
            }
        }
        Ok(None) => {
            supported.store(false, Ordering::Relaxed);
            for (_, reply) in batch {
                let _ = reply.send(Ok(LinkAnswer::UseSingle));
            }
        }
        Err(e) => {
            let failed = match e.downcast_ref::<Refused>() {
                Some(r) => Failed {
                    msg: r.0.clone(),
                    refused: true,
                },
                None => Failed {
                    msg: format!("{e:#}"),
                    refused: false,
                },
            };
            for (_, reply) in batch {
                let _ = reply.send(Err(failed.clone()));
            }
        }
    }
}
