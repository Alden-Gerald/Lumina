use crate::providers::Result;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError, Sender},
        Mutex,
    },
    time::Duration,
};

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Access {
    Full,
    AutoReview,
    #[default]
    Manual,
}

#[derive(Clone, Serialize)]
pub struct Request<'a> {
    pub sequence: usize,
    pub action: &'a str,
    pub details: &'a str,
}

struct Decision {
    sequence: usize,
    send: Sender<bool>,
}

#[derive(Default)]
pub struct Pending(Mutex<HashMap<String, Decision>>);

impl Pending {
    pub fn wait(
        &self,
        id: &str,
        sequence: usize,
        cancelled: &AtomicBool,
        notify: impl FnOnce() -> Result<()>,
    ) -> Result<bool> {
        let (send, receive) = mpsc::channel();
        self.0
            .lock()
            .map_err(|error| error.to_string())?
            .insert(id.into(), Decision { sequence, send });

        let result = notify().and_then(|()| loop {
            if cancelled.load(Ordering::Relaxed) {
                break Err("Task cancelled.".into());
            }
            match receive.recv_timeout(Duration::from_millis(200)) {
                Ok(approved) => break Ok(approved),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    break Err("The approval request was closed.".into());
                }
            }
        });
        if let Ok(mut pending) = self.0.lock() {
            pending.remove(id);
        }
        result
    }

    pub fn decide(&self, id: &str, sequence: usize, approved: bool) -> Result<()> {
        let mut pending = self.0.lock().map_err(|error| error.to_string())?;
        if pending
            .get(id)
            .is_some_and(|request| request.sequence == sequence)
        {
            if let Some(request) = pending.remove(id) {
                return request
                    .send
                    .send(approved)
                    .map_err(|_| "This approval is no longer pending.".into());
            }
        }
        Err("This approval is no longer pending.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approval_accepts_only_the_current_task_and_sequence_once() {
        let pending = Pending::default();
        let cancelled = AtomicBool::new(false);
        let approved = pending
            .wait("task", 2, &cancelled, || {
                assert!(pending.decide("another task", 2, true).is_err());
                assert!(pending.decide("task", 1, true).is_err());
                pending.decide("task", 2, false)?;
                assert!(pending.decide("task", 2, true).is_err());
                Ok(())
            })
            .unwrap();
        assert!(!approved);
    }

    #[test]
    fn cancelling_a_wait_removes_the_request() {
        let pending = Pending::default();
        let cancelled = AtomicBool::new(false);
        assert!(pending
            .wait("task", 1, &cancelled, || {
                cancelled.store(true, Ordering::Relaxed);
                Ok(())
            })
            .is_err());
        assert!(pending.decide("task", 1, true).is_err());
    }
}
