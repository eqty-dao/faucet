use eqty_faucet_client::{ClientError, Event, StopReason};
use eqty_faucet_protocol::{Amount, Asset, Balance, ErrorCode, PayoutState, SessionStatus};
use serde::Serialize;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    io::{self, IsTerminal, Write},
    time::{Duration, Instant},
};

pub struct Output<W: Write> {
    json: bool,
    view: RefCell<View<W>>,
}

struct View<W: Write> {
    writer: W,
    interactive: bool,
    color: bool,
    columns: usize,
    started: Instant,
    phase: &'static str,
    frame: usize,
    progress: bool,
    asset: Option<Asset>,
    balance: Balance,
    balance_known: bool,
    target: Option<Amount>,
    duration: Option<Duration>,
    payouts: HashMap<String, PayoutState>,
    links: HashSet<String>,
}

impl<W: Write> Output<W> {
    pub fn new(json: bool, writer: W, interactive: bool, color: bool, columns: usize) -> Self {
        Self {
            json,
            view: RefCell::new(View {
                writer,
                interactive: interactive && !json,
                color: color && !json,
                columns,
                started: Instant::now(),
                phase: "Connecting",
                frame: 0,
                progress: false,
                asset: None,
                balance: Balance::default(),
                balance_known: false,
                target: None,
                duration: None,
                payouts: HashMap::new(),
                links: HashSet::new(),
            }),
        }
    }

    pub fn is_json(&self) -> bool {
        self.json
    }

    pub fn start(&self) -> Result<(), ClientError> {
        if !self.json {
            let mut view = self.view.borrow_mut();
            let title = view.highlight("EQTY Faucet");
            view.line(&format!("\n{title}"))?;
            if !view.interactive {
                view.line("Connecting to faucet...")?;
            }
            view.writer.flush()?;
        }
        Ok(())
    }

    pub fn set_asset(&self, asset: &Asset) {
        self.view.borrow_mut().asset = Some(asset.clone());
    }

    pub fn set_balance(&self, balance: &Balance) {
        let mut view = self.view.borrow_mut();
        view.balance = balance.clone();
        view.balance_known = true;
    }

    pub fn set_limits(&self, target: Option<Amount>, duration: Option<Duration>) {
        let mut view = self.view.borrow_mut();
        view.target = target;
        view.duration = duration;
    }

    pub fn json(&self, value: &impl Serialize) -> Result<(), ClientError> {
        let mut view = self.view.borrow_mut();
        serde_json::to_writer(&mut view.writer, value).map_err(|_| ClientError::InvalidResponse)?;
        writeln!(view.writer)?;
        view.writer.flush()?;
        Ok(())
    }

    pub fn event(&self, event: Event) -> Result<(), ClientError> {
        if self.json {
            return self.json(&event);
        }
        if let Event::AssetEvent { asset, data } = event {
            let (previous_asset, previous_balance, previous_known) = {
                let mut view = self.view.borrow_mut();
                (
                    view.asset.replace(asset),
                    view.balance.clone(),
                    view.balance_known,
                )
            };
            let result = self.event(*data);
            let mut view = self.view.borrow_mut();
            view.asset = previous_asset;
            view.balance = previous_balance;
            view.balance_known = previous_known;
            return result;
        }
        let mut view = self.view.borrow_mut();
        match event {
            Event::AssetEvent { .. } => unreachable!("handled above"),
            Event::Companion { asset } => {
                view.line(&format!(
                    "  Also earning {} with every proof · payout from {} {}",
                    asset.symbol,
                    asset.min_payout.format_tokens(asset.decimals)?,
                    asset.symbol
                ))?;
            }
            Event::Configured {
                asset,
                recipient,
                threads,
            } => {
                view.asset = Some(asset.clone());
                view.phase = "Mining";
                let symbol = view
                    .asset
                    .as_ref()
                    .map(|a| a.symbol.clone())
                    .unwrap_or_default();
                view.line(&format!("Base Sepolia · test {symbol}\n"))?;
                view.line(&format!("  Wallet       {recipient}"))?;
                if let Some(target) = view.target {
                    let amount = view.tokens(target)?;
                    view.line(&format!("  Goal         {amount} of new credit"))?;
                }
                view.line(&format!(
                    "  CPU          {threads} thread{}",
                    if threads == 1 { "" } else { "s" }
                ))?;
                if let Some(duration) = view.duration {
                    view.line(&format!(
                        "  Time limit   {}",
                        humantime::format_duration(duration)
                    ))?;
                }
                let minimum = view.tokens(asset.min_payout)?;
                let payout = match asset.auto_payout {
                    Some(threshold) if threshold == asset.min_payout => {
                        format!("Automatic from {minimum}")
                    }
                    Some(threshold) => format!(
                        "Automatic from {}; minimum {minimum}",
                        view.tokens(threshold)?
                    ),
                    None => format!("Minimum {minimum}"),
                };
                view.line(&format!("  Payout       {payout}"))?;
                if view.balance_known {
                    view.balances()?;
                }
                view.line("\n  Ctrl-C to stop. Your session is saved.\n")?;
            }
            Event::Credited {
                credited,
                duplicate,
                balance,
            } => {
                view.balance = balance;
                view.balance_known = true;
                if !view.interactive {
                    let amount = view.tokens(credited)?;
                    let available = view.tokens(view.balance.available)?;
                    if duplicate {
                        view.line(&format!(
                            "  Existing proof recovered · Available {available}"
                        ))?;
                    } else {
                        view.line(&format!("  +{amount} credited · Available {available}"))?;
                    }
                }
            }
            Event::Payout {
                payout,
                explorer_links,
            } => {
                // This event has no balance snapshot. Do not display pre-reservation credit as available.
                view.balance_known = false;
                let changed =
                    view.payouts.insert(payout.id.to_string(), payout.state) != Some(payout.state);
                if changed {
                    let label = match payout.state {
                        PayoutState::Queued => "Payout requested",
                        PayoutState::Prepared => "Transfer prepared",
                        PayoutState::Broadcast => "Transfer sent",
                        PayoutState::Reconciling => "Checking transfer",
                        PayoutState::Confirmed => "Received",
                        PayoutState::Failed => "Transfer failed",
                    };
                    let amount = view.tokens(payout.amount)?;
                    view.line(&format!("  {label} · {amount}"))?;
                }
                for link in explorer_links {
                    if view.links.insert(link.clone()) {
                        view.line(&format!("  {}", terminal_text(&link)))?;
                    }
                }
            }
            Event::Stopped { summary } => {
                view.balance = summary.balance;
                view.balance_known = true;
                let label = match summary.reason {
                    StopReason::Target => "Goal reached",
                    StopReason::Duration => "Time limit reached",
                    StopReason::Interrupted => "Stopped",
                };
                let heading = view.highlight(label);
                view.line(&format!("\n{heading}"))?;
                let amount = view.tokens(summary.earned_this_run)?;
                view.line(&format!("  Earned       {amount} this run"))?;
                view.balances()?;
                if let Some(other) = summary.companion {
                    view.line(&format!(
                        "  Also earned  {} {} this run",
                        other.earned_this_run.format_tokens(other.asset.decimals)?,
                        other.asset.symbol
                    ))?;
                    view.line(&format!(
                        "  {} credit   {} available · {} reserved · {} paid",
                        other.asset.symbol,
                        other
                            .balance
                            .available
                            .format_tokens(other.asset.decimals)?,
                        other.balance.reserved.format_tokens(other.asset.decimals)?,
                        other.balance.paid.format_tokens(other.asset.decimals)?
                    ))?;
                }
                view.line("  Continue later with the same session.\n")?;
            }
        }
        view.writer.flush()?;
        Ok(())
    }

    pub fn status(&self, status: &SessionStatus) -> Result<(), ClientError> {
        if self.json {
            return self.json(&serde_json::json!({"event":"status","status":status}));
        }
        let mut view = self.view.borrow_mut();
        view.asset = Some(status.asset.clone());
        view.balance = status.balance.clone();
        view.balance_known = true;
        let symbol = view
            .asset
            .as_ref()
            .map(|a| a.symbol.clone())
            .unwrap_or_default();
        view.line(&format!("Base Sepolia · test {symbol}\n"))?;
        view.line(&format!("  Wallet       {}", status.recipient))?;
        view.balances()?;
        let minimum = view.tokens(status.asset.min_payout)?;
        let maximum = view.tokens(status.asset.max_payout)?;
        view.line(&format!("  Payout range {minimum} to {maximum}\n"))?;
        view.writer.flush()?;
        Ok(())
    }

    pub fn waiting_for_payout(&self) {
        self.view.borrow_mut().phase = "Following payout";
    }

    pub fn tick(&self) -> Result<(), ClientError> {
        let mut view = self.view.borrow_mut();
        if !view.interactive {
            return Ok(());
        }
        let frames = ['|', '/', '-', '\\'];
        let frame = frames[view.frame % frames.len()];
        view.frame += 1;
        let elapsed = elapsed(view.started.elapsed());
        let mut line = format!("  {frame} {} · {elapsed}", view.phase);
        if view.asset.is_some() && view.balance_known && view.phase == "Mining" {
            let available = view.tokens(view.balance.available)?;
            let paid = view.tokens(view.balance.paid)?;
            let balances = format!(" · Available {available}");
            let paid = format!(" · Paid total {paid}");
            if line.chars().count() + balances.chars().count() + paid.chars().count()
                < view.columns.saturating_sub(1)
            {
                line.push_str(&balances);
                line.push_str(&paid);
            } else if line.chars().count() + balances.chars().count()
                < view.columns.saturating_sub(1)
            {
                line.push_str(&balances);
            }
        }
        if line.chars().count() >= view.columns.saturating_sub(1) {
            line = format!("  {frame} Working · {elapsed}");
        }
        write!(view.writer, "\r\x1b[2K{line}")?;
        view.progress = true;
        view.writer.flush()?;
        Ok(())
    }

    pub fn complete(&self) -> Result<(), ClientError> {
        let mut view = self.view.borrow_mut();
        view.clear()?;
        if !self.json
            && view.phase == "Following payout"
            && view
                .payouts
                .values()
                .any(|state| !matches!(state, PayoutState::Confirmed | PayoutState::Failed))
        {
            view.line("  Transfer is still pending. Follow it with eqty-faucet status.")?;
            view.writer.flush()?;
        }
        Ok(())
    }

    pub fn finish(&self) -> Result<(), ClientError> {
        self.view.borrow_mut().clear()?;
        Ok(())
    }

    pub fn error(&self, error: &ClientError) {
        let _ = self.finish();
        if self.json {
            let _ = self.json(&serde_json::json!({"event":"error","exit_code":error.exit_code(),"message":error.to_string()}));
        } else {
            let label = if self.view.borrow().color && io::stderr().is_terminal() {
                "\x1b[1;31mError\x1b[0m"
            } else {
                "Error"
            };
            eprintln!("{label}: {}", terminal_text(&friendly_error(error)));
        }
    }
}

impl<W: Write> View<W> {
    fn highlight(&self, text: &str) -> String {
        if self.color {
            format!("\x1b[1;34m{text}\x1b[0m")
        } else {
            text.to_owned()
        }
    }

    fn clear(&mut self) -> io::Result<()> {
        if self.progress {
            write!(self.writer, "\r\x1b[2K")?;
            self.progress = false;
            self.writer.flush()?;
        }
        Ok(())
    }

    fn line(&mut self, text: &str) -> io::Result<()> {
        self.clear()?;
        writeln!(self.writer, "{text}")
    }

    fn tokens(&self, amount: Amount) -> Result<String, ClientError> {
        let asset = self.asset.as_ref().ok_or(ClientError::NoSession)?;
        Ok(format!(
            "{} {}",
            amount.format_tokens(asset.decimals)?,
            asset.symbol
        ))
    }

    fn balances(&mut self) -> Result<(), ClientError> {
        for (label, amount) in [
            ("Available", self.balance.available),
            ("In transfer", self.balance.reserved),
            ("Paid total", self.balance.paid),
        ] {
            let amount = self.tokens(amount)?;
            self.line(&format!("  {label:<12} {amount}"))?;
        }
        Ok(())
    }
}

fn elapsed(duration: Duration) -> String {
    let seconds = duration.as_secs();
    if seconds >= 3600 {
        format!(
            "{:02}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    } else {
        format!("{:02}:{:02}", seconds / 60, seconds % 60)
    }
}

fn terminal_text(text: &str) -> String {
    let mut safe = String::new();
    for character in text.chars() {
        if character.is_control() {
            safe.extend(character.escape_default());
        } else {
            safe.push(character);
        }
    }
    safe
}

fn friendly_error(error: &ClientError) -> String {
    match error {
        ClientError::NoSession => "No saved session yet. Start with eqty-faucet mine --address 0xYOUR_ADDRESS --amount 10.".into(),
        ClientError::Remote { code: ErrorCode::TreasuryUnavailable | ErrorCode::CapacityExhausted, .. } => "The faucet is temporarily unavailable. Existing credit is kept; try again later.".into(),
        ClientError::Remote { code: ErrorCode::InsufficientCredit, .. } => "Check your available credit and payout limits with eqty-faucet status.".into(),
        _ => error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eqty_faucet_client::MiningSummary;
    use eqty_faucet_protocol::{Address, Payout, Word};

    const QUARTER: Amount = Amount(250_000_000_000_000_000);
    const TEN: Amount = Amount(10_000_000_000_000_000_000);

    fn asset() -> Asset {
        Asset {
            id: "eqty-base-sepolia".into(),
            network: "base-sepolia".into(),
            chain_id: 84532,
            token: Some(Address([4; 20])),
            symbol: "EQTY".into(),
            decimals: 18,
            policy_version: 2,
            reward: QUARTER,
            difficulty: Word(4_400_000),
            min_payout: TEN,
            max_payout: Amount(TEN.0 * 100),
            auto_payout: Some(TEN),
            available: true,
            explorer_transaction_url: "https://sepolia.basescan.org/tx/".into(),
        }
    }

    fn configured() -> Event {
        Event::Configured {
            asset: asset(),
            recipient: Address([5; 20]),
            threads: 1,
        }
    }

    fn payout(state: PayoutState) -> Event {
        Event::Payout {
            payout: Payout {
                id: "00000000-0000-0000-0000-000000000001".parse().unwrap(),
                session_id: "00000000-0000-0000-0000-000000000002".parse().unwrap(),
                amount: TEN,
                state,
                transaction_hashes: Vec::new(),
                confirmations: 1,
                required_confirmations: 1,
                error: None,
            },
            explorer_links: vec!["https://sepolia.basescan.org/tx/example".into()],
        }
    }

    fn text(output: Output<Vec<u8>>) -> String {
        String::from_utf8(output.view.into_inner().writer).unwrap()
    }

    #[test]
    fn human_credit_and_summary_use_exact_token_units() {
        let output = Output::new(false, Vec::new(), false, false, 80);
        output.start().unwrap();
        output.set_limits(Some(QUARTER), Some(Duration::from_secs(60)));
        output.event(configured()).unwrap();
        let balance = Balance {
            earned: QUARTER,
            available: QUARTER,
            ..Default::default()
        };
        output
            .event(Event::Credited {
                credited: QUARTER,
                duplicate: false,
                balance: balance.clone(),
            })
            .unwrap();
        output
            .event(Event::Stopped {
                summary: MiningSummary {
                    companion: None,
                    reason: StopReason::Target,
                    earned_this_run: QUARTER,
                    balance,
                },
            })
            .unwrap();
        output.complete().unwrap();
        let text = text(output);
        assert!(text.contains("Goal reached") && text.contains("0.25 EQTY this run"));
        assert!(text.contains("Automatic from 10 EQTY") && text.contains("1 thread"));
        assert!(!text.contains("250000000000000000") && !text.contains("\x1b"));
    }

    #[test]
    fn pending_transfers_are_never_reported_as_received() {
        let output = Output::new(false, Vec::new(), false, false, 80);
        output.set_asset(&asset());
        output.waiting_for_payout();
        output.event(payout(PayoutState::Reconciling)).unwrap();
        output.complete().unwrap();
        let text = text(output);
        assert!(text.contains("Checking transfer · 10 EQTY") && text.contains("still pending"));
        assert!(!text.contains("Received"));
    }

    #[test]
    fn payout_polls_do_not_flood_the_terminal_and_confirmation_is_explicit() {
        let output = Output::new(false, Vec::new(), false, false, 80);
        output.set_asset(&asset());
        for state in [
            PayoutState::Reconciling,
            PayoutState::Reconciling,
            PayoutState::Confirmed,
            PayoutState::Confirmed,
        ] {
            output.event(payout(state)).unwrap();
        }
        let text = text(output);
        assert_eq!(text.matches("Checking transfer").count(), 1);
        assert_eq!(text.matches("Received · 10 EQTY").count(), 1);
        assert_eq!(text.matches("https://").count(), 1);
    }

    #[test]
    fn json_schema_and_stream_remain_unchanged_even_with_a_tty() {
        let output = Output::new(true, Vec::new(), true, true, 80);
        let event = configured();
        output.start().unwrap();
        output.tick().unwrap();
        output.event(event.clone()).unwrap();
        output.complete().unwrap();
        let text = text(output);
        assert_eq!(text.lines().count(), 1);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&text).unwrap(),
            serde_json::to_value(event).unwrap()
        );
        assert!(!text.contains("\x1b"));
    }

    #[test]
    fn payout_events_invalidate_a_pre_reservation_balance() {
        let output = Output::new(false, Vec::new(), true, false, 80);
        output.set_balance(&Balance {
            available: TEN,
            ..Default::default()
        });
        output.event(configured()).unwrap();
        output.tick().unwrap();
        output.event(payout(PayoutState::Queued)).unwrap();
        output.tick().unwrap();
        let text = text(output);
        assert!(!text.rsplit('\r').next().unwrap().contains("Available"));
    }

    #[test]
    fn recovered_duplicates_do_not_claim_new_earnings() {
        let output = Output::new(false, Vec::new(), false, false, 80);
        output.set_asset(&asset());
        output
            .event(Event::Credited {
                credited: QUARTER,
                duplicate: true,
                balance: Balance {
                    available: QUARTER,
                    ..Default::default()
                },
            })
            .unwrap();
        let text = text(output);
        assert!(text.contains("Existing proof recovered") && !text.contains("+0.25"));
    }

    #[test]
    fn remote_links_cannot_inject_terminal_controls() {
        let output = Output::new(false, Vec::new(), false, false, 80);
        output.set_asset(&asset());
        let mut event = payout(PayoutState::Broadcast);
        if let Event::Payout { explorer_links, .. } = &mut event {
            *explorer_links = vec!["https://example.test/\x1b[2J\n/tx".into()];
        }
        output.event(event).unwrap();
        let text = text(output);
        assert!(!text.contains('\x1b'));
        assert!(text.contains("\\u{1b}[2J\\n/tx"));
    }
}
