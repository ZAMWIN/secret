//! Update handling: track pts/qts/seq, on gap call updates.getDifference.

/// Cursor for detecting gaps in the MTProto update stream.
#[derive(Debug, Default)]
pub struct UpdateState {
    /// Message pts value.
    pub pts: i32,
    /// Secret chat qts value.
    pub qts: i32,
    /// Update sequence number.
    pub seq: i32,
}

impl UpdateState {
    /// Apply a received update batch (not implemented yet).
    pub fn apply(&mut self, _pts: i32, _qts: i32, _seq: i32) {
        todo!("tg::updates::apply")
    }
}

#[cfg(test)]
mod tests {
    use super::UpdateState;

    #[test]
    fn state_starts_empty() {
        let state = UpdateState::default();
        assert_eq!((state.pts, state.qts, state.seq), (0, 0, 0));
    }
}
