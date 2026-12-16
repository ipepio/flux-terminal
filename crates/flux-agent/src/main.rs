//! Standalone explicit composer. The terminal does not spawn this binary.
use std::{
    fs::OpenOptions,
    io::{self, Read, Write},
};

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("flux-agent: {err}");
            std::process::ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let endpoint = args.next().and_then(|s| s.into_string().ok());
    let model = args.next().and_then(|s| s.into_string().ok());
    let (Some(endpoint), Some(model), None) = (endpoint, model, args.next()) else {
        return Err("usage: flux-agent ENDPOINT MODEL < draft.txt".into());
    };
    let token = match std::env::var("FLUX_AGENT_TOKEN") {
        Ok(token) => Some(token),
        Err(std::env::VarError::NotPresent) => None,
        Err(_) => return Err("invalid FLUX_AGENT_TOKEN".into()),
    };
    let provider = flux_agent::Provider::new(&endpoint, &model, token.as_deref())?;
    let mut draft = String::new();
    io::stdin()
        .lock()
        .take(16385)
        .read_to_string(&mut draft)
        .map_err(|_| "could not read UTF-8 draft")?;
    let pending = provider.prepare(draft)?;
    // Approval comes from the controlling terminal, never from piped data.
    let mut tty = OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty")
        .map_err(|_| "interactive approval requires a controlling terminal")?;
    // A one-time challenge prevents queued terminal input from approving a
    // later draft. Use one canonical terminal line, not a blocking fixed read
    // that waits for more input after a short negative answer.
    let mut random = [0; 8];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut random)?;
    let challenge = format!("SEND-{:016x}", u64::from_ne_bytes(random));
    let auth = if token.is_some() {
        "FLUX_AGENT_TOKEN will be sent as a bearer credential"
    } else {
        "no bearer credential"
    };
    writeln!(
        tty,
        "Destination: {}\nModel: {}\nAuthentication: {auth}\nMessage (escaped): {:?}\nType {challenge} to approve this exact request; anything else cancels:",
        pending.endpoint(),
        pending.model(),
        pending.message()
    )?;
    let mut approval = String::new();
    use std::io::BufRead as _;
    if io::BufReader::new(&mut tty)
        .take(64)
        .read_line(&mut approval)
        .is_err()
        || approval.strip_suffix('\n') != Some(&challenge)
    {
        return Ok(());
    }
    let mut running = pending.approve()?;
    let mut stdout = io::stdout().lock();
    while let Some(text) = running.next_text() {
        for c in text.chars() {
            // Never turn streamed OSC/CSI or bidi into terminal actions.
            if (c.is_control() && !matches!(c, '\n' | '\t'))
                || matches!(c, '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            {
                write!(stdout, "{}", c.escape_unicode())?;
            } else {
                write!(stdout, "{c}")?;
            }
        }
        stdout.flush()?;
    }
    running.finish()?;
    writeln!(stdout)?;
    Ok(())
}
