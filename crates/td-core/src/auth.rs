//! Authorization mapping between `TDLib`'s update states and the UI steps.

use tdlib_rs::enums::AuthorizationState;

/// What the sign-in screen should show next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthStep {
    /// `TDLib` parameters are being submitted.
    Parameters,
    /// Ask for the phone number.
    Phone,
    /// Ask for the login code.
    Code,
    /// Ask for the 2FA password.
    Password,
    /// QR-code authentication pending: carries the login link to render
    /// as a QR code. The link is token-bearing — never log it.
    QrCode(String),
    /// The account is signed in.
    Ready,
    /// The client is logging out or closing.
    Closed,
    /// A state this client does not handle yet, kept for diagnostics.
    Other(String),
}

impl AuthStep {
    /// Map one `TDLib` authorization state to a UI step.
    #[must_use]
    pub fn from_state(state: &AuthorizationState) -> Self {
        match state {
            AuthorizationState::WaitTdlibParameters => Self::Parameters,
            AuthorizationState::WaitPhoneNumber => Self::Phone,
            AuthorizationState::WaitCode(_) => Self::Code,
            AuthorizationState::WaitPassword(_) => Self::Password,
            AuthorizationState::Ready => Self::Ready,
            AuthorizationState::LoggingOut
            | AuthorizationState::Closing
            | AuthorizationState::Closed => Self::Closed,
            AuthorizationState::WaitRegistration(_) => Self::Other("WaitRegistration".into()),
            AuthorizationState::WaitEmailAddress(_) => Self::Other("WaitEmailAddress".into()),
            AuthorizationState::WaitEmailCode(_) => Self::Other("WaitEmailCode".into()),
            AuthorizationState::WaitOtherDeviceConfirmation(state) => {
                Self::QrCode(state.link.clone())
            }
            // Never Debug-format the payload: some states carry secrets
            // that `Other` surfaces in UI.
            AuthorizationState::WaitPremiumPurchase(_) => Self::Other("Other".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use tdlib_rs::enums::AuthorizationState;
    use tdlib_rs::types;

    use super::AuthStep;

    #[test]
    fn the_sign_in_states_map_to_their_screens() {
        let parameters = AuthorizationState::WaitTdlibParameters;
        let phone = AuthorizationState::WaitPhoneNumber;
        let ready = AuthorizationState::Ready;
        let closed = AuthorizationState::Closed;

        assert_eq!(AuthStep::from_state(&parameters), AuthStep::Parameters);
        assert_eq!(AuthStep::from_state(&phone), AuthStep::Phone);
        assert_eq!(AuthStep::from_state(&ready), AuthStep::Ready);
        assert_eq!(AuthStep::from_state(&closed), AuthStep::Closed);
    }

    #[test]
    fn a_qr_state_carries_the_link_for_rendering() {
        let qr = AuthorizationState::WaitOtherDeviceConfirmation(
            types::AuthorizationStateWaitOtherDeviceConfirmation {
                link: "tg://login?token=abc".into(),
            },
        );
        assert_eq!(
            AuthStep::from_state(&qr),
            AuthStep::QrCode("tg://login?token=abc".into())
        );
    }

    #[test]
    fn an_unhandled_state_is_kept_for_diagnostics_without_payload() {
        let registration =
            AuthorizationState::WaitRegistration(types::AuthorizationStateWaitRegistration {
                terms_of_service: types::TermsOfService::default(),
            });
        let step = AuthStep::from_state(&registration);
        assert_eq!(step, AuthStep::Other("WaitRegistration".into()));
    }
}
