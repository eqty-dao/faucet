use eqty_faucet_client::test_support::{Faults, TestService};
use serde_json::Value;
use std::{
    ffi::OsString,
    path::Path,
    process::{Command, Output},
};

async fn cli(endpoint: &str, state: &Path, arguments: &[&str]) -> Output {
    let binary = std::env::var_os("EQTY_FAUCET_TEST_BINARY")
        .unwrap_or_else(|| env!("CARGO_BIN_EXE_eqty-faucet").into());
    cli_binary(binary, endpoint, state, arguments).await
}

async fn cli_binary(binary: OsString, endpoint: &str, state: &Path, arguments: &[&str]) -> Output {
    let endpoint = endpoint.to_owned();
    let state = state.join("private-state");
    let arguments: Vec<_> = arguments.iter().map(|v| v.to_string()).collect();
    tokio::task::spawn_blocking(move || {
        Command::new(binary)
            .args(["--json", "--endpoint", &endpoint, "--state-dir"])
            .arg(state)
            .args(arguments)
            .output()
            .unwrap()
    })
    .await
    .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires previous and current client binaries; run through public-channel upgrade CI"]
async fn released_client_upgrade_preserves_private_state_and_credit() {
    let old = std::env::var_os("EQTY_FAUCET_OLD_BINARY").expect("set the previous release binary");
    let new = std::env::var_os("EQTY_FAUCET_TEST_BINARY").expect("set the current release binary");
    for (binary, expected) in [(&old, "0.1.0"), (&new, env!("CARGO_PKG_VERSION"))] {
        let output = Command::new(binary).arg("--version").output().unwrap();
        assert!(output.status.success());
        assert_eq!(
            String::from_utf8(output.stdout).unwrap().trim(),
            format!("eqty-faucet {expected}")
        );
    }
    assert_ne!(env!("CARGO_PKG_VERSION"), "0.1.0");
    let service = TestService::start(false, Faults::default()).await;
    let state = tempfile::tempdir().unwrap();
    let arguments = [
        "mine",
        "--address",
        "0x0505050505050505050505050505050505050505",
        "--threads",
        "1",
        "--until",
        "0.000003",
        "--duration",
        "10s",
    ];
    let earned = events(&cli_binary(old, &service.endpoint, state.path(), &arguments).await);
    assert_eq!(earned.last().unwrap()["summary"]["earned_this_run"], "3");
    let status =
        events(&cli_binary(new.clone(), &service.endpoint, state.path(), &["status"]).await);
    assert_eq!(status[0]["status"]["balance"]["available"], "3");
    let payout = events(&cli_binary(new, &service.endpoint, state.path(), &["payout"]).await);
    assert_eq!(payout[0]["payout"]["state"], "confirmed");
    assert_eq!(payout[0]["payout"]["amount"], "3");
    assert_eq!(service.counts().0, 3);
    assert_eq!(service.counts().1, 1);
}

fn events(output: &Output) -> Vec<Value> {
    assert!(
        output.status.success(),
        "stdout: {} stderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    let stdout = std::str::from_utf8(&output.stdout).unwrap();
    assert!(!stdout.contains("resume_token"));
    assert!(!stdout.contains("Bearer"));
    stdout
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn binary_mines_resumes_reads_status_and_requests_payout() {
    let service = TestService::start_joint(false, Faults::default()).await;
    let state = tempfile::tempdir().unwrap();
    let args = [
        "mine",
        "--address",
        "0x0505050505050505050505050505050505050505",
        "--threads",
        "2",
        "--amount",
        "0.000003",
    ];
    let mined = events(&cli(&service.endpoint, state.path(), &args).await);
    let stopped = mined.last().unwrap();
    assert_eq!(stopped["event"], "stopped");
    assert_eq!(stopped["summary"]["reason"], "target");
    assert_eq!(stopped["summary"]["earned_this_run"], "3");
    let status = events(&cli(&service.endpoint, state.path(), &["status"]).await);
    assert_eq!(status[0]["status"]["balance"]["available"], "3");
    let paid = events(&cli(&service.endpoint, state.path(), &["payout"]).await);
    assert_eq!(paid[0]["data"]["payout"]["state"], "confirmed");
    assert_eq!(paid[1]["data"]["payout"]["state"], "confirmed");
    assert_eq!(paid[0]["data"]["payout"]["amount"], "3");
    events(&cli(&service.endpoint, state.path(), &args).await);
    assert_eq!(service.counts().0, 6);
    assert_eq!(service.counts().1, 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn binary_reports_machine_readable_configuration_failure() {
    let state = tempfile::tempdir().unwrap();
    let output = cli("http://example.com/api/v1", state.path(), &["status"]).await;
    assert_eq!(output.status.code(), Some(2));
    let error: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(error["event"], "error");
    assert_eq!(error["exit_code"], 2);
    assert!(output.stderr.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn amount_target_spans_automatic_payouts_without_a_duration() {
    let service = TestService::start_joint(true, Faults::default()).await;
    let state = tempfile::tempdir().unwrap();
    let mined = events(
        &cli(
            &service.endpoint,
            state.path(),
            &[
                "mine",
                "--address",
                "0x0505050505050505050505050505050505050505",
                "--amount",
                "0.000006",
            ],
        )
        .await,
    );
    let summary = &mined.last().unwrap()["summary"];
    assert_eq!(summary["reason"], "target");
    assert_eq!(summary["earned_this_run"], "6");
    assert_eq!(summary["balance"]["paid"], "6");
    assert_eq!(summary["balance"]["available"], "0");
    assert_eq!(service.counts().0, 6);
    assert_eq!(service.counts().1, 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn default_command_stops_at_both_payout_thresholds_and_only_counts_new_credit() {
    let service = TestService::start_joint(true, Faults::default()).await;
    let state = tempfile::tempdir().unwrap();
    let args = [
        "mine",
        "--address",
        "0x0505050505050505050505050505050505050505",
    ];
    for _ in 0..2 {
        let records = events(&cli(&service.endpoint, state.path(), &args).await);
        let summary = &records.last().unwrap()["summary"];
        assert_eq!(summary["reason"], "target");
        assert_eq!(summary["earned_this_run"], "3");
        assert_eq!(summary["companion"]["earned_this_run"], "3");
        assert_eq!(
            records.iter().find(|r| r["event"] == "configured").unwrap()["threads"],
            1
        );
    }
    assert_eq!(service.counts().0, 6);
}

async fn automatic_cli(endpoint: &str, state: &Path, arguments: &[&str], agent: bool) -> Output {
    let binary = std::env::var_os("EQTY_FAUCET_TEST_BINARY")
        .unwrap_or_else(|| env!("CARGO_BIN_EXE_eqty-faucet").into());
    let endpoint = endpoint.to_owned();
    let state = state.join("private-state");
    let arguments: Vec<_> = arguments.iter().map(|value| value.to_string()).collect();
    tokio::task::spawn_blocking(move || {
        let mut command = Command::new(binary);
        for key in [
            "CODEX_CI",
            "CODEX_THREAD_ID",
            "CLAUDECODE",
            "GEMINI_CLI",
            "CURSOR_AGENT",
        ] {
            command.env_remove(key);
        }
        if agent {
            command.env("CLAUDECODE", "1");
        }
        command
            .args(["--endpoint", &endpoint, "--state-dir"])
            .arg(state)
            .args(arguments)
            .output()
            .unwrap()
    })
    .await
    .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn redirected_output_is_json_and_human_override_formats_real_balances() {
    let service = TestService::start_joint(false, Faults::default()).await;
    let state = tempfile::tempdir().unwrap();
    let output = automatic_cli(
        &service.endpoint,
        state.path(),
        &[
            "mine",
            "--address",
            "0x0505050505050505050505050505050505050505",
            "--amount",
            "0.000003",
        ],
        false,
    )
    .await;
    assert_eq!(
        events(&output).last().unwrap()["summary"]["earned_this_run"],
        "3"
    );
    let output = automatic_cli(
        &service.endpoint,
        state.path(),
        &["--human", "status"],
        true,
    )
    .await;
    assert!(output.status.success() && output.stderr.is_empty());
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("EQTY Faucet") && text.contains("Available    0.000003 EQTY"));
    assert!(text.contains("Paid total") && text.contains("Payout range"));
    assert!(!text.contains("\x1b") && !text.contains("\"event\""));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn automatic_agent_errors_and_explicit_format_conflicts_are_predictable() {
    let state = tempfile::tempdir().unwrap();
    let output = automatic_cli("http://127.0.0.1:1/api/v1", state.path(), &["status"], true).await;
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap()["event"],
        "error"
    );
    assert!(output.stderr.is_empty());
    let output = automatic_cli(
        "http://127.0.0.1:1/api/v1",
        state.path(),
        &["--json", "--human", "status"],
        false,
    )
    .await;
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("cannot be used with"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn native_cli_selects_eth_and_resumes_with_correct_units() {
    let service = TestService::start_joint(true, Faults::default()).await;
    let state = tempfile::tempdir().unwrap();
    let mined = cli(
        &service.endpoint,
        state.path(),
        &[
            "mine",
            "--address",
            "0x0505050505050505050505050505050505050505",
            "--threads",
            "1",
            "--until",
            "0.000000000000000005",
            "ETH",
            "--duration",
            "10s",
        ],
    )
    .await;
    let records = events(&mined);
    assert_eq!(records.last().unwrap()["summary"]["earned_this_run"], "5");
    let status = events(&cli(&service.endpoint, state.path(), &["status"]).await);
    assert_eq!(status[0]["status"]["asset"]["symbol"], "ETH");
    assert_eq!(status[0]["status"]["balance"]["paid"], "3");
    assert_eq!(status[1]["status"]["asset"]["symbol"], "EQTY");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn until_eqty_still_earns_eth_and_continuous_rejects_implicit_bounds() {
    let service = TestService::start_joint(
        false,
        Faults {
            lost_proof_responses: 1,
            ..Faults::default()
        },
    )
    .await;
    let state = tempfile::tempdir().unwrap();
    let args = [
        "mine",
        "--address",
        "0x0505050505050505050505050505050505050505",
        "--until",
        "0.000002",
        "EQTY",
    ];
    let records = events(&cli(&service.endpoint, state.path(), &args).await);
    assert_eq!(records.last().unwrap()["summary"]["earned_this_run"], "2");
    assert_eq!(
        records.last().unwrap()["summary"]["companion"]["earned_this_run"],
        "2"
    );
    assert_eq!(service.counts().0, 2);
    for bound in [vec!["--duration", "1s"], vec!["--until", "1", "ETH"]] {
        let mut args = vec![
            "mine",
            "--address",
            "0x0505050505050505050505050505050505050505",
            "--continuous",
        ];
        args.extend(bound);
        let result = cli(&service.endpoint, state.path(), &args).await;
        assert_eq!(result.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&result.stderr).contains("cannot be used with"));
    }
}
