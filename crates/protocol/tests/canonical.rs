use eqty_faucet_protocol::{Challenge, Hash32};
use serde_json::Value;

#[test]
fn canonical_encoding_matches_independent_python_vector_and_binds_every_field() {
    let vector: Value = serde_json::from_str(include_str!("../vectors/pow-v1.json")).unwrap();
    let challenge: Challenge = serde_json::from_value(vector["challenge"].clone()).unwrap();
    assert_eq!(
        hex::encode(challenge.canonical_bytes().unwrap()),
        vector["canonical_hex"]
    );
    assert_eq!(
        challenge.digest().unwrap(),
        vector["digest"]
            .as_str()
            .unwrap()
            .parse::<Hash32>()
            .unwrap()
    );
    for field in [
        "protocol_version",
        "algorithm",
        "policy_version",
        "session_id",
        "challenge_id",
        "seed",
        "chain_id",
        "token",
        "recipient",
        "reward",
        "difficulty",
        "nonces_per_seed",
        "max_proofs",
        "issued_at",
        "expires_at",
    ] {
        let mut changed = vector["challenge"].clone();
        changed[field] = match field {
            "algorithm" => "sha256".into(),
            "session_id" | "challenge_id" => "00000000-0000-0000-0000-000000000099".into(),
            "seed" => format!("0x{}", "77".repeat(32)).into(),
            "token" | "recipient" => format!("0x{}", "88".repeat(20)).into(),
            "reward" => "1000000000001".into(),
            "difficulty" => "3".into(),
            _ => (changed[field].as_u64().unwrap() + 1).into(),
        };
        let changed: Challenge = serde_json::from_value(changed).unwrap();
        if let Ok(digest) = changed.digest() {
            assert_ne!(digest, challenge.digest().unwrap(), "{field}");
        }
    }
}
