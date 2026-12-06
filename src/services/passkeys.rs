//! WebAuthn passkeys, as the PHP panel's `PasskeyService`, `CoseKey` and `Base64Url`: registration
//! and sign-in options, attestation (`none`) and assertion checks, ES256 and RS256 keys stored as
//! PEM public keys, so passkeys registered by either panel work with both.

use base64::Engine;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig};
use base64::engine::{DecodePaddingMode, general_purpose};
use ciborium::Value as Cbor;
use laravel::model::{create, update};
use laravel::session::Session;
use rand::RngCore;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::config::Skyport;
use crate::models::{Passkey, User};

const REGISTRATION_SESSION_KEY: &str = "passkeys.registration";
const AUTHENTICATION_SESSION_KEY: &str = "passkeys.authentication";

const FLAG_USER_PRESENT: u8 = 0x01;
const FLAG_USER_VERIFIED: u8 = 0x04;
const FLAG_ATTESTED_CREDENTIAL_DATA: u8 = 0x40;

const ES256: i64 = -7;
const RS256: i64 = -257;

/// A refusal of a passkey ceremony, reported on the `passkey` field.
fn refuse(message: &str) -> laravel::Error {
    crate::http::handlers::invalid("passkey", message)
}

/// Removes every passkey of the user. Called when someone other than the signed-in user sets
/// their password (a reset link, an administrator, an API key): whoever had access before may
/// have registered a passkey of their own.
pub async fn remove_all(user_id: i64) -> laravel::Result<()> {
    laravel::db::query!("delete from passkeys where user_id = {user_id}")
        .statement()
        .await?;

    Ok(())
}

/// `Base64Url::encode`: URL-safe base64 without padding.
pub fn base64url_encode(bytes: &[u8]) -> String {
    general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// `Base64Url::decode`, which accepts both base64 alphabets, with or without padding.
pub fn base64url_decode(value: &str) -> Option<Vec<u8>> {
    const LENIENT: GeneralPurpose = GeneralPurpose::new(
        &base64::alphabet::STANDARD,
        GeneralPurposeConfig::new()
            .with_decode_padding_mode(DecodePaddingMode::Indifferent)
            .with_decode_allow_trailing_bits(true),
    );
    LENIENT.decode(value.replace('-', "+").replace('_', "/")).ok()
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    left.len() == right.len() && bool::from(left.ct_eq(right))
}

fn random_challenge() -> String {
    let mut bytes = [0_u8; 32];
    rand::thread_rng().fill_bytes(&mut bytes);
    base64url_encode(&bytes)
}

/// `configuredRpId`: the configured relying party, or `APP_URL`'s host, lowercased and checked.
pub fn relying_party_id() -> laravel::Result<String> {
    let configured = Skyport::current()
        .webauthn_rp_id
        .clone()
        .map(|id| id.trim().to_lowercase())
        .filter(|id| !id.is_empty());
    let rp_id = configured.unwrap_or_else(|| {
        url::Url::parse(&laravel::config().app.url)
            .ok()
            .and_then(|url| url.host_str().map(|host| host.trim().to_lowercase()))
            .unwrap_or_default()
    });

    let valid = !rp_id.is_empty()
        && rp_id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'.' || byte == b'-')
        && !rp_id.starts_with('.')
        && !rp_id.ends_with('.')
        && !rp_id.contains("..");
    if !valid {
        return Err(refuse("Passkey relying party configuration is invalid."));
    }
    Ok(rp_id)
}

/// `allowedOrigins`: the configured origins, or `APP_URL`'s origin when none are configured.
pub fn allowed_origins() -> laravel::Result<Vec<String>> {
    let configured = &Skyport::current().webauthn_allowed_origins;
    let candidates: Vec<String> = if configured.iter().any(|origin| !origin.trim().is_empty()) {
        configured.clone()
    } else {
        vec![laravel::config().app.url.clone()]
    };

    let mut origins: Vec<String> = Vec::new();
    for origin in candidates {
        if let Some(normalized) = normalize_origin(&origin, false)
            && !origins.contains(&normalized)
        {
            origins.push(normalized);
        }
    }
    if origins.is_empty() {
        return Err(refuse("Passkey origin configuration is invalid."));
    }
    Ok(origins)
}

/// `normalizeOrigin`: `scheme://host[:port]` lowercased, without a default port. A client's
/// origin (`strict`) must be exactly that, without surrounding whitespace or a path.
pub fn normalize_origin(origin: &str, strict: bool) -> Option<String> {
    let candidate = if strict { origin } else { origin.trim() };
    if candidate.is_empty() || candidate != candidate.trim() {
        return None;
    }
    let url = url::Url::parse(candidate).ok()?;
    let scheme = url.scheme().to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    if !url.username().is_empty() || url.password().is_some() || url.query().is_some() || url.fragment().is_some() {
        return None;
    }
    // `url` turns an empty path into `/`; PHP's `parse_url` leaves it out.
    let has_path = candidate
        .split_once("://")
        .map(|(_, rest)| rest)
        .is_some_and(|rest| rest.contains('/'));
    if strict && has_path {
        return None;
    }
    let host = url.host_str()?.to_ascii_lowercase();

    Some(match url.port() {
        Some(port) => format!("{scheme}://{host}:{port}"),
        None => format!("{scheme}://{host}"),
    })
}

/// `registrationOptions`: the `PublicKeyCredentialCreationOptions` for `user`, remembering the
/// challenge in the session.
pub async fn registration_options(user: &User, session: &Session) -> laravel::Result<Value> {
    let rp_id = relying_party_id()?;
    let challenge = random_challenge();
    session.put(
        REGISTRATION_SESSION_KEY,
        json!({ "challenge": challenge, "rp_id": rp_id, "user_id": user.id }),
    );

    let exclude: Vec<Value> = Passkey::query()
        .filter(Passkey::user_id.eq(user.id))
        .get()
        .await?
        .into_iter()
        .map(|passkey| {
            json!({
                "id": passkey.credential_id,
                "transports": passkey.transports.unwrap_or_else(|| json!([])),
                "type": "public-key",
            })
        })
        .collect();

    Ok(json!({
        "publicKey": {
            "attestation": "none",
            "authenticatorSelection": {
                "residentKey": "required",
                "userVerification": "required",
            },
            "challenge": challenge,
            "excludeCredentials": exclude,
            "pubKeyCredParams": [
                { "alg": ES256, "type": "public-key" },
                { "alg": RS256, "type": "public-key" },
            ],
            "rp": { "id": rp_id, "name": laravel::config().app.name },
            "timeout": 60000,
            "user": {
                "displayName": user.name,
                "id": base64url_encode(user.id.to_string().as_bytes()),
                "name": user.email,
            },
        }
    }))
}

/// The registration a browser returns (`navigator.credentials.create`).
#[derive(Debug, Clone)]
pub struct Registration {
    pub name: Option<String>,
    pub raw_id: String,
    pub attestation_object: String,
    pub client_data_json: String,
    pub transports: Option<Vec<String>>,
}

/// `register`: checks the attestation against the session's challenge and stores the passkey.
pub async fn register(user: &User, session: &Session, registration: Registration) -> laravel::Result<Passkey> {
    let pending: Option<Value> = session.pull(REGISTRATION_SESSION_KEY);
    let rp_id = relying_party_id()?;
    let origins = allowed_origins()?;

    let challenge = pending.as_ref().and_then(|pending| {
        let same_user = pending["user_id"].as_i64() == Some(user.id);
        let same_rp = pending["rp_id"]
            .as_str()
            .is_some_and(|pending_rp| constant_time_eq(pending_rp.as_bytes(), rp_id.as_bytes()));
        (same_user && same_rp)
            .then(|| pending["challenge"].as_str().map(str::to_owned))
            .flatten()
    });
    let Some(challenge) = challenge else {
        return Err(refuse("Your passkey setup session has expired. Try again."));
    };

    let client_data_json =
        base64url_decode(&registration.client_data_json).ok_or_else(|| refuse("The passkey response was invalid."))?;
    let client_data: Value =
        serde_json::from_slice(&client_data_json).map_err(|_| refuse("The passkey response was invalid."))?;
    if !client_data.is_object() {
        return Err(refuse("The passkey response was invalid."));
    }
    assert_client_data(&client_data, "webauthn.create", &challenge, &origins)?;

    let attestation = base64url_decode(&registration.attestation_object)
        .and_then(|bytes| ciborium::from_reader::<Cbor, _>(bytes.as_slice()).ok())
        .ok_or_else(|| refuse("The passkey attestation was invalid."))?;
    let auth_data = cbor_map_get_text(&attestation, "authData")
        .and_then(Cbor::as_bytes)
        .ok_or_else(|| refuse("The passkey attestation was invalid."))?;

    let data = parse_authenticator_data(auth_data, true)?;
    assert_rp_id_hash(&data.rp_id_hash, &rp_id)?;
    assert_user_verification(data.flags)?;

    let credential = data
        .credential
        .ok_or_else(|| refuse("The authenticator data did not contain a credential."))?;
    let credential_id = base64url_encode(&credential.id);
    let raw_id = base64url_decode(&registration.raw_id)
        .map(|raw| base64url_encode(&raw))
        .ok_or_else(|| refuse("The passkey identifier did not match the attestation."))?;
    if !constant_time_eq(credential_id.as_bytes(), raw_id.as_bytes()) {
        return Err(refuse("The passkey identifier did not match the attestation."));
    }

    let taken = Passkey::query()
        .filter(Passkey::credential_id.eq(&credential_id))
        .count()
        .await?;
    if taken > 0 {
        return Err(refuse("This passkey has already been registered."));
    }

    let public_key =
        cose_key_to_pem(&credential.public_key).map_err(|_| refuse("The credential public key was invalid."))?;
    let name = match registration.name.as_deref().map(str::trim) {
        Some(name) if !name.is_empty() => name.to_owned(),
        _ => {
            let count = Passkey::query().filter(Passkey::user_id.eq(user.id)).count().await?;
            format!("Passkey {}", count + 1)
        }
    };

    create!(Passkey {
        user_id: user.id,
        aaguid: format_aaguid(&credential.aaguid),
        counter: i64::from(data.sign_count),
        credential_id: credential_id,
        name: name,
        public_key: public_key,
        transports: Some(json!(registration.transports.unwrap_or_default())),
    })
    .await
}

/// `authenticationOptions`: the `PublicKeyCredentialRequestOptions` for a discoverable sign-in.
pub fn authentication_options(session: &Session) -> laravel::Result<Value> {
    let rp_id = relying_party_id()?;
    let challenge = random_challenge();
    session.put(
        AUTHENTICATION_SESSION_KEY,
        json!({ "challenge": challenge, "rp_id": rp_id }),
    );

    Ok(json!({
        "publicKey": {
            "allowCredentials": [],
            "challenge": challenge,
            "rpId": rp_id,
            "timeout": 60000,
            "userVerification": "required",
        }
    }))
}

/// The assertion a browser returns (`navigator.credentials.get`).
#[derive(Debug, Clone)]
pub struct Assertion {
    pub raw_id: String,
    pub authenticator_data: String,
    pub client_data_json: String,
    pub signature: String,
}

/// `authenticate`'s checks: the user whose passkey signed the session's challenge. The caller
/// signs them in.
pub async fn verify_assertion(session: &Session, assertion: Assertion) -> laravel::Result<User> {
    let pending: Option<Value> = session.pull(AUTHENTICATION_SESSION_KEY);
    let rp_id = relying_party_id()?;
    let origins = allowed_origins()?;

    let challenge = pending.as_ref().and_then(|pending| {
        let same_rp = pending["rp_id"]
            .as_str()
            .is_some_and(|pending_rp| constant_time_eq(pending_rp.as_bytes(), rp_id.as_bytes()));
        same_rp
            .then(|| pending["challenge"].as_str().map(str::to_owned))
            .flatten()
    });
    let Some(challenge) = challenge else {
        return Err(refuse("Your passkey sign-in session has expired. Try again."));
    };

    let decoded = (|| {
        Some((
            base64url_encode(&base64url_decode(&assertion.raw_id)?),
            base64url_decode(&assertion.client_data_json)?,
            base64url_decode(&assertion.authenticator_data)?,
            base64url_decode(&assertion.signature)?,
        ))
    })();
    let Some((credential_id, client_data_json, authenticator_data, signature)) = decoded else {
        return Err(refuse("The passkey response was invalid."));
    };

    let passkey = Passkey::query()
        .filter(Passkey::credential_id.eq(&credential_id))
        .first()
        .await?;
    let owner = match &passkey {
        Some(passkey) => User::find(passkey.user_id).await?,
        None => None,
    };
    let (Some(mut passkey), Some(owner)) = (passkey, owner) else {
        return Err(refuse("We could not find a matching passkey."));
    };

    let client_data: Value =
        serde_json::from_slice(&client_data_json).map_err(|_| refuse("The passkey response was invalid."))?;
    if !client_data.is_object() {
        return Err(refuse("The passkey response was invalid."));
    }
    assert_client_data(&client_data, "webauthn.get", &challenge, &origins)?;

    let data = parse_authenticator_data(&authenticator_data, false)?;
    assert_rp_id_hash(&data.rp_id_hash, &rp_id)?;
    assert_user_verification(data.flags)?;

    let mut signed = authenticator_data.clone();
    signed.extend_from_slice(&Sha256::digest(&client_data_json));
    if !verify_signature(&passkey.public_key, &signed, &signature) {
        return Err(refuse("The passkey signature could not be verified."));
    }

    let sign_count = i64::from(data.sign_count);
    if sign_count > 0 && sign_count <= passkey.counter {
        return Err(refuse("This passkey response could not be trusted."));
    }
    if owner.is_suspended() {
        return Err(refuse("This account is suspended."));
    }

    let counter = passkey.counter.max(sign_count);
    update!(passkey {
        counter: counter,
        last_used_at: laravel::now(),
    })
    .await?;

    Ok(owner)
}

/// What `parseAuthenticatorData` reads.
#[derive(Debug)]
struct AuthenticatorData {
    rp_id_hash: Vec<u8>,
    flags: u8,
    sign_count: u32,
    credential: Option<AttestedCredential>,
}

#[derive(Debug)]
struct AttestedCredential {
    aaguid: Vec<u8>,
    id: Vec<u8>,
    public_key: Cbor,
}

fn parse_authenticator_data(payload: &[u8], require_credential: bool) -> laravel::Result<AuthenticatorData> {
    if payload.len() < 37 {
        return Err(refuse("The authenticator data was incomplete."));
    }
    let rp_id_hash = payload[..32].to_vec();
    let flags = payload[32];
    let sign_count = u32::from_be_bytes([payload[33], payload[34], payload[35], payload[36]]);
    let mut data = AuthenticatorData {
        rp_id_hash,
        flags,
        sign_count,
        credential: None,
    };

    if flags & FLAG_ATTESTED_CREDENTIAL_DATA != FLAG_ATTESTED_CREDENTIAL_DATA {
        if require_credential {
            return Err(refuse("The authenticator data did not contain a credential."));
        }
        return Ok(data);
    }

    let mut offset = 37;
    if payload.len() < offset + 18 {
        return Err(refuse("The authenticator attestation data was incomplete."));
    }
    let aaguid = payload[offset..offset + 16].to_vec();
    offset += 16;
    let length = usize::from(u16::from_be_bytes([payload[offset], payload[offset + 1]]));
    offset += 2;
    let Some(id) = payload.get(offset..offset + length) else {
        return Err(refuse("The authenticator credential data was invalid."));
    };
    offset += length;

    let public_key: Cbor =
        ciborium::from_reader(&payload[offset..]).map_err(|_| refuse("The credential public key was invalid."))?;
    if !public_key.is_map() {
        return Err(refuse("The credential public key was invalid."));
    }

    data.credential = Some(AttestedCredential {
        aaguid,
        id: id.to_vec(),
        public_key,
    });
    Ok(data)
}

fn assert_client_data(client_data: &Value, kind: &str, challenge: &str, origins: &[String]) -> laravel::Result<()> {
    if client_data["type"].as_str() != Some(kind) {
        return Err(refuse("The passkey response type was invalid."));
    }
    let matches = client_data["challenge"]
        .as_str()
        .is_some_and(|client| constant_time_eq(challenge.as_bytes(), client.as_bytes()));
    if !matches {
        return Err(refuse("The passkey challenge did not match."));
    }
    let cross_origin = client_data.get("crossOrigin").unwrap_or(&Value::Bool(false));
    if cross_origin != &Value::Bool(false) {
        return Err(refuse("Cross-origin passkey responses are not allowed."));
    }
    let origin = client_data["origin"]
        .as_str()
        .and_then(|origin| normalize_origin(origin, true));
    if !origin.is_some_and(|origin| origins.contains(&origin)) {
        return Err(refuse("The passkey response came from an unexpected origin."));
    }
    Ok(())
}

fn assert_rp_id_hash(rp_id_hash: &[u8], rp_id: &str) -> laravel::Result<()> {
    if !constant_time_eq(&Sha256::digest(rp_id.as_bytes()), rp_id_hash) {
        return Err(refuse("The passkey response targeted an unexpected relying party."));
    }
    Ok(())
}

fn assert_user_verification(flags: u8) -> laravel::Result<()> {
    if flags & FLAG_USER_PRESENT != FLAG_USER_PRESENT {
        return Err(refuse("The passkey response did not prove user presence."));
    }
    if flags & FLAG_USER_VERIFIED != FLAG_USER_VERIFIED {
        return Err(refuse("The passkey response did not prove user verification."));
    }
    Ok(())
}

/// `formatAaguid`: the AAGUID as a UUID, or `None` when it's all zeros.
fn format_aaguid(aaguid: &[u8]) -> Option<String> {
    let hex = hex::encode(aaguid);
    if hex.len() != 32 || hex.bytes().all(|byte| byte == b'0') {
        return None;
    }
    Some(format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    ))
}

fn cbor_map_get_text<'a>(map: &'a Cbor, key: &str) -> Option<&'a Cbor> {
    map.as_map()?
        .iter()
        .find(|(candidate, _)| candidate.as_text() == Some(key))
        .map(|(_, value)| value)
}

fn cbor_map_get_int(map: &Cbor, key: i64) -> Option<&Cbor> {
    map.as_map()?
        .iter()
        .find(|(candidate, _)| candidate.as_integer().and_then(|int| i64::try_from(int).ok()) == Some(key))
        .map(|(_, value)| value)
}

fn cbor_int(value: Option<&Cbor>) -> Option<i64> {
    value?.as_integer().and_then(|int| i64::try_from(int).ok())
}

/// `CoseKey::toPem`: an ES256 (EC2, P-256) or RSA COSE key as a PEM `PUBLIC KEY`, built byte for
/// byte as the PHP panel builds it.
pub fn cose_key_to_pem(key: &Cbor) -> Result<String, &'static str> {
    match cbor_int(cbor_map_get_int(key, 1)) {
        Some(2) => {
            if cbor_int(cbor_map_get_int(key, 3)) != Some(ES256) {
                return Err("Only ES256 passkeys are supported.");
            }
            let x = cbor_map_get_int(key, -2).and_then(Cbor::as_bytes);
            let y = cbor_map_get_int(key, -3).and_then(Cbor::as_bytes);
            let (Some(x), Some(y)) = (x, y) else {
                return Err("Invalid EC2 public key coordinates.");
            };
            let algorithm = asn1::sequence(&[
                asn1::object_identifier(&[1, 2, 840, 10045, 2, 1]),
                asn1::object_identifier(&[1, 2, 840, 10045, 3, 1, 7]),
            ]);
            let point = [&[0x04][..], x, y].concat();
            Ok(asn1::pem(&asn1::sequence(&[algorithm, asn1::bit_string(&point)])))
        }
        Some(3) => {
            let modulus = cbor_map_get_int(key, -1).and_then(Cbor::as_bytes);
            let exponent = cbor_map_get_int(key, -2).and_then(Cbor::as_bytes);
            let (Some(modulus), Some(exponent)) = (modulus, exponent) else {
                return Err("Invalid RSA public key.");
            };
            let public_key = asn1::sequence(&[asn1::integer(modulus), asn1::integer(exponent)]);
            let algorithm = asn1::sequence(&[
                asn1::object_identifier(&[1, 2, 840, 113_549, 1, 1, 1]),
                vec![0x05, 0x00],
            ]);
            Ok(asn1::pem(&asn1::sequence(&[algorithm, asn1::bit_string(&public_key)])))
        }
        _ => Err("Unsupported COSE key type."),
    }
}

/// `openssl_verify(.., OPENSSL_ALGO_SHA256)` against a stored PEM key: ECDSA P-256 with a DER
/// signature, or RSA PKCS#1 v1.5.
fn verify_signature(public_key_pem: &str, message: &[u8], signature: &[u8]) -> bool {
    use p256::pkcs8::DecodePublicKey;

    if let Ok(key) = p256::ecdsa::VerifyingKey::from_public_key_pem(public_key_pem) {
        use p256::ecdsa::signature::Verifier;
        return p256::ecdsa::Signature::from_der(signature)
            .is_ok_and(|signature| key.verify(message, &signature).is_ok());
    }
    if let Ok(key) = <rsa::RsaPublicKey as rsa::pkcs8::DecodePublicKey>::from_public_key_pem(public_key_pem) {
        let digest = Sha256::digest(message);
        return key
            .verify(rsa::Pkcs1v15Sign::new::<Sha256>(), &digest, signature)
            .is_ok();
    }
    false
}

/// The DER pieces `CoseKey` writes.
mod asn1 {
    use base64::Engine;

    pub fn length(length: usize) -> Vec<u8> {
        if length < 128 {
            return vec![u8::try_from(length).unwrap_or(0)];
        }
        let bytes: Vec<u8> = length.to_be_bytes().into_iter().skip_while(|byte| *byte == 0).collect();
        let mut encoded = vec![0x80 | u8::try_from(bytes.len()).unwrap_or(0)];
        encoded.extend(bytes);
        encoded
    }

    fn tagged(tag: u8, payload: &[u8]) -> Vec<u8> {
        let mut encoded = vec![tag];
        encoded.extend(length(payload.len()));
        encoded.extend_from_slice(payload);
        encoded
    }

    pub fn sequence(parts: &[Vec<u8>]) -> Vec<u8> {
        tagged(0x30, &parts.concat())
    }

    pub fn integer(payload: &[u8]) -> Vec<u8> {
        let trimmed: Vec<u8> = payload.iter().copied().skip_while(|byte| *byte == 0).collect();
        let mut normalized = if trimmed.is_empty() { vec![0] } else { trimmed };
        if normalized[0] & 0x80 != 0 {
            normalized.insert(0, 0);
        }
        tagged(0x02, &normalized)
    }

    pub fn bit_string(payload: &[u8]) -> Vec<u8> {
        let mut content = vec![0];
        content.extend_from_slice(payload);
        tagged(0x03, &content)
    }

    pub fn object_identifier(parts: &[u64]) -> Vec<u8> {
        let mut encoded = vec![u8::try_from(40 * parts[0] + parts[1]).unwrap_or(0)];
        for part in &parts[2..] {
            let mut segment = vec![u8::try_from(part & 0x7F).unwrap_or(0)];
            let mut rest = part >> 7;
            while rest > 0 {
                segment.insert(0, u8::try_from(rest & 0x7F).unwrap_or(0) | 0x80);
                rest >>= 7;
            }
            encoded.extend(segment);
        }
        tagged(0x06, &encoded)
    }

    /// PHP's `chunk_split(base64_encode($der), 64, "\n")` between the `PUBLIC KEY` armour.
    pub fn pem(der: &[u8]) -> String {
        let encoded = base64::engine::general_purpose::STANDARD.encode(der);
        let mut body = String::new();
        for chunk in encoded.as_bytes().chunks(64) {
            body.push_str(std::str::from_utf8(chunk).unwrap_or_default());
            body.push('\n');
        }
        format!("-----BEGIN PUBLIC KEY-----\n{body}-----END PUBLIC KEY-----\n")
    }
}

/// Test support: an authenticator with a P-256 key that registers and signs like a browser's.
pub mod testing {
    use p256::ecdsa::signature::Signer;
    use p256::ecdsa::{Signature, SigningKey};

    use super::*;

    /// A software authenticator for tests.
    pub struct Authenticator {
        key: SigningKey,
        pub credential_id: Vec<u8>,
        pub sign_count: u32,
    }

    impl Default for Authenticator {
        fn default() -> Self {
            Self::new()
        }
    }

    impl Authenticator {
        pub fn new() -> Self {
            let mut credential_id = vec![0_u8; 32];
            rand::thread_rng().fill_bytes(&mut credential_id);
            Self {
                key: SigningKey::random(&mut rand::thread_rng()),
                credential_id,
                sign_count: 0,
            }
        }

        /// The COSE form of the public key.
        pub fn cose_key(&self) -> Cbor {
            let point = self.key.verifying_key().to_encoded_point(false);
            Cbor::Map(vec![
                (Cbor::Integer(1.into()), Cbor::Integer(2.into())),
                (Cbor::Integer(3.into()), Cbor::Integer(ES256.into())),
                (Cbor::Integer((-1).into()), Cbor::Integer(1.into())),
                (
                    Cbor::Integer((-2).into()),
                    Cbor::Bytes(point.x().map(|x| x.to_vec()).unwrap_or_default()),
                ),
                (
                    Cbor::Integer((-3).into()),
                    Cbor::Bytes(point.y().map(|y| y.to_vec()).unwrap_or_default()),
                ),
            ])
        }

        /// The PEM key the panel stores for this authenticator.
        pub fn public_key_pem(&self) -> String {
            cose_key_to_pem(&self.cose_key()).unwrap_or_default()
        }

        /// Authenticator data for `rp_id` with `flags`, and the attested credential when
        /// `attested`.
        pub fn authenticator_data(&self, rp_id: &str, flags: u8, attested: bool) -> Vec<u8> {
            let mut data = Sha256::digest(rp_id.as_bytes()).to_vec();
            data.push(if attested {
                flags | FLAG_ATTESTED_CREDENTIAL_DATA
            } else {
                flags
            });
            data.extend_from_slice(&self.sign_count.to_be_bytes());
            if attested {
                data.extend_from_slice(&[0x11; 16]);
                data.extend_from_slice(&u16::try_from(self.credential_id.len()).unwrap_or(0).to_be_bytes());
                data.extend_from_slice(&self.credential_id);
                ciborium::into_writer(&self.cose_key(), &mut data).ok();
            }
            data
        }

        /// The browser's `clientDataJSON`.
        pub fn client_data(kind: &str, challenge: &str, origin: &str) -> Vec<u8> {
            serde_json::to_vec(&json!({ "type": kind, "challenge": challenge, "origin": origin, "crossOrigin": false }))
                .unwrap_or_default()
        }

        /// A `navigator.credentials.create` response.
        pub fn registration(&self, challenge: &str, origin: &str, rp_id: &str) -> Value {
            let auth_data = self.authenticator_data(rp_id, FLAG_USER_PRESENT | FLAG_USER_VERIFIED, true);
            let attestation = Cbor::Map(vec![
                (Cbor::Text("fmt".into()), Cbor::Text("none".into())),
                (Cbor::Text("attStmt".into()), Cbor::Map(vec![])),
                (Cbor::Text("authData".into()), Cbor::Bytes(auth_data)),
            ]);
            let mut attestation_object = Vec::new();
            ciborium::into_writer(&attestation, &mut attestation_object).ok();
            let id = base64url_encode(&self.credential_id);

            json!({
                "id": id,
                "rawId": id,
                "type": "public-key",
                "response": {
                    "attestationObject": base64url_encode(&attestation_object),
                    "clientDataJSON": base64url_encode(&Self::client_data("webauthn.create", challenge, origin)),
                    "transports": ["internal"],
                },
            })
        }

        /// A `navigator.credentials.get` response, signing with this authenticator.
        pub fn assertion(&self, challenge: &str, origin: &str, rp_id: &str, flags: u8) -> Value {
            let auth_data = self.authenticator_data(rp_id, flags, false);
            let client_data = Self::client_data("webauthn.get", challenge, origin);
            let mut signed = auth_data.clone();
            signed.extend_from_slice(&Sha256::digest(&client_data));
            let signature: Signature = self.key.sign(&signed);
            let id = base64url_encode(&self.credential_id);

            json!({
                "id": id,
                "rawId": id,
                "type": "public-key",
                "response": {
                    "authenticatorData": base64url_encode(&auth_data),
                    "clientDataJSON": base64url_encode(&client_data),
                    "signature": base64url_encode(signature.to_der().as_bytes()),
                    "userHandle": null,
                },
            })
        }
    }

    /// User present and verified.
    pub const VERIFIED: u8 = FLAG_USER_PRESENT | FLAG_USER_VERIFIED;
    /// User present only.
    pub const PRESENT_ONLY: u8 = FLAG_USER_PRESENT;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64url_round_trips_and_accepts_either_alphabet() {
        assert_eq!(base64url_encode(&[0xfb, 0xff]), "-_8");
        assert_eq!(base64url_decode("-_8"), Some(vec![0xfb, 0xff]));
        assert_eq!(base64url_decode("+/8="), Some(vec![0xfb, 0xff]));
        assert_eq!(base64url_decode("*"), None);
    }

    #[test]
    fn origins_normalize_like_php() {
        assert_eq!(
            normalize_origin("HTTPS://Panel.Example.com:443", false).as_deref(),
            Some("https://panel.example.com")
        );
        assert_eq!(
            normalize_origin("http://localhost:8000/", false).as_deref(),
            Some("http://localhost:8000")
        );
        assert_eq!(normalize_origin("http://localhost:8000/", true), None);
        assert_eq!(normalize_origin(" https://a.example", true), None);
        assert_eq!(normalize_origin("https://user@a.example", false), None);
        assert_eq!(normalize_origin("https://a.example?x=1", false), None);
        assert_eq!(normalize_origin("ftp://a.example", false), None);
        assert_eq!(normalize_origin("", false), None);
    }

    #[test]
    fn aaguids_format_as_uuids() {
        assert_eq!(format_aaguid(&[0; 16]), None);
        assert_eq!(
            format_aaguid(&[0x11; 16]).as_deref(),
            Some("11111111-1111-1111-1111-111111111111")
        );
    }

    #[test]
    fn cose_keys_become_pem_that_verifies() {
        let authenticator = testing::Authenticator::new();
        let pem = authenticator.public_key_pem();
        assert!(pem.starts_with("-----BEGIN PUBLIC KEY-----\n"));

        let challenge = "challenge";
        let assertion = authenticator.assertion(challenge, "https://a.example", "a.example", testing::VERIFIED);
        let auth_data = base64url_decode(assertion["response"]["authenticatorData"].as_str().unwrap()).unwrap();
        let client_data = base64url_decode(assertion["response"]["clientDataJSON"].as_str().unwrap()).unwrap();
        let signature = base64url_decode(assertion["response"]["signature"].as_str().unwrap()).unwrap();
        let mut signed = auth_data.clone();
        signed.extend_from_slice(&Sha256::digest(&client_data));
        assert!(verify_signature(&pem, &signed, &signature));
        assert!(!verify_signature(&pem, b"other", &signature));
        assert!(!verify_signature("not a key", &signed, &signature));
    }

    #[test]
    fn rsa_keys_encode_like_the_php_panel() {
        use rsa::pkcs8::DecodePublicKey;
        use rsa::traits::PublicKeyParts;

        let modulus = [0xC5_u8; 256];
        let key = Cbor::Map(vec![
            (Cbor::Integer(1.into()), Cbor::Integer(3.into())),
            (Cbor::Integer((-1).into()), Cbor::Bytes(modulus.to_vec())),
            (Cbor::Integer((-2).into()), Cbor::Bytes(vec![1, 0, 1])),
        ]);
        let pem = cose_key_to_pem(&key).unwrap();
        let parsed = rsa::RsaPublicKey::from_public_key_pem(&pem).unwrap();
        assert_eq!(parsed.e().to_bytes_be(), vec![1, 0, 1]);
        assert_eq!(parsed.n().to_bytes_be(), modulus.to_vec());

        let unsupported = Cbor::Map(vec![(Cbor::Integer(1.into()), Cbor::Integer(1.into()))]);
        assert!(cose_key_to_pem(&unsupported).is_err());
        let wrong_curve = Cbor::Map(vec![
            (Cbor::Integer(1.into()), Cbor::Integer(2.into())),
            (Cbor::Integer(3.into()), Cbor::Integer((-35).into())),
        ]);
        assert!(cose_key_to_pem(&wrong_curve).is_err());
        assert_eq!(asn1::length(300), vec![0x82, 0x01, 0x2C]);
        assert_eq!(asn1::integer(&[0, 0, 5]), vec![0x02, 0x01, 0x05]);
        assert_eq!(asn1::integer(&[]), vec![0x02, 0x01, 0x00]);
    }
}
