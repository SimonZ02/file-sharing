mod file_utils;
mod peers;
mod protocol;
mod receiver;
mod sender;

use iroh::{Endpoint, SecretKey, endpoint::presets};
use iroh_mdns_address_lookup::{DiscoveryEvent, MdnsAddressLookup};
use n0_future::StreamExt;
use peers::Peers;
use std::collections::HashSet;
use std::time::Duration;
use tokio::time::timeout;

const ALPN: &[u8] = b"iroh-file/0";

const USAGE: &str = "usage:
  cargo run
  cargo run -- scan
  cargo run -- peers
  cargo run -- save <name> <id>
  cargo run -- forget <name>
  cargo run -- <name|id> <path>";

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();

    let mut peers = Peers::load()?;

    match args.as_slice() {
        ["peers"] => {
            let mut list: Vec<_> = peers.iter().collect();
            list.sort_by_key(|(name, _)| *name);
            if list.is_empty() {
                println!("no saved devices");
            }
            for (name, id) in list {
                println!("{name}\t{id}");
            }
            return Ok(());
        }
        ["save", name, id] => {
            peers.add(name.to_string(), id.parse()?);
            peers.save()?;
            println!("saved {name}");
            return Ok(());
        }
        ["forget", name] => {
            if peers.remove(name) {
                peers.save()?;
                println!("forgot {name}");
            } else {
                println!("no device named {name}");
            }
            return Ok(());
        }
        _ => {}
    }

    let secret_key = load_or_create_key()?;
    let endpoint = Endpoint::builder(presets::N0)
        .secret_key(secret_key)
        .bind()
        .await?;

    let mdns = MdnsAddressLookup::builder().build(endpoint.id())?;
    endpoint.address_lookup()?.add(mdns.clone());

    wait_until_online(&endpoint).await;

    match args.as_slice() {
        [] => receiver::listen(endpoint).await?,
        ["scan"] => scan(&mdns, &peers).await,
        [target, path] => {
            let peer_id = peers.resolve(target)?; // "laptop" or a raw id
        
            tokio::select! {
                result = sender::send_file(endpoint.clone(), peer_id, path.to_string()) => result?,
                _ = tokio::signal::ctrl_c() => {
                println!("transfer cancelled");
                endpoint.close().await;
                }
            }
        }
        _ => println!("{USAGE}"),
    }

    Ok(())
}

fn load_or_create_key() -> anyhow::Result<SecretKey> {
    match std::fs::read("endpoint.key") {
        Ok(bytes) => Ok(SecretKey::from_bytes(&bytes.as_slice().try_into()?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let key = SecretKey::generate();
            std::fs::write("endpoint.key", key.to_bytes())?;
            Ok(key)
        }
        Err(e) => Err(e.into()),
    }
}

async fn wait_until_online(endpoint: &Endpoint) {
    match timeout(Duration::from_secs(5), endpoint.online()).await {
        Ok(()) => println!("online"),
        Err(_) => println!("offline"),
        // Jetzt kann mann online und offline.
    }
}

async fn scan(mdns: &MdnsAddressLookup, peers: &Peers) {
    println!("scanning LAN for 5 seconds...");
    let mut events = mdns.subscribe().await;
    let mut seen = HashSet::new();

    let _ = timeout(Duration::from_secs(5), async {
        while let Some(event) = events.next().await {
            match event {
                DiscoveryEvent::Discovered { endpoint_info, .. } => {
                    if seen.insert(endpoint_info.endpoint_id) {
                        let ips: Vec<_> = endpoint_info.ip_addrs().collect();
                        let id = endpoint_info.endpoint_id;
                        match peers.name_of(&id) {
                            Some(name) => println!("found {name} ({id}) at {ips:?}"),
                            None => println!("found {id} at {ips:?}"),
                        }
                    }
                }
                DiscoveryEvent::Expired { endpoint_id } => {
                    seen.remove(&endpoint_id);
                    println!("gone: {endpoint_id}");
                }
                _ => {}
            }
        }
    })
    .await;

    println!("scan done");
}
