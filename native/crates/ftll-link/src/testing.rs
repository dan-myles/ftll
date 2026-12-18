//! Helpers for tests of links and the code built on them.

/// A UDP proxy from IPv6 loopback to an IPv4 address, for one peer: with a dialer bound to `::1`
/// only and an iroh endpoint bound to `127.0.0.1` only, it is the one direct path between them,
/// which [`UdpProxy::cut`] kills on demand (T1, iroh failover tests). Stops when dropped.
pub struct UdpProxy {
    /// Where the dialer sends: `[::1]:port`.
    pub front: std::net::SocketAddr,
    cut: std::sync::Arc<std::sync::atomic::AtomicBool>,
    tasks: [tokio::task::JoinHandle<()>; 2],
}

impl UdpProxy {
    pub async fn start(upstream: std::net::SocketAddr) -> std::io::Result<Self> {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};
        use tokio::net::UdpSocket;
        let front = Arc::new(UdpSocket::bind("[::1]:0").await?);
        let back = Arc::new(UdpSocket::bind("127.0.0.1:0").await?);
        let cut = Arc::new(AtomicBool::new(false));
        let peer = Arc::new(std::sync::Mutex::new(None::<std::net::SocketAddr>));
        let addr = front.local_addr()?;
        let out = tokio::spawn({
            let (front, back, cut, peer) = (front.clone(), back.clone(), cut.clone(), peer.clone());
            async move {
                let mut buf = vec![0u8; 65_536];
                while let Ok((n, from)) = front.recv_from(&mut buf).await {
                    *peer.lock().unwrap_or_else(|e| e.into_inner()) = Some(from);
                    if !cut.load(Ordering::SeqCst) {
                        let _ = back.send_to(&buf[..n], upstream).await;
                    }
                }
            }
        });
        let back_task = tokio::spawn({
            let cut = cut.clone();
            async move {
                let mut buf = vec![0u8; 65_536];
                while let Ok((n, _)) = back.recv_from(&mut buf).await {
                    let to = *peer.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(to) = to.filter(|_| !cut.load(Ordering::SeqCst)) {
                        let _ = front.send_to(&buf[..n], to).await;
                    }
                }
            }
        });
        Ok(Self {
            front: addr,
            cut,
            tasks: [out, back_task],
        })
    }

    /// Drops every datagram both ways from now on, as a dead network link would.
    pub fn cut(&self) {
        self.cut.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

impl Drop for UdpProxy {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}
