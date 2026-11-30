//! Password hashing, session tokens, and the authenticated-user extractor.

use argon2::{
    password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use axum::{
    extract::FromRequestParts,
    http::{header::AUTHORIZATION, request::Parts},
};
use chrono::{DateTime, Utc};
use rand::Rng;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::sync::Arc;
use uuid::Uuid;

use crate::db::DbUser;
use crate::error::{AppError, AppResult};
use crate::state::AppState;

/// Public-facing user fields. Never includes the password hash.
#[derive(Debug, Clone, Serialize)]
pub struct SessionUser {
    pub id: Uuid,
    pub email: String,
    pub display_name: String,
    pub created_at: DateTime<Utc>,
}

impl From<DbUser> for SessionUser {
    fn from(user: DbUser) -> Self {
        Self {
            id: user.id,
            email: user.email,
            display_name: user.display_name,
            created_at: user.created_at,
        }
    }
}

/// An authenticated request. Handlers can take this as the first extractor.
#[derive(Debug, Clone)]
pub struct AuthUser {
    pub user: SessionUser,
    pub token_hash: String,
}

#[axum::async_trait]
impl FromRequestParts<Arc<AppState>> for AuthUser {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<AppState>,
    ) -> Result<Self, Self::Rejection> {
        let header = parts
            .headers
            .get(AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .ok_or_else(|| AppError::Unauthorized("Sign in to continue.".to_string()))?;
        let token = header
            .strip_prefix("Bearer ")
            .or_else(|| header.strip_prefix("bearer "))
            .ok_or_else(|| AppError::Unauthorized("Invalid authorization header.".to_string()))?;
        let token_hash = hash_token(token.trim());
        let user =
            state.db.user_for_token(&token_hash).await?.ok_or_else(|| {
                AppError::Unauthorized("Session expired. Sign in again.".to_string())
            })?;
        Ok(Self {
            user: user.into(),
            token_hash,
        })
    }
}

/// Validate a bearer token outside the extractor (used by the WebSocket feed,
/// which receives the token as a query parameter).
pub async fn user_from_token(state: &AppState, token: &str) -> AppResult<SessionUser> {
    let hash = hash_token(token.trim());
    state
        .db
        .user_for_token(&hash)
        .await?
        .map(SessionUser::from)
        .ok_or_else(|| AppError::Unauthorized("Session expired. Sign in again.".to_string()))
}

pub fn hash_password(password: &str) -> AppResult<String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|error| AppError::Internal(format!("could not hash password: {error}")))
}

pub fn verify_password(hash: &str, password: &str) -> bool {
    PasswordHash::new(hash)
        .ok()
        .and_then(|parsed| {
            Argon2::default()
                .verify_password(password.as_bytes(), &parsed)
                .ok()
        })
        .is_some()
}

/// Generate a random session token and the hash stored in the database.
pub fn new_session_token() -> (String, String) {
    let mut bytes = [0_u8; 32];
    rand::thread_rng().fill(&mut bytes);
    let token = to_hex(&bytes);
    let hash = hash_token(&token);
    (token, hash)
}

pub fn hash_token(token: &str) -> String {
    to_hex(&Sha256::digest(token.as_bytes()))
}

fn to_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passwords_round_trip() {
        let hash = hash_password("meridian-demo").unwrap();
        assert!(verify_password(&hash, "meridian-demo"));
        assert!(!verify_password(&hash, "wrong-password"));
    }

    #[test]
    fn session_tokens_are_high_entropy_and_hashed() {
        let (token, hash) = new_session_token();
        assert_eq!(token.len(), 64);
        assert_eq!(hash.len(), 64);
        assert_ne!(token, hash);
        assert_eq!(hash, hash_token(&token));
        let (other, _) = new_session_token();
        assert_ne!(token, other);
    }
}
