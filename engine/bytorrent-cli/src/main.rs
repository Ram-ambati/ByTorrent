// Desktop CLI runner and future multi-link simulator (M4–M7).
// Lets us test `bytorrent-core` quickly on PC without rebuilding the Android app.

use bytorrent_core::network::transport::{probe_public_ip, DefaultTransport, NetworkId};

#[tokio::main]
async fn main() {
    println!("ByTorrent CLI starting — {}", bytorrent_core::engine_version());

    let transport = DefaultTransport;
    let default_net = NetworkId(0); // Desktop placeholder ID (default OS network).

    println!("Running Tokio TCP probe against api.ipify.org:80 ...");
    match probe_public_ip(&transport, default_net, "api.ipify.org", 80).await {
        Ok(res) => {
            println!("  Public IP : {}", res.public_ip);
            println!("  DNS addr  : {}", res.dns_addr);
            println!("  Elapsed   : {} ms", res.elapsed_ms);
        }
        Err(err) => {
            eprintln!("  Probe failed: {err}");
        }
    }
}
