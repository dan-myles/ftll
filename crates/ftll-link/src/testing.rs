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
