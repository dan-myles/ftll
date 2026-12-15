//! Helpers for tests of links and the code built on them.

use std::pin::Pin;
use std::task::{Context, Poll};

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

pub use crate::rng::Rng;

/// Wraps a stream so every read and write moves a random number of bytes, at least one, and
/// sometimes returns `Pending` first. Shakes out code that assumes whole frames per call.
pub struct Chunky<T> {
    inner: T,
    rng: Rng,
    max: usize,
}

impl<T> Chunky<T> {
    pub fn new(inner: T, seed: u64) -> Self {
        Self::with_max(inner, seed, 4096)
    }

    /// Moves at most `max` bytes per call.
    pub fn with_max(inner: T, seed: u64, max: usize) -> Self {
        Self {
            inner,
            rng: Rng::new(seed),
            max: max.max(1),
        }
    }

    fn take(&mut self, available: usize) -> usize {
        // Mostly tiny pieces, sometimes up to `max`.
        let cap = if self.rng.chance(4) {
            self.max
        } else {
            16.min(self.max)
        };
        available.min(1 + self.rng.below(cap as u64) as usize)
    }

    fn stall(&mut self, cx: &mut Context<'_>) -> bool {
        if self.rng.chance(8) {
            cx.waker().wake_by_ref();
            true
        } else {
            false
        }
    }
}

impl<T: AsyncRead + Unpin> AsyncRead for Chunky<T> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        if buf.remaining() == 0 {
            return Poll::Ready(Ok(()));
        }
        if self.stall(cx) {
            return Poll::Pending;
        }
        let n = self.take(buf.remaining());
        let mut limited = ReadBuf::new(&mut buf.initialize_unfilled()[..n]);
        let this = &mut *self;
        match Pin::new(&mut this.inner).poll_read(cx, &mut limited) {
            Poll::Ready(Ok(())) => {
                let got = limited.filled().len();
                buf.advance(got);
                Poll::Ready(Ok(()))
            }
            other => other,
        }
    }
}

impl<T: AsyncWrite + Unpin> AsyncWrite for Chunky<T> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        if data.is_empty() {
            return Pin::new(&mut self.inner).poll_write(cx, data);
        }
        if self.stall(cx) {
            return Poll::Pending;
        }
        let n = self.take(data.len());
        Pin::new(&mut self.inner).poll_write(cx, &data[..n])
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rng_is_deterministic_and_spread() {
        let mut a = Rng::new(3);
        let mut b = Rng::new(3);
        let xs: Vec<u64> = (0..100).map(|_| a.next_u64()).collect();
        let ys: Vec<u64> = (0..100).map(|_| b.next_u64()).collect();
        assert_eq!(xs, ys);
        let mut c = Rng::new(4);
        let mut buckets = [0u32; 10];
        for _ in 0..10_000 {
            buckets[(c.unit() * 10.0) as usize] += 1;
        }
        assert!(buckets.iter().all(|&n| (800..1200).contains(&n)), "{buckets:?}");
    }
}
