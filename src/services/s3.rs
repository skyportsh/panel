//! S3-compatible storage for backups (AWS, MinIO, Backblaze B2, Cloudflare R2, Wasabi, ...).
//!
//! The panel never handles archive bytes: it signs URLs with AWS Signature Version 4 and hands
//! them to skyportd, which uploads the parts of a multipart upload, completes it, and downloads
//! the archive again to restore it. Browsers download through a short-lived presigned URL.

use std::fmt::Write as _;

use hmac::{Hmac, Mac};
use laravel::http::client::reqwest;
use sha2::{Digest, Sha256};

/// `x-amz-content-sha256` of a request whose body isn't signed.
const UNSIGNED_PAYLOAD: &str = "UNSIGNED-PAYLOAD";
/// Parts are at least this big (S3's minimum is 5 MiB, except for the last part).
pub const MIN_PART_SIZE: u64 = 100 * 1024 * 1024;
/// S3 allows at most this many parts in one upload.
pub const MAX_PARTS: u64 = 10_000;

/// Where backups are stored and how to sign for it.
#[derive(Clone, PartialEq, Eq)]
pub struct S3Config {
    /// `https://s3.eu-central-1.amazonaws.com`, `https://<account>.r2.cloudflarestorage.com`, ...
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    pub access_key: String,
    pub secret_key: String,
    /// `https://endpoint/bucket/key` instead of `https://bucket.endpoint/key` (MinIO and most
    /// self-hosted stores need this).
    pub path_style: bool,
}

impl std::fmt::Debug for S3Config {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("S3Config")
            .field("endpoint", &self.endpoint)
            .field("region", &self.region)
            .field("bucket", &self.bucket)
            .field("access_key", &self.access_key)
            .field("secret_key", &"[redacted]")
            .field("path_style", &self.path_style)
            .finish()
    }
}

/// The time a request is signed at, as SigV4 writes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SigningTime {
    /// `20130524T000000Z`
    pub amz_date: String,
}

impl SigningTime {
    pub fn now() -> Self {
        Self::from_unix(laravel::now().timestamp().as_second())
    }

    pub fn from_unix(seconds: i64) -> Self {
        let days = seconds.div_euclid(86_400);
        let rest = seconds.rem_euclid(86_400);
        let (year, month, day) = civil_from_days(days);
        Self {
            amz_date: format!(
                "{year:04}{month:02}{day:02}T{:02}{:02}{:02}Z",
                rest / 3600,
                rest % 3600 / 60,
                rest % 60
            ),
        }
    }

    fn date(&self) -> &str {
        &self.amz_date[..8]
    }
}

/// Days since 1970-01-01 to a proleptic Gregorian date (Howard Hinnant's algorithm).
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// Percent-encodes everything but SigV4's unreserved characters; `/` too unless `keep_slash`.
fn uri_encode(value: &str, keep_slash: bool) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') || (keep_slash && byte == b'/') {
            encoded.push(byte as char);
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

fn hmac(key: &[u8], data: &str) -> Vec<u8> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC takes any key length");
    mac.update(data.as_bytes());
    mac.finalize().into_bytes().to_vec()
}

fn sha256_hex(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

/// A request ready to sign: method, host, path and query, with the headers it will carry.
struct Canonical<'a> {
    method: &'a str,
    host: String,
    /// Already percent-encoded.
    path: String,
    query: Vec<(String, String)>,
    headers: Vec<(String, String)>,
    payload_hash: &'a str,
}

impl Canonical<'_> {
    fn signed_headers(&self) -> String {
        self.sorted_headers()
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>()
            .join(";")
    }

    fn sorted_headers(&self) -> Vec<(String, String)> {
        let mut headers: Vec<(String, String)> = self
            .headers
            .iter()
            .map(|(name, value)| (name.to_ascii_lowercase(), value.trim().to_owned()))
            .chain(std::iter::once(("host".to_owned(), self.host.clone())))
            .collect();
        headers.sort();
        headers
    }

    fn query_string(&self) -> String {
        let mut query: Vec<(String, String)> = self
            .query
            .iter()
            .map(|(key, value)| (uri_encode(key, false), uri_encode(value, false)))
            .collect();
        query.sort();
        query
            .iter()
            .map(|(key, value)| format!("{key}={value}"))
            .collect::<Vec<_>>()
            .join("&")
    }

    fn request(&self) -> String {
        let headers: String = self
            .sorted_headers()
            .iter()
            .map(|(name, value)| format!("{name}:{value}\n"))
            .collect();
        format!(
            "{}\n{}\n{}\n{}\n{}\n{}",
            self.method,
            self.path,
            self.query_string(),
            headers,
            self.signed_headers(),
            self.payload_hash
        )
    }
}

impl S3Config {
    fn endpoint_url(&self) -> Result<url::Url, String> {
        let endpoint =
            url::Url::parse(self.endpoint.trim()).map_err(|_| "The S3 endpoint is not a valid URL.".to_owned())?;
        if !matches!(endpoint.scheme(), "http" | "https") || endpoint.host_str().is_none() {
            return Err("The S3 endpoint must be an http:// or https:// URL.".to_owned());
        }
        Ok(endpoint)
    }

    /// The host and encoded path of `key` (an empty key addresses the bucket).
    fn location(&self, key: &str) -> Result<(String, String, String), String> {
        let endpoint = self.endpoint_url()?;
        let mut host = endpoint.host_str().unwrap_or_default().to_owned();
        if let Some(port) = endpoint.port() {
            host = format!("{host}:{port}");
        }
        let base = endpoint.path().trim_end_matches('/');
        let key = uri_encode(key, true);
        let (host, path) = if self.path_style {
            (host, format!("{base}/{}/{key}", uri_encode(&self.bucket, false)))
        } else {
            (format!("{}.{host}", self.bucket), format!("{base}/{key}"))
        };
        Ok((endpoint.scheme().to_owned(), host, path))
    }

    fn signing_key(&self, time: &SigningTime) -> Vec<u8> {
        let date = hmac(format!("AWS4{}", self.secret_key).as_bytes(), time.date());
        let region = hmac(&date, &self.region);
        let service = hmac(&region, "s3");
        hmac(&service, "aws4_request")
    }

    fn scope(&self, time: &SigningTime) -> String {
        format!("{}/{}/s3/aws4_request", time.date(), self.region)
    }

    fn signature(&self, canonical: &Canonical<'_>, time: &SigningTime) -> String {
        let string_to_sign = format!(
            "AWS4-HMAC-SHA256\n{}\n{}\n{}",
            time.amz_date,
            self.scope(time),
            sha256_hex(canonical.request().as_bytes())
        );
        hex::encode(hmac(&self.signing_key(time), &string_to_sign))
    }

    /// A URL anyone holding it may use for `method` on `key` until it expires.
    pub fn presign(
        &self,
        method: &str,
        key: &str,
        query: &[(&str, &str)],
        expires_seconds: u64,
        time: &SigningTime,
    ) -> Result<String, String> {
        let (scheme, host, path) = self.location(key)?;
        let mut canonical = Canonical {
            method,
            host: host.clone(),
            path,
            query: query
                .iter()
                .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
                .collect(),
            headers: Vec::new(),
            payload_hash: UNSIGNED_PAYLOAD,
        };
        canonical.query.extend([
            ("X-Amz-Algorithm".to_owned(), "AWS4-HMAC-SHA256".to_owned()),
            (
                "X-Amz-Credential".to_owned(),
                format!("{}/{}", self.access_key, self.scope(time)),
            ),
            ("X-Amz-Date".to_owned(), time.amz_date.clone()),
            ("X-Amz-Expires".to_owned(), expires_seconds.min(604_800).to_string()),
            ("X-Amz-SignedHeaders".to_owned(), "host".to_owned()),
        ]);
        let signature = self.signature(&canonical, time);

        Ok(format!(
            "{scheme}://{host}{}?{}&X-Amz-Signature={signature}",
            canonical.path,
            canonical.query_string()
        ))
    }

    /// Signs and sends a request from the panel itself.
    async fn send(
        &self,
        method: reqwest::Method,
        key: &str,
        query: &[(&str, &str)],
        body: Vec<u8>,
    ) -> Result<(reqwest::StatusCode, String), String> {
        let time = SigningTime::now();
        let (scheme, host, path) = self.location(key)?;
        let payload_hash = sha256_hex(&body);
        let canonical = Canonical {
            method: method.as_str(),
            host,
            path,
            query: query
                .iter()
                .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
                .collect(),
            headers: vec![
                ("x-amz-content-sha256".to_owned(), payload_hash.clone()),
                ("x-amz-date".to_owned(), time.amz_date.clone()),
            ],
            payload_hash: &payload_hash,
        };
        let authorization = format!(
            "AWS4-HMAC-SHA256 Credential={}/{}, SignedHeaders={}, Signature={}",
            self.access_key,
            self.scope(&time),
            canonical.signed_headers(),
            self.signature(&canonical, &time)
        );
        let query = canonical.query_string();
        let url = if query.is_empty() {
            format!("{scheme}://{}{}", canonical.host, canonical.path)
        } else {
            format!("{scheme}://{}{}?{query}", canonical.host, canonical.path)
        };

        let response = client()
            .request(method, url)
            .header("authorization", authorization)
            .header("x-amz-content-sha256", payload_hash.as_str())
            .header("x-amz-date", time.amz_date.as_str())
            .body(body)
            .send()
            .await
            .map_err(|error| format!("The storage could not be reached: {}", error.without_url()))?;
        let status = response.status();
        let text = response.text().await.unwrap_or_default();

        Ok((status, text))
    }

    /// Starts a multipart upload of `key` and returns its upload ID.
    pub async fn create_multipart_upload(&self, key: &str) -> Result<String, String> {
        let (status, body) = self
            .send(reqwest::Method::POST, key, &[("uploads", "")], Vec::new())
            .await?;
        if !status.is_success() {
            return Err(storage_error("start the upload", status, &body));
        }
        xml_text(&body, "UploadId").ok_or_else(|| "The storage did not return an upload ID.".to_owned())
    }

    pub async fn abort_multipart_upload(&self, key: &str, upload_id: &str) -> Result<(), String> {
        let (status, body) = self
            .send(reqwest::Method::DELETE, key, &[("uploadId", upload_id)], Vec::new())
            .await?;
        if status.is_success() || status == reqwest::StatusCode::NOT_FOUND {
            Ok(())
        } else {
            Err(storage_error("abort the upload", status, &body))
        }
    }

    pub async fn delete_object(&self, key: &str) -> Result<(), String> {
        let (status, body) = self.send(reqwest::Method::DELETE, key, &[], Vec::new()).await?;
        if status.is_success() || status == reqwest::StatusCode::NOT_FOUND {
            Ok(())
        } else {
            Err(storage_error("delete the archive", status, &body))
        }
    }

    /// Checks that the bucket exists and the keys may list it.
    pub async fn check(&self) -> Result<(), String> {
        let (status, body) = self
            .send(
                reqwest::Method::GET,
                "",
                &[("list-type", "2"), ("max-keys", "1")],
                Vec::new(),
            )
            .await?;
        if status.is_success() {
            Ok(())
        } else {
            Err(storage_error("list the bucket", status, &body))
        }
    }
}

fn client() -> &'static reqwest::Client {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(10))
            .timeout(std::time::Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("the S3 client builds")
    })
}

/// The text of the first `<tag>` in an XML document.
fn xml_text(document: &str, tag: &str) -> Option<String> {
    let start = document.find(&format!("<{tag}>"))? + tag.len() + 2;
    let end = start + document[start..].find(&format!("</{tag}>"))?;
    let value = document[start..end]
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    Some(value)
}

fn storage_error(action: &str, status: reqwest::StatusCode, body: &str) -> String {
    match (xml_text(body, "Code"), xml_text(body, "Message")) {
        (Some(code), Some(message)) => format!("The storage refused to {action}: {code}: {message}"),
        (Some(code), None) => format!("The storage refused to {action}: {code}"),
        _ => format!("The storage refused to {action} ({status})."),
    }
}

/// The size of each part when uploading `size` bytes: [`MIN_PART_SIZE`], or bigger when the
/// archive would otherwise need more than [`MAX_PARTS`] parts.
pub fn part_size_for(size: u64) -> u64 {
    MIN_PART_SIZE.max(size.div_ceil(MAX_PARTS))
}

/// How many parts `size` bytes take at `part_size` (an empty archive is one empty part).
pub fn part_count(size: u64, part_size: u64) -> u64 {
    size.div_ceil(part_size.max(1)).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The credentials of AWS's SigV4 examples.
    fn example() -> S3Config {
        S3Config {
            endpoint: "https://s3.amazonaws.com".to_owned(),
            region: "us-east-1".to_owned(),
            bucket: "examplebucket".to_owned(),
            access_key: "AKIAIOSFODNN7EXAMPLE".to_owned(),
            secret_key: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".to_owned(),
            path_style: false,
        }
    }

    fn example_time() -> SigningTime {
        SigningTime {
            amz_date: "20130524T000000Z".to_owned(),
        }
    }

    /// "Authenticating Requests: Using Query Parameters" in the S3 API reference.
    #[test]
    fn presigned_urls_match_the_aws_example() {
        let url = example()
            .presign("GET", "test.txt", &[], 86_400, &example_time())
            .unwrap();
        assert_eq!(
            url,
            "https://examplebucket.s3.amazonaws.com/test.txt?X-Amz-Algorithm=AWS4-HMAC-SHA256\
             &X-Amz-Credential=AKIAIOSFODNN7EXAMPLE%2F20130524%2Fus-east-1%2Fs3%2Faws4_request\
             &X-Amz-Date=20130524T000000Z&X-Amz-Expires=86400&X-Amz-SignedHeaders=host\
             &X-Amz-Signature=aeeed9bbccd4d02ee5c0109b86d86835f995330da4c265957d157751f604d404"
        );
    }

    /// "Authenticating Requests: Using the Authorization Header", the GET Object example.
    #[test]
    fn header_signatures_match_the_aws_example() {
        let config = example();
        let empty = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        let canonical = Canonical {
            method: "GET",
            host: "examplebucket.s3.amazonaws.com".to_owned(),
            path: "/test.txt".to_owned(),
            query: Vec::new(),
            headers: vec![
                ("Range".to_owned(), "bytes=0-9".to_owned()),
                ("x-amz-content-sha256".to_owned(), empty.to_owned()),
                ("x-amz-date".to_owned(), "20130524T000000Z".to_owned()),
            ],
            payload_hash: empty,
        };
        assert_eq!(canonical.signed_headers(), "host;range;x-amz-content-sha256;x-amz-date");
        assert_eq!(
            config.signature(&canonical, &example_time()),
            "f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"
        );
    }

    #[test]
    fn path_style_endpoints_keep_their_port_and_encode_keys() {
        let config = S3Config {
            endpoint: "http://minio.local:9000/".to_owned(),
            bucket: "backups".to_owned(),
            path_style: true,
            ..example()
        };
        let url = config
            .presign(
                "PUT",
                "skyport/1/a b.tar.gz",
                &[("partNumber", "2"), ("uploadId", "x/y")],
                3600,
                &example_time(),
            )
            .unwrap();
        assert!(
            url.starts_with("http://minio.local:9000/backups/skyport/1/a%20b.tar.gz?"),
            "{url}"
        );
        assert!(url.contains("partNumber=2&uploadId=x%2Fy"), "{url}");

        let bad = S3Config {
            endpoint: "ftp://example.com".to_owned(),
            ..example()
        };
        assert!(bad.presign("GET", "k", &[], 60, &example_time()).is_err());
    }

    #[test]
    fn signing_times_are_utc_calendar_dates() {
        assert_eq!(SigningTime::from_unix(0).amz_date, "19700101T000000Z");
        assert_eq!(SigningTime::from_unix(1_369_353_600).amz_date, "20130524T000000Z");
        assert_eq!(SigningTime::from_unix(1_709_251_199).amz_date, "20240229T235959Z");
    }

    #[test]
    fn parts_grow_for_very_large_archives() {
        assert_eq!(part_size_for(0), MIN_PART_SIZE);
        assert_eq!(part_count(0, MIN_PART_SIZE), 1);
        assert_eq!(part_count(MIN_PART_SIZE + 1, MIN_PART_SIZE), 2);
        let huge = 2 * MIN_PART_SIZE * MAX_PARTS;
        assert_eq!(part_size_for(huge), 2 * MIN_PART_SIZE);
        assert_eq!(part_count(huge, part_size_for(huge)), MAX_PARTS);
    }

    #[test]
    fn storage_errors_show_the_s3_code_and_message() {
        let body = "<Error><Code>AccessDenied</Code><Message>Access &amp; denied</Message></Error>";
        assert_eq!(
            storage_error("list the bucket", reqwest::StatusCode::FORBIDDEN, body),
            "The storage refused to list the bucket: AccessDenied: Access & denied"
        );
        assert_eq!(
            xml_text("<R><UploadId>abc</UploadId></R>", "UploadId").as_deref(),
            Some("abc")
        );
    }

    #[test]
    fn secrets_are_left_out_of_debug_output() {
        assert!(!format!("{:?}", example()).contains("wJalr"));
    }
}
