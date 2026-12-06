//! Network transport of the Cardigann engine: one HTTP client per indexer, with its own
//! cookies, no automatic redirection (the engine checks where they lead), time limits and a
//! size limit on answers.

use std::error::Error as _;
use std::sync::Arc;
use std::time::Duration;

use reqwest::cookie::Jar;

use super::engine::{HttpRequest, HttpResponse, Method, Transport, TransportError};

/// Largest answer read from a site.
const MAX_BODY: usize = 32 * 1024 * 1024;

/// HTTP transport of one indexer.
pub struct HttpTransport {
    client: reqwest::Client,
}

impl HttpTransport {
    pub fn new() -> Result<Self, String> {
        let client = reqwest::Client::builder()
            .cookie_provider(Arc::new(Jar::default()))
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(45))
            .gzip(true)
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self { client })
    }
}

fn transport_error(error: &reqwest::Error, url: &str) -> TransportError {
    if error.is_timeout() {
        return TransportError::Timeout;
    }
    let mut chain = String::new();
    let mut source: Option<&dyn std::error::Error> = error.source();
    while let Some(cause) = source {
        chain.push_str(&cause.to_string().to_ascii_lowercase());
        chain.push(' ');
        source = cause.source();
    }
    if error.is_connect()
        && (chain.contains("dns error")
            || chain.contains("failed to lookup address")
            || chain.contains("no such host")
            || chain.contains("name or service not known"))
    {
        return TransportError::Dns(super::urls::host(url).unwrap_or_default());
    }
    // URLs may hold API keys or passkeys: never part of the message
    let message = error.to_string();
    TransportError::Network(match error.url() {
        Some(u) => message.replace(u.as_str(), "<url>"),
        None => message,
    })
}

impl Transport for HttpTransport {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, TransportError> {
        let mut builder = match request.method {
            Method::Get => self.client.get(&request.url),
            Method::Post => self.client.post(&request.url),
        };
        for (name, value) in &request.headers {
            builder = builder.header(name, value);
        }
        if let Some(form) = &request.form {
            builder = builder.form(form);
        }
        let mut response = builder
            .send()
            .await
            .map_err(|e| transport_error(&e, &request.url))?;
        let status = response.status().as_u16();
        let headers = response
            .headers()
            .iter()
            .map(|(name, value)| {
                (
                    name.as_str().to_ascii_lowercase(),
                    String::from_utf8_lossy(value.as_bytes()).into_owned(),
                )
            })
            .collect();
        let mut body = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|e| transport_error(&e, &request.url))?
        {
            if body.len() + chunk.len() > MAX_BODY {
                return Err(TransportError::Network("the answer is too large".into()));
            }
            body.extend_from_slice(&chunk);
        }
        // Only the host: paths and queries may carry a passkey.
        tracing::debug!(
            host = super::urls::host(&request.url).unwrap_or_default(),
            status,
            bytes = body.len(),
            "indexer request"
        );
        Ok(HttpResponse {
            status,
            headers,
            body,
        })
    }

    async fn sleep(&self, duration: Duration) {
        tokio::time::sleep(duration).await;
    }

    fn decode(&self, bytes: &[u8], encoding: &str) -> String {
        match encoding_rs::Encoding::for_label(encoding.trim().as_bytes()) {
            Some(encoding) if encoding != encoding_rs::UTF_8 => {
                encoding.decode_without_bom_handling(bytes).0.into_owned()
            }
            _ => String::from_utf8_lossy(bytes).into_owned(),
        }
    }

    fn encode(&self, text: &str, encoding: &str) -> Vec<u8> {
        match encoding_rs::Encoding::for_label(encoding.trim().as_bytes()) {
            Some(encoding) => encoding.encode(text).0.into_owned(),
            None => text.as_bytes().to_vec(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn character_sets() {
        let transport = HttpTransport::new().unwrap();
        assert_eq!(transport.decode(&[0xc0, 0xe8], "windows-1251"), "Аи");
        assert_eq!(transport.decode("é".as_bytes(), "UTF-8"), "é");
        assert_eq!(transport.encode("é", "ISO-8859-1"), vec![0xe9]);
        assert_eq!(transport.encode("é", "unknown"), "é".as_bytes());
    }
}
