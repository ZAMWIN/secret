//! Phone login flow: send code, sign in, optional 2FA (SRP).

use anyhow::Result;

/// Perform full interactive login. Persists session to `TG_SESSION_PATH`.
pub async fn login(_api_id: i32, _api_hash: &str, _phone: &str) -> Result<()> {
    todo!("tg::auth::login")
}

#[cfg(test)]
mod tests {
    #[test]
    fn module_is_compiled() {
        // Login will be implemented with the grammers helper, not custom SRP.
    }
}
