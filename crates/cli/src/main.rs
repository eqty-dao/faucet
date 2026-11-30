use clap::{Parser, Subcommand};
use eqty_faucet_client::{
    CancellationToken, ClientError, Event, FaucetClient, MiningOptions, StateStore,
};
use eqty_faucet_protocol::{Address, Amount, DEFAULT_ENDPOINT};
use serde_json::json;
use std::{
    io::{self, Write},
    path::PathBuf,
    time::Duration,
};

#[derive(Parser)]
#[command(
    version,
    about = "Earn small test-EQTY credits through explicit, local CPU work. Test EQTY is not gas."
)]
struct Arguments {
    #[arg(long, global = true, default_value = DEFAULT_ENDPOINT)]
    endpoint: String,
    #[arg(
        long,
        global = true,
        help = "Private state directory. Use a separate directory per recipient/endpoint."
    )]
    state_dir: Option<PathBuf>,
    #[arg(
        long,
        global = true,
        help = "Emit newline-delimited JSON events on stdout"
    )]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Perform foreground CPU work, saving credit and unfinished requests for recovery.
    Mine {
        #[arg(long, default_value = "base-sepolia")]
        network: String,
        #[arg(long)]
        address: Address,
        #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u16).range(1..=256))]
        threads: u16,
        #[arg(long, value_parser = parse_duration, help = "Maximum run duration, e.g. 5m (default 5m without --until)")]
        duration: Option<Duration>,
        #[arg(
            long,
            help = "Stop after earning this many test EQTY in this run, excluding previous credit"
        )]
        until: Option<String>,
    },
    /// Read balances and pending payouts for the saved session.
    Status,
    /// Request a payout or reconcile the existing request. Pending is never reported as confirmed.
    Payout {
        #[arg(
            long,
            help = "Amount in test EQTY (default: available credit, capped at the service maximum)"
        )]
        amount: Option<String>,
        #[arg(long, value_parser = parse_duration, help = "Poll for confirmation for at most this duration; pending state is retained")]
        wait: Option<Duration>,
    },
}

fn parse_duration(input: &str) -> Result<Duration, String> {
    let duration = humantime::parse_duration(input)
        .map_err(|_| "invalid duration; use e.g. 30s or 5m".to_string())?;
    if duration.is_zero() || duration > Duration::from_secs(86400) {
        return Err("duration must be positive and at most 24 hours".to_string());
    }
    Ok(duration)
}

#[tokio::main]
async fn main() {
    let arguments = Arguments::parse();
    let json_output = arguments.json;
    if let Err(error) = run(arguments).await {
        if json_output {
            let _ = output(
                &json!({"event":"error","exit_code":error.exit_code(),"message":error.to_string()}),
            );
        } else {
            eprintln!("{error}");
        }
        std::process::exit(error.exit_code());
    }
}

async fn run(arguments: Arguments) -> Result<(), ClientError> {
    let directory = match arguments.state_dir {
        Some(path) => path,
        None => StateStore::default_directory()?,
    };
    let mut client = FaucetClient::open(&arguments.endpoint, &directory)?;
    let mut emit = |event: Event| -> Result<(), ClientError> {
        if arguments.json {
            output(&event)?;
        } else {
            match event {
                Event::Configured {
                    asset,
                    recipient,
                    threads,
                } => {
                    eprintln!(
                        "{} on {} (chain {}), contract {}, decimals {}, recipient {}",
                        asset.symbol,
                        asset.network,
                        asset.chain_id,
                        asset.token,
                        asset.decimals,
                        recipient
                    );
                    eprintln!(
                        "Reward {} test EQTY/proof; difficulty {}; minimum payout {} test EQTY; {} CPU thread(s).",
                        asset.reward.format_tokens(asset.decimals)?,
                        asset.difficulty,
                        asset.min_payout.format_tokens(asset.decimals)?,
                        threads
                    );
                }
                Event::Credited {
                    credited,
                    duplicate,
                    balance,
                } => eprintln!(
                    "Accepted {credited} base units (recovered duplicate: {duplicate}); available {} base units.",
                    balance.available
                ),
                Event::Payout {
                    payout,
                    explorer_links,
                } => {
                    eprintln!(
                        "Payout {}: {:?}, amount {} base units.",
                        payout.id, payout.state, payout.amount
                    );
                    for hash in payout.transaction_hashes {
                        eprintln!("Transaction: {hash}");
                    }
                    for link in explorer_links {
                        eprintln!("Explorer: {link}");
                    }
                }
                Event::Stopped { summary } => eprintln!(
                    "Stopped: {:?}; earned {} base units this run. Accepted credit remains saved.",
                    summary.reason, summary.earned_this_run
                ),
            }
        }
        Ok(())
    };
    match arguments.command {
        Command::Mine {
            network,
            address,
            threads,
            duration,
            until,
        } => {
            let asset = client.prepare(&network, address).await?;
            let until = until
                .as_deref()
                .map(|v| Amount::parse_tokens(v, asset.decimals))
                .transpose()
                .map_err(|_| {
                    ClientError::Configuration("invalid token target or excess decimal precision")
                })?;
            let duration = duration.or_else(|| until.is_none().then_some(Duration::from_secs(300)));
            let cancel = CancellationToken::new();
            let signal_cancel = cancel.clone();
            let signal = tokio::spawn(async move {
                if tokio::signal::ctrl_c().await.is_ok() {
                    signal_cancel.cancel();
                }
            });
            let result = client
                .mine(
                    MiningOptions {
                        threads: threads.into(),
                        duration,
                        until,
                    },
                    cancel,
                    &mut emit,
                )
                .await;
            signal.abort();
            result?;
        }
        Command::Status => {
            let status = client.status().await?;
            if arguments.json {
                output(&json!({"event":"status","status":status}))?;
            } else {
                println!(
                    "Available: {} test EQTY; reserved: {}; paid: {}",
                    status
                        .balance
                        .available
                        .format_tokens(status.asset.decimals)?,
                    status
                        .balance
                        .reserved
                        .format_tokens(status.asset.decimals)?,
                    status.balance.paid.format_tokens(status.asset.decimals)?
                );
                for payout in status.pending_payouts {
                    let explorer_links = client.explorer_links(&payout)?;
                    emit(Event::Payout {
                        payout,
                        explorer_links,
                    })?;
                }
            }
        }
        Command::Payout { amount, wait } => {
            let decimals = client.asset()?.decimals;
            let amount = amount
                .as_deref()
                .map(|v| Amount::parse_tokens(v, decimals))
                .transpose()
                .map_err(|_| {
                    ClientError::Configuration("invalid token amount or excess decimal precision")
                })?;
            let payout = client.payout(amount, &mut emit).await?;
            if let Some(wait) = wait {
                let cancel = CancellationToken::new();
                let signal_cancel = cancel.clone();
                let signal = tokio::spawn(async move {
                    if tokio::signal::ctrl_c().await.is_ok() {
                        signal_cancel.cancel();
                    }
                });
                let result = client.track_payout(payout, wait, cancel, &mut emit).await;
                signal.abort();
                result?;
            }
        }
    }
    Ok(())
}

fn output(value: &impl serde::Serialize) -> Result<(), ClientError> {
    let mut stdout = io::stdout().lock();
    serde_json::to_writer(&mut stdout, value).map_err(|_| ClientError::InvalidResponse)?;
    writeln!(stdout)?;
    stdout.flush()?;
    Ok(())
}
