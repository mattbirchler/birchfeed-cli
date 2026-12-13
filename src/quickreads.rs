//! The sentences for the ways a Quick Reads save can fail, ported from the web
//! client so two clients looking at the same account cannot explain the same
//! failure two different ways. The server owns the codes; this file owns the
//! English.

use crate::api::ApiError;

pub const NOT_CONNECTED: &str = "Connect Quick Reads in Birchfeed Settings first.";
pub const NOT_CONFIGURED: &str = "Integrations are switched off on this server.";

pub fn save_error_text(err: &ApiError) -> &'static str {
    match err.code.as_deref() {
        Some("not_connected") => NOT_CONNECTED,
        Some("reconnect_required") => "Reconnect Quick Reads in Birchfeed Settings.",
        Some("entry_has_no_url") => "This entry has no link to save.",
        Some("quickreads_unauthorized") => "Quick Reads rejected your key. Reconnect it in Birchfeed Settings.",
        Some("quickreads_unavailable") => "Could not reach Quick Reads. Try again in a moment.",
        Some("integrations_not_configured") => NOT_CONFIGURED,
        _ => "Could not save to Quick Reads.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::ApiErrorKind;

    fn err(kind: ApiErrorKind, code: Option<&str>) -> ApiError {
        ApiError { kind, code: code.map(String::from), message: "x".into() }
    }

    #[test]
    fn codes_become_shared_sentences() {
        assert_eq!(save_error_text(&err(ApiErrorKind::Server, Some("not_connected"))), NOT_CONNECTED);
        assert_eq!(
            save_error_text(&err(ApiErrorKind::Server, Some("quickreads_unavailable"))),
            "Could not reach Quick Reads. Try again in a moment."
        );
        assert_eq!(save_error_text(&err(ApiErrorKind::Server, Some("mystery_code"))), "Could not save to Quick Reads.");
        assert_eq!(save_error_text(&err(ApiErrorKind::Network, None)), "Could not save to Quick Reads.");
    }
}
