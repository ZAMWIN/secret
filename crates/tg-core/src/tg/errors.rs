//! Error classification shared by the protocol and application layers.

use grammers_client::InvocationError;

/// Whether an error is Telegram's "show nothing to the user" code 406.
///
/// The server uses 406 for requests whose failure should be silent, so the UI
/// must not turn it into a toast, banner or login error. The request itself
/// still fails: callers keep their failure state.
pub fn is_ignored(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        cause
            .downcast_ref::<InvocationError>()
            .is_some_and(is_ignored_invocation)
    })
}

fn is_ignored_invocation(error: &InvocationError) -> bool {
    matches!(error, InvocationError::Rpc(rpc) if rpc.code == 406)
}

#[cfg(test)]
mod tests {
    use grammers_client::sender::RpcError;
    use grammers_client::InvocationError;

    use super::is_ignored;

    fn rpc(code: i32) -> InvocationError {
        InvocationError::Rpc(RpcError {
            code,
            name: "TEST_ERROR".into(),
            value: None,
            caused_by: None,
        })
    }

    #[test]
    fn only_the_406_code_is_ignored() {
        assert!(is_ignored(&anyhow::Error::new(rpc(406))));
        assert!(is_ignored(
            &anyhow::Error::new(rpc(406)).context("send failed")
        ));
        assert!(!is_ignored(&anyhow::Error::new(rpc(420))));
        assert!(!is_ignored(&anyhow::anyhow!("plain failure")));
    }
}
