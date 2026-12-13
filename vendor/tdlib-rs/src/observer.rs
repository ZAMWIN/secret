// Copyright 2020 - developers of the `grammers` project.
// Copyright 2021 - developers of the `tdlib-rs` project.
// Copyright 2024 - developers of the `tgt` project.
//
// Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
// https://www.apache.org/licenses/LICENSE-2.0> or the MIT license
// <LICENSE-MIT or https://opensource.org/licenses/MIT>, at your
// option. This file may not be copied, modified, or distributed
// except according to those terms.
use futures_channel::oneshot;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::RwLock;

pub(super) struct Observer {
    requests: RwLock<HashMap<u32, oneshot::Sender<Value>>>,
}

impl Observer {
    pub fn new() -> Self {
        Observer {
            requests: RwLock::default(),
        }
    }

    fn lock_requests(
        &self,
    ) -> std::sync::RwLockWriteGuard<'_, HashMap<u32, oneshot::Sender<Value>>> {
        self.requests
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn subscribe(&self, extra: u32) -> oneshot::Receiver<Value> {
        let (sender, receiver) = oneshot::channel();
        self.lock_requests().insert(extra, sender);
        receiver
    }

    pub fn notify(&self, response: Value) {
        let Some(extra) = response
            .get("@extra")
            .and_then(serde_json::Value::as_u64)
            .and_then(|value| u32::try_from(value).ok())
        else {
            log::warn!("dropping response without a numeric @extra");
            return;
        };
        match self.lock_requests().remove(&extra) {
            Some(sender) => {
                if sender.send(response).is_err() {
                    log::warn!("Got a response of an unaccessible request");
                }
            }
            None => {
                log::warn!("Got a response of an unknown request");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Observer;
    use serde_json::json;
    use std::sync::Arc;

    #[test]
    fn responses_without_extra_are_dropped() {
        let observer = Observer::new();
        observer.notify(json!({"@type": "ok"}));
        observer.notify(json!({"@extra": "nope"}));
    }

    #[test]
    fn notify_delivers_to_the_subscriber() {
        let observer = Observer::new();
        let mut receiver = observer.subscribe(42);
        observer.notify(json!({"@extra": 42, "@type": "ok"}));
        assert!(receiver.try_recv().is_ok());
    }

    #[test]
    fn a_poisoned_lock_recovers() {
        let observer = Arc::new(Observer::new());
        let poisoner = Arc::clone(&observer);
        let joined = std::thread::spawn(move || {
            let _guard = poisoner.requests.write().unwrap();
            panic!("poison the lock on purpose");
        })
        .join();
        assert!(joined.is_err());
        // Must not panic: subscribe recovers via into_inner.
        let mut receiver = observer.subscribe(7);
        observer.notify(json!({"@extra": 7}));
        assert!(receiver.try_recv().is_ok());
    }
}
