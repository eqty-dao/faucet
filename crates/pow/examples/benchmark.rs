use eqty_faucet_pow::{Mode, Solver, verify};
use eqty_faucet_protocol::Challenge;
use serde_json::{Value, json};
use std::{hint::black_box, time::Instant};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let fixture: Value = serde_json::from_str(eqty_faucet_protocol::CONFORMANCE_VECTORS)?;
    let challenge: Challenge = serde_json::from_value(fixture["challenge"].clone())?;
    let mut solver = Solver::new(&challenge, Mode::Compiled)?;
    let attempts = 100_000u64;
    let start = Instant::now();
    for nonce in 0..attempts {
        black_box(solver.hash(nonce));
    }
    let solver_seconds = start.elapsed().as_secs_f64();
    let proof = (0..100)
        .find_map(|n| solver.attempt(n))
        .ok_or("no proof found")?;
    let start = Instant::now();
    for _ in 0..1000 {
        verify(&challenge, black_box(&proof))?;
    }
    let verification_seconds = start.elapsed().as_secs_f64();
    println!(
        "{}",
        json!({"architecture":std::env::consts::ARCH,"os":std::env::consts::OS,"algorithm":"hashwx-v1","upstream":"74b567a31276a4c5d7cb232a5b7639467f49f961","workers":1,"attempts":attempts,"attempts_per_second":attempts as f64/solver_seconds,"verification_microseconds":verification_seconds*1000.0})
    );
    Ok(())
}
