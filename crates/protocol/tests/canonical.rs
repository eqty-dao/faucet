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

#[test]
fn joint_preimage_binds_both_rewards_and_keeps_legacy_encoding_unchanged() {
    use eqty_faucet_protocol::{Amount, NativeReward};
    let vector: Value = serde_json::from_str(include_str!("../vectors/pow-v1.json")).unwrap();
    let legacy: Challenge = serde_json::from_value(vector["challenge"].clone()).unwrap();
    assert!(
        serde_json::to_value(&legacy)
            .unwrap()
            .get("native_reward")
            .is_none()
    );
    let mut joint = legacy.clone();
    joint.protocol_version = 3;
    joint.chain_id = 84532;
    joint.native_reward = Some(NativeReward {
        asset_id: "eth-base-sepolia".into(),
        policy_version: 1,
        reward: Amount(3),
    });
    let bytes = joint.canonical_bytes().unwrap();
    assert!(bytes.starts_with(b"eqty-faucet/pow/v3\0joint\0hashwx-v1\0"));
    let digest = joint.digest().unwrap();
    for field in ["asset_id", "policy_version", "reward"] {
        let mut changed = serde_json::to_value(&joint).unwrap();
        changed["native_reward"][field] = match field {
            "asset_id" => "other-eth".into(),
            "policy_version" => 2.into(),
            _ => "4".into(),
        };
        let changed: Challenge = serde_json::from_value(changed).unwrap();
        assert_ne!(changed.digest().unwrap(), digest);
    }
    let mut changed = joint.clone();
    changed.reward.0 += 1;
    assert_ne!(changed.digest().unwrap(), digest);
    changed = joint.clone();
    changed.native_reward = None;
    assert!(changed.validate().is_err());
    changed = joint;
    changed.protocol_version = 1;
    assert!(changed.validate().is_err());
}
