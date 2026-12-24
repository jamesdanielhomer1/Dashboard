//! Whether there is a newer image for a container. It asks the place where the image came from,
//! such as Docker Hub, which version its name means today, and compares that with the one here.
//! Nothing is downloaded. `check_images: false` in the settings switches it off.

use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use super::Seen;
use crate::{
    command, defaults,
    sources::{Reading, Source},
};

/// Where an image comes from: `films:1` is `library/films` on Docker Hub.
#[derive(Clone, Debug, PartialEq)]
struct Origin {
    registry: String,
    name: String,
    tag: String,
}

impl Origin {
    /// Nothing for an image that is fixed to one version, or has no name.
    fn of(image: &str) -> Option<Self> {
        if image.contains('@') || image.starts_with("sha256:") {
            return None;
        }
        // A colon before the last slash is for a port.
        let at = image.rfind(':').filter(|at| !image[*at..].contains('/'));
        let (path, tag) = at.map_or((image, "latest"), |at| (&image[..at], &image[at + 1..]));
        let (registry, name) = match path.split_once('/') {
            Some((first, rest)) if first.contains(['.', ':']) || first == "localhost" => {
                (first, rest.to_string())
            }
            Some(_) => ("docker.io", path.to_string()),
            None => ("docker.io", format!("library/{path}")),
        };
        let registry = match registry {
            "docker.io" | "index.docker.io" => "registry-1.docker.io",
            other => other,
        };
        // These go into a web address, so nothing else may.
        let good = |text: &str, more: &str| {
            let fine = |c: char| c.is_ascii_alphanumeric() || more.contains(c);
            !text.is_empty() && !text.ends_with('/') && text.len() <= 255 && text.chars().all(fine)
        };
        let fine = good(registry, ".-:") && good(&name, "._-/") && good(tag, "._-");
        fine.then(|| Self {
            registry: registry.into(),
            name,
            tag: tag.into(),
        })
    }
}

/// Runs `curl` with these words and gives what it says. Passed in for tests.
type Fetch = dyn Fn(&[&str]) -> Result<String, String> + Send;

fn curl(args: &[&str]) -> Result<String, String> {
    let limit = defaults::REGISTRY_TIME.as_secs().to_string();
    // First of all: no settings from a file.
    let mut words = vec!["-q", "--silent", "--show-error", "--proto", "=https"];
    words.extend(["--max-time", &limit, "--max-filesize", "100000"]);
    words.extend(args);
    match command::run(
        "curl",
        &words,
        defaults::REGISTRY_TIME + Duration::from_secs(2),
    )? {
        Some(output) => output.good("curl"),
        None => Err("install curl to see whether there are newer images".into()),
    }
}

/// The last part of an answer with this name, such as the `docker-content-digest` header.
fn header<'a>(answer: &'a str, name: &str) -> Option<&'a str> {
    let mut lines = answer.lines().filter_map(|line| line.split_once(':'));
    let (_, value) = lines.rfind(|(one, _)| one.trim().eq_ignore_ascii_case(name))?;
    Some(value.trim())
}

/// `realm` in `Bearer realm="https://…",service="…",scope="…"`
fn part<'a>(challenge: &'a str, name: &str) -> Option<&'a str> {
    let (_, rest) = challenge.split_once(&format!("{name}=\""))?;
    Some(rest.split_once('"')?.0)
}

/// What the name of the image means today.
fn newest(origin: &Origin, fetch: &Fetch) -> Result<String, String> {
    const KINDS: &str = "Accept: application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.list.v2+json, application/vnd.oci.image.manifest.v1+json, application/vnd.docker.distribution.manifest.v2+json";
    let Origin {
        registry,
        name,
        tag,
    } = origin;
    let address = format!("https://{registry}/v2/{name}/manifests/{tag}");
    let first = fetch(&["--head", "--header", KINDS, &address])?;
    let found = |answer: &str| header(answer, "docker-content-digest").map(str::to_string);
    if let Some(digest) = found(&first) {
        return Ok(digest);
    }
    // Public images too want a pass, which anyone gets.
    let refused = "it is not public";
    let challenge = header(&first, "www-authenticate").ok_or("it does not say what is newest")?;
    let realm = part(challenge, "realm").ok_or(refused)?;
    let service = format!("service={}", part(challenge, "service").unwrap_or_default());
    let scope = format!("scope=repository:{name}:pull");
    let pass = [
        "--get",
        "--data-urlencode",
        &service,
        "--data-urlencode",
        &scope,
        "--url",
        realm,
    ];
    let pass: Value = serde_json::from_str(&fetch(&pass)?).map_err(|_| refused)?;
    let pass = pass["token"].as_str().or(pass["access_token"].as_str());
    let pass = format!("Authorization: Bearer {}", pass.ok_or(refused)?);
    let answer = fetch(&["--head", "--header", KINDS, "--header", &pass, &address])?;
    found(&answer).ok_or(refused.into())
}

/// The name of an image, and the versions of it that are here.
type Image = (String, Vec<String>);

pub struct Images {
    seen: Arc<Seen>,
    wanted: Box<dyn Fn() -> bool + Send>,
    fetch: Box<Fetch>,
    /// What each name meant when it was last asked for. A container with another image asks anew.
    asked: HashMap<Image, (Instant, Result<String, String>)>,
}

impl Images {
    pub fn new(seen: Arc<Seen>, wanted: Box<dyn Fn() -> bool + Send>) -> Self {
        Self {
            seen,
            wanted,
            fetch: Box::new(curl),
            asked: HashMap::new(),
        }
    }
}

impl Source for Images {
    fn name(&self) -> &'static str {
        "images"
    }

    fn metrics(&self) -> &'static [&'static str] {
        &[]
    }

    fn every(&self) -> Duration {
        defaults::IMAGES_EVERY
    }

    fn read(&mut self) -> Result<Reading, String> {
        if !(self.wanted)() {
            return Ok(Reading::Absent);
        }
        let Some(containers) = self.seen.containers.lock().unwrap().clone() else {
            return Ok(Reading::Starting);
        };
        // An image can be known under several versions.
        let versions = |one: &Value| -> Option<Vec<String>> {
            let all = one["digests"].as_array()?.iter();
            all.map(|one| one.as_str().map(str::to_string)).collect()
        };
        let mut images: Vec<Image> = containers
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|one| Some((one["image"].as_str()?.into(), versions(one)?)))
            .collect();
        images.sort_unstable();
        images.dedup();
        self.asked.retain(|asked, (at, answer)| {
            // What failed is tried again sooner, but not at every look.
            let kept = match answer {
                Ok(_) => defaults::IMAGE_ASKED_EVERY,
                Err(_) => defaults::IMAGE_ASKED_AGAIN,
            };
            at.elapsed() < kept && images.contains(asked)
        });
        let mut list = Vec::new();
        for asked in images {
            let (image, digests) = &asked;
            let Some(origin) = Origin::of(image) else {
                continue;
            };
            let (_, answer) = self
                .asked
                .entry(asked.clone())
                .or_insert_with(|| (Instant::now(), newest(&origin, &*self.fetch)));
            list.push(match answer {
                Ok(newest) => {
                    json!({ "image": image, "digests": digests, "newer": !digests.contains(newest) })
                }
                Err(why) => json!({ "image": image, "digests": digests, "newer": null, "why": why }),
            });
        }
        Ok(Reading::Ready {
            values: Vec::new(),
            details: json!(list),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    #[test]
    fn names_of_images_say_where_they_are_from() {
        for (image, expected) in [
            ("films", "registry-1.docker.io library/films latest"),
            ("films:1.2", "registry-1.docker.io library/films 1.2"),
            ("me/films", "registry-1.docker.io me/films latest"),
            ("docker.io/me/films:1", "registry-1.docker.io me/films 1"),
            ("ghcr.io/me/a/films:1", "ghcr.io me/a/films 1"),
            ("here:5000/films", "here:5000 films latest"),
            ("localhost/films:1", "localhost films 1"),
        ] {
            let Origin {
                registry,
                name,
                tag,
            } = Origin::of(image).unwrap();
            assert_eq!(format!("{registry} {name} {tag}"), expected);
        }
        for image in [
            "films@sha256:abc",
            "sha256:abc",
            "",
            "films:",
            "a b",
            "x/y?z:1",
        ] {
            assert_eq!(Origin::of(image), None, "{image}");
        }
    }

    fn registry(args: &[&str]) -> Result<String, String> {
        let words = args.join(" ");
        Ok(if words.contains("private") {
            "HTTP/2 403\r\n\r\n".into()
        } else if words.contains("--url https://pass.example/token") {
            assert!(
                words.contains("service=here") && words.contains("scope=repository:me/films:pull")
            );
            r#"{"token":"abc"}"#.into()
        } else if words.contains("Bearer abc") || words.contains("open.example") {
            "HTTP/2 200\r\nDocker-Content-Digest: sha256:new\r\n\r\n".into()
        } else {
            "HTTP/2 401\r\nwww-authenticate: Bearer realm=\"https://pass.example/token\",service=\"here\"\r\n\r\n".into()
        })
    }

    #[test]
    fn a_newer_image_is_noticed_once_in_a_while() {
        let seen = Arc::new(Seen::default());
        let on = Arc::new(Mutex::new(true));
        let wanted = on.clone();
        let mut images = Images::new(seen.clone(), Box::new(move || *wanted.lock().unwrap()));
        images.fetch = Box::new(registry);
        assert_eq!(images.read(), Ok(Reading::Starting));
        *seen.containers.lock().unwrap() = Some(json!([
            { "name": "a", "image": "me/films:1", "digests": ["sha256:old"] },
            { "name": "b", "image": "me/films:1", "digests": ["sha256:old"] },
            { "name": "c", "image": "open.example/x", "digests": ["sha256:old", "sha256:new"] },
            { "name": "d", "image": "private/x", "digests": ["sha256:old"] },
            { "name": "e", "image": "made-here" },
            { "name": "f", "image": "films@sha256:old", "digests": ["sha256:old"] },
        ]));
        let expected = json!([
            { "image": "me/films:1", "digests": ["sha256:old"], "newer": true },
            { "image": "open.example/x", "digests": ["sha256:old", "sha256:new"], "newer": false },
            { "image": "private/x", "digests": ["sha256:old"], "newer": null,
              "why": "it does not say what is newest" },
        ]);
        let list = |reading| match reading {
            Ok(Reading::Ready { details, .. }) => details,
            other => panic!("{other:?}"),
        };
        assert_eq!(list(images.read()), expected);
        images.fetch = Box::new(|_| panic!("asked again"));
        assert_eq!(list(images.read()), expected);
        // The container was made again from an image that is newer than the last answer.
        let one = json!([{ "name": "a", "image": "me/films:1", "digests": ["sha256:newest"] }]);
        *seen.containers.lock().unwrap() = Some(one);
        images.fetch = Box::new(|_| Ok("docker-content-digest: sha256:newest".into()));
        assert_eq!(list(images.read())[0]["newer"], false);
        *on.lock().unwrap() = false;
        assert_eq!(images.read(), Ok(Reading::Absent));
    }

    #[test]
    fn a_registry_that_says_no_is_no_news() {
        let origin = Origin::of("me/films").unwrap();
        let no_pass = |args: &[&str]| {
            if args.contains(&"--get") {
                Ok("{}".into())
            } else {
                registry(args)
            }
        };
        assert_eq!(newest(&origin, &no_pass).unwrap_err(), "it is not public");
        let gone = |_: &[&str]| Err("could not resolve host".to_string());
        assert_eq!(
            newest(&origin, &gone).unwrap_err(),
            "could not resolve host"
        );
    }
}
