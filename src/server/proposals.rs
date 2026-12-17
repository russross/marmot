//! Ephemeral delivery. Empty first envelope acknowledges a live subscription.
use super::{SchedulingService, policy, status};
use crate::store::accounts;
use crate::wire::{Delivery, DirectedProposal, Empty, ProposalEnvelope, proposals_server::Proposals};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::{Sender, channel};
use tokio_stream::wrappers::ReceiverStream;
use tonic::{Request, Response, Status, codegen::Bytes};

type Listener = Sender<Result<ProposalEnvelope, Status>>;
#[derive(Default)]
pub(super) struct Registry {
    listeners: Vec<(Bytes, Listener)>,
    window: Option<Instant>,
    sent: usize,
}

#[tonic::async_trait]
impl Proposals for SchedulingService {
    type SubscribeStream = ReceiverStream<Result<ProposalEnvelope, Status>>;
    async fn subscribe(&self, request: Request<Empty>) -> Result<Response<Self::SubscribeStream>, Status> {
        let (token, _) = policy::credentials(&request).map_err(status)?;
        self.store.inspect(|db| accounts::authenticate(db, &token)).map_err(status)?;
        let (tx, rx) = channel(4);
        let mut registry = self.proposals.lock().unwrap();
        registry.listeners.retain(|(_, tx)| !tx.is_closed());
        if registry.listeners.len() >= 128 {
            return Err(Status::resource_exhausted("Too many listeners"));
        }
        tx.try_send(Ok(ProposalEnvelope::default())).expect("new listener");
        registry.listeners.push((token.clone(), tx.clone()));
        let service = self.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    () = tx.closed()=> break,
                    () = tokio::time::sleep(Duration::from_secs(30))=>{}
                }
                if service.store.inspect(|db| accounts::authenticate(db, &token)).is_err() {
                    let _ = tx.try_send(Err(Status::unauthenticated("Session ended")));
                    break;
                }
            }
            service.proposals.lock().unwrap().listeners.retain(|(_, listener)| !listener.same_channel(&tx));
        });
        Ok(Response::new(ReceiverStream::new(rx)))
    }

    async fn send(&self, request: Request<DirectedProposal>) -> Result<Response<Delivery>, Status> {
        let DirectedProposal { recipient, payload } = request.into_inner();
        if recipient.is_empty() || payload.is_empty() || payload.len() > 524288 {
            return Err(Status::invalid_argument("Expected recipient and 1–524288 bytes"));
        }
        let mut registry = self.proposals.lock().unwrap();
        if registry.window.is_none_or(|start| start.elapsed() >= Duration::from_secs(1)) {
            registry.window = Some(Instant::now());
            registry.sent = 0;
        }
        if registry.sent >= 16 {
            return Err(Status::resource_exhausted("Proposal rate exceeded"));
        }
        registry.sent += 1;
        let mut delivered = false;
        self.store
            .inspect(|db| {
                for (token, tx) in &registry.listeners {
                    if accounts::authenticate(db, token).is_ok_and(|a| a.name == recipient) {
                        delivered |= tx.try_send(Ok(ProposalEnvelope { payload: payload.clone() })).is_ok();
                    }
                }
                Ok(())
            })
            .map_err(status)?;
        Ok(Response::new(Delivery { delivered }))
    }
}
