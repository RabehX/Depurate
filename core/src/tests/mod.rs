//! Real captured responses are not in the repository. Tests that need them are ignored by default; run
//! them with `DEPURATE_FIXTURE_DIR=<folder> cargo test -- --include-ignored`.

mod captures;
mod certificates;
mod config;
mod filters;
mod hostile;
mod media;
mod network;
mod player;
mod proxy;
mod report;
mod requests;
mod support;
mod theme;
mod watch;
