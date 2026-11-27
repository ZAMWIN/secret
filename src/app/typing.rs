//! Throttle outgoing typing notifications and expire the visible indicator.

use std::time::Duration;

use tokio::time::Instant;

use crate::tg::PeerId;

pub(super) const THROTTLE: Duration = Duration::from_secs(4);
const EXPIRES: Duration = Duration::from_secs(6);

#[derive(Default)]
pub(super) struct Typing {
    last_sent: Option<Instant>,
    visible: Option<(PeerId, Instant)>,
}

impl Typing {
    pub(super) fn should_send(&mut self, now: Instant) -> bool {
        if self
            .last_sent
            .is_some_and(|sent| now.duration_since(sent) < THROTTLE)
        {
            return false;
        }
        self.last_sent = Some(now);
        true
    }

    pub(super) fn observe(&mut self, peer: PeerId, now: Instant) {
        self.visible = Some((peer, now + EXPIRES));
    }

    pub(super) fn cancel(&mut self, peer: PeerId) -> bool {
        if self.visible.is_some_and(|(chat, _)| chat == peer) {
            self.visible = None;
            return true;
        }
        false
    }

    pub(super) fn expire(&mut self, now: Instant) -> bool {
        if self.visible.is_some_and(|(_, deadline)| now >= deadline) {
            self.visible = None;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::{Typing, EXPIRES, THROTTLE};
    use crate::tg::PeerId;
    use tokio::time::Instant;

    #[test]
    fn typing_is_throttled_and_expires() {
        let mut typing = Typing::default();
        let alice = PeerId::user(1).unwrap();
        let now = Instant::now();
        assert!(typing.should_send(now));
        assert!(!typing.should_send(now));
        assert!(typing.should_send(now + THROTTLE));
        typing.observe(alice, now);
        assert!(!typing.expire(now + THROTTLE));
        assert!(typing.expire(now + EXPIRES));
        assert!(!typing.expire(now + 2 * EXPIRES));
    }
}
