use eqty_faucet_pow::{Mode, Solver, seed_for, verify};
use eqty_faucet_protocol::{Challenge, Hash32, Proof, Word};
use serde_json::Value;

#[test]
fn protocol_vectors_cover_seed_rotation_nonce_bounds_and_forged_hashes() {
    let fixture: Value = serde_json::from_str(eqty_faucet_protocol::CONFORMANCE_VECTORS).unwrap();
    let challenge: Challenge = serde_json::from_value(fixture["challenge"].clone()).unwrap();
    for mode in [Mode::Interpreted, Mode::Compiled] {
        let mut solver = Solver::new(&challenge, mode).unwrap();
        for vector in fixture["proofs"].as_array().unwrap() {
            let nonce: Word = serde_json::from_value(vector["nonce"].clone()).unwrap();
            let hash: Word = serde_json::from_value(vector["hash"].clone()).unwrap();
            let expected_seed: Hash32 = vector["seed"].as_str().unwrap().parse().unwrap();
            assert_eq!(
                seed_for(challenge.digest().unwrap(), nonce.0 / 463),
                expected_seed.0
            );
            assert_eq!(solver.hash(nonce.0), hash.0);
            let proof = Proof {
                challenge_id: challenge.challenge_id,
                nonce,
                hash,
            };
            assert_eq!(
                verify(&challenge, &proof).is_ok(),
                vector["valid"].as_bool().unwrap()
            );
            let mut forged = proof;
            forged.hash = Word(0);
            assert!(verify(&challenge, &forged).is_err());
        }
    }
}

#[test]
fn valid_work_cannot_be_redirected_or_repriced() {
    let fixture: Value = serde_json::from_str(eqty_faucet_protocol::CONFORMANCE_VECTORS).unwrap();
    let challenge: Challenge = serde_json::from_value(fixture["challenge"].clone()).unwrap();
    let vector = fixture["proofs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["valid"] == true)
        .unwrap();
    let proof = Proof {
        challenge_id: challenge.challenge_id,
        nonce: vector["nonce"].as_str().unwrap().parse().unwrap(),
        hash: vector["hash"].as_str().unwrap().parse().unwrap(),
    };
    verify(&challenge, &proof).unwrap();
    let mut changed = challenge.clone();
    changed.recipient.0[0] ^= 1;
    assert!(verify(&changed, &proof).is_err());
    changed = challenge;
    changed.reward.0 += 1;
    assert!(verify(&changed, &proof).is_err());
}

#[test]
fn native_domain_is_distinct_and_v1_identity_cannot_be_relabelled() {
    let fixture: Value = serde_json::from_str(eqty_faucet_protocol::CONFORMANCE_VECTORS).unwrap();
    let erc20: Challenge = serde_json::from_value(fixture["challenge"].clone()).unwrap();
    let mut native = erc20.clone();
    native.token = None;
    assert!(native.validate().is_err());
    native.protocol_version = 2;
    native.difficulty = Word(2);
    assert_ne!(native.digest().unwrap(), erc20.digest().unwrap());
    let mut solver = Solver::new(&native, Mode::Compiled).unwrap();
    let proof = (0..).find_map(|n| solver.attempt(n)).unwrap();
    verify(&native, &proof).unwrap();
    let mut forged = native.clone();
    forged.token = erc20.token;
    assert!(verify(&forged, &proof).is_err());
    native.protocol_version = 1;
    assert!(verify(&native, &proof).is_err());
}
