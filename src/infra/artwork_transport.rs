//! Bounded, cancellable transport boundary for artwork requests.
//!
//! This module deliberately has no network implementation. A platform transport can
//! implement [`Transport`] while callers consume response data incrementally.

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

#[derive(Clone, Default)]
pub struct CancellationToken(Arc<AtomicBool>);

impl CancellationToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransportError {
    Cancelled,
    ResponseTooLarge,
    Failed(String),
}

/// Receives a successful HTTP status and bounded response bytes in individual blocks.
/// Implementations must stop producing blocks when the consumer returns an error.
pub trait Transport {
    fn get(
        &mut self,
        url: &str,
        max_bytes: usize,
        cancellation: &CancellationToken,
        receive: &mut dyn FnMut(&[u8]) -> Result<(), TransportError>,
    ) -> Result<u16, TransportError>;
}

/// Collects a response while enforcing the byte bound and checking cancellation between blocks.
pub fn fetch(
    transport: &mut impl Transport,
    url: &str,
    max_bytes: usize,
    cancellation: &CancellationToken,
) -> Result<(u16, Vec<u8>), TransportError> {
    if cancellation.is_cancelled() {
        return Err(TransportError::Cancelled);
    }

    let mut body = Vec::new();
    let status = transport.get(url, max_bytes, cancellation, &mut |block| {
        if cancellation.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        if body.len().saturating_add(block.len()) > max_bytes {
            return Err(TransportError::ResponseTooLarge);
        }
        body.extend_from_slice(block);
        Ok(())
    })?;

    if cancellation.is_cancelled() {
        return Err(TransportError::Cancelled);
    }
    Ok((status, body))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MockTransport {
        blocks: Vec<Vec<u8>>,
        cancel_after_first: bool,
    }

    impl Transport for MockTransport {
        fn get(
            &mut self,
            _: &str,
            _: usize,
            cancellation: &CancellationToken,
            receive: &mut dyn FnMut(&[u8]) -> Result<(), TransportError>,
        ) -> Result<u16, TransportError> {
            for (index, block) in self.blocks.iter().enumerate() {
                receive(block)?;
                if self.cancel_after_first && index == 0 {
                    cancellation.cancel();
                }
            }
            Ok(200)
        }
    }

    #[test]
    fn collects_multiple_blocks_within_limit() {
        let mut transport = MockTransport {
            blocks: vec![b"art".to_vec(), b"work".to_vec()],
            cancel_after_first: false,
        };
        let token = CancellationToken::new();
        assert_eq!(
            fetch(&mut transport, "https://example.invalid", 7, &token),
            Ok((200, b"artwork".to_vec()))
        );
    }

    #[test]
    fn rejects_body_over_limit() {
        let mut transport = MockTransport {
            blocks: vec![b"123".to_vec(), b"45".to_vec()],
            cancel_after_first: false,
        };
        assert_eq!(
            fetch(&mut transport, "test", 4, &CancellationToken::new()),
            Err(TransportError::ResponseTooLarge)
        );
    }

    #[test]
    fn cancellation_mid_response_stops_consumption() {
        let mut transport = MockTransport {
            blocks: vec![b"first".to_vec(), b"second".to_vec()],
            cancel_after_first: true,
        };
        let token = CancellationToken::new();
        assert_eq!(
            fetch(&mut transport, "test", 20, &token),
            Err(TransportError::Cancelled)
        );
        assert!(token.is_cancelled());
    }

    #[test]
    fn pre_cancelled_request_does_not_start() {
        let mut transport = MockTransport {
            blocks: vec![],
            cancel_after_first: false,
        };
        let token = CancellationToken::new();
        token.cancel();
        assert_eq!(
            fetch(&mut transport, "test", 20, &token),
            Err(TransportError::Cancelled)
        );
    }
}
