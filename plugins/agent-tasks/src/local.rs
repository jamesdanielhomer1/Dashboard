//! Models on the person's own computers. They are listed in ~/.config/mainlib/agents.yaml.
//! Their servers must be on an own network: what an agent reads is sent to them.

use std::{
    fs,
    net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs},
    path::Path,
    time::Duration,
};

use serde::{Deserialize, Serialize};

use crate::files::write;

/// How the choice of a local model starts, before its name.
pub const PREFIX: &str = "local:";

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Local {
    /// The model's name as its server knows it, such as qwen3:8b.
    pub name: String,
    /// The program that runs it, for people to read.
    #[serde(default)]
    pub via: String,
    pub url: String,
    /// Whether it can think before it answers.
    #[serde(default)]
    pub think: bool,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    version: u32,
    #[serde(default)]
    models: Option<Vec<Local>>,
}

const START: &str = "\
# Local models for the Agents page. The page adds and removes them here, and you can too.
# version must stay 1. think: true gives the model a switch for thinking.
version: 1
models:
";

pub fn parse(text: &str) -> Result<Vec<Local>, String> {
    let settings: Settings = serde_saphyr::from_str(text).map_err(|e| {
        e.without_snippet()
            .to_string()
            .lines()
            .next()
            .unwrap_or("")
            .to_string()
    })?;
    if settings.version != 1 {
        return Err("version: use 1".into());
    }
    let models = settings.models.unwrap_or_default();
    for (i, model) in models.iter().enumerate() {
        check(model)?;
        if models[..i].iter().any(|m| m.name == model.name) {
            return Err(format!("{} is there twice", model.name));
        }
    }
    Ok(models)
}

/// The models in the file. No file means none.
pub fn read(file: &Path) -> Result<Vec<Local>, String> {
    match fs::read_to_string(file) {
        Ok(text) => parse(&text),
        Err(_) => Ok(Vec::new()),
    }
}

fn check(model: &Local) -> Result<(), String> {
    let plain = |text: &str| !text.trim().is_empty() && !text.chars().any(char::is_control);
    if !plain(&model.name) || model.name.len() > 100 || model.name.starts_with('-') {
        return Err("name: use the name of the model on its server".into());
    }
    parts(&model.url).map(drop)
}

/// The start of the address, its host and its port.
fn parts(url: &str) -> Result<(&str, &str, u16), String> {
    let wrong = || format!("url: {url:?} is not an address such as http://localhost:11434");
    let (start, rest) = url.split_once("://").ok_or_else(wrong)?;
    let usual = match start {
        "http" => 80,
        "https" => 443,
        _ => return Err(wrong()),
    };
    let rest = rest.trim_end_matches('/');
    if rest.contains(['/', '@', '?', '#', ' ', '"']) || rest.is_empty() {
        return Err(wrong());
    }
    let (host, port) = match rest.rsplit_once(':') {
        Some((host, port)) if !port.contains(']') => (host, port.parse().map_err(|_| wrong())?),
        _ => (rest, usual),
    };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    match host.is_empty() {
        true => Err(wrong()),
        false => Ok((start, host, port)),
    }
}

fn is_own_network(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let shared = ip.octets()[0] == 100 && ip.octets()[1] & 0xc0 == 64;
            // 100.64.0.0/10 is what VPNs such as Tailscale use
            ip.is_loopback() || ip.is_private() || shared
        }
        IpAddr::V6(ip) => match ip.to_ipv4_mapped() {
            Some(ip) => is_own_network(ip.into()),
            None => ip.is_loopback() || ip.segments()[0] & 0xfe00 == 0xfc00,
        },
    }
}

/// How long a server on the own network may take to pick up.
const ANSWERS: Duration = Duration::from_secs(3);

fn answers(at: &SocketAddr) -> bool {
    TcpStream::connect_timeout(at, ANSWERS).is_ok()
}

/// Whether something is there at all. Claude's program would try for minutes.
pub fn is_there(model: &Local) -> Result<(), String> {
    address(model)?;
    let (_, host, port) = parts(&model.url)?;
    let mut found = (host, port).to_socket_addrs().into_iter().flatten();
    match found.any(|at| answers(&at)) {
        true => Ok(()),
        false => Err(format!("Nothing answers at {host}, port {port}")),
    }
}

/// The address to use now. The name is looked up here and replaced by what was found, so that
/// it cannot lead somewhere else a moment later.
pub fn address(model: &Local) -> Result<String, String> {
    let (start, host, port) = parts(&model.url)?;
    let found = (host, port).to_socket_addrs();
    let found: Vec<_> = found
        .map_err(|e| format!("{host} was not found: {e}"))?
        .collect();
    if found.is_empty() {
        return Err(format!("{host} was not found"));
    }
    if let Some(bad) = found.iter().find(|a| !is_own_network(a.ip())) {
        return Err(format!(
            "{host} is {}, which is not on your own network",
            bad.ip()
        ));
    }
    // localhost can be two addresses, and most programs listen on only one of them
    let at = match &found[..] {
        [one] => one,
        several => several.iter().find(|a| answers(a)).unwrap_or(&found[0]),
    };
    match start {
        // With encryption the certificate is for the name, and it proves who answers
        "https" => Ok(format!("https://{host}:{port}")),
        _ => Ok(format!("http://{at}")),
    }
}

/// Adds a model at the end of the file. Everything a person wrote there stays.
pub fn add(file: &Path, model: &Local) -> Result<(), String> {
    check(model)?;
    let mut want = read(file)?;
    if want.iter().any(|m| m.name == model.name) {
        return Err(format!("{} is there already", model.name));
    }
    want.push(model.clone());
    let mut text = fs::read_to_string(file).unwrap_or_else(|_| START.into());
    if !text.ends_with('\n') {
        text.push('\n');
    }
    // Text in JSON's quotes is YAML too
    let quoted = |text: &str| serde_json::Value::from(text).to_string();
    text.push_str(&format!(
        "  - name: {}\n    via: {}\n    url: {}\n    think: {}\n",
        quoted(&model.name),
        quoted(&model.via),
        quoted(&model.url),
        model.think
    ));
    keep(file, &text, &want)
}

pub fn remove(file: &Path, name: &str) -> Result<(), String> {
    let mut want = read(file)?;
    let at = want.iter().position(|m| m.name == name);
    let at = at.ok_or_else(|| format!("there is no model {name}"))?;
    want.remove(at);
    let text = fs::read_to_string(file).map_err(|e| e.to_string())?;
    let mut item = None;
    let mut kept = String::new();
    for line in text.lines() {
        let inside = line.starts_with([' ', '-']) && !line.trim_start().starts_with('#');
        if inside && line.trim_start().starts_with("- ") {
            item = Some(item.map_or(0, |n| n + 1));
        }
        if !(inside && item == Some(at)) {
            kept.push_str(line);
            kept.push('\n');
        }
    }
    keep(file, &kept, &want)
}

/// Saves the text only if it says exactly what was wanted.
fn keep(file: &Path, text: &str, want: &[Local]) -> Result<(), String> {
    if parse(text).is_ok_and(|got| got == want) {
        return write(file, text).map_err(|e| format!("{}: {e}", file.display()));
    }
    Err(format!(
        "{} is written in a way that this cannot change. Change it by hand",
        file.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::files;

    fn model(name: &str, url: &str) -> Local {
        Local {
            name: name.into(),
            via: "Ollama".into(),
            url: url.into(),
            think: true,
        }
    }

    #[test]
    fn models_are_added_and_removed_and_comments_stay() {
        let file = files().settings;
        assert!(read(&file).unwrap().is_empty());
        let (a, b) = (
            model("qwen3:8b", "http://localhost:11434"),
            model("b \"x\"", "http://10.0.0.2:80"),
        );
        add(&file, &a).unwrap();
        assert!(add(&file, &a).unwrap_err().contains("already"));
        let text = fs::read_to_string(&file).unwrap() + "# The big one\n";
        fs::write(&file, text).unwrap();
        add(&file, &b).unwrap();
        assert_eq!(read(&file).unwrap(), [a, b.clone()]);
        remove(&file, "qwen3:8b").unwrap();
        assert_eq!(read(&file).unwrap(), [b]);
        assert!(fs::read_to_string(&file).unwrap().contains("# The big one"));
        assert!(remove(&file, "qwen3:8b").is_err());
        remove(&file, "b \"x\"").unwrap();
        assert!(read(&file).unwrap().is_empty());
        add(&file, &model("c", "http://[::1]:8080")).unwrap();
        assert_eq!(read(&file).unwrap().len(), 1);
    }

    #[test]
    fn what_a_person_wrote_between_models_stays() {
        let file = files().settings;
        let text = "version: 1\nmodels:\n  - name: a\n    url: http://localhost:1\n  # Mine";
        write(&file, text).unwrap();
        add(&file, &model("b", "http://localhost:2")).unwrap();
        remove(&file, "a").unwrap();
        let text = fs::read_to_string(&file).unwrap();
        assert!(
            text.starts_with("version: 1\nmodels:\n  # Mine\n  - name: \"b\"\n"),
            "{text}"
        );
    }

    #[test]
    fn a_name_has_a_length_that_fits() {
        let long = |length: usize| check(&model(&"n".repeat(length), "http://localhost:1"));
        assert_eq!(long(100), Ok(()));
        assert!(long(101).is_err());
        assert!(check(&model("-x", "http://localhost:1")).is_err());
    }

    #[test]
    fn a_file_in_another_style_is_not_damaged() {
        let file = files().settings;
        let text = "version: 1\nmodels: [{name: a, url: 'http://localhost:1'}]\n";
        write(&file, text).unwrap();
        assert!(
            add(&file, &model("b", "http://localhost:2"))
                .unwrap_err()
                .contains("by hand")
        );
        assert!(remove(&file, "a").is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), text);
        for bad in ["version: 2", "version: 1\nmodel: []", "models: ["] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        assert!(parse("version: 1\nmodels:\n").is_ok_and(|m| m.is_empty()));
    }

    #[test]
    fn the_address_that_answers_is_used() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let here = model("m", &format!("http://localhost:{port}"));
        assert_eq!(address(&here).unwrap(), format!("http://127.0.0.1:{port}"));
        assert_eq!(is_there(&here), Ok(()));
        crate::testing::close(server);
        assert!(is_there(&here).unwrap_err().contains("Nothing answers"));
    }

    #[test]
    fn only_addresses_on_an_own_network_are_used() {
        let at = |url: &str| address(&model("m", url));
        assert_eq!(
            at("http://127.0.0.1:11434/").unwrap(),
            "http://127.0.0.1:11434"
        );
        assert_eq!(at("http://[::1]:80").unwrap(), "http://[::1]:80");
        assert_eq!(at("http://[::1]").unwrap(), "http://[::1]:80");
        assert_eq!(
            at("https://192.168.1.5").unwrap(),
            "https://192.168.1.5:443"
        );
        for own in [
            "10.1.2.3",
            "172.16.0.1",
            "100.64.0.1",
            "[fd00::1]",
            "[::ffff:10.0.0.1]",
        ] {
            assert!(at(&format!("http://{own}:1")).is_ok(), "{own}");
        }
        for other in [
            "8.8.8.8",
            "169.254.169.254",
            "0.0.0.0",
            "100.128.0.1",
            "[fe80::1]",
            "[2001:db8::1]",
        ] {
            assert!(at(&format!("http://{other}:1")).is_err(), "{other}");
        }
        for wrong in [
            "",
            "localhost",
            "ftp://x",
            "http://",
            "http://a:b",
            "http://a/b",
            "http://u@a",
            "http://:80",
        ] {
            assert!(parts(wrong).is_err(), "{wrong}");
        }
        assert!(check(&model("--help", "http://localhost")).is_err());
        assert!(check(&model(" ", "http://localhost")).is_err());
    }
}
