//! Multiplex private Agent surfaces and FastLLM Hub on one loopback port.
//! Only the first request chooses a destination. Force Connection: close for
//! HTTP, so later requests can never inherit the first request's authority.
use super::err;
use crate::catalog::Result;
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    net::{Shutdown, TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};

#[derive(Clone)]
pub(super) struct Target {
    pub prefix: String,
    pub port: u16,
    pub cookie: String,
    pub socket: Option<std::path::PathBuf>,
}

pub(super) type Mount = Arc<Mutex<Option<Target>>>;
#[derive(Clone, Default)]
pub struct Route {
    pub(super) dsh: Mount,
    pub(super) fastagent: Mount,
}

pub struct Surface {
    pub port: u16,
    stop: Arc<AtomicBool>,
}
impl Drop for Surface {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = TcpStream::connect(("127.0.0.1", self.port));
    }
}
impl Surface {
    pub fn listen(port: u16, studio: Option<u16>, route: Route) -> Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", port)).map_err(err)?;
        let port = listener.local_addr().map_err(err)?.port();
        let stop = Arc::new(AtomicBool::new(false));
        let quit = stop.clone();
        thread::spawn(move || {
            let clients = Arc::new(());
            while !quit.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        if quit.load(Ordering::Acquire) {
                            break;
                        }
                        if Arc::strong_count(&clients) > 128 {
                            continue;
                        }
                        let lease = clients.clone();
                        let route = route.clone();
                        thread::spawn(move || {
                            let _lease = lease;
                            let _ = serve(stream, port, studio, route);
                        });
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
        });
        Ok(Self { port, stop })
    }
}

fn deny(client: &mut TcpStream) -> io::Result<()> {
    client.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
}

#[cfg(unix)]
fn connect_socket(path: &std::path::Path) -> io::Result<std::os::unix::net::UnixStream> {
    use std::os::unix::net::UnixStream;
    #[cfg(target_os = "linux")]
    if path.as_os_str().as_encoded_bytes().len() >= 108 {
        // Studio binds a relative name. A long installation directory can
        // exceed sockaddr_un.sun_path for the Hub's absolute connection.
        use std::os::{fd::AsRawFd, unix::fs::OpenOptionsExt};
        let dir = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
        let short = std::path::PathBuf::from(format!("/proc/self/fd/{}", dir.as_raw_fd()))
            .join(path.file_name().ok_or(io::ErrorKind::InvalidInput)?);
        return UnixStream::connect(short);
    }
    UnixStream::connect(path)
}

fn serve(mut client: TcpStream, port: u16, studio: Option<u16>, route: Route) -> io::Result<()> {
    client.set_read_timeout(Some(Duration::from_secs(15)))?;
    let mut buf = [0; 32768];
    let mut used = 0;
    let mut fields = [httparse::EMPTY_HEADER; 96];
    let mut req = httparse::Request::new(&mut fields);
    let end = loop {
        let n = client.read(&mut buf[used..])?;
        if n == 0 {
            return Ok(());
        }
        used += n;
        if buf[..used].windows(4).any(|v| v == b"\r\n\r\n") {
            match req.parse(&buf[..used]) {
                Ok(httparse::Status::Complete(n)) => break n,
                _ => return deny(&mut client),
            }
        }
    };
    let path = req.path.unwrap_or_default();
    let method = req.method.unwrap_or_default();
    let field = |key: &str| {
        req.headers
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case(key))
            .and_then(|h| std::str::from_utf8(h.value).ok())
    };
    let host = field("host").unwrap_or("");
    let mount = if path.starts_with("/_fastagent/") {
        "/_fastagent/"
    } else {
        "/_dsh/"
    };
    let native = path.starts_with(mount);
    // Only the desktop listener can serve the initial iframe navigation from
    // another origin. Require the exact per-launch path, never an API request.
    let desktop_frame = studio.is_none()
        && method == "GET"
        && field("sec-fetch-dest") == Some("iframe")
        && path
            .strip_prefix(mount)
            .and_then(|s| s.strip_suffix('/'))
            .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok_and(|u| u.to_string() == id));
    let upgrade = native && field("upgrade").is_some_and(|v| v.eq_ignore_ascii_case("websocket"));
    if (host != format!("127.0.0.1:{port}") && host != format!("localhost:{port}"))
        || field("origin").is_some_and(|v| v != format!("http://{host}"))
        || field("transfer-encoding").is_some()
        || ["host", "origin", "content-length", "upgrade"]
            .iter()
            .any(|k| {
                req.headers
                    .iter()
                    .filter(|h| h.name.eq_ignore_ascii_case(k))
                    .count()
                    > 1
            })
        || !path.starts_with('/')
        || path.starts_with("//")
        || (native && field("sec-fetch-site") == Some("cross-site") && !desktop_frame)
    {
        return deny(&mut client);
    }
    let target = if native {
        let slot = if mount == "/_fastagent/" {
            &route.fastagent
        } else {
            &route.dsh
        };
        slot.lock().unwrap().clone()
    } else {
        None
    };
    let (to, uri) = if let Some(t) = target.as_ref() {
        let Some(uri) = path
            .strip_prefix(&t.prefix)
            .filter(|x| x.starts_with('/') && !x.starts_with("//"))
        else {
            return deny(&mut client);
        };
        (t.port, uri)
    } else if native {
        return deny(&mut client);
    } else {
        let Some(p) = studio else {
            return deny(&mut client);
        };
        (p, path)
    };
    let length = match field("content-length").unwrap_or("0").parse::<u64>() {
        Ok(n) => n,
        Err(_) => return deny(&mut client),
    };
    if native
        && (!matches!(method, "GET" | "HEAD" | "POST" | "PUT" | "DELETE" | "PATCH")
            || (upgrade
                && (method != "GET"
                    || field("origin").is_none()
                    || !uri.ends_with("/api/remote.mux"))))
    {
        return deny(&mut client);
    }
    if length > 16 * 1024 * 1024 {
        return client.write_all(
            b"HTTP/1.1 413 Payload Too Large\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
    }

    client.set_nodelay(true)?;
    let conn = if upgrade { "Upgrade" } else { "close" };
    let authority = if native {
        format!("127.0.0.1:{to}")
    } else {
        host.into()
    };
    let mut head =
        format!("{method} {uri} HTTP/1.1\r\nHost: {authority}\r\nConnection: {conn}\r\n");
    for h in req.headers.iter() {
        let key = h.name.to_ascii_lowercase();
        if (desktop_frame && key == "sec-fetch-site")
            || matches!(
                key.as_str(),
                "connection" | "host" | "upgrade" | "proxy-connection" | "keep-alive"
            )
            || native
                && matches!(
                    key.as_str(),
                    "origin"
                        | "cookie"
                        | "authorization"
                        | "referer"
                        | "x-api-key"
                        | "x-fastllm-hub"
                        | "forwarded"
                        | "x-forwarded-host"
                )
        {
            continue;
        }
        let Ok(value) = std::str::from_utf8(h.value) else {
            return deny(&mut client);
        };
        head.push_str(&format!("{}: {value}\r\n", h.name));
    }
    if native {
        if field("origin").is_some() {
            head.push_str(&format!("Origin: http://{authority}\r\n"))
        }
        if let Some(t) = &target {
            if !t.cookie.is_empty() {
                head.push_str(&format!("Cookie: {}\r\n", t.cookie))
            }
        }
        if upgrade {
            head.push_str("Upgrade: websocket\r\n")
        }
    }
    head.push_str("\r\n");
    if let Some(socket) = target.as_ref().and_then(|t| t.socket.as_ref()) {
        if upgrade
            || !matches!(
                (method, uri),
                ("GET", "/" | "/app.js" | "/app.css" | "/mark.svg")
                    | ("POST", "/api/call" | "/api/watch")
            )
        {
            return deny(&mut client);
        }
        #[cfg(unix)]
        {
            let Ok(mut up) = connect_socket(socket) else {
                return client.write_all(
                    b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
            };
            up.write_all(head.as_bytes())?;
            let first = (used - end).min(length as usize);
            up.write_all(&buf[end..end + first])?;
            let rest = length - first as u64;
            if io::copy(&mut (&mut client).take(rest), &mut up)? == rest {
                io::copy(&mut up, &mut client)?;
            }
            return Ok(());
        }
        #[cfg(not(unix))]
        {
            let _ = socket;
            return deny(&mut client);
        }
    }
    let mut up = TcpStream::connect(("127.0.0.1", to))?;
    up.set_nodelay(true)?;
    up.write_all(head.as_bytes())?;
    if upgrade {
        up.write_all(&buf[end..used])?;
        client.set_read_timeout(None)?;
        let mut upstream = up.try_clone()?;
        let mut browser = client.try_clone()?;
        thread::spawn(move || {
            let _ = io::copy(&mut browser, &mut upstream);
            let _ = upstream.shutdown(Shutdown::Both);
        });
    } else if length > 0 {
        let first = (used - end).min(length as usize);
        up.write_all(&buf[end..end + first])?;
        let remaining = length - first as u64;
        if io::copy(&mut (&mut client).take(remaining), &mut up)? != remaining {
            return Ok(());
        }
    }
    if native {
        let _ = io::copy(&mut up, &mut client);
    } else {
        // This proxy serves one request per socket. tiny_http omits the
        // Connection header even when the upstream request specified close.
        // Advertise closure before a client can reuse the socket for a POST.
        let mut input = BufReader::new(up);
        let mut status = Vec::new();
        (&mut input).take(4096).read_until(b'\n', &mut status)?;
        if !status.ends_with(b"\r\n") {
            return deny(&mut client);
        }
        status.extend_from_slice(b"Connection: close\r\n");
        client.write_all(&status)?;
        let _ = io::copy(&mut input, &mut client);
    }
    let _ = client.shutdown(Shutdown::Both);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get(port: u16, path: &str, headers: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        write!(
            stream,
            "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{headers}\r\n"
        )
        .unwrap();
        let mut out = String::new();
        stream.read_to_string(&mut out).unwrap();
        out
    }
    #[test]
    fn desktop_mount_serves_only_the_active_workspace() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let prefix = format!("/_dsh/{}", uuid::Uuid::new_v4());
        let route = Route::default();
        *route.dsh.lock().unwrap() = Some(Target {
            prefix: prefix.clone(),
            port: listener.local_addr().unwrap().port(),
            cookie: "test=stub".into(),
            socket: None,
        });
        let node = Surface::listen(0, Some(0), route.clone()).unwrap();
        let desktop = Surface::listen(0, None, route.clone()).unwrap();
        let frame = "Sec-Fetch-Site: cross-site\r\nSec-Fetch-Dest: iframe\r\n";
        let page = format!("{prefix}/");
        assert!(get(desktop.port, "/api/v1", "").contains("403 Forbidden"));
        assert!(get(node.port, &page, frame).contains("403 Forbidden"));
        assert!(
            get(desktop.port, &format!("{page}api/session/list"), frame).contains("403 Forbidden")
        );
        let worker = thread::spawn(move || {
            let (mut client, _) = listener.accept().unwrap();
            let mut buf = Vec::new();
            let mut byte = [0];
            while !buf.ends_with(b"\r\n\r\n") {
                client.read_exact(&mut byte).unwrap();
                buf.push(byte[0]);
            }
            client
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
                .unwrap();
            String::from_utf8(buf).unwrap()
        });
        let result = get(desktop.port, &page, frame);
        assert!(result.ends_with("ok"));
        let head = worker.join().unwrap();
        assert!(head.starts_with("GET / HTTP/1.1\r\n"));
        assert!(head.contains("Cookie: test=stub"));
        assert!(!head.contains("cross-site"));
        route.dsh.lock().unwrap().take();
        assert!(get(desktop.port, &page, frame).contains("403 Forbidden"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn fastagent_long_paths_and_separate_mounts() {
        use std::{fs, os::unix::net::UnixListener};
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir(&dir).unwrap();
        let deep = dir.join("a".repeat(108));
        fs::create_dir(&deep).unwrap();
        let short_dir = dir.join("short");
        std::os::unix::fs::symlink(&deep, &short_dir).unwrap();
        let socket = short_dir.join("http.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let route = Route::default();
        let prefix = format!("/_fastagent/{}", uuid::Uuid::new_v4());
        *route.fastagent.lock().unwrap() = Some(Target {
            prefix: prefix.clone(),
            port: 0,
            cookie: String::new(),
            socket: Some(deep.join("http.sock")),
        });
        let hub = Surface::listen(0, Some(0), route.clone()).unwrap();
        let worker = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            let mut reader = BufReader::new(&stream);
            while !line.ends_with("\r\n\r\n") {
                assert_ne!(reader.read_line(&mut line).unwrap(), 0);
            }
            assert!(line.starts_with("GET / HTTP/1.1\r\n"));
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
                .unwrap();
        });
        let page = format!("{prefix}/");
        assert!(get(hub.port, &page, "").ends_with("ok"));
        worker.join().unwrap();
        assert!(get(hub.port, &page.replace("_fastagent", "_dsh"), "").contains("403 Forbidden"));
        route.fastagent.lock().unwrap().take();
        assert!(get(hub.port, &page, "").contains("403 Forbidden"));
        fs::remove_file(socket).unwrap();
        fs::remove_file(short_dir).unwrap();
        fs::remove_dir(deep).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
