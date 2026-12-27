use axum::http::{HeaderMap, header::AUTHORIZATION};
use trasker_operations::access::SecretHash;

use super::error::ApiError;

/// The hash of the secret in `Authorization: Bearer <secret>`. It does not say
/// that the token is valid: the operation checks that in its own transaction.
pub(super) fn secret_hash(headers: &HeaderMap) -> Result<SecretHash, ApiError> {
    headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split_once(' '))
        .filter(|(scheme, secret)| scheme.eq_ignore_ascii_case("bearer") && !secret.is_empty())
        .map(|(_, secret)| SecretHash::of(secret))
        .ok_or_else(ApiError::token_missing)
}
