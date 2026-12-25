//! The web pages that the browser tests and the evals work on, served on this machine.

use std::{io, net::SocketAddr, path::PathBuf, time::Duration};
use tokio::{
    io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader},
    net::{TcpListener, TcpStream},
    task::JoinHandle,
    time::sleep,
};

const PAGES: [(&str, &str); 6] = [
    ("/data.html", include_str!("../pages/data.html")),
    ("/form.html", include_str!("../pages/form.html")),
    ("/frames.html", include_str!("../pages/frames.html")),
    ("/inner.html", include_str!("../pages/inner.html")),
    ("/second.html", include_str!("../pages/second.html")),
    ("/waits.html", include_str!("../pages/waits.html")),
];

/// A web server that runs until it is dropped.
#[derive(Debug)]
pub struct Site {
    address: SocketAddr,
    server: JoinHandle<()>,
}

impl Site {
    /// Serve the pages on a free port.
    ///
    /// # Errors
    /// When there is none.
    pub async fn start() -> io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let address = listener.local_addr()?;
        let server = tokio::spawn(async move {
            while let Ok((connection, _)) = listener.accept().await {
                // A browser opens connections that it never uses, and closes others early.
                tokio::spawn(answer(connection));
            }
        });
        Ok(Self { address, server })
    }

    /// The address of the site, without a slash at its end.
    #[must_use]
    pub fn url(&self) -> String {
        format!("http://{}", self.address)
    }
}

impl Drop for Site {
    fn drop(&mut self) {
        self.server.abort();
    }
}

/// The directory with the files of the pages.
#[must_use]
pub fn directory() -> PathBuf {
    concat!(env!("CARGO_MANIFEST_DIR"), "/pages").into()
}

async fn answer(connection: TcpStream) -> io::Result<()> {
    let mut connection = BufReader::new(connection);
    let mut request = String::new();
    connection.read_line(&mut request).await?;
    // The headers end with an empty line.
    let mut header = String::new();
    while connection.read_line(&mut header).await? > 2 {
        header.clear();
    }
    let target = request.split(' ').nth(1).unwrap_or_default();
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let (status, headers, body) = match path {
        // Content that takes a while to arrive.
        "/slow" => {
            let ms = query.strip_prefix("ms=").and_then(|ms| ms.parse().ok()).unwrap_or(500);
            sleep(Duration::from_millis(ms)).await;
            ("200 OK", "content-type: application/json", r#"{"value":42}"#)
        }
        // A file that the browser saves instead of showing it.
        "/download" => {
            ("200 OK", "content-type: text/plain\r\ncontent-disposition: attachment; filename=\"claude-cua-report.txt\"", "report\n")
        }
        _ => match PAGES.iter().find(|(name, _)| *name == path) {
            Some((_, page)) => ("200 OK", "content-type: text/html; charset=utf-8", *page),
            None => ("404 Not Found", "content-type: text/plain", "not found"),
        },
    };
    let length = body.len();
    let response = format!("HTTP/1.1 {status}\r\n{headers}\r\ncontent-length: {length}\r\nconnection: close\r\n\r\n{body}");
    connection.write_all(response.as_bytes()).await?;
    connection.shutdown().await
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncReadExt as _;

    async fn get(site: &Site, target: &str) -> String {
        let mut connection = TcpStream::connect(site.address).await.unwrap();
        connection.write_all(format!("GET {target} HTTP/1.1\r\nhost: test\r\n\r\n").as_bytes()).await.unwrap();
        let mut answer = String::new();
        connection.read_to_string(&mut answer).await.unwrap();
        answer
    }

    #[tokio::test]
    async fn it_serves_pages_data_and_a_file() {
        let site = Site::start().await.unwrap();
        assert!(get(&site, "/form.html?kept").await.contains("<title>CUA Test Page</title>"));
        assert!(get(&site, "/slow?ms=1").await.ends_with("\r\n\r\n{\"value\":42}"));
        assert!(get(&site, "/download").await.contains("filename=\"claude-cua-report.txt\""));
        assert!(get(&site, "/other").await.starts_with("HTTP/1.1 404"));
    }
}
