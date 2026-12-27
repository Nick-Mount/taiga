//! What comes from the web.

use crate::releases::Listed;
use std::io::{Read, Write};
use std::sync::LazyLock;
use std::time::Duration;
use ureq::Agent;

/// Where GitHub lists the releases. Another place can be set to try the launcher out.
const RELEASES: &str = "https://api.github.com/repos/thetazero/taiga/releases";
const OTHER_RELEASES: &str = "TAIGA_RELEASES";
/// How many GitHub lists at once.
const PAGE: usize = 100;

static AGENT: LazyLock<Agent> = LazyLock::new(|| {
    Agent::config_builder()
        .https_only(std::env::var_os(OTHER_RELEASES).is_none() && !cfg!(test))
        .user_agent("taiga-launcher")
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_recv_response(Some(Duration::from_secs(20)))
        // Not for all of it, as some have a slow connection.
        .timeout_per_read(Some(Duration::from_secs(30)))
        .build()
        .into()
});

/// Everything at this address, but not more than so many bytes.
pub fn get(at: &str, most: u64, to: &mut impl Write) -> Result<(), String> {
    let mut answer = AGENT.get(at).call().map_err(couldnt_get)?;
    let mut from = answer.body_mut().as_reader().take(most + 1);
    let size = std::io::copy(&mut from, to).map_err(|error| format!("The download stopped: {error}"))?;
    if size > most { Err("The download is bigger than it should be".into()) } else { Ok(()) }
}

fn couldnt_get(error: ureq::Error) -> String {
    match error {
        // GitHub only answers so many questions an hour from one place.
        ureq::Error::StatusCode(403 | 429) => "GitHub is busy. Try again in a while".into(),
        ureq::Error::StatusCode(code) => format!("GitHub said {code}"),
        _ => "Can't reach GitHub".into(),
    }
}

/// All releases of the game and the launcher.
pub fn releases() -> Result<Vec<Listed>, String> {
    let from = std::env::var(OTHER_RELEASES).unwrap_or_else(|_| RELEASES.into());
    let mut all = Vec::new();
    for page in 1.. {
        let mut answer = AGENT.get(format!("{from}?per_page={PAGE}&page={page}")).call().map_err(couldnt_get)?;
        let bytes = answer.body_mut().read_to_vec().map_err(couldnt_get)?;
        let listed: Vec<Listed> = serde_json::from_slice(&bytes).map_err(|_| "GitHub's answer makes no sense")?;
        let is_last = listed.len() < PAGE;
        all.extend(listed);
        if is_last {
            break;
        }
    }
    Ok(all)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    /// A server that gives everyone this, and where it is.
    pub fn serve(bytes: Vec<u8>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let asked = BufReader::new(&stream).lines().map_while(Result::ok).take_while(|line| !line.is_empty());
                asked.for_each(drop);
                let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", bytes.len());
                let _ = (&stream).write_all(head.as_bytes()).and_then(|()| (&stream).write_all(&bytes));
            }
        });
        format!("http://{address}/")
    }

    #[test]
    fn nothing_bigger_than_expected_is_taken() {
        let at = serve(vec![7; 1000]);
        let mut bytes = Vec::new();
        get(&at, 1000, &mut bytes).unwrap();
        assert_eq!(bytes.len(), 1000);
        assert!(get(&at, 999, &mut Vec::new()).is_err());
    }
}
