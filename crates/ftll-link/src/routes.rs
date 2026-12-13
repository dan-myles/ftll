//! Ordered paths to one paired commander. Each address must prove the same TLS identity
//! before it sees a credential. Only the existing reconnect loop owns a session and its outbox.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use crate::pairing::{Endpoint, Fingerprint};
use crate::tls::{Pin, TlsDialer};
use crate::transport::tcp::TcpDialer;
use crate::{Dialer, Stream};

pub const MAX_FALLBACKS: usize = 4;

#[derive(Debug, Clone)]
pub struct Routes {
    addresses: Vec<String>,
    pin: Fingerprint,
    next: Arc<AtomicUsize>,
}

impl Routes {
    pub fn fingerprint(&self) -> Fingerprint {
        self.pin
    }

    pub fn new(primary: String, fallbacks: &[String], pin: Fingerprint) -> io::Result<Self> {
        let invalid = |message| io::Error::new(io::ErrorKind::InvalidInput, message);
        if fallbacks.len() > MAX_FALLBACKS {
            return Err(invalid(format!("at most {MAX_FALLBACKS} fallback routes")));
        }
        let mut addresses = vec![primary];
        for address in fallbacks {
            let address = Endpoint::parse(address).map_err(|e| invalid(e.0))?.addr();
            if addresses.contains(&address) {
                return Err(invalid(format!("duplicate route {address}")));
            }
            addresses.push(address);
        }
        Ok(Self {
            addresses,
            pin,
            next: Arc::default(),
        })
    }
}

impl Dialer for Routes {
    async fn dial(&self) -> io::Result<Stream> {
        let count = self.addresses.len();
        let mut errors = Vec::new();
        for _ in 0..count {
            // Advance before awaiting: even a cancelled dial or a dropped FTLL handshake
            // leaves the next route first in line. A failed full round returns to its start.
            let index = self.next.fetch_add(1, Ordering::Relaxed) % count;
            let address = &self.addresses[index];
            let dialer = TlsDialer::new(TcpDialer::new(address.clone()), Pin::Exact(self.pin));
            if count == 1 {
                return dialer.dial().await;
            }
            // Share the usual ten-second connect budget, leaving room for scheduling.
            let budget = Duration::from_secs(9) / count as u32;
            match tokio::time::timeout(budget, dialer.dial()).await {
                Ok(Ok(stream)) => return Ok(stream),
                Ok(Err(error)) => errors.push(format!("{address}: {error}")),
                Err(_) => errors.push(format!("{address}: timed out")),
            }
        }
        Err(io::Error::other(errors.join(", ")))
    }

    fn describe(&self) -> String {
        format!("{} (TLS)", self.addresses.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tls::ServerIdentity;
    use crate::transport::tcp::TcpListener;

    #[tokio::test]
    async fn a_wrong_identity_is_skipped_and_drops_advance_in_order() {
        let wrong = ServerIdentity::generate().unwrap();
        let right = ServerIdentity::generate().unwrap();
        let mut addresses = Vec::new();
        let (sent, mut seen) = tokio::sync::mpsc::unbounded_channel();
        for (index, identity) in [&wrong, &right, &right].into_iter().enumerate() {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            addresses.push(listener.local_addr().unwrap().to_string());
            let acceptor = identity.acceptor().unwrap();
            let sent = sent.clone();
            tokio::spawn(async move {
                while let Ok(stream) = listener.accept().await {
                    if sent.send(index).is_err() {
                        break;
                    }
                    let _ = acceptor.accept(stream).await;
                }
            });
        }
        let routes = Routes::new(addresses.remove(0), &addresses, right.fingerprint()).unwrap();
        tokio::time::timeout(Duration::from_secs(60), async {
            for _ in 0..3 {
                drop(routes.dial().await.unwrap());
            }
            for index in [0, 1, 2, 0, 1] {
                assert_eq!(seen.recv().await, Some(index));
            }
        })
        .await
        .unwrap();
    }
}
