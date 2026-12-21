//! Ready checks: when the steps that wait for a service may start.

use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const ATTEMPT: Duration = Duration::from_secs(2);

/// Whether the port accepts a connection.
pub async fn port(port: u16) -> bool {
    matches!(
        tokio::time::timeout(ATTEMPT, TcpStream::connect(("127.0.0.1", port))).await,
        Ok(Ok(_))
    )
}

/// Whether the address answers HTTP. Without a path any status counts: the
/// server is up. With a path, the status must be below 500.
pub async fn http(port: u16, path: Option<&str>) -> bool {
    tokio::time::timeout(ATTEMPT, status(port, path.unwrap_or("/")))
        .await
        .ok()
        .flatten()
        .is_some_and(|code| path.is_none() || code < 500)
}

/// The status code of `GET path`, by hand: one request, no dependency.
async fn status(port: u16, path: &str) -> Option<u16> {
    let mut s = TcpStream::connect(("127.0.0.1", port)).await.ok()?;
    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: localhost\r\nUser-Agent: portplane-ready\r\nAccept: */*\r\nConnection: close\r\n\r\n"
    );
    s.write_all(req.as_bytes()).await.ok()?;
    let mut buf = [0u8; 64];
    let mut n = 0;
    while n < 12 {
        let read = s.read(&mut buf[n..]).await.ok()?;
        if read == 0 {
            break;
        }
        n += read;
    }
    let head = std::str::from_utf8(&buf[..n]).ok()?;
    let mut parts = head.split_whitespace();
    let proto = parts.next()?;
    if !proto.starts_with("HTTP/") {
        return None;
    }
    parts.next()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    async fn server(reply: &'static str) -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let p = l.local_addr().unwrap().port();
        tokio::spawn(async move {
            loop {
                let (mut s, _) = l.accept().await.unwrap();
                let mut b = [0u8; 512];
                let _ = s.read(&mut b).await;
                let _ = s.write_all(reply.as_bytes()).await;
            }
        });
        p
    }

    #[tokio::test]
    async fn checks() {
        let ok = server("HTTP/1.1 404 Not Found\r\n\r\n").await;
        assert!(port(ok).await);
        assert!(http(ok, None).await, "any status means up");
        assert!(http(ok, Some("/health")).await, "404 is below 500");
        let bad = server("HTTP/1.1 503 Busy\r\n\r\n").await;
        assert!(http(bad, None).await);
        assert!(!http(bad, Some("/health")).await);
        let raw = server("hello\r\n").await;
        assert!(!http(raw, None).await, "not HTTP");
        let closed = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        assert!(!port(closed).await);
    }
}
