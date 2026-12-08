#![cfg(feature = "netsim-oracle")]

use std::{
    io::{BufRead, BufReader, Write},
    net::SocketAddr,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    time::{Duration, Instant},
};

use teloxide_core::{
    requests::Requester,
    types::{ChatAction, ChatId},
    Bot, RequestError,
};

struct ChildFixture {
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
}

impl ChildFixture {
    fn start(program: &std::ffi::OsStr, args: &[&str]) -> Self {
        // The deadline bounds startup, control I/O, and cleanup even if a
        // foreign process fails to close its pipe.
        let mut child = Command::new("timeout")
            .args(["-k", "1s", "30s"])
            .arg(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("start local fixture");
        let input = child.stdin.take();
        let output = BufReader::new(child.stdout.take().unwrap());
        Self { child, input, output }
    }

    fn line(&mut self) -> String {
        let mut line = String::new();
        assert_ne!(self.output.read_line(&mut line).unwrap(), 0, "fixture closed");
        line.trim_end().to_owned()
    }

    fn address(&mut self) -> SocketAddr {
        let address: SocketAddr = self.line().parse().expect("fixture address");
        assert!(address.ip().is_loopback());
        address
    }

    fn request(&mut self, command: &str) -> String {
        let input = self.input.as_mut().unwrap();
        writeln!(input, "{command}").unwrap();
        input.flush().unwrap();
        self.line()
    }

    fn control(&mut self, command: &str) {
        assert_eq!(self.request(command), "ok");
    }

    fn refused(&mut self) -> u64 {
        self.request("refused").parse().expect("NetSim refusal counter")
    }

    fn finish(mut self) {
        self.input.take();
        assert!(self.child.wait().unwrap().success(), "fixture exit");
    }
}

impl Drop for ChildFixture {
    fn drop(&mut self) {
        self.input.take();
        let _ = self.child.wait();
    }
}

#[test]
fn same_bot_recovers_after_simulated_outage() {
    let simulator = std::env::var_os("MTPROTO_NETSIM_SIDECAR")
        .expect("MTPROTO_NETSIM_SIDECAR must be the pinned standalone sidecar");
    let fixture_path = concat!(env!("CARGO_MANIFEST_DIR"), "/netsim/http-fixture.py");
    let mut server = ChildFixture::start("python3".as_ref(), &[fixture_path]);
    let upstream = server.address();
    let mut proxy = ChildFixture::start(&simulator, &[&upstream.to_string(), "perfect"]);
    let proxy_address = proxy.address();

    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    runtime.block_on(async {
        // This scenario exercises new connections on one client. Reusing an
        // earlier connection could fail after a reset without hitting the
        // simulator's explicit refusal path.
        let client = reqwest::Client::builder()
            .no_proxy()
            .pool_max_idle_per_host(0)
            .timeout(Duration::from_secs(2))
            .build()
            .unwrap();
        let bot = Bot::with_client("123456:synthetic", client)
            .set_api_url(format!("http://{proxy_address}/").parse().unwrap());

        let start = Instant::now();
        bot.send_chat_action(ChatId(1), ChatAction::Typing).await.expect("healthy request");
        let healthy = start.elapsed();

        // A reachable HTTP 400 must not count as a simulated outage.
        // ChatId(2) is locally valid but the synthetic server rejects it.
        let rejected = bot.send_chat_action(ChatId(2), ChatAction::Typing).await;
        assert!(
            matches!(&rejected, Err(RequestError::Api(_))),
            "fixture mismatch should be an API error, got {rejected:?}",
        );

        let refusals_before = proxy.refused();
        assert_eq!(refusals_before, 0, "healthy and HTTP 400 controls must reach the server");
        proxy.control("outage");
        let start = Instant::now();
        let failed = bot.send_chat_action(ChatId(1), ChatAction::Typing).await;
        assert!(
            matches!(&failed, Err(RequestError::Network(_))),
            "controlled outage should be a transport error, got {failed:?}",
        );
        let failed_elapsed = start.elapsed();
        let refusals_during = proxy.refused();
        assert!(
            refusals_during > refusals_before,
            "the controlled NetSim outage must refuse a connection",
        );

        proxy.control("heal");
        let start = Instant::now();
        // This is an explicit new invocation, not a claim that arbitrary
        // non-idempotent methods may be retried after ambiguous delivery.
        bot.send_chat_action(ChatId(1), ChatAction::Typing).await.expect("recovered request");
        assert_eq!(proxy.refused(), refusals_during, "no additional refusal after healing");
        eprintln!(
            "healthy={healthy:?} outage_error={failed_elapsed:?} new_request_after_heal={:?}",
            start.elapsed()
        );
    });
    proxy.finish();
    server.finish();
}
