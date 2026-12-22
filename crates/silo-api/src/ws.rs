//! What the events and the Watch Together socket share: the ticket handshake, the trust store, and a limit on silence.
use crate::{ApiError, Result, Secret};
use futures_util::{SinkExt, StreamExt};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::time::{Instant, timeout, timeout_at};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::{self, Message};
use tokio_tungstenite::{Connector, MaybeTlsStream, WebSocketStream};

/// The server pings every 20 s (`internal/api/handlers/ws_shared.go` L13): silence for longer than this is a dropped
/// link nobody reported.
const SILENCE: Duration = Duration::from_secs(60);

fn tls_connector() -> Result<Connector> {
    use rustls_platform_verifier::ConfigVerifierExt;
    // Same trust as the HTTP client: the Windows certificate store via the platform verifier (ADR-0004 L3).
    let config = rustls::ClientConfig::with_platform_verifier().map_err(|e| ApiError::Tls {
        kind: crate::TlsProblem::Other,
        message: e.to_string(),
    })?;
    Ok(Connector::Rustls(Arc::new(config)))
}

fn ws_error(e: tungstenite::Error) -> ApiError {
    match e {
        tungstenite::Error::Http(r) => ApiError::Http {
            status: r.status().as_u16(),
            problem: None,
            retry_after: None,
        },
        other => {
            if let Some(kind) = crate::error::tls_problem(&other) {
                return ApiError::Tls {
                    kind,
                    message: crate::error::error_chain(&other),
                };
            }
            ApiError::Unreachable(crate::error::error_chain(&other))
        }
    }
}

fn silent() -> ApiError {
    ApiError::Unreachable("the socket went silent".into())
}

pub(crate) struct Socket {
    ws: WebSocketStream<MaybeTlsStream<TcpStream>>,
    silence: Duration,
    /// When something last arrived. Kept here, not per read: callers drop and repeat reads while they also send.
    heard: Instant,
}

impl Socket {
    /// Connect to `url`, offering `protocol` and the single-use ticket as subprotocols (never in the URL).
    pub async fn connect(url: String, protocol: &str, ticket: &Secret) -> Result<Self> {
        Self::connect_within(url, protocol, ticket, SILENCE).await
    }

    async fn connect_within(url: String, protocol: &str, ticket: &Secret, silence: Duration) -> Result<Self> {
        let connector = if url.starts_with("wss:") {
            Some(tls_connector()?)
        } else {
            None
        };
        let mut request = url.into_client_request().map_err(ws_error)?;
        let protocols = HeaderValue::from_str(&format!("{protocol}, silo.ticket.{}", ticket.expose()))
            .map_err(|_| ApiError::Internal("ticket is not a valid header value".into()))?;
        request.headers_mut().insert("sec-websocket-protocol", protocols);
        let handshake = tokio_tungstenite::connect_async_tls_with_config(request, None, true, connector);
        let (ws, response) = timeout(silence, handshake)
            .await
            .map_err(|_| silent())?
            .map_err(ws_error)?;
        let chosen = response
            .headers()
            .get("sec-websocket-protocol")
            .and_then(|v| v.to_str().ok());
        if chosen != Some(protocol) {
            return Err(ApiError::Internal(format!(
                "{protocol} socket chose protocol {chosen:?}"
            )));
        }
        Ok(Self {
            ws,
            silence,
            heard: Instant::now(),
        })
    }

    pub async fn send(&mut self, text: String) -> Result<()> {
        timeout(self.silence, self.ws.send(Message::text(text)))
            .await
            .map_err(|_| silent())?
            .map_err(ws_error)
    }

    /// The next message, pings included (the library answers them while reading); `None` once the socket closed, an
    /// error after [`SILENCE`] without anything.
    pub async fn next(&mut self) -> Option<Result<Message>> {
        let Ok(message) = timeout_at(self.heard + self.silence, self.ws.next()).await else {
            return Some(Err(silent()));
        };
        self.heard = Instant::now();
        match message? {
            Ok(m) => Some(Ok(m)),
            Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => None,
            Err(e) => Some(Err(ws_error(e))),
        }
    }

    pub async fn close(mut self) {
        let _ = timeout(Duration::from_secs(2), self.ws.close(None)).await;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::result_large_err)] // test code (the handshake callback signature is fixed by tungstenite)
mod tests {
    use super::*;
    use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};

    #[test]
    fn tls_connector_builds() {
        assert!(tls_connector().is_ok());
    }

    #[tokio::test]
    async fn a_server_that_never_answers_the_handshake_fails() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/x", listener.local_addr().unwrap());
        let silence = Duration::from_millis(100);
        let r = timeout(
            Duration::from_secs(5),
            Socket::connect_within(url, "p", &Secret::new("t"), silence),
        )
        .await;
        assert!(matches!(r, Ok(Err(ApiError::Unreachable(_)))));
    }

    #[tokio::test]
    async fn a_silent_link_fails_even_while_the_client_keeps_sending() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/x", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_hdr_async(tcp, |_: &Request, mut resp: Response| {
                resp.headers_mut()
                    .insert("sec-websocket-protocol", HeaderValue::from_static("p"));
                Ok(resp)
            })
            .await
            .unwrap();
            ws.send(Message::Ping(Vec::new().into())).await.unwrap();
            // Then nothing: the link is gone, but the connection stays open.
            std::future::pending::<()>().await;
        });
        let mut s = Socket::connect_within(url, "p", &Secret::new("t"), Duration::from_millis(300))
            .await
            .unwrap();
        assert!(matches!(s.next().await, Some(Ok(Message::Ping(_)))));
        let failed = timeout(Duration::from_secs(5), async {
            loop {
                // As the Watch Together loop does: every send drops the read and starts it again.
                if let Ok(r) = timeout(Duration::from_millis(50), s.next()).await {
                    break r;
                }
                let _ = s.send("ping".into()).await;
            }
        })
        .await
        .unwrap();
        assert!(matches!(failed, Some(Err(ApiError::Unreachable(_)))));
        server.abort();
    }
}
