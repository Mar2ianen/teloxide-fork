// SPDX-License-Identifier: GPL-2.0-or-later
// Built only as a separate executable in the pinned mtproto-engine workspace.
// This process never links teloxide or uses real Telegram credentials.

use std::{
    io::{self, BufRead, Write},
    net::SocketAddr,
    time::Duration,
};

use mtproto_netsim::{NetSim, Profile};

fn main() -> io::Result<()> {
    let mut args = std::env::args().skip(1);
    let upstream: SocketAddr = args.next().expect("loopback upstream").parse().unwrap();
    assert!(upstream.ip().is_loopback(), "test sidecar accepts only loopback");
    let profile = Profile::by_name(&args.next().expect("profile")).expect("known profile");
    assert!(args.next().is_none(), "unexpected arguments");

    let sim = NetSim::start(upstream, profile, 0x174_178)?;
    let mut output = io::stdout().lock();
    writeln!(output, "{}", sim.address)?;
    output.flush()?;
    for line in io::stdin().lock().lines() {
        match line?.as_str() {
            "outage" => sim.outage(Duration::from_secs(60)),
            "heal" => sim.end_outage(),
            "reset" => sim.reset_all(),
            "refused" => {
                writeln!(output, "{}", sim.stats().refused)?;
                output.flush()?;
                continue;
            }
            "quit" => break,
            _ => return Err(io::Error::new(io::ErrorKind::InvalidInput, "unknown command")),
        }
        writeln!(output, "ok")?;
        output.flush()?;
    }
    Ok(())
}
