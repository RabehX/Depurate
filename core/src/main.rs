//! `depurate-ctl`: the daemon that filters YouTube's traffic, and the tool that controls it.
//!
//! From the inside out: `proto` and `mutator` edit messages and touch nothing else, `proxy` feeds them
//! the apps' traffic, and `daemon` starts all parts and restarts nothing: the service script does that.

#[macro_use]
mod log;

mod apps;
mod ca;
mod cache;
mod channel_list;
mod cli;
mod clock;
mod compression;
mod config;
mod daemon;
mod daily;
mod diagnostics;
mod ebpf;
mod files;
mod http_client;
mod integrations;
mod ipc;
mod kernel_events;
mod md5;
mod media;
mod metadata;
mod mutator;
mod net;
mod ns_mount;
mod proto;
mod proxy;
mod rro;
mod rules;
mod sockets;
mod sync;
mod watcher;
mod x509;

#[cfg(test)]
mod tests;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(err) = cli::run_cli(&args) {
        eprintln!("depurate-ctl error: {err}");
        std::process::exit(1);
    }
}
