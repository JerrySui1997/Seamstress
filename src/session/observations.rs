//! Owner-thread dispatch and receipts for immutable, asynchronous observations.
use super::EditorSession;
use crate::{
    asset::{self, AssetProject, inspection::MaterialObservation},
    bridge::Request,
};
use serde_json::{Value, json};
use std::sync::{Arc, mpsc};

type Response = Result<Value, String>;
#[derive(Default)]
pub(super) struct ObservationQueue {
    pending: Vec<Pending>,
}
struct Pending {
    request_id: Option<String>,
    signature: String,
    receiver: mpsc::Receiver<Response>,
    waiters: Vec<Request>,
}
impl ObservationQueue {
    pub(super) fn pending_signature(&self, id: &str) -> Option<&str> {
        self.pending
            .iter()
            .find(|p| p.request_id.as_deref() == Some(id))
            .map(|p| p.signature.as_str())
    }
}

pub(super) struct Observation {
    project: Arc<AssetProject>,
    material: Option<MaterialObservation>,
    revision: u64,
    evaluated_revision: Option<u64>,
    kind: ObservationKind,
}
enum ObservationKind {
    Sample(u64, [f32; 2]),
    Diagnostics,
    Pick([f32; 2], [u32; 2], asset::render::ViewSettings),
}
impl Observation {
    pub(super) fn run(self) -> Response {
        match self.kind {
            ObservationKind::Sample(set, uv) => {
                let mut value = self
                    .material
                    .ok_or("Material maps are unavailable")?
                    .sample(set, uv)?;
                value["revision"] = json!(self.revision);
                Ok(value)
            }
            ObservationKind::Diagnostics => {
                let diagnostics = match self.material {
                    Some(material) => material.diagnostics(&self.project)?,
                    None => asset::inspection::diagnostics(&self.project, None),
                };
                Ok(
                    json!({"revision":self.revision,"evaluated_revision":self.evaluated_revision,"diagnostics":diagnostics}),
                )
            }
            ObservationKind::Pick(pixel, size, settings) => {
                let hit = self.material.ok_or("Material maps are unavailable")?.pick(
                    &self.project,
                    pixel,
                    size,
                    &settings,
                )?;
                Ok(json!({"revision":self.revision,"hit":hit}))
            }
        }
    }
}
impl EditorSession {
    pub fn is_observation(method: &str) -> bool {
        matches!(
            method,
            "asset.sample" | "asset.diagnostics" | "asset.pick_view"
        )
    }
    pub(super) fn observation_material(&self) -> Result<MaterialObservation, String> {
        if let (Some(snapshot), Some(reader)) = (&self.asset_resident, &self.asset_readback) {
            if snapshot.revision != self.revision {
                return Err("Material snapshot revision is stale".into());
            }
            return Ok(MaterialObservation::Resident(
                snapshot.clone(),
                reader.clone(),
            ));
        }
        self.asset_maps
            .clone()
            .map(MaterialObservation::Cpu)
            .ok_or("Material maps are unavailable".into())
    }
    pub(super) fn observation(&self, method: &str, params: &Value) -> Result<Observation, String> {
        let project = self.document.asset.clone().ok_or("Import a mesh first")?;
        let ready = self.asset_rendered_revision == Some(self.revision);
        if !ready && method != "asset.diagnostics" {
            return Err("Wait for current material evaluation before observing".into());
        }
        let material = if ready && (self.asset_resident.is_some() || self.asset_maps.is_some()) {
            Some(self.observation_material()?)
        } else {
            None
        };
        let kind = match method {
            "asset.sample" => ObservationKind::Sample(
                params["texture_set_id"]
                    .as_u64()
                    .ok_or("Missing texture_set_id")?,
                serde_json::from_value(params["uv"].clone()).map_err(|e| e.to_string())?,
            ),
            "asset.diagnostics" => ObservationKind::Diagnostics,
            "asset.pick_view" => {
                let mut settings = asset::render::ViewSettings::framed(&project.mesh);
                settings.camera =
                    serde_json::from_value(params["camera"].clone()).map_err(|e| e.to_string())?;
                ObservationKind::Pick(
                    serde_json::from_value(params["pixel"].clone()).map_err(|e| e.to_string())?,
                    serde_json::from_value(params["size"].clone()).map_err(|e| e.to_string())?,
                    settings,
                )
            }
            _ => return Err("Unsupported observation".into()),
        };
        Ok(Observation {
            project,
            material,
            revision: self.revision,
            evaluated_revision: self.asset_rendered_revision,
            kind,
        })
    }

    /// Called by native and unattended owners. Responses retain their normal wire shape.
    pub fn defer_observation(&mut self, mut request: Request) {
        if !request.is_current() {
            return;
        }
        let prepared = self.prepare_command(&request.method, &request.params);
        let (request_id, signature, receipt) = match prepared {
            Ok(value) => value,
            Err(error) => {
                let _ = request.reply.send(Err(error));
                return;
            }
        };
        if let Some(result) = receipt {
            let _ = request.reply.send_shared(result);
            return;
        }
        if let Some(pending) = self
            .observations
            .pending
            .iter_mut()
            .find(|p| request_id.is_some() && p.request_id == request_id)
        {
            if pending.waiters.len() >= 32 {
                let _ = request
                    .reply
                    .send(Err("Observation waiter queue is full".into()));
            } else {
                request.discard_params();
                pending.waiters.push(request);
            }
            return;
        }
        if self.observations.pending.len() >= 2 {
            let _ = request.reply.send(Err(
                "Observation queue is full; retry after pending reads finish".into(),
            ));
            return;
        }
        let observation = match self.observation(&request.method, &request.params) {
            Ok(value) => value,
            Err(error) => {
                self.remember_command(request_id, signature, Err(error.clone()));
                let _ = request.reply.send(Err(error));
                return;
            }
        };
        let (sender, receiver) = mpsc::sync_channel(1);
        match std::thread::Builder::new()
            .name("asset-observation".into())
            .spawn(move || {
                let _ = sender.send(observation.run());
            }) {
            Ok(_) => self.observations.pending.push(Pending {
                request_id,
                signature,
                receiver,
                waiters: {
                    request.discard_params();
                    vec![request]
                },
            }),
            Err(error) => {
                let _ = request.reply.send(Err(error.to_string()));
            }
        }
    }
    pub fn poll_observations(&mut self) {
        let mut index = 0;
        while index < self.observations.pending.len() {
            let result = match self.observations.pending[index].receiver.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Disconnected) => {
                    Err("Observation worker disconnected".into())
                }
                Err(mpsc::TryRecvError::Empty) => {
                    index += 1;
                    continue;
                }
            };
            let pending = self.observations.pending.swap_remove(index);
            self.remember_command(pending.request_id, pending.signature, result.clone());
            for waiter in pending.waiters {
                if waiter.is_current() {
                    let _ = waiter.reply.send(result.clone());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn request(
        session: &EditorSession,
        id: &str,
        expires_at: Instant,
    ) -> (Request, mpsc::Receiver<Response>) {
        let (reply, receiver) = mpsc::channel();
        (
            Request {
                prepared_identity: None,
                method: "asset.diagnostics".into(),
                params: json!({"session_id":session.session_id,"request_id":id}),
                reply: reply.into(),
                expires_at,
            },
            receiver,
        )
    }
    #[test]
    fn expired_observation_does_not_start_or_record_a_receipt() {
        let mut session = EditorSession::new(Default::default());
        let (request, receiver) =
            request(&session, "expired", Instant::now() - Duration::from_secs(1));
        session.defer_observation(request);
        assert!(session.observations.pending.is_empty());
        assert!(session.receipts.is_empty());
        assert!(receiver.try_recv().is_err());
        assert_eq!(session.revision, 0);
        assert_eq!(session.history.counts(), (0, 0));
    }
    #[test]
    fn pending_receipts_join_conflict_bound_and_complete_on_owner() {
        let mut session = EditorSession::new(Default::default());
        let future = Instant::now() + Duration::from_secs(30);
        let (first, receiver) = request(&session, "first", future);
        let (id, signature, _) = session
            .prepare_command(&first.method, &first.params)
            .unwrap();
        let (worker, result) = mpsc::channel();
        session.observations.pending.push(Pending {
            request_id: id,
            signature,
            receiver: result,
            waiters: vec![first],
        });
        let (duplicate, joined) = request(&session, "first", future);
        session.defer_observation(duplicate);
        assert_eq!(session.observations.pending.len(), 1);
        let (mut conflict, rejected) = request(&session, "first", future);
        conflict.method = "asset.sample".into();
        conflict.params["texture_set_id"] = json!(1);
        conflict.params["uv"] = json!([0., 0.]);
        session.defer_observation(conflict);
        assert!(
            rejected
                .recv()
                .unwrap()
                .unwrap_err()
                .contains("different command")
        );
        for _ in 0..30 {
            let (duplicate, _) = request(&session, "first", future);
            session.defer_observation(duplicate);
        }
        let (duplicate, rejected) = request(&session, "first", future);
        session.defer_observation(duplicate);
        assert!(
            rejected
                .recv()
                .unwrap()
                .unwrap_err()
                .contains("queue is full")
        );
        let (_held, result) = mpsc::channel();
        session.observations.pending.push(Pending {
            request_id: None,
            signature: String::new(),
            receiver: result,
            waiters: vec![],
        });
        let (third, rejected) = request(&session, "third", future);
        session.defer_observation(third);
        assert!(
            rejected
                .recv()
                .unwrap()
                .unwrap_err()
                .contains("queue is full")
        );
        assert_eq!(session.revision, 0);
        assert!(
            session
                .command("capabilities.get", json!({}), std::path::Path::new("."))
                .is_ok()
        );
        worker
            .send(Ok(json!({"revision":0,"diagnostics":{}})))
            .unwrap();
        assert!(session.receipts.is_empty());
        session.poll_observations();
        let received = receiver.recv().unwrap().unwrap();
        assert_eq!(joined.recv().unwrap().unwrap(), received);
        assert_eq!(
            session.receipts["first"].1.success_fields().unwrap(),
            &received
        );
    }
}
