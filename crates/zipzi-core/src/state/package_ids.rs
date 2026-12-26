//! Stable identities shared by package import and declaration lookup after editing.
use sha2::{Digest, Sha256};

pub fn stable_package_id(
    document_id: &str,
    parts: &[&[u8]],
    contains_id: impl Fn(&str) -> bool,
) -> String {
    for salt in 0u64.. {
        let mut digest = Sha256::new();
        digest.update(document_id);
        for part in parts {
            digest.update(part);
        }
        digest.update(salt.to_le_bytes());
        let mut bytes: [u8; 16] = digest.finalize()[..16].try_into().unwrap();
        bytes[6] = (bytes[6] & 0x0f) | 0x80;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        let id = uuid::Uuid::from_bytes(bytes).to_string();
        if !contains_id(&id) {
            return id;
        }
    }
    unreachable!("salt space exhausted")
}

/// Repeated references share the ID of the first declaration.
pub fn model3_expression_id(
    document_id: &str,
    first: usize,
    original_name: &str,
    contains_id: impl Fn(&str) -> bool,
) -> String {
    stable_package_id(
        document_id,
        &[
            b"expression",
            &(first as u64).to_le_bytes(),
            original_name.as_bytes(),
        ],
        contains_id,
    )
}
