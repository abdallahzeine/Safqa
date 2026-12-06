//! A stored password hash must not decide how much work verifying it takes.

use argon2::{Algorithm, Argon2, Params, Version, password_hash::PasswordHasher};
use base64::{Engine, engine::general_purpose::STANDARD};
use pbkdf2::pbkdf2_hmac;
use safqa::password::{
    HashKind, Verification, hash_password, supported_usable_hash, verify_password,
};
use sha2::Sha256;
use std::time::{Duration, Instant};

const PASSWORD: &str = "password1";

const REFUSED: Verification = Verification {
    verified: false,
    hash_kind: None,
    needs_rehash: false,
};

/// A correct Argon2id hash of `PASSWORD` with these costs.
fn argon2_hash(m: u32, t: u32, p: u32) -> String {
    let params = Params::new(m, t, p, Some(32)).expect("test costs");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password(PASSWORD.as_bytes())
        .expect("hash")
        .to_string()
}

/// A correct Django PBKDF2 hash of `PASSWORD` with this iteration count.
fn django_hash(iterations: u32) -> String {
    let mut digest = [0u8; 32];
    pbkdf2_hmac::<Sha256>(PASSWORD.as_bytes(), b"testSalt", iterations, &mut digest);
    format!(
        "pbkdf2_sha256${iterations}$testSalt${}",
        STANDARD.encode(digest)
    )
}

fn assert_refused(encoded: &str) {
    assert_eq!(verify_password(PASSWORD, encoded), REFUSED);
    assert!(!supported_usable_hash(encoded));
}

#[test]
fn argon2_memory_above_the_ceiling_is_refused() {
    assert_refused(&argon2_hash(262_145, 1, 1));
}

#[test]
fn argon2_time_cost_above_the_ceiling_is_refused() {
    assert_refused(&argon2_hash(64, 11, 1));
}

#[test]
fn argon2_parallelism_above_the_ceiling_is_refused() {
    assert_refused(&argon2_hash(128, 1, 9));
}

#[test]
fn pbkdf2_iterations_above_the_ceiling_are_refused() {
    assert_refused(&django_hash(2_000_001));
}

#[test]
fn absurd_costs_are_refused_without_doing_the_work() {
    let argon = |params: &str| {
        format!(
            "$argon2id$v=19${params}$c29tZXNhbHRzb21lc2FsdA$\
             AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"
        )
    };
    let started = Instant::now();
    for encoded in [
        argon("m=4294967295,t=1,p=1"),
        argon("m=64,t=4294967295,p=1"),
        format!(
            "pbkdf2_sha256$4294967295$testSalt${}",
            STANDARD.encode([0; 32])
        ),
    ] {
        assert_refused(&encoded);
    }
    assert!(started.elapsed() < Duration::from_secs(1));
}

#[test]
fn argon2_costs_at_the_ceiling_still_verify() {
    for encoded in [
        argon2_hash(262_144, 1, 1),
        argon2_hash(64, 10, 1),
        argon2_hash(64, 1, 8),
    ] {
        let checked = verify_password(PASSWORD, &encoded);
        assert!(checked.verified);
        assert_eq!(checked.hash_kind, Some(HashKind::Argon2));
        assert!(supported_usable_hash(&encoded));
    }
}

#[test]
fn the_apps_own_hashes_verify_and_need_no_rehash() {
    let encoded = hash_password(PASSWORD).expect("hash");
    assert_eq!(
        verify_password(PASSWORD, &encoded),
        Verification {
            verified: true,
            hash_kind: Some(HashKind::Argon2),
            needs_rehash: false,
        }
    );
}

#[test]
fn legacy_pbkdf2_hashes_up_to_the_ceiling_verify_and_need_rehash() {
    // 1_500_000 is the highest count in the legacy shop data.
    for iterations in [1_500_000, 2_000_000] {
        assert_eq!(
            verify_password(PASSWORD, &django_hash(iterations)),
            Verification {
                verified: true,
                hash_kind: Some(HashKind::DjangoPbkdf2Sha256),
                needs_rehash: true,
            }
        );
    }
}
