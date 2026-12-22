//! Finds out which server a connection is for, from the first message of its TLS handshake.

use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::time::timeout;

const MAX_HELLO: usize = 5 + 16 * 1024;
const HANDSHAKE: usize = 22;
const CLIENT_HELLO: usize = 1;
const SERVER_NAME: usize = 0;
const HOST_NAME: usize = 0;

enum Hello {
    Complete(Vec<u8>),
    /// More of it is still on its way.
    Partial,
    /// Not a TLS handshake.
    Other,
}

/// Reads the start of a connection, up to the end of the first TLS message.
pub async fn read_client_hello(client: &mut (impl AsyncRead + Unpin)) -> Option<Vec<u8>> {
    let mut data = Vec::with_capacity(4096);
    let mut patience = Duration::from_secs(6);
    while data.len() < MAX_HELLO && matches!(join_records(&data), Hello::Partial) {
        let room = (MAX_HELLO - data.len()) as u64;
        match timeout(patience, client.take(room).read_buf(&mut data)).await {
            Ok(Ok(read)) if read > 0 => patience = Duration::from_millis(500),
            _ => break,
        }
    }
    (!data.is_empty()).then_some(data)
}

/// The server name in a complete first message.
pub fn parse_sni_from_client_hello(data: &[u8]) -> Option<String> {
    let Hello::Complete(hello) = join_records(data) else { return None };
    let mut hello = Reader(&hello);
    let _version_and_random = hello.take(2 + 32)?;
    let _session = hello.block(1)?;
    let _ciphers = hello.block(2)?;
    let _compression = hello.block(1)?;
    let mut extensions = hello.block(2)?;
    loop {
        let kind = extensions.number(2)?;
        let extension = extensions.block(2)?;
        if kind == SERVER_NAME {
            return host_name(extension);
        }
    }
}

fn host_name(mut extension: Reader) -> Option<String> {
    let mut names = extension.block(2)?;
    loop {
        let kind = names.number(1)?;
        let name = names.block(2)?;
        if kind == HOST_NAME {
            return String::from_utf8(name.0.to_vec()).ok();
        }
    }
}

/// Puts the message together. It may be spread over several TLS records.
fn join_records(data: &[u8]) -> Hello {
    let mut records = Reader(data);
    let mut message = Vec::new();
    loop {
        match records.number(1) {
            None => return Hello::Partial,
            Some(HANDSHAKE) => {}
            Some(_) => return Hello::Other,
        }
        let Some(record) = records.take(2).and_then(|_version| records.block(2)) else { return Hello::Partial };
        message.extend_from_slice(record.0);
        let mut body = Reader(&message);
        if body.number(1).is_some_and(|kind| kind != CLIENT_HELLO) {
            return Hello::Other;
        }
        if let Some(hello) = body.block(3) {
            return Hello::Complete(hello.0.to_vec());
        }
    }
}

/// Reads fields one after another, and stops at the end of the data.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(taken)
    }

    fn number(&mut self, bytes: usize) -> Option<usize> {
        Some(self.take(bytes)?.iter().fold(0, |number, &byte| number << 8 | usize::from(byte)))
    }

    /// A block that starts with its own length.
    fn block(&mut self, len_bytes: usize) -> Option<Self> {
        let len = self.number(len_bytes)?;
        self.take(len).map(Self)
    }
}
