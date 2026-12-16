use super::*;
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    thread,
};

fn accept(listener: &TcpListener) -> TcpStream {
    listener.set_nonblocking(true).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    loop {
        match listener.accept() {
            Ok((socket, _)) => {
                socket.set_nonblocking(false).unwrap();
                return socket;
            }
            Err(err)
                if err.kind() == std::io::ErrorKind::WouldBlock
                    && std::time::Instant::now() < deadline =>
            {
                thread::sleep(Duration::from_millis(5))
            }
            Err(err) => panic!("expected local connection: {err}"),
        }
    }
}

fn receive_request(socket: &mut TcpStream) -> serde_json::Value {
    socket
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut bytes = Vec::new();
    let mut one = [0];
    while !bytes.ends_with(b"\r\n\r\n") {
        assert!(bytes.len() < 4096);
        socket.read_exact(&mut one).unwrap();
        bytes.push(one[0]);
    }
    let headers = std::str::from_utf8(&bytes).unwrap().to_ascii_lowercase();
    assert!(headers.starts_with("post /v1/chat/completions http/1.1\r\n"));
    assert!(!headers.contains("authorization:"));
    let length: usize = headers
        .lines()
        .find_map(|line| line.strip_prefix("content-length: "))
        .unwrap()
        .parse()
        .unwrap();
    assert!(length <= 4096);
    let mut body = vec![0; length];
    socket.read_exact(&mut body).unwrap();
    serde_json::from_slice(&body).unwrap()
}

fn provider(listener: &TcpListener) -> Provider {
    Provider::new(
        &format!(
            "http://{}/v1/chat/completions",
            listener.local_addr().unwrap()
        ),
        "example",
        None,
    )
    .unwrap()
}

fn run_response(response: &str) -> (String, Result<(), Error>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let pending = provider(&listener)
        .prepare("solo este texto áñ".to_owned())
        .unwrap();
    listener.set_nonblocking(true).unwrap();
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert_eq!(pending.message(), "solo este texto áñ");
    let mut running = pending.approve().unwrap();
    thread::scope(|scope| {
        scope.spawn(|| {
            let mut socket = accept(&listener);
            let body = receive_request(&mut socket);
            assert_eq!(body, serde_json::json!({"model":"example","messages":[{"role":"user","content":"solo este texto áñ"}],"stream":true}));
            // Single bytes test fragmented syntax and Unicode. A negative case
            // may close the socket earlier, which is an expected write error.
            for byte in response.as_bytes() { if socket.write_all(&[*byte]).is_err() { break; } }
        });
        let mut text = String::new();
        while let Some(delta) = running.next_text() {
            text.push_str(&delta);
        }
        (text, running.finish())
    })
}

const OK: &str = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nConnection: close\r\n\r\n";

#[test]
fn exact_approval_streams_fragmented_text() {
    let response = format!(
        "{OK}: ready\r\ndata: {{\"choices\":[{{\"index\":0,\"delta\":{{\"content\":\"你好\"}}}}]}}\r\n\r\ndata: [DONE]\r\n\r\n"
    );
    assert_eq!(run_response(&response), ("你好".to_owned(), Ok(())));
}

#[test]
fn rejects_redirect_eof_invalid_mime_and_tool_output() {
    assert_eq!(run_response("HTTP/1.1 302 Found\r\nLocation: https://example.invalid/leak\r\nContent-Length: 0\r\n\r\n").1, Err(Error::Status(302)));
    assert_eq!(run_response(OK).1, Err(Error::Protocol));
    assert_eq!(
        run_response("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 0\r\n\r\n").1,
        Err(Error::Protocol)
    );
    let tool =
        format!("{OK}data: {{\"choices\":[{{\"index\":0,\"delta\":{{\"tool_calls\":[]}}}}]}}\n\n");
    assert_eq!(run_response(&tool).1, Err(Error::Protocol));
}

#[test]
fn cancels_live_connection() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut running = provider(&listener)
        .prepare("ping".into())
        .unwrap()
        .approve()
        .unwrap();
    let mut socket = accept(&listener);
    receive_request(&mut socket);
    socket.write_all(OK.as_bytes()).unwrap();
    running.cancel();
    assert_eq!(running.finish(), Err(Error::Cancelled));
    let mut remaining = [0; 1];
    match socket.read(&mut remaining) {
        Ok(0) => {}
        Err(err) if err.kind() == std::io::ErrorKind::ConnectionReset => {}
        result => panic!("expected a closed connection, got {result:?}"),
    }
}

#[test]
fn validates_destination_and_draft_without_io() {
    for url in [
        "file:///v1/chat/completions",
        "http://example.test/v1/chat/completions",
        "http://localhost/v1/chat/completions",
        "https://secret@host/v1/chat/completions",
        "https://host/v1/chat/completions?k=secret",
        "https://host/v1/chat/completions#secret",
    ] {
        assert!(matches!(Provider::new(url, "m", None), Err(Error::Config)));
    }
    assert!(Provider::new("http://[::1]:8080/v1/chat/completions", "m", None).is_ok());
    assert!(matches!(
        Provider::new("http://127.0.0.1/v1/chat/completions", "m", Some("secret")),
        Err(Error::Config)
    ));
    let provider = Provider::new(
        "https://example.test/v1/chat/completions",
        "m",
        Some("secret"),
    )
    .unwrap();
    assert!(matches!(
        provider.prepare("escape\u{1b}".into()),
        Err(Error::Input)
    ));
}
