//! HTTPS requests, made as the original makes them.

use std::time::Duration;

use ureq::Agent;
use ureq::Proxy;
use ureq::config::AutoHeaderValue;
use url::Url;

pub struct Request<'a> {
    pub url: &'a str,
    pub headers: &'a [(&'a str, &'a str)],
    /// The URL of the proxy to go through.
    pub proxy: Option<&'a str>,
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

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread::{self, JoinHandle};
    use std::time::Instant;

    use super::*;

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
            let (url, server) = serve(None);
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
            server.join().unwrap();
        }
    }
}
