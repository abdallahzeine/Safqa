//! Password primitives for Rust callers. Verification never writes or rehashes.
//!
//! These functions perform blocking cryptographic work. Callers own scheduling,
//! transactions, credential changes and session rotation; hashes stay in Rust.

use argon2::{
    Algorithm, Argon2, Params, Version,
    password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use pbkdf2::pbkdf2_hmac;
use sha2::Sha256;
use subtle::ConstantTimeEq;

use crate::error::{ApiError, Result};

const MEMORY_KIB: u32 = 65536;
const TIME_COST: u32 = 2;
const PARALLELISM: u32 = 1;
const OUTPUT_BYTES: usize = 32;
const MIN_CHARACTERS: usize = 8;
const MAX_NEW_PASSWORD_BYTES: usize = 1024;
const MIN_CURRENT_SALT_BYTES: usize = 16;
// Most work a stored hash may ask for. Anything above is treated as unusable.
const MAX_MEMORY_KIB: u32 = 262_144;
const MAX_TIME_COST: u32 = 10;
const MAX_PARALLELISM: u32 = 8;
// The legacy shop data uses 1_500_000.
const MAX_PBKDF2_ITERATIONS: u32 = 2_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HashKind {
    Argon2,
    DjangoPbkdf2Sha256,
}

/// Safe internal metadata, deliberately not a frontend DTO.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Verification {
    pub verified: bool,
    /// None means an unusable, malformed or unsupported encoding.
    pub hash_kind: Option<HashKind>,
    /// Only true after successful verification; never performs the rehash.
    pub needs_rehash: bool,
}

/// Create an Argon2id v19 PHC record with a fresh OS-random salt.
///
/// Requires 8 Unicode characters and at most 1024 UTF-8 bytes, without trimming.
/// Errors contain only safe validation messages or the common internal envelope.
pub fn hash_password(password: &str) -> Result<String> {
    if password.len() > MAX_NEW_PASSWORD_BYTES {
        return Err(ApiError::validation(
            "password",
            "Password must be at most 1024 UTF-8 bytes.",
        ));
    }
    if password.chars().count() < MIN_CHARACTERS {
        return Err(ApiError::validation(
            "password",
            "Password must contain at least eight characters.",
        ));
    }

    encode_password(password)
}

/// Preserve an existing verified credential, including legacy lengths. This is
/// not a new/changed-password path: verification is required before policy rehash.
pub(crate) fn rehash_verified_password(password: &str, encoded: &str) -> Result<String> {
    if !verify_password(password, encoded).verified {
        return Err(ApiError::new(
            "invalid_credentials",
            "Invalid username or password.",
        ));
    }
    encode_password(password)
}

fn encode_password(password: &str) -> Result<String> {
    let params = Params::new(MEMORY_KIB, TIME_COST, PARALLELISM, Some(OUTPUT_BYTES))
        .map_err(|_| ApiError::internal())?;
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password(password.as_bytes())
        .map(|hash| hash.to_string())
        .map_err(|_| ApiError::internal())
}

/// Verify borrowed credentials without enforcing new-password length policy.
///
/// Encoded Argon2 parameters and legacy PBKDF2 iterations/salt are honored up to
/// the ceilings above; a costlier hash fails without running either KDF.
/// All verification failures are non-authentication, with no raw crate errors.
pub fn verify_password(password: &str, encoded: &str) -> Verification {
    let Some(parsed) = parse_hash(encoded) else {
        return Verification {
            verified: false,
            hash_kind: None,
            needs_rehash: false,
        };
    };

    let (kind, verified, needs_rehash) = match parsed {
        ParsedHash::Argon2 { hash, needs_rehash } => (
            HashKind::Argon2,
            Argon2::default()
                .verify_password(password.as_bytes(), &hash)
                .is_ok(),
            needs_rehash,
        ),
        ParsedHash::Django {
            iterations,
            salt,
            digest,
        } => {
            let mut derived = [0u8; OUTPUT_BYTES];
            pbkdf2_hmac::<Sha256>(
                password.as_bytes(),
                salt.as_bytes(),
                iterations,
                &mut derived,
            );
            (
                HashKind::DjangoPbkdf2Sha256,
                bool::from(derived.ct_eq(&digest)),
                true,
            )
        }
    };

    Verification {
        verified,
        hash_kind: Some(kind),
        needs_rehash: verified && needs_rehash,
    }
}

/// Structural support only: does not verify a password or perform expensive work.
/// Account activity/admin eligibility and transactional protection belong to callers.
pub fn supported_usable_hash(encoded: &str) -> bool {
    parse_hash(encoded).is_some()
}

enum ParsedHash<'a> {
    Argon2 {
        hash: PasswordHash,
        needs_rehash: bool,
    },
    Django {
        iterations: u32,
        salt: &'a str,
        digest: [u8; OUTPUT_BYTES],
    },
}

fn parse_hash(encoded: &str) -> Option<ParsedHash<'_>> {
    if encoded.starts_with('$') {
        let mut hash = PasswordHash::new(encoded).ok()?;
        let algorithm = Algorithm::try_from(hash.algorithm.as_str()).ok()?;
        // The reference Argon2 encoding uses v16 when the version is absent.
        // RustCrypto otherwise defaults to v19, so normalize this local parse.
        let version = Version::try_from(hash.version.unwrap_or(16)).ok()?;
        hash.version = Some(version.into());
        // The crate supplies defaults for missing costs; stored credentials must
        // explicitly encode all three so a malformed record cannot use defaults.
        for name in ["m", "t", "p"] {
            hash.params.get(name)?;
        }
        for (index, (name, _)) in hash.params.iter().enumerate() {
            if hash
                .params
                .iter()
                .take(index)
                .any(|(previous, _)| previous == name)
            {
                return None;
            }
        }
        let salt = hash.salt.as_ref()?;
        let output = hash.hash.as_ref()?;
        let params = Params::try_from(&hash).ok()?;
        if params.m_cost() > MAX_MEMORY_KIB
            || params.t_cost() > MAX_TIME_COST
            || params.p_cost() > MAX_PARALLELISM
        {
            return None;
        }
        let needs_rehash = algorithm != Algorithm::Argon2id
            || version != Version::V0x13
            || params.m_cost() != MEMORY_KIB
            || params.t_cost() != TIME_COST
            || params.p_cost() != PARALLELISM
            || output.len() != OUTPUT_BYTES
            || salt.len() < MIN_CURRENT_SALT_BYTES
            || !params.keyid().is_empty()
            || !params.data().is_empty();
        return Some(ParsedHash::Argon2 { hash, needs_rehash });
    }

    let mut fields = encoded.split('$');
    if fields.next()? != "pbkdf2_sha256" {
        return None;
    }
    let iterations = fields.next()?;
    if iterations.is_empty() || !iterations.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let iterations: u32 = iterations.parse().ok()?;
    if iterations == 0 || iterations > MAX_PBKDF2_ITERATIONS {
        return None;
    }
    let salt = fields.next()?;
    let encoded_digest = fields.next()?;
    if salt.is_empty() || fields.next().is_some() || encoded_digest.len() != 44 {
        return None;
    }
    let mut digest = [0u8; OUTPUT_BYTES];
    if STANDARD.decode_slice(encoded_digest, &mut digest).ok()? != OUTPUT_BYTES {
        return None;
    }
    Some(ParsedHash::Django {
        iterations,
        salt,
        digest,
    })
}
