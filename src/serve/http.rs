//! A very small web server, only for this computer. It only answers `GET`.

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::sync::mpsc::{sync_channel, RecvTimeoutError};
use std::sync::Arc;
use std::time::Duration;

use super::{detail, hardware, learn, person, rights, Asked, Shared};

/// The page and its parts, which are built into neops.
const FILES: [(&str, &str, &str); 20] = [
    ("/", "text/html", include_str!("assets/index.html")),
    ("/style.css", "text/css", include_str!("assets/style.css")),
    ("/main.js", SCRIPT, include_str!("assets/main.js")),
    ("/stage.js", SCRIPT, include_str!("assets/stage.js")),
    ("/city.js", SCRIPT, include_str!("assets/city.js")),
    ("/machine.js", SCRIPT, include_str!("assets/machine.js")),
    ("/traffic.js", SCRIPT, include_str!("assets/traffic.js")),
    ("/hud.js", SCRIPT, include_str!("assets/hud.js")),
    ("/timeline.js", SCRIPT, include_str!("assets/timeline.js")),
    ("/details.js", SCRIPT, include_str!("assets/details.js")),
    ("/deep.js", SCRIPT, include_str!("assets/deep.js")),
    ("/inspect.js", SCRIPT, include_str!("assets/inspect.js")),
    ("/views.js", SCRIPT, include_str!("assets/views.js")),
    ("/flame.js", SCRIPT, include_str!("assets/flame.js")),
    ("/learn.js", SCRIPT, include_str!("assets/learn.js")),
    ("/tour.js", SCRIPT, include_str!("assets/tour.js")),
    ("/lessons.js", SCRIPT, include_str!("assets/lessons.js")),
    ("/sims.js", SCRIPT, include_str!("assets/sims.js")),
    ("/layout.js", SCRIPT, include_str!("assets/layout.js")),
    (
        "/algorithms.js",
        SCRIPT,
        include_str!("assets/algorithms.js"),
    ),
];
const SCRIPT: &str = "text/javascript";
const THREE: &str = include_str!("assets/vendor/three.module.min.js");
const CONTROLS: &str = include_str!("assets/vendor/OrbitControls.js");

/// The browser may load only what this server sends, and nobody may frame it.
const PROTECTION: &str = "Content-Security-Policy: default-src 'none'; script-src 'self'; \
style-src 'self'; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'\r\n\
X-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nCache-Control: no-store\r\n";

pub struct Request {
    pub path: String,
    pub query: String,
    pub host: String,
    pub origin: Option<String>,
}

pub fn parse(text: &str) -> Option<Request> {
    let mut lines = text.split("\r\n");
    let mut first = lines.next()?.split(' ');
    if first.next()? != "GET" {
        return None;
    }
    let target = first.next()?;
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let mut request = Request {
        path: path.to_string(),
        query: query.to_string(),
        host: String::new(),
        origin: None,
    };
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        match name.to_ascii_lowercase().as_str() {
            "host" => request.host = value.trim().to_string(),
            "origin" => request.origin = Some(value.trim().to_string()),
            _ => {}
        }
    }
    Some(request)
}

/// Only requests that are addressed to this computer by name. A web page that
/// points its own domain here would carry that domain instead.
pub fn is_local(request: &Request, port: u16) -> bool {
    let allowed = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
    let own_origin = request
        .origin
        .as_ref()
        .is_none_or(|o| o.strip_prefix("http://") == Some(&request.host));
    allowed.contains(&request.host) && own_origin
}

/// A value in the query, with `%xx` decoded.
pub fn value(query: &str, name: &str) -> Option<String> {
    let raw = query
        .split('&')
        .find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='))?;
    let mut bytes = Vec::new();
    let mut rest = raw.as_bytes();
    while let Some((&byte, tail)) = rest.split_first() {
        let code = |t: &[u8]| u8::from_str_radix(std::str::from_utf8(t.get(..2)?).ok()?, 16).ok();
        match code(tail).filter(|_| byte == b'%') {
            Some(decoded) => {
                bytes.push(decoded);
                rest = &tail[2..];
            }
            None => {
                bytes.push(byte);
                rest = tail;
            }
        }
    }
    String::from_utf8(bytes).ok()
}

/// Compares without telling by the time taken how much was right.
pub fn same(a: &str, b: &str) -> bool {
    let differences = a.bytes().zip(b.bytes()).fold(0, |d, (x, y)| d | (x ^ y));
    a.len() == b.len() && differences == 0
}

fn respond(stream: &mut TcpStream, status: &str, kind: &str, body: &str) -> io::Result<()> {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}; charset=utf-8\r\n\
         Content-Length: {}\r\n{PROTECTION}Connection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body.as_bytes())
}

fn read_request(stream: &mut TcpStream) -> io::Result<String> {
    let mut bytes = Vec::new();
    let mut part = [0; 1024];
    while !bytes.windows(4).any(|w| w == b"\r\n\r\n") {
        let read = stream.read(&mut part)?;
        if read == 0 || bytes.len() > 8192 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        bytes.extend_from_slice(&part[..read]);
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Sends what happens as it happens, until the browser goes away.
fn stream_events(stream: &mut TcpStream, shared: &Shared) -> io::Result<()> {
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n{PROTECTION}\
         Connection: close\r\n\r\n"
    );
    stream.write_all(head.as_bytes())?;
    let (sender, receiver) = sync_channel::<Arc<str>>(32);
    // What a new viewer needs right away.
    let first = shared.join(sender);
    for message in first {
        stream.write_all(message.as_bytes())?;
    }
    loop {
        match receiver.recv_timeout(Duration::from_secs(10)) {
            Ok(message) => stream.write_all(message.as_bytes())?,
            // Notices when nobody listens anymore.
            Err(RecvTimeoutError::Timeout) => stream.write_all(b": still here\n\n")?,
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        }
    }
}

pub fn handle(mut stream: TcpStream, shared: &Shared) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;
    let text = read_request(&mut stream)?;
    let Some(request) = parse(&text) else {
        return respond(&mut stream, "405 Method Not Allowed", "text/plain", "");
    };
    if !is_local(&request, shared.port) {
        return respond(&mut stream, "403 Forbidden", "text/plain", "");
    }
    // The page and its parts say nothing about the machine; its readings do.
    let allowed = || value(&request.query, "k").is_some_and(|k| same(&k, &shared.token));
    let number = |name| value(&request.query, name).and_then(|v| v.parse::<u64>().ok());
    let path = request.path.as_str();
    if let Some((_, kind, body)) = FILES.iter().find(|file| file.0 == path) {
        return respond(&mut stream, "200 OK", kind, body);
    }
    let json = "application/json";
    match path {
        "/three.module.min.js" => respond(&mut stream, "200 OK", SCRIPT, THREE),
        "/OrbitControls.js" => {
            let controls = CONTROLS.replace("from 'three'", "from './three.module.min.js'");
            respond(&mut stream, "200 OK", SCRIPT, &controls)
        }
        "/events" | "/program" | "/timeline" | "/replay" | "/inventory" | "/inspect"
        | "/variable" | "/learn"
            if !allowed() =>
        {
            respond(&mut stream, "401 Unauthorized", "text/plain", "")
        }
        "/events" => stream_events(&mut stream, shared),
        "/program" => {
            let name = value(&request.query, "name").unwrap_or_default();
            let pids = shared.members(&name);
            let body = detail::read(&name, &pids);
            respond(&mut stream, "200 OK", json, &body)
        }
        "/inspect" => {
            let Some(pid) = number("pid").and_then(|p| u32::try_from(p).ok()) else {
                return respond(&mut stream, "400 Bad Request", "text/plain", "");
            };
            let asked = Asked {
                after: number("after").unwrap_or(0),
                view: value(&request.query, "view").unwrap_or_default(),
                sample: number("sample") == Some(1),
                restart: number("restart") == Some(1),
            };
            let body = shared.inspect(pid, &asked);
            respond(&mut stream, "200 OK", json, &body)
        }
        // The value of one environment variable, only when asked for.
        "/variable" => {
            let Some(pid) = number("pid").and_then(|p| u32::try_from(p).ok()) else {
                return respond(&mut stream, "400 Bad Request", "text/plain", "");
            };
            let name = value(&request.query, "name").unwrap_or_default();
            respond(&mut stream, "200 OK", json, &rights::variable(pid, &name))
        }
        "/learn" => {
            let body = learn::read(person());
            respond(&mut stream, "200 OK", json, &body)
        }
        "/inventory" => respond(&mut stream, "200 OK", json, &hardware::inventory()),
        "/timeline" => {
            let body = shared.timeline(number("after").unwrap_or(0));
            respond(&mut stream, "200 OK", json, &body)
        }
        "/replay" => {
            let from = number("from").unwrap_or(0);
            let body = shared.replay(from, number("to").unwrap_or(from));
            respond(&mut stream, "200 OK", json, &body)
        }
        _ => respond(&mut stream, "404 Not Found", "text/plain", ""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(text: &str) -> Request {
        parse(text).unwrap()
    }

    #[test]
    fn answers_only_local_names() {
        let own = "GET /events?k=ab HTTP/1.1\r\nHost: localhost:7\r\n\r\n";
        assert!(is_local(&request(own), 7));
        assert!(!is_local(&request(own), 8));
        let rebound = "GET / HTTP/1.1\r\nHost: evil.example:7\r\n\r\n";
        assert!(!is_local(&request(rebound), 7));
        let foreign = "GET / HTTP/1.1\r\nHost: 127.0.0.1:7\r\nOrigin: http://evil.example\r\n\r\n";
        assert!(!is_local(&request(foreign), 7));
        assert!(parse("POST / HTTP/1.1\r\n\r\n").is_none());
    }

    /// A script that is imported but not in the table would be answered with
    /// "not found", and the page would stay empty.
    #[test]
    fn serves_every_imported_script() {
        let served = |name: &str| FILES.iter().any(|(path, _, _)| *path == format!("/{name}"));
        for (path, _, body) in FILES.iter().filter(|(_, kind, _)| *kind == SCRIPT) {
            for part in body.split("from './").skip(1) {
                let name = part.split('\'').next().unwrap();
                assert!(
                    served(name) || name == "three.module.min.js" || name == "OrbitControls.js",
                    "{path} imports ./{name}, which is not served"
                );
            }
        }
    }

    /// Whatever the details menu can switch on, the tour has to show somewhere,
    /// or it would leave out what the "everything" level shows.
    #[test]
    fn the_tour_covers_every_detail() {
        let details = include_str!("assets/details.js");
        let tour = include_str!("assets/tour.js");
        let groups = details
            .split("const GROUPS = [")
            .nth(1)
            .and_then(|rest| rest.split("const ITEMS").next())
            .unwrap();
        // Every stop lists what it needs in `show: [...]`.
        let shown: String = tour
            .split("show: [")
            .skip(1)
            .map(|rest| rest.split(']').next().unwrap())
            .collect::<Vec<_>>()
            .join(",");
        let mut ids = 0;
        for part in groups.split("['").skip(1) {
            // An item reads ['id', 'title', level]; a group ['name', [ ...
            let Some((id, rest)) = part.split_once('\'') else {
                continue;
            };
            if rest.starts_with(", '") {
                ids += 1;
                assert!(
                    shown.contains(&format!("'{id}'")),
                    "the tour never shows '{id}'"
                );
            }
        }
        assert!(ids > 40, "found only {ids} details");
    }

    #[test]
    fn reads_query_values() {
        assert_eq!(value("k=1&name=a%20b%2F%C3%A9", "name").unwrap(), "a b/é");
        assert_eq!(value("k=1", "name"), None);
        assert_eq!(value("name=100%", "name").unwrap(), "100%");
        assert!(same("abc", "abc") && !same("abc", "abd") && !same("abc", "ab"));
    }
}
