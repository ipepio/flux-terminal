//! Explicit, text-only OpenAI-compatible requests. Nothing is sent until the
//! caller approves the exact destination, model, and message. This crate has
//! no shell, filesystem, clipboard, or tool execution interface.

pub mod proposal;
pub mod queue;
mod sse;
#[cfg(test)]
mod tests;

use futures_util::StreamExt;
use reqwest::{Client, Url, redirect::Policy};
use serde::{Deserialize, Serialize};
use std::{fmt, sync::Arc, time::Duration};
use tokio::sync::{mpsc, oneshot};

const MAX_INPUT: usize = 16 * 1024;
const MAX_OUTPUT: usize = 128 * 1024;
const MAX_STREAM: usize = 2 * 1024 * 1024;
const MAX_EVENTS: usize = 8192;
const CHANNEL_CAPACITY: usize = 16;
const TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Config,
    Input,
    Runtime,
    Transport,
    Status(u16),
    Protocol,
    Limit,
    TimedOut,
    Cancelled,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match *self {
            Self::Config => "invalid provider configuration",
            Self::Input => "invalid message",
            Self::Runtime => "could not start request worker",
            Self::Transport => "provider transport failed",
            Self::Status(code) => return write!(f, "provider returned HTTP {code}"),
            Self::Protocol => "invalid or incomplete provider stream",
            Self::Limit => "provider stream exceeded a local limit",
            Self::TimedOut => "provider request timed out",
            Self::Cancelled => "provider request cancelled",
        })
    }
}

impl std::error::Error for Error {}

pub struct Provider {
    endpoint: Url,
    model: String,
    authorization: Option<reqwest::header::HeaderValue>,
}

impl Provider {
    /// A complete `/chat/completions` URL, without userinfo, query or fragment.
    /// Plain HTTP is only accepted for literal loopback IPs and never with a
    /// credential. Redirects and inherited system proxies are not used.
    pub fn new(endpoint: &str, model: &str, token: Option<&str>) -> Result<Self, Error> {
        if endpoint.len() > 2048
            || !(1..=128).contains(&model.len())
            || model.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            return Err(Error::Config);
        }
        let endpoint = Url::parse(endpoint).map_err(|_| Error::Config)?;
        let local = endpoint.host_str().is_some_and(|host| {
            host.trim_start_matches('[')
                .trim_end_matches(']')
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
        });
        if !endpoint.username().is_empty()
            || endpoint.password().is_some()
            || endpoint.query().is_some()
            || endpoint.fragment().is_some()
            || !endpoint.path().ends_with("/chat/completions")
            || endpoint.host().is_none()
            || (endpoint.scheme() != "https"
                && !(endpoint.scheme() == "http" && local && token.is_none()))
        {
            return Err(Error::Config);
        }
        let authorization = token
            .map(|token| {
                if !(1..=4096).contains(&token.len())
                    || !token.bytes().all(|b| b.is_ascii_graphic())
                {
                    return Err(Error::Config);
                }
                let mut value = reqwest::header::HeaderValue::from_str(&format!("Bearer {token}"))
                    .map_err(|_| Error::Config)?;
                value.set_sensitive(true);
                Ok(value)
            })
            .transpose()?;
        Ok(Self {
            endpoint,
            model: model.to_owned(),
            authorization,
        })
    }

    pub fn prepare(self, message: String) -> Result<Pending, Error> {
        if message.len() > MAX_INPUT
            || message.trim().is_empty()
            || message
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
        {
            return Err(Error::Input);
        }
        Ok(Pending {
            provider: self,
            message,
        })
    }
}

/// Draft, not an authorization. For informed approval, display these three
/// inputs literally. No terminal snapshot or ambient context is included.
#[must_use]
pub struct Pending {
    provider: Provider,
    message: String,
}

impl Pending {
    pub fn endpoint(&self) -> &str {
        self.provider.endpoint.as_str()
    }
    pub fn model(&self) -> &str {
        &self.provider.model
    }
    pub fn message(&self) -> &str {
        &self.message
    }

    /// Call only after explicit user approval of this exact draft. This
    /// consumes the draft; the worker never retries automatically.
    pub fn approve(self) -> Result<Running, Error> {
        self.approve_with_notifier(|_| {})
    }

    /// Approves with a notifier invoked after every bounded output send and
    /// once after the request finishes. The caller owns the returned
    /// [`Running`] as the single reader: it drains text with
    /// [`Running::try_recv_text`] on each `Text` wake and takes the definitive
    /// result once with [`Running::take_result`] on `Done`. Cancelling (or
    /// dropping the handle) requests cancellation; the notifier never blocks.
    pub fn approve_with_notifier(
        self,
        notify: impl Fn(AgentNotify) + Send + Sync + 'static,
    ) -> Result<Running, Error> {
        let (output_tx, output) = mpsc::channel(CHANNEL_CAPACITY);
        let (cancel, cancel_rx) = oneshot::channel();
        let (done_tx, done) = oneshot::channel();
        let notify: Arc<dyn Fn(AgentNotify) + Send + Sync + 'static> = Arc::new(notify);
        std::thread::Builder::new()
            .name("flux-agent-request".into())
            .spawn(move || {
                let result = match tokio::runtime::Builder::new_current_thread().enable_all().build()
                {
                    Ok(runtime) => runtime.block_on(async {
                        tokio::select! {
                            biased;
                            _ = cancel_rx => Err(Error::Cancelled),
                            result = tokio::time::timeout(TIMEOUT, self.run(output_tx.clone(), notify.clone())) => result.unwrap_or(Err(Error::TimedOut)),
                        }
                    }),
                    Err(_) => Err(Error::Runtime),
                };
                let _ = done_tx.send(result);
                notify(AgentNotify::Done);
            })
            .map_err(|_| Error::Runtime)?;
        Ok(Running {
            output,
            cancel: Some(cancel),
            done: Some(done),
        })
    }

    async fn run(
        self,
        output_tx: mpsc::Sender<String>,
        notify: Arc<dyn Fn(AgentNotify) + Send + Sync + 'static>,
    ) -> Result<(), Error> {
        let client = Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(10))
            .build()
            .map_err(|_| Error::Config)?;
        let mut req = client
            .post(self.provider.endpoint)
            .header(reqwest::header::ACCEPT, "text/event-stream")
            .json(&Request {
                model: &self.provider.model,
                messages: [Message {
                    role: "user",
                    content: &self.message,
                }],
                stream: true,
            });
        if let Some(value) = self.provider.authorization {
            req = req.header(reqwest::header::AUTHORIZATION, value);
        }
        let response = req.send().await.map_err(|_| Error::Transport)?;
        if !response.status().is_success() {
            return Err(Error::Status(response.status().as_u16()));
        }
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .ok_or(Error::Protocol)?;
        if !content_type
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .eq_ignore_ascii_case("text/event-stream")
        {
            return Err(Error::Protocol);
        }
        let mut stream = response.bytes_stream();
        let mut parser = sse::Decoder::new();
        let (mut output_bytes, mut wire_bytes, mut events) = (0, 0, 0);
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|_| Error::Transport)?;
            wire_bytes += chunk.len();
            if wire_bytes > MAX_STREAM {
                return Err(Error::Limit);
            }
            let mut input = chunk.as_ref();
            while let Some(frame) = parser.next(&mut input)? {
                events += 1;
                if events > MAX_EVENTS {
                    return Err(Error::Limit);
                }
                if frame == b"[DONE]" {
                    return Ok(());
                }
                let event: Chunk = serde_json::from_slice(&frame).map_err(|_| Error::Protocol)?;
                for choice in event.choices {
                    if choice.index != 0 {
                        continue;
                    }
                    if choice.delta.tool_calls.is_some() || choice.delta.function_call.is_some() {
                        return Err(Error::Protocol);
                    }
                    if let Some(text) = choice.delta.content {
                        output_bytes += text.len();
                        if output_bytes > MAX_OUTPUT {
                            return Err(Error::Limit);
                        }
                        if !text.is_empty() {
                            output_tx.send(text).await.map_err(|_| Error::Cancelled)?;
                            // Despierta al lector único (UI) tras cada send.
                            notify(AgentNotify::Text);
                        }
                    }
                }
            }
        }
        Err(Error::Protocol)
    }
}

/// Wakes for the single reader of a [`Running`] handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentNotify {
    /// Bounded text was sent; drain with [`Running::try_recv_text`].
    Text,
    /// The request finished; take the definitive result once with
    /// [`Running::take_result`].
    Done,
}

pub struct Running {
    output: mpsc::Receiver<String>,
    cancel: Option<oneshot::Sender<()>>,
    done: Option<oneshot::Receiver<Result<(), Error>>>,
}

impl Running {
    pub fn next_text(&mut self) -> Option<String> {
        self.output.blocking_recv()
    }
    /// Non-blocking drain of already-sent text: `None` while there is none
    /// (or once the stream ended).
    pub fn try_recv_text(&mut self) -> Option<String> {
        self.output.try_recv().ok()
    }
    /// Definitive result, taken exactly once and WITHOUT blocking the UI
    /// thread: `None` while the worker has not finished yet (wait for
    /// `AgentNotify::Done` and call again). On success the oneshot is
    /// consumed, so later calls return `None`. Dropping the handle also
    /// requests cancellation.
    pub fn take_result(&mut self) -> Option<Result<(), Error>> {
        match self.done.as_mut()?.try_recv() {
            Ok(res) => {
                self.done = None;
                self.output.close();
                Some(res)
            }
            Err(oneshot::error::TryRecvError::Closed) => {
                self.done = None;
                self.output.close();
                Some(Err(Error::Runtime))
            }
            // Sin resultado todavía: no se consume `done` ni se cierra
            // `output`; el llamador reintenta en el próximo despertar.
            Err(oneshot::error::TryRecvError::Empty) => None,
        }
    }
    pub fn cancel(&mut self) {
        if let Some(cancel) = self.cancel.take() {
            let _ = cancel.send(());
        }
    }
    /// Drain all text first, or cancel before waiting. A slow reader creates
    /// backpressure. Dropping the handle also requests cancellation.
    pub fn finish(mut self) -> Result<(), Error> {
        self.output.close();
        self.done
            .take()
            .and_then(|done| done.blocking_recv().ok())
            .unwrap_or(Err(Error::Runtime))
    }
}

#[cfg(test)]
mod api_tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::mpsc::{Receiver, sync_channel};
    use std::time::{Duration, Instant};

    const STUB_DEADLINE: Duration = Duration::from_secs(10);

    /// Stub local SSE con plazos finitos en accept/read: `hold` retiene la
    /// conexión hasta que el cliente cierre (o venza el plazo). Nada de red
    /// real ni esperas infinitas.
    fn stub_server(hold: bool) -> (u16, Receiver<bool>, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind stub");
        let port = listener.local_addr().expect("addr").port();
        listener.set_nonblocking(true).expect("nonblocking");
        let (closed_tx, closed_rx) = sync_channel::<bool>(1);
        let handle = std::thread::spawn(move || {
            let deadline = Instant::now() + STUB_DEADLINE;
            let stream = loop {
                if Instant::now() >= deadline {
                    let _ = closed_tx.send(false);
                    return;
                }
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => {
                        let _ = closed_tx.send(false);
                        return;
                    }
                }
            };
            stream
                .set_read_timeout(Some(STUB_DEADLINE))
                .expect("read timeout");
            serve(stream, hold, closed_tx);
        });
        (port, closed_rx, handle)
    }

    fn serve(mut stream: TcpStream, hold: bool, closed_tx: std::sync::mpsc::SyncSender<bool>) {
        let mut buf = [0u8; 4096];
        let mut request = Vec::new();
        while !request.windows(4).any(|w| w == b"\r\n\r\n") {
            match stream.read(&mut buf) {
                Ok(0) | Err(_) => {
                    let _ = closed_tx.send(false);
                    return;
                }
                Ok(n) => request.extend_from_slice(&buf[..n]),
            }
        }
        if hold {
            // Retiene hasta EOF del cliente (cancelación/drop) o plazo.
            loop {
                match stream.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => continue,
                }
            }
            let _ = closed_tx.send(true);
            return;
        }
        let body = concat!(
            "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"hola \"}}]}\n\n",
            "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"mundo\"}}]}\n\n",
            "data: [DONE]\n\n",
        );
        let response = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n{body}"
        );
        let _ = stream.write_all(response.as_bytes());
        let _ = stream.flush();
        let _ = closed_tx.send(true);
    }

    fn endpoint(port: u16) -> String {
        format!("http://127.0.0.1:{port}/chat/completions")
    }

    fn pending_for(port: u16) -> Pending {
        let provider = Provider::new(&endpoint(port), "modelo", None).expect("provider stub");
        provider.prepare("hola".to_string()).expect("prepare stub")
    }

    /// El notifier despierta tras cada send bounded y tras done; el lector
    /// único drena con `try_recv_text` y toma el resultado definitivo una vez.
    #[test]
    fn notifier_drena_texto_local() {
        let (port, closed_rx, server) = stub_server(false);
        let sends = Arc::new(AtomicUsize::new(0));
        let done = Arc::new(AtomicBool::new(false));
        let notifier_sends = Arc::clone(&sends);
        let notifier_done = Arc::clone(&done);
        let mut running = pending_for(port)
            .approve_with_notifier(move |event| match event {
                AgentNotify::Text => {
                    notifier_sends.fetch_add(1, Ordering::SeqCst);
                }
                AgentNotify::Done => {
                    notifier_done.store(true, Ordering::SeqCst);
                }
            })
            .expect("approve con notifier");
        let deadline = Instant::now() + STUB_DEADLINE;
        let mut text = String::new();
        loop {
            while let Some(chunk) = running.try_recv_text() {
                text.push_str(&chunk);
            }
            if done.load(Ordering::SeqCst) {
                break;
            }
            assert!(Instant::now() < deadline, "timeout del stub SSE local");
            std::thread::sleep(Duration::from_millis(10));
        }
        let finish = running.take_result();
        assert!(
            running.take_result().is_none(),
            "resultado definitivo dos veces"
        );
        assert_eq!(text, "hola mundo");
        assert!(matches!(finish, Some(Ok(()))));
        assert!(
            sends.load(Ordering::SeqCst) >= 2,
            "falta un send notificado"
        );
        assert!(closed_rx.recv_timeout(STUB_DEADLINE).expect("stub cerrado"));
        server.join().expect("servidor stub");
    }

    /// `cancel` y el `Drop` piden cancelación; el resultado definitivo llega
    /// una sola vez y el stub cierra con plazo.
    #[test]
    fn cancel_y_drop_cancelan() {
        let (port, closed_rx, server) = stub_server(true);
        let mut running = pending_for(port).approve().expect("approve stub");
        // El stub retiene la conexión: `take_result` no puede bloquear el
        // hilo de UI mientras el resultado no llega (devuelve `None` al
        // instante, sin consumir el oneshot).
        let inicio = Instant::now();
        assert!(
            running.take_result().is_none(),
            "sin resultado, take_result no debe bloquear"
        );
        assert!(
            inicio.elapsed() < Duration::from_secs(1),
            "take_result bloqueó el hilo de UI"
        );
        running.cancel();
        let deadline = Instant::now() + STUB_DEADLINE;
        let mut finish = None;
        while finish.is_none() {
            finish = running.take_result();
            assert!(Instant::now() < deadline, "timeout de cancelación stub");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(matches!(finish, Some(Err(Error::Cancelled))));
        assert!(
            running.take_result().is_none(),
            "resultado definitivo dos veces"
        );
        // El stub siempre responde (EOF si hubo conexión, plazo si no): el
        // cancel immediate puede evitar la conexión.
        assert!(
            closed_rx.recv_timeout(STUB_DEADLINE * 2).is_ok(),
            "stub sin cierre"
        );
        server.join().expect("servidor stub");

        // Drop del handle: la cancelación llega sin cancelar explícitamente.
        let (port, _closed_rx, server) = stub_server(true);
        let done = Arc::new(AtomicBool::new(false));
        let notifier_done = Arc::clone(&done);
        let running = pending_for(port)
            .approve_with_notifier(move |event| {
                if event == AgentNotify::Done {
                    notifier_done.store(true, Ordering::SeqCst);
                }
            })
            .expect("approve stub");
        drop(running);
        let deadline = Instant::now() + STUB_DEADLINE;
        while !done.load(Ordering::SeqCst) {
            assert!(Instant::now() < deadline, "timeout de drop stub");
            std::thread::sleep(Duration::from_millis(10));
        }
        server.join().expect("servidor stub");
    }
}

#[derive(Serialize)]
struct Request<'a> {
    model: &'a str,
    messages: [Message<'a>; 1],
    stream: bool,
}
#[derive(Serialize)]
struct Message<'a> {
    role: &'static str,
    content: &'a str,
}
#[derive(Deserialize)]
struct Chunk {
    choices: Vec<Choice>,
}
#[derive(Deserialize)]
struct Choice {
    index: u32,
    delta: Delta,
}
#[derive(Deserialize)]
struct Delta {
    content: Option<String>,
    tool_calls: Option<serde_json::Value>,
    function_call: Option<serde_json::Value>,
}
