//! Copies request and response bodies as they stream through, without delaying them,
//! and decodes `Content-Encoding` for display.

use std::future::Future;
use std::io::Read;
use std::pin::Pin;
use std::task::{Context, Poll};

use bytes::Bytes;
use http_body::{Body as HttpBody, Frame, SizeHint};
use http_body_util::combinators::BoxBody;
use hudsucker::Body;
use tokio::sync::mpsc;

use crate::event::{CapturedBody, Direction, ProxyEvent};

/// Bytes of each body kept for display. The full body is always forwarded.
pub const BODY_CAPTURE_LIMIT: usize = 2 * 1024 * 1024;
/// Upper bound for decoded output, so a tiny compressed body can't expand without limit.
const DECODED_LIMIT: u64 = 32 * 1024 * 1024;

/// Wraps `body` so its bytes are copied (up to [`BODY_CAPTURE_LIMIT`]) and reported
/// as one [`ProxyEvent::Body`] when the body ends or is dropped.
pub(crate) fn capture(
    body: Body,
    id: u64,
    direction: Direction,
    events: mpsc::UnboundedSender<ProxyEvent>,
) -> Body {
    Body::from(BoxBody::new(CaptureBody {
        inner: body,
        id,
        direction,
        kept: Vec::new(),
        total: 0,
        events: Some(events),
    }))
}

struct CaptureBody {
    inner: Body,
    id: u64,
    direction: Direction,
    kept: Vec<u8>,
    total: u64,
    /// `None` once the event has been sent.
    events: Option<mpsc::UnboundedSender<ProxyEvent>>,
}

impl CaptureBody {
    fn record(&mut self, data: &Bytes) {
        self.total += data.len() as u64;
        let room = BODY_CAPTURE_LIMIT.saturating_sub(self.kept.len());
        self.kept.extend_from_slice(&data[..data.len().min(room)]);
    }

    fn finish(&mut self, complete: bool) {
        let Some(events) = self.events.take() else {
            return;
        };
        if self.total == 0 && complete {
            return; // Nothing to show for an empty body.
        }
        let data = Bytes::from(std::mem::take(&mut self.kept));
        let _ = events.send(ProxyEvent::Body(CapturedBody {
            id: self.id,
            direction: self.direction,
            truncated: (data.len() as u64) < self.total,
            data,
            total_size: self.total,
            complete,
        }));
    }
}

impl HttpBody for CaptureBody {
    type Data = Bytes;
    type Error = hudsucker::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        let this = &mut *self;
        match Pin::new(&mut this.inner).poll_frame(cx) {
            Poll::Ready(Some(Ok(frame))) => {
                if let Some(data) = frame.data_ref() {
                    this.record(data);
                }
                Poll::Ready(Some(Ok(frame)))
            }
            Poll::Ready(None) => {
                this.finish(true);
                Poll::Ready(None)
            }
            Poll::Ready(Some(Err(e))) => {
                this.finish(false);
                Poll::Ready(Some(Err(e)))
            }
            Poll::Pending => Poll::Pending,
        }
    }

    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.inner.size_hint()
    }
}

impl Drop for CaptureBody {
    fn drop(&mut self) {
        // Reached when the body was never read to the end (client went away), or when
        // it was empty and the server never polled it.
        let complete = self.inner.is_end_stream();
        self.finish(complete);
    }
}

/// Passes `body` on at no more than `kbps` kilobits per second, in pieces of
/// about a tenth of a second, to imitate a slow network.
pub(crate) fn throttle(body: Body, kbps: u32) -> Body {
    let bytes_per_second = (u64::from(kbps) * 1000 / 8).max(1);
    Body::from(BoxBody::new(Throttled {
        inner: body,
        bytes_per_second,
        piece: (bytes_per_second / 10).max(256) as usize,
        held: Bytes::new(),
        wait: None,
    }))
}

struct Throttled {
    inner: Body,
    bytes_per_second: u64,
    piece: usize,
    /// Data read from `inner` and not yet passed on.
    held: Bytes,
    wait: Option<Pin<Box<tokio::time::Sleep>>>,
}

impl HttpBody for Throttled {
    type Data = Bytes;
    type Error = hudsucker::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        let this = &mut *self;
        if let Some(wait) = this.wait.as_mut() {
            if wait.as_mut().poll(cx).is_pending() {
                return Poll::Pending;
            }
            this.wait = None;
        }
        if this.held.is_empty() {
            match Pin::new(&mut this.inner).poll_frame(cx) {
                Poll::Ready(Some(Ok(frame))) => match frame.into_data() {
                    Ok(data) => this.held = data,
                    Err(frame) => return Poll::Ready(Some(Ok(frame))),
                },
                other => return other,
            }
        }
        let piece = this.held.split_to(this.held.len().min(this.piece));
        let pause =
            std::time::Duration::from_secs_f64(piece.len() as f64 / this.bytes_per_second as f64);
        this.wait = Some(Box::pin(tokio::time::sleep(pause)));
        Poll::Ready(Some(Ok(Frame::data(piece))))
    }

    fn is_end_stream(&self) -> bool {
        self.held.is_empty() && self.inner.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.inner.size_hint()
    }
}

/// Undoes `Content-Encoding` (gzip, deflate, br, zstd; comma lists applied in reverse).
/// `identity` and a missing header return the data unchanged.
pub fn decode_content(encoding: Option<&str>, data: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = data.to_vec();
    let Some(encoding) = encoding else {
        return Ok(out);
    };
    for enc in encoding.split(',').map(str::trim).rev() {
        out = match enc.to_ascii_lowercase().as_str() {
            "" | "identity" => out,
            "gzip" | "x-gzip" => read_all(flate2::read::MultiGzDecoder::new(&out[..]))?,
            "deflate" => read_all(flate2::read::ZlibDecoder::new(&out[..]))
                .or_else(|_| read_all(flate2::read::DeflateDecoder::new(&out[..])))?,
            "br" => read_all(brotli::Decompressor::new(&out[..], 64 * 1024))?,
            "zstd" => {
                read_all(zstd::stream::read::Decoder::new(&out[..]).map_err(|e| e.to_string())?)?
            }
            other => return Err(format!("unsupported content-encoding: {other}")),
        };
    }
    Ok(out)
}

fn read_all(reader: impl Read) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    reader
        .take(DECODED_LIMIT)
        .read_to_end(&mut out)
        .map_err(|e| format!("could not decode body: {e}"))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn gzip(data: &[u8]) -> Vec<u8> {
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        enc.write_all(data).unwrap();
        enc.finish().unwrap()
    }

    fn brotli_enc(data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut w = brotli::CompressorWriter::new(&mut out, 4096, 5, 22);
            w.write_all(data).unwrap();
        }
        out
    }

    #[test]
    fn decodes_each_supported_encoding() {
        let text = b"{\"hello\":\"world\"}";
        assert_eq!(decode_content(None, text).unwrap(), text);
        assert_eq!(decode_content(Some("identity"), text).unwrap(), text);
        assert_eq!(decode_content(Some("gzip"), &gzip(text)).unwrap(), text);
        assert_eq!(decode_content(Some("br"), &brotli_enc(text)).unwrap(), text);
        let z = zstd::stream::encode_all(&text[..], 3).unwrap();
        assert_eq!(decode_content(Some("zstd"), &z).unwrap(), text);
        let mut zl = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        zl.write_all(text).unwrap();
        assert_eq!(
            decode_content(Some("deflate"), &zl.finish().unwrap()).unwrap(),
            text
        );
    }

    #[test]
    fn applies_stacked_encodings_in_reverse() {
        let text = b"stacked";
        let both = brotli_enc(&gzip(text)); // gzip first, then br
        assert_eq!(decode_content(Some("gzip, br"), &both).unwrap(), text);
    }

    #[test]
    fn reports_bad_or_unknown_encodings() {
        assert!(decode_content(Some("gzip"), b"not gzip").is_err());
        assert!(decode_content(Some("compress"), b"x").is_err());
    }

    #[tokio::test]
    async fn capture_forwards_everything_and_keeps_a_bounded_copy() {
        use http_body_util::BodyExt;
        let big = vec![7u8; BODY_CAPTURE_LIMIT + 10];
        let (tx, mut rx) = mpsc::unbounded_channel();
        let body = capture(Body::from(big.clone()), 5, Direction::Response, tx);
        let forwarded = body.collect().await.unwrap().to_bytes();
        assert_eq!(forwarded.len(), big.len());

        let ProxyEvent::Body(b) = rx.recv().await.unwrap() else {
            panic!("expected a body event")
        };
        assert_eq!(b.id, 5);
        assert_eq!(b.direction, Direction::Response);
        assert_eq!(b.total_size, big.len() as u64);
        assert_eq!(b.data.len(), BODY_CAPTURE_LIMIT);
        assert!(b.truncated);
        assert!(b.complete);
    }

    #[tokio::test]
    async fn empty_body_sends_nothing() {
        use http_body_util::BodyExt;
        let (tx, mut rx) = mpsc::unbounded_channel();
        let body = capture(Body::empty(), 1, Direction::Request, tx);
        body.collect().await.unwrap();
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn dropped_body_is_reported_incomplete() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let stream = futures_stream();
        let body = capture(Body::from_stream(stream), 2, Direction::Response, tx);
        drop(body);
        let ProxyEvent::Body(b) = rx.recv().await.unwrap() else {
            panic!("expected a body event")
        };
        assert!(!b.complete);
    }

    fn futures_stream()
    -> impl hudsucker::futures::Stream<Item = Result<Bytes, std::io::Error>> + Send + Sync {
        hudsucker::futures::stream::iter(vec![Ok(Bytes::from_static(b"part"))])
    }
}
