//! HTTPS requests, made as the original makes them.

use std::fs;
use std::time::Duration;

use ureq::Agent;
use ureq::Proxy;
use ureq::config::AutoHeaderValue;
use ureq::tls::{Certificate, PemItem, RootCerts, TlsConfig, parse_pem};
use url::Url;

use crate::js;
use crate::system::System;

pub struct Request<'a> {
    pub url: &'a str,
    pub headers: &'a [(&'a str, &'a str)],
    /// The URL of the proxy to go through.
    pub proxy: Option<&'a str>,
    /// A file of certificates to trust besides Mozilla's.
    pub extra_certificates: Option<&'a str>,
    /// For everything from the name lookup to the end of the body.
    pub timeout: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub retry_after: Option<String>,
    pub body: String,
}

/// The response, whatever its status, or `None` when none came in time.
pub fn get(request: &Request) -> Option<Response> {
    let proxy = match request.proxy {
        // Which encodes what ureq rejects in a password, as Node does
        Some(url) => Some(Proxy::new(Url::parse(url).ok()?.as_str()).ok()?),
        None => None,
    };
    let agent: Agent = Agent::config_builder()
        // Set even without one, as ureq otherwise takes one from variables the
        // original doesn't read
        .proxy(proxy)
        .tls_config(
            TlsConfig::builder()
                .root_certs(trusted_roots(request.extra_certificates))
                .build(),
        )
        .timeout_global(Some(request.timeout))
        .http_status_as_error(false)
        .max_redirects(0)
        // Node sends neither
        .user_agent(AutoHeaderValue::None)
        .accept(AutoHeaderValue::None)
        .build()
        .into();
    let mut builder = agent.get(request.url);
    for (name, value) in request.headers {
        builder = builder.header(*name, *value);
    }
    let mut response = builder.call().ok()?;
    let retry_after = response.headers().get("retry-after");
    let retry_after = retry_after.and_then(|value| Some(value.to_str().ok()?.to_owned()));
    let body = response.body_mut().read_to_vec().ok()?;
    Some(Response {
        status: response.status().as_u16(),
        retry_after,
        body: String::from_utf8_lossy(&body).into_owned(),
    })
}

/// Mozilla's certificates and the file's. One that can't be read adds none, as
/// in Node.
fn trusted_roots(extra: Option<&str>) -> RootCerts {
    let extra: Vec<_> = extra
        .and_then(|path| fs::read(path).ok())
        .map(|pem| parse_pem(&pem).filter_map(certificate).collect())
        .unwrap_or_default();
    if extra.is_empty() {
        return RootCerts::WebPki;
    }
    let mozilla = webpki_root_certs::TLS_SERVER_ROOT_CERTS.iter();
    mozilla
        .map(|certificate| Certificate::from_der(certificate))
        .chain(extra)
        .into()
}

fn certificate(item: Result<PemItem<'static>, ureq::Error>) -> Option<Certificate<'static>> {
    match item {
        Ok(PemItem::Certificate(certificate)) => Some(certificate),
        _ => None,
    }
}

/// The file of extra certificates that Node, and so the original, trusts.
pub fn extra_certificates(system: &dyn System) -> Option<String> {
    system.env("NODE_EXTRA_CA_CERTS")
}

/// The proxy the environment names for requests to the host.
pub fn proxy_url(system: &dyn System, host: &str) -> Option<String> {
    let url = system.env("HTTPS_PROXY")?;
    let url = js::trim(&url);
    let exclusions = [system.env("NO_PROXY"), system.env("no_proxy")];
    if url.is_empty() || exclusions.iter().flatten().any(|list| excludes(list, host)) {
        return None;
    }
    let is_scheme = |scheme: &str| {
        scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"+.-".contains(&b))
    };
    Some(match url.split_once("://") {
        Some((scheme, _)) if scheme.eq_ignore_ascii_case("https") => url.to_owned(),
        // The original speaks HTTP to any other kind, SOCKS included
        Some((scheme, rest)) if is_scheme(scheme) => format!("http://{rest}"),
        _ => format!("http://{url}"),
    })
}

/// Whether a NO_PROXY list has the host or a domain it is in.
fn excludes(list: &str, host: &str) -> bool {
    list.split(|c| c == ',' || js::is_whitespace(c))
        .any(|entry| {
            let entry = entry.to_ascii_lowercase();
            let domain = match entry.rsplit_once(':') {
                Some((domain, "443")) => domain,
                Some(_) => return false,
                None => &entry,
            };
            if domain == "*" {
                return true;
            }
            let domain = domain
                .strip_prefix("*.")
                .or_else(|| domain.strip_prefix('.'))
                .unwrap_or(domain);
            let subdomain = host.strip_suffix(domain);
            !domain.is_empty() && subdomain.is_some_and(|sub| sub.is_empty() || sub.ends_with('.'))
        })
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread::{self, JoinHandle};
    use std::time::Instant;

    use super::*;
    use crate::test_support::{FakeSystem, TempDir};

    fn proxy(variables: &[(&'static str, &str)]) -> Option<String> {
        let mut system = FakeSystem::new([]);
        for (name, value) in variables {
            system.set_env(name, value);
        }
        proxy_url(&system, "api.anthropic.com")
    }

    /// A server that takes one connection, and what it was sent there. Without
    /// a reply, it keeps the connection open until the client closes it.
    fn serve(reply: Option<&'static str>) -> (String, JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut received = Vec::new();
            let mut buffer = [0; 4096];
            while !received.ends_with(b"\r\n\r\n") {
                let count = stream.read(&mut buffer).unwrap();
                assert_ne!(count, 0, "closed within the request");
                received.extend(&buffer[..count]);
            }
            match reply {
                Some(reply) => stream.write_all(reply.as_bytes()).unwrap(),
                None => assert!(matches!(stream.read(&mut buffer), Ok(0) | Err(_))),
            }
            String::from_utf8(received).unwrap()
        });
        (address, server)
    }

    fn request<'a>(url: &'a str, proxy: Option<&'a str>) -> Request<'a> {
        Request {
            url,
            headers: &[("Authorization", "Bearer token")],
            proxy,
            extra_certificates: None,
            timeout: Duration::from_secs(10),
        }
    }

    #[test]
    fn sends_only_the_given_headers() {
        let (url, server) = serve(Some("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}"));
        let response = get(&request(&format!("{url}/path"), None)).unwrap();
        assert_eq!((response.status, response.body.as_str()), (200, "{}"));
        let received = server.join().unwrap().to_lowercase();
        let mut names: Vec<_> = received
            .lines()
            .skip(1)
            .filter_map(|line| Some(line.split_once(':')?.0))
            .collect();
        names.sort_unstable();
        assert!(received.starts_with("get /path http/1.1\r\n"));
        assert!(received.contains("\r\nauthorization: bearer token\r\n"));
        assert_eq!(names, ["authorization", "host"]);
    }

    #[test]
    fn returns_every_status_without_following_redirects() {
        let limited = "HTTP/1.1 429 Slow\r\nRetry-After: 7\r\nContent-Length: 0\r\n\r\n";
        let (url, server) = serve(Some(limited));
        let expected = Response {
            status: 429,
            retry_after: Some("7".into()),
            body: String::new(),
        };
        assert_eq!(get(&request(&url, None)), Some(expected));
        server.join().unwrap();

        let moved = "HTTP/1.1 302 Found\r\nLocation: /other\r\nContent-Length: 0\r\n\r\n";
        let (url, server) = serve(Some(moved));
        assert_eq!(get(&request(&url, None)).unwrap().status, 302);
        server.join().unwrap();
    }

    #[test]
    fn asks_the_proxy_for_a_tunnel() {
        for (password, encoded) in [
            // user:p@ss
            ("p%40ss", "dXNlcjpwQHNz"),
            // user:p^|{s
            ("p^|{s", "dXNlcjpwXnx7cw=="),
        ] {
            let (proxy, server) = serve(Some("HTTP/1.1 502 No\r\nContent-Length: 0\r\n\r\n"));
            let proxy = proxy.replace("http://", &format!("http://user:{password}@"));
            let request = request("https://host.invalid/path", Some(&proxy));
            assert_eq!(get(&request), None);
            // Not to wait for a connection that never comes
            let _ = std::net::TcpStream::connect(proxy.rsplit('@').next().unwrap());
            let received = server.join().unwrap();
            assert!(received.starts_with("CONNECT host.invalid:443 HTTP/1.1\r\n"));
            let header = format!("\r\nProxy-Authorization: Basic {encoded}\r\n");
            assert!(received.contains(&header), "{password}");
            // The token is for the host only
            assert!(!received.contains("Bearer"));
        }
    }

    #[test]
    fn gives_up_on_a_server_or_proxy_that_never_answers() {
        for through_proxy in [false, true] {
            // On a slow machine the time can be up before the server is reached, so
            // don't wait for it
            let (url, _) = serve(None);
            let started = Instant::now();
            let request = Request {
                timeout: Duration::from_millis(100),
                ..match through_proxy {
                    true => request("https://host.invalid/", Some(&url)),
                    false => request(&url, None),
                }
            };
            assert_eq!(get(&request), None);
            assert!(started.elapsed() < Duration::from_secs(5));
        }
    }

    #[test]
    fn trusts_the_certificates_of_a_file_besides_mozillas() {
        let directory = TempDir::new();
        let path = directory.join("extra.pem");
        let roots = || trusted_roots(path.to_str());
        assert!(matches!(roots(), RootCerts::WebPki));
        fs::write(&path, "none").unwrap();
        assert!(matches!(roots(), RootCerts::WebPki));

        let pem = "-----BEGIN CERTIFICATE-----\nAQID\n-----END CERTIFICATE-----\n";
        fs::write(&path, format!("a comment\n{pem}{pem}")).unwrap();
        let RootCerts::Specific(roots) = roots() else {
            panic!("only Mozilla's");
        };
        let mozilla = webpki_root_certs::TLS_SERVER_ROOT_CERTS;
        assert_eq!(roots.len(), mozilla.len() + 2);
        assert_eq!(roots[0].der(), mozilla[0].as_ref());
        assert_eq!(roots.last().unwrap().der(), [1, 2, 3]);
    }

    #[test]
    fn reads_the_proxy_as_the_original_does() {
        for (value, expected) in [
            ("http://proxy:1", Some("http://proxy:1")),
            ("HTTPS://proxy:1", Some("HTTPS://proxy:1")),
            ("proxy:1", Some("http://proxy:1")),
            ("socks5://proxy:1", Some("http://proxy:1")),
            ("://bad-proxy", Some("http://://bad-proxy")),
            ("  ", None),
        ] {
            assert_eq!(proxy(&[("HTTPS_PROXY", value)]).as_deref(), expected);
        }
        assert_eq!(proxy(&[]), None);
        let others = ["https_proxy", "ALL_PROXY", "HTTP_PROXY"];
        assert_eq!(proxy(&others.map(|name| (name, "http://proxy:1"))), None);
    }

    #[test]
    fn heeds_no_proxy() {
        for (list, is_excluded) in [
            ("*", true),
            ("api.anthropic.com", true),
            ("anthropic.com", true),
            (".anthropic.com", true),
            ("*.anthropic.com", true),
            ("API.Anthropic.COM", true),
            ("api.anthropic.com:443", true),
            ("localhost, api.anthropic.com", true),
            ("localhost,,anthropic.com", true),
            ("localhost anthropic.com", true),
            ("", false),
            ("localhost", false),
            ("example.com", false),
            ("pi.anthropic.com", false),
            ("notanthropic.com", false),
            ("api.anthropic.com:8443", false),
            (".", false),
        ] {
            for name in ["NO_PROXY", "no_proxy"] {
                let found = proxy(&[("HTTPS_PROXY", "http://proxy:1"), (name, list)]);
                assert_eq!(found.is_none(), is_excluded, "{name}={list}");
            }
        }
    }
}
