//! Scratch (not committed): serve the ECU simulator on a TCP port so the
//! real app can connect to it with connection type TCP.
//! usage: cargo run -p libretune-core --example zz_sim_tcp -- <ini> <port>
//! stdin: "drop" / "up" toggles the link.
use libretune_core::ini::EcuDefinition;
use libretune_core::simulator::EcuSimulator;
use std::io::{BufRead, Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let def = EcuDefinition::from_file(&args[1]).expect("ini");
    let port = args.get(2).map(|p| p.as_str()).unwrap_or("29099");
    let sim = Arc::new(EcuSimulator::from_definition(&def));
    println!("simulator for '{}' on 127.0.0.1:{port}", def.signature);
    {
        let sim = Arc::clone(&sim);
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines().map_while(Result::ok) {
                match line.trim() {
                    "drop" => {
                        sim.set_link_dropped(true);
                        println!("link DOWN")
                    }
                    "up" => {
                        sim.set_link_dropped(false);
                        println!("link UP")
                    }
                    _ => {}
                }
            }
        });
    }
    {
        let sim = Arc::clone(&sim);
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(20));
            sim.tick_engine(Duration::from_millis(20));
        });
    }
    let listener = TcpListener::bind(format!("127.0.0.1:{port}")).unwrap();
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else { continue };
        println!("client connected");
        let mut to_sim = sim.channel();
        let mut from_sim = sim.channel();
        let mut rx = stream.try_clone().unwrap();
        let alive = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let alive_rx = Arc::clone(&alive);
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            loop {
                match rx.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let _ = to_sim.write_all(&buf[..n]);
                    }
                }
            }
            alive_rx.store(false, std::sync::atomic::Ordering::SeqCst);
            println!("client gone");
        });
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while alive.load(std::sync::atomic::Ordering::SeqCst) {
                match from_sim.read(&mut buf) {
                    Ok(n) if n > 0 => {
                        if stream.write_all(&buf[..n]).is_err() {
                            break;
                        }
                    }
                    Ok(_) => std::thread::sleep(Duration::from_millis(1)),
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(1))
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
        });
    }
}
