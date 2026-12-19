//! Share links: upload a capture to any S3-compatible bucket (Cloudflare R2, AWS S3, MinIO...)
//! that is served publicly, and remember which files are shared.
//!
//! The bucket is set in Settings > Sharing; the secret key lives in secrets.json (see settings.rs).
//! Requests are signed here (AWS Signature V4), so no outside tool is needed.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use std::fs;

use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::settings::{self, Settings};

use settings::support_dir;

// ---------- credentials ----------

const SECRET: &str = "share_secret_access_key";

pub fn set_secret(secret: &str) -> Result<(), String> { settings::set_secret(SECRET, secret) }

fn secret() -> Option<String> { settings::secret(SECRET) }

pub fn has_secret() -> bool { secret().is_some() }

struct Config { key: String, secret: String, endpoint: String, bucket: String, region: String, public_url: String }

fn config() -> Result<Config, String> {
    let s = settings::load();
    let need = |v: &str, what: &str| if v.trim().is_empty() {
        Err(format!("sharing is not set up: add the {what} in Settings → Sharing → Advanced"))
    } else { Ok(v.trim().to_string()) };
    let endpoint = need(&s.share_endpoint, "endpoint URL")?.trim_end_matches('/').to_string();
    crate::network::validate_url(&endpoint)?;
    let public_url = need(&s.share_public_url, "public URL")?.trim_end_matches('/').to_string();
    crate::network::validate_url(&public_url)?;
    Ok(Config {
        endpoint,
        bucket: need(&s.share_bucket, "bucket")?,
        key: need(&s.share_key_id, "access key ID")?,
        public_url,
        region: if s.share_region.trim().is_empty() { "auto".into() } else { s.share_region.trim().into() },
        secret: secret().ok_or("sharing is not set up: add the secret access key in Settings → Sharing → Advanced")?,
    })
}

/// Older versions kept the bucket in share.env; move it into Settings + secrets.json once.
pub fn import_share_env(s: &mut Settings) -> bool {
    let path = support_dir().join("share.env");
    let Ok(text) = fs::read_to_string(&path) else { return false };
    let vars: BTreeMap<&str, &str> = text.lines().filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim(), v.trim().trim_matches(|c| c == '"' || c == '\''))).collect();
    let get = |k: &str| vars.get(k).map(|v| v.to_string()).unwrap_or_default();
    if let Some(sec) = vars.get("S3_SECRET_KEY") && set_secret(sec).is_err() { return false }
    s.share_endpoint = get("S3_ENDPOINT_URL");
    s.share_bucket = get("S3_BUCKET");
    s.share_key_id = get("S3_ACCESS_KEY");
    s.share_public_url = get("S3_PUBLIC_URL");
    s.share_region = get("S3_REGION");
    let _ = fs::remove_file(path);
    true
}

// ---------- AWS Signature V4 ----------

fn hex(b: &[u8]) -> String { b.iter().map(|x| format!("{x:02x}")).collect() }

fn hmac(key: &[u8], msg: &str) -> Vec<u8> {
    let mut m = Hmac::<Sha256>::new_from_slice(key).expect("hmac takes any key length");
    m.update(msg.as_bytes());
    m.finalize().into_bytes().to_vec()
}

/// RFC 3986 encoding as S3 wants it; '/' kept between key segments.
fn uri_encode(s: &str) -> String {
    s.bytes().map(|b| match b {
        b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => (b as char).to_string(),
        _ => format!("%{b:02X}"),
    }).collect()
}

/// `20130524T000000Z` for a Unix time.
fn amz_date(secs: u64) -> String {
    let (days, rem) = (secs / 86400, secs % 86400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days as i64 + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}{m:02}{d:02}T{:02}{:02}{:02}Z", rem / 3600, rem / 60 % 60, rem % 60)
}

/// The Authorization header for a request with no query string. `headers` must include host
/// and x-amz-date; every header given is signed.
fn authorization(c: &Config, method: &str, path: &str, headers: &[(&str, &str)], payload_hash: &str, date: &str) -> String {
    let mut h: Vec<(String, &str)> = headers.iter().map(|(k, v)| (k.to_lowercase(), v.trim())).collect();
    h.sort();
    let canon_headers: String = h.iter().map(|(k, v)| format!("{k}:{v}\n")).collect();
    let signed = h.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>().join(";");
    let canonical = format!("{method}\n{path}\n\n{canon_headers}\n{signed}\n{payload_hash}");
    let scope = format!("{}/{}/s3/aws4_request", &date[..8], c.region);
    let to_sign = format!("AWS4-HMAC-SHA256\n{date}\n{scope}\n{}", hex(&Sha256::digest(canonical.as_bytes())));
    let mut k = hmac(format!("AWS4{}", c.secret).as_bytes(), &date[..8]);
    for part in [c.region.as_str(), "s3", "aws4_request"] { k = hmac(&k, part) }
    format!("AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={signed}, Signature={}", c.key, hex(&hmac(&k, &to_sign)))
}

/// Short reason from an S3 XML error body.
fn s3_error(status: u16, body: &str) -> String {
    let tag = |t: &str| body.split_once(&format!("<{t}>")).and_then(|(_, r)| r.split_once(&format!("</{t}>"))).map(|(v, _)| v.to_string());
    match tag("Message").or_else(|| tag("Code")) {
        Some(m) => format!("upload refused ({status}): {m}"),
        None => format!("upload refused ({status})"),
    }
}

/// PUT or DELETE one object, path-style (`endpoint/bucket/key`), which every S3 service accepts.
fn request(c: &Config, method: &str, key: &str, body: Option<(fs::File, &str)>) -> Result<(), String> {
    let path = uri_encode(&format!("/{}/{key}", c.bucket));
    let (scheme, rest) = c.endpoint.split_once("://").unwrap_or(("https", &c.endpoint));
    let host = rest.split('/').next().unwrap_or("").to_string();
    let date = amz_date(SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0));
    let mut headers = vec![("host", host.as_str()), ("x-amz-date", date.as_str()), ("x-amz-content-sha256", "UNSIGNED-PAYLOAD")];
    if let Some((_, mime)) = &body {
        headers.push(("content-type", mime));
        headers.push(("cache-control", "public, max-age=31536000, immutable"));
    }
    let auth = authorization(c, method, &path, &headers, "UNSIGNED-PAYLOAD", &date);
    let url = format!("{scheme}://{host}{path}");
    let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
    fn signed<B>(mut r: ureq::RequestBuilder<B>, headers: &[(&str, &str)], auth: &str) -> ureq::RequestBuilder<B> {
        for (k, v) in headers.iter().filter(|(k, _)| *k != "host") { r = r.header(*k, *v) }
        r.header("authorization", auth)
    }
    let resp = match body {
        Some((file, _)) => signed(agent.put(&url), &headers, &auth).send(file),
        None => signed(agent.delete(&url), &headers, &auth).call(),
    }.map_err(|e| format!("could not reach {host}: {e}"))?;
    let status = resp.status().as_u16();
    if (200..300).contains(&status) { return Ok(()) }
    let text = resp.into_body().read_to_string().unwrap_or_default();
    Err(s3_error(status, &text))
}

// ---------- shared files ----------

/// One shared file: its public link and the object key to delete it later.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Shared { pub url: String, pub key: String }

fn records_file() -> PathBuf { support_dir().join("shares.json") }

pub fn records() -> BTreeMap<String, Shared> {
    fs::read_to_string(records_file()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn save_records(r: &BTreeMap<String, Shared>) {
    let saved = serde_json::to_string_pretty(r).map_err(|e| e.to_string())
        .and_then(|json| settings::write_atomic(&records_file(), json.as_bytes(), 0o600));
    if let Err(e) = saved { eprintln!("caprec: could not save share links: {e}") }
}

pub fn link_for(file: &Path) -> Option<String> {
    records().get(&file.display().to_string()).map(|s| s.url.clone())
}

/// Unguessable folder name: 128 random bits.
fn random_id() -> Result<String, String> {
    let mut b = [0u8; 16];
    fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).map_err(|e| e.to_string())?;
    Ok(hex(&b))
}

/// Keep links readable and URL-safe: letters, digits, dot, dash, underscore.
pub fn url_name(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '-' }).collect();
    let s = s.trim_matches('-').to_string();
    if s.is_empty() { "capture".into() } else { s }
}

fn mime(p: &Path) -> &'static str {
    match p.extension().and_then(|e| e.to_str()).map(str::to_lowercase).as_deref() {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("mp4") => "video/mp4",
        Some("mov") => "video/quicktime",
        Some("mkv") => "video/x-matroska",
        Some("webm") => "video/webm",
        Some("txt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn upload(c: &Config, file: &Path) -> Result<(String, String), String> {
    let name = file.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let key = format!("s/{}/{}", random_id()?, url_name(&name));
    let f = fs::File::open(file).map_err(|e| e.to_string())?;
    request(c, "PUT", &key, Some((f, mime(file))))?;
    Ok((format!("{}/{key}", c.public_url), key))
}

/// Upload (or reuse an existing link) and return the public URL.
pub fn share(file: &Path) -> Result<String, String> {
    if let Some(url) = link_for(file) { return Ok(url) }
    let c = config()?;
    let (url, key) = upload(&c, file)?;
    let mut r = records();
    r.insert(file.display().to_string(), Shared { url: url.clone(), key });
    save_records(&r);
    Ok(url)
}

/// Delete the uploaded copy; the link stops working.
pub fn unshare(file: &Path) -> Result<(), String> {
    let mut r = records();
    let Some(s) = r.get(&file.display().to_string()).cloned() else { return Ok(()) };
    let c = config()?;
    request(&c, "DELETE", &s.key, None)?;
    r.remove(&file.display().to_string());
    save_records(&r);
    Ok(())
}

/// Settings > Sharing > Test: upload a tiny file, fetch it from the public URL, delete it.
pub fn self_test() -> Result<String, String> {
    let c = config()?;
    let f = settings::private_tmp_file("share-test", ".txt")?;
    fs::write(&f, b"caprec share test\n").map_err(|e| e.to_string())?;
    let uploaded = upload(&c, &f);
    let _ = fs::remove_file(&f);
    let (url, key) = uploaded?;
    let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
    let got = agent.get(&url).call().map(|r| r.status().as_u16());
    request(&c, "DELETE", &key, None)?;
    match got {
        Ok(200) => Ok(format!("Works: uploaded, opened {} and deleted the test file.", c.public_url)),
        Ok(code) => Err(format!("Upload works, but the public URL answered {code}: check that {} serves bucket {}", c.public_url, c.bucket)),
        Err(e) => Err(format!("Upload works, but the public URL could not be opened: {e}")),
    }
}

/// Keep the record when a shared file is renamed locally (the link itself does not change).
pub fn renamed(from: &Path, to: &Path) {
    let mut r = records();
    if let Some(s) = r.remove(&from.display().to_string()) {
        r.insert(to.display().to_string(), s);
        save_records(&r);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_names_are_safe() {
        assert_eq!(url_name("2026-11-26_23.22.48_rec.mp4"), "2026-11-26_23.22.48_rec.mp4");
        assert_eq!(url_name("My clip (final).mp4"), "My-clip--final-.mp4");
        assert_eq!(url_name("éé"), "capture");
    }

    #[test]
    fn ids_are_random_hex() {
        let (a, b) = (random_id().unwrap(), random_id().unwrap());
        assert_eq!(a.len(), 32);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }

    #[test]
    fn dates() {
        assert_eq!(amz_date(0), "19700101T000000Z");
        assert_eq!(amz_date(1369353600), "20130524T000000Z");
        assert_eq!(amz_date(1709251199), "20240229T235959Z"); // leap day
    }

    /// The worked example from the AWS S3 Signature V4 documentation (GET Object).
    #[test]
    fn signature_matches_aws_example() {
        let c = Config {
            key: "AKIAIOSFODNN7EXAMPLE".into(), secret: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".into(),
            endpoint: String::new(), bucket: String::new(), region: "us-east-1".into(), public_url: String::new(),
        };
        let empty = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        let auth = authorization(&c, "GET", "/test.txt", &[
            ("Host", "examplebucket.s3.amazonaws.com"), ("Range", "bytes=0-9"),
            ("x-amz-content-sha256", empty), ("x-amz-date", "20130524T000000Z"),
        ], empty, "20130524T000000Z");
        assert_eq!(auth, "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request, \
            SignedHeaders=host;range;x-amz-content-sha256;x-amz-date, \
            Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41");
    }

    #[test]
    fn s3_errors_are_readable() {
        assert_eq!(s3_error(403, "<Error><Code>AccessDenied</Code><Message>Access Denied</Message></Error>"),
            "upload refused (403): Access Denied");
        assert_eq!(s3_error(500, ""), "upload refused (500)");
    }

    #[test]
    fn keys_are_encoded() {
        assert_eq!(uri_encode("/b/s/ab/My clip+1.mp4"), "/b/s/ab/My%20clip%2B1.mp4");
    }

    /// Real round trip with the bucket in Settings: `cargo test -- --ignored share_round_trip`
    #[test]
    #[ignore]
    fn share_round_trip() {
        assert!(self_test().is_ok(), "{:?}", self_test());
        let f = std::env::temp_dir().join("caprec selftest.png");
        fs::write(&f, b"\x89PNG\r\n\x1a\nnot-a-real-image").unwrap();
        let url = share(&f).unwrap();
        assert!(url.ends_with("/caprec-selftest.png"), "{url}");
        assert_eq!(share(&f).unwrap(), url, "second share reuses the link");
        let get = |u: &str| ureq::get(u).call().map(|r| r.status().as_u16()).unwrap_or_else(|e| match e {
            ureq::Error::StatusCode(c) => c, e => panic!("{e}") });
        assert_eq!(get(&url), 200);
        unshare(&f).unwrap();
        assert!(link_for(&f).is_none());
        assert_eq!(get(&format!("{url}?gone")), 404, "deleted object still served");
        let _ = fs::remove_file(f);
    }
}
