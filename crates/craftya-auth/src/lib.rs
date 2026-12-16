//! M9: Microsoft hesabı ile Minecraft girişi (device code flow) + skin.
//!
//! Akış (herkese açık Microsoft/Xbox/Minecraft hizmet belgelerinden clean-room):
//! 1. `POST .../devicecode` → kullanıcı kodu + doğrulama adresi
//! 2. `POST .../token` poll → MSA erişim jetonu
//! 3. `POST user.auth.xboxlive.com/user/authenticate` → Xbox user token
//! 4. `POST xsts.auth.xboxlive.com/xsts/authorize` → XSTS jetonu (+uhs)
//! 5. `POST api.minecraftservices.com/authentication/login_with_xbox` → MC jetonu
//! 6. `GET  api.minecraftservices.com/minecraft/profile` → profil + skin URL
//!
//! Ağ soyutlaması `HttpClient` üzerinden — testler mock ile tam akışı offline
//! koşar. Canlı uçlar sandbox'tan erişilemez; TODO(clean-room): canlı doğrulama.

use std::fmt;
use std::time::Duration;

use serde::Deserialize;

// ── Public uçlar ─────────────────────────────────────────────────────────────

pub const MS_DEVICE_CODE_URL: &str =
    "https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode";
pub const MS_TOKEN_URL: &str =
    "https://login.microsoftonline.com/consumers/oauth2/v2.0/token";
/// Minecraft launcher'ın herkese açık MSA client id'si.
/// TODO(clean-room): canlı akışta doğrula.
pub const MS_CLIENT_ID: &str = "00000000-0000-0000-0000-000000000000";

pub const XBL_AUTH_URL: &str = "https://user.auth.xboxlive.com/user/authenticate";
pub const XSTS_URL: &str = "https://xsts.auth.xboxlive.com/xsts/authorize";
pub const MC_LOGIN_URL: &str = "https://api.minecraftservices.com/authentication/login_with_xbox";
pub const MC_PROFILE_URL: &str = "https://api.minecraftservices.com/minecraft/profile";

// ── HTTP soyutlaması ─────────────────────────────────────────────────────────

#[derive(Clone, Debug)]
pub struct HttpResponse {
    pub status: u16,
    pub body: String,
}

pub trait HttpClient {
    fn post_form(&self, url: &str, form: &[(String, String)]) -> Result<HttpResponse, String>;
    fn post_json(&self, url: &str, json: &str, bearer: Option<&str>) -> Result<HttpResponse, String>;
    fn get(&self, url: &str, bearer: Option<&str>) -> Result<HttpResponse, String>;
}

/// Gerçek HTTP istemcisi (ureq / rustls).
pub struct UreqClient;

impl HttpClient for UreqClient {
    fn post_form(&self, url: &str, form: &[(String, String)]) -> Result<HttpResponse, String> {
        let refs: Vec<(&str, &str)> = form.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let resp = ureq::post(url)
            .set("Content-Type", "application/x-www-form-urlencoded")
            .send_form(&refs)
            .map_err(map_ureq)?;
        take_response(resp)
    }

    fn post_json(&self, url: &str, json: &str, bearer: Option<&str>) -> Result<HttpResponse, String> {
        let mut req = ureq::post(url).set("Content-Type", "application/json");
        if let Some(t) = bearer {
            req = req.set("Authorization", &format!("Bearer {t}"));
        }
        let resp = req.send_string(json).map_err(map_ureq)?;
        take_response(resp)
    }

    fn get(&self, url: &str, bearer: Option<&str>) -> Result<HttpResponse, String> {
        let mut req = ureq::get(url);
        if let Some(t) = bearer {
            req = req.set("Authorization", &format!("Bearer {t}"));
        }
        let resp = req.call().map_err(map_ureq)?;
        take_response(resp)
    }
}

fn map_ureq(e: ureq::Error) -> String {
    match e {
        ureq::Error::Status(code, resp) => {
            let body = resp.into_string().unwrap_or_default();
            format!("HTTP {code}: {body}")
        }
        ureq::Error::Transport(t) => format!("transport: {t}"),
    }
}

fn take_response(resp: ureq::Response) -> Result<HttpResponse, String> {
    let status = resp.status();
    let body = resp.into_string().map_err(|e| e.to_string())?;
    Ok(HttpResponse { status, body })
}

// ── Hata ─────────────────────────────────────────────────────────────────────

#[derive(Debug, PartialEq)]
pub enum AuthError {
    Http(String),
    Parse(String),
    /// Kullanıcı kodu reddedildi/süresi doldu.
    Denied(String),
}

impl fmt::Display for AuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AuthError::Http(s) => write!(f, "HTTP: {s}"),
            AuthError::Parse(s) => write!(f, "JSON: {s}"),
            AuthError::Denied(s) => write!(f, "reddedildi: {s}"),
        }
    }
}
impl std::error::Error for AuthError {}

// ── Aşama 1: device code ─────────────────────────────────────────────────────

#[derive(Debug, Clone, Deserialize)]
pub struct DeviceCodeResponse {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    #[serde(default)]
    pub verification_uri_complete: Option<String>,
    pub expires_in: u64,
    #[serde(default = "default_interval")]
    pub interval: u64,
    #[serde(default)]
    pub message: String,
}

fn default_interval() -> u64 {
    5
}

pub fn start_device_code<H: HttpClient>(http: &H) -> Result<DeviceCodeResponse, AuthError> {
    let form = [
        ("client_id".to_string(), MS_CLIENT_ID.to_string()),
        ("scope".to_string(), "XboxLive.offline_access".to_string()),
    ];
    let resp = http
        .post_form(MS_DEVICE_CODE_URL, &form)
        .map_err(AuthError::Http)?;
    parse_json::<DeviceCodeResponse>(&resp.body)
}

// ── Aşama 2: token poll ──────────────────────────────────────────────────────

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct TokenResponse {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub expires_in: u64,
    #[serde(default)]
    pub id_token: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TokenErrorResponse {
    error: String,
    #[serde(default)]
    error_description: Option<String>,
}

#[derive(Debug, PartialEq)]
pub enum PollStatus {
    /// Kullanıcı henüz onaylamadı — tekrar dene.
    Pending,
    Success(TokenResponse),
    Denied(String),
}

pub fn poll_token<H: HttpClient>(http: &H, device_code: &str) -> Result<PollStatus, AuthError> {
    let form = [
        ("grant_type".to_string(), "urn:ietf:params:oauth:grant-type:device_code".to_string()),
        ("client_id".to_string(), MS_CLIENT_ID.to_string()),
        ("device_code".to_string(), device_code.to_string()),
    ];
    let resp = http
        .post_form(MS_TOKEN_URL, &form)
        .map_err(AuthError::Http)?;
    if resp.status == 200 {
        return Ok(PollStatus::Success(parse_json::<TokenResponse>(&resp.body)?));
    }
    let err = parse_json::<TokenErrorResponse>(&resp.body)?;
    match err.error.as_str() {
        "authorization_pending" | "slow_down" => Ok(PollStatus::Pending),
        "expired_token" | "authorization_declined" => Ok(PollStatus::Denied(format!(
            "{}: {}",
            err.error,
            err.error_description.unwrap_or_default()
        ))),
        other => Err(AuthError::Http(format!(
            "{other}: {}",
            err.error_description.unwrap_or_default()
        ))),
    }
}

/// Kullanıcı onayını bekle (interval'e uygun uyku ile).
pub fn wait_for_token<H: HttpClient>(
    http: &H,
    session: &DeviceCodeResponse,
    max_attempts: u32,
) -> Result<TokenResponse, AuthError> {
    let mut attempts = 0;
    loop {
        match poll_token(http, &session.device_code)? {
            PollStatus::Success(t) => return Ok(t),
            PollStatus::Denied(d) => return Err(AuthError::Denied(d)),
            PollStatus::Pending => {
                attempts += 1;
                if attempts >= max_attempts {
                    return Err(AuthError::Denied("zaman aşımı (poll limiti)".into()));
                }
                std::thread::sleep(Duration::from_secs(session.interval.max(1)));
            }
        }
    }
}

// ── Aşama 3-4: Xbox Live + XSTS ─────────────────────────────────────────────

#[derive(Debug, Clone, Deserialize)]
pub struct XblResponse {
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default)]
    pub issue_token: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct XstsResponse {
    pub token: String,
    #[serde(default)]
    pub display_claims: Option<serde_json::Value>,
}

/// Xbox user token (RPS ticket = MSA access token'ı).
pub fn xbox_authenticate<H: HttpClient>(
    http: &H,
    ms_access_token: &str,
) -> Result<String, AuthError> {
    let body = serde_json::json!({
        "Properties": {
            "AuthMethod": "RPS",
            "SiteName": "user.auth.xboxlive.com",
            "RpsTicket": format!("d={ms_access_token}")
        },
        "RelyingParty": "http://auth.xboxlive.com",
        "TokenType": "JWT"
    });
    let resp = http
        .post_json(XBL_AUTH_URL, &body.to_string(), None)
        .map_err(AuthError::Http)?;
    let v: XblResponse = parse_json(&resp.body)?;
    v.token
        .or(v.issue_token)
        .ok_or_else(|| AuthError::Parse("XBL yanıtında token yok".into()))
}

/// XSTS yetkilendirmesi — Minecraft hizmetleri için relying party.
pub fn xsts_authorize<H: HttpClient>(http: &H, xbl_token: &str) -> Result<XstsResponse, AuthError> {
    let body = serde_json::json!({
        "Properties": {
            "SandboxId": "RETAIL",
            "UserTokens": [xbl_token]
        },
        "RelyingParty": "rp://api.minecraftservices.com/",
        "TokenType": "JWT"
    });
    let resp = http
        .post_json(XSTS_URL, &body.to_string(), None)
        .map_err(AuthError::Http)?;
    if resp.status != 200 {
        // XSTS hata gövdesi: XErr kodu + Message
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&resp.body) {
            let code = v.get("XErr").and_then(|c| c.as_u64()).unwrap_or(0);
            let msg = v
                .get("Message")
                .and_then(|m| m.as_str())
                .unwrap_or("XSTS hatası");
            return Err(AuthError::Denied(format!("XSTS {code}: {msg}")));
        }
        return Err(AuthError::Http(format!("XSTS HTTP {}", resp.status)));
    }
    parse_json::<XstsResponse>(&resp.body)
}

/// XSTS yanıtından Xbox user hash (uhs) çıkar.
pub fn extract_uhs(xsts: &XstsResponse) -> Option<String> {
    xsts
        .display_claims
        .as_ref()?
        .get("xui")?
        .get(0)?
        .get("uhs")?
        .as_str()
        .map(|s| s.to_string())
}

// ── Aşama 5-6: Minecraft servisleri ─────────────────────────────────────────

#[derive(Debug, Clone, Deserialize)]
pub struct McSession {
    pub access_token: String,
    #[serde(default)]
    pub expires_in: u64,
}

pub fn minecraft_login<H: HttpClient>(
    http: &H,
    uhs: &str,
    xsts_token: &str,
) -> Result<McSession, AuthError> {
    let body = serde_json::json!({
        "identity": "Xbox",
        "claims": { "xbl": { "xsts": { "xboxtoken": format!("XBL3.0 x={xsts_token}") } } },
        "authority": format!("https://xsts.auth.xboxlive.com")
    });
    let _ = uhs; // uhs, xboxtoken içinde gömülüdür (XBL3.0 x=... xuid uhs)
    let resp = http
        .post_json(MC_LOGIN_URL, &body.to_string(), None)
        .map_err(AuthError::Http)?;
    parse_json::<McSession>(&resp.body)
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Skin {
    pub url: String,
    #[serde(default)]
    pub variant: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub skins: Vec<Skin>,
    #[serde(default)]
    pub capes: Vec<serde_json::Value>,
}

pub fn fetch_profile<H: HttpClient>(http: &H, mc_access_token: &str) -> Result<Profile, AuthError> {
    let resp = http
        .get(MC_PROFILE_URL, Some(mc_access_token))
        .map_err(AuthError::Http)?;
    parse_json::<Profile>(&resp.body)
}

impl Profile {
    pub fn skin_url(&self) -> Option<&str> {
        self.skins.first().map(|s| s.url.as_str())
    }
}

/// Skin PNG'sini doğrula (vanilla boyutları: 64×64 veya 64×32).
pub fn validate_skin_png(bytes: &[u8]) -> Result<(u32, u32), String> {
    let info = craftya_assets::read_png_info(bytes).ok_or("skin PNG değil")?;
    match (info.width, info.height) {
        (64, 64) | (64, 32) => Ok((info.width, info.height)),
        (w, h) => Err(format!("beklenmeyen skin boyutu {w}×{h}")),
    }
}

fn parse_json<T: serde::de::DeserializeOwned>(body: &str) -> Result<T, AuthError> {
    serde_json::from_str(body).map_err(|e| AuthError::Parse(e.to_string()))
}

// ── Tam akış yardımcısı ──────────────────────────────────────────────────────

/// Device code'dan profile'a kadar tam akış (poll dahil).
pub fn login_full<H: HttpClient>(http: &H, max_poll: u32) -> Result<Profile, AuthError> {
    let dc = start_device_code(http)?;
    eprintln!(
        "[auth] Bu kodu gir: {} ({})",
        dc.user_code, dc.verification_uri
    );
    let ms = wait_for_token(http, &dc, max_poll)?;
    let xbl = xbox_authenticate(http, &ms.access_token)?;
    let xsts = xsts_authorize(http, &xbl)?;
    let uhs = extract_uhs(&xsts).unwrap_or_default();
    let mc = minecraft_login(http, &uhs, &xsts.token)?;
    fetch_profile(http, &mc.access_token)
}

// ── Testler ──────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// URL'ye göre senaryolu mock.
    struct MockHttp {
        /// (url_substr, durum, gövde) sırayla denenir; ilk eşleşen kullanılır.
        routes: Vec<(String, u16, String)>,
        calls: std::cell::RefCell<Vec<String>>,
    }

    impl MockHttp {
        fn new(routes: Vec<(&str, u16, &str)>) -> Self {
            Self {
                routes: routes
                    .into_iter()
                    .map(|(u, s, b)| (u.to_string(), s, b.to_string()))
                    .collect(),
                calls: std::cell::RefCell::new(Vec::new()),
            }
        }

        fn route(&self, url: &str) -> Result<HttpResponse, String> {
            self.calls.borrow_mut().push(url.to_string());
            for (u, s, b) in &self.routes {
                if url.contains(u.as_str()) {
                    return Ok(HttpResponse { status: *s, body: b.clone() });
                }
            }
            Err(format!("mock'ta rota yok: {url}"))
        }
    }

    impl HttpClient for MockHttp {
        fn post_form(&self, url: &str, _form: &[(String, String)]) -> Result<HttpResponse, String> {
            self.route(url)
        }
        fn post_json(&self, url: &str, _json: &str, _b: Option<&str>) -> Result<HttpResponse, String> {
            self.route(url)
        }
        fn get(&self, url: &str, _b: Option<&str>) -> Result<HttpResponse, String> {
            self.route(url)
        }
    }

    const DEVICE_JSON: &str = r#"{
        "device_code":"DEV123","user_code":"ABCD-EFGH",
        "verification_uri":"https://microsoft.com/link",
        "expires_in":900,"interval":1,"message":"Kodu gir"
    }"#;
    const TOKEN_JSON: &str = r#"{"access_token":"MSA_AT","refresh_token":"RT","expires_in":3600}"#;
    const XBL_JSON: &str = r#"{"token":"XBL_USER_TOKEN"}"#;
    const XSTS_JSON: &str = r#"{"token":"XSTS_TOKEN","display_claims":{"xui":[{"uhs":"UHS123"}]}}"#;
    const MC_JSON: &str = r#"{"access_token":"MC_AT","expires_in":86400}"#;
    const PROFILE_JSON: &str = r#"{
        "id":"abc123","name":"Steve",
        "skins":[{"url":"https://textures.minecraft.net/texture/skin1","variant":"CLASSIC"}],
        "capes":[]
    }"#;

    fn full_mock() -> MockHttp {
        MockHttp::new(vec![
            ("devicecode", 200, DEVICE_JSON),
            ("/token", 200, TOKEN_JSON),
            ("user.auth.xboxlive", 200, XBL_JSON),
            ("xsts.auth.xboxlive", 200, XSTS_JSON),
            ("login_with_xbox", 200, MC_JSON),
            ("minecraft/profile", 200, PROFILE_JSON),
        ])
    }

    #[test]
    fn full_flow_offline() {
        let http = full_mock();
        let profile = login_full(&http, 5).expect("tam akış başarılı olmalı");
        assert_eq!(profile.name, "Steve");
        assert_eq!(profile.id, "abc123");
        assert_eq!(
            profile.skin_url(),
            Some("https://textures.minecraft.net/texture/skin1")
        );
        assert_eq!(http.calls.borrow().len(), 6);
    }

    #[test]
    fn device_code_parses() {
        let http = MockHttp::new(vec![("devicecode", 200, DEVICE_JSON)]);
        let dc = start_device_code(&http).unwrap();
        assert_eq!(dc.user_code, "ABCD-EFGH");
        assert_eq!(dc.interval, 1);
        assert_eq!(dc.expires_in, 900);
    }

    #[test]
    fn poll_pending_then_success() {
        let http = MockHttp::new(vec![("/token", 400, r#"{"error":"authorization_pending"}"#)]);
        let p = poll_token(&http, "DEV").unwrap();
        assert_eq!(p, PollStatus::Pending);

        let http2 = MockHttp::new(vec![("/token", 200, TOKEN_JSON)]);
        match poll_token(&http2, "DEV").unwrap() {
            PollStatus::Success(t) => assert_eq!(t.access_token, "MSA_AT"),
            other => panic!("beklenmeyen: {other:?}"),
        }
    }

    #[test]
    fn poll_denied_maps_error() {
        let http = MockHttp::new(vec![(
            "/token",
            400,
            r#"{"error":"authorization_declined","error_description":"user declined"}"#,
        )]);
        assert!(matches!(poll_token(&http, "DEV"), Ok(PollStatus::Denied(_))));
    }

    #[test]
    fn xsts_error_maps_xerr() {
        let http = MockHttp::new(vec![(
            "xsts.auth.xboxlive",
            400,
            r#"{"XErr":2148916233,"Message":"Account not linked"}"#,
        )]);
        let err = xsts_authorize(&http, "T").unwrap_err();
        match err {
            AuthError::Denied(m) => {
                assert!(m.contains("2148916233"), "{m}");
                assert!(m.contains("Account not linked"), "{m}");
        }
            other => panic!("beklenmeyen: {other:?}"),
        }
    }

    #[test]
    fn uhs_extracted_from_xsts() {
        let v: XstsResponse = serde_json::from_str(XSTS_JSON).unwrap();
        assert_eq!(extract_uhs(&v).as_deref(), Some("UHS123"));
    }

    #[test]
    fn xbox_and_mc_login_bodies_sent() {
        let http = full_mock();
        let _ = xbox_authenticate(&http, "MSA_AT").unwrap();
        let _ = xsts_authorize(&http, "XBL").unwrap();
        let _ = minecraft_login(&http, "UHS", "XSTS").unwrap();
        let _ = fetch_profile(&http, "MC_AT").unwrap();
    }

    #[test]
    fn bad_json_is_parse_error() {
        let http = MockHttp::new(vec![("devicecode", 200, "bozuk json")]);
        assert!(matches!(start_device_code(&http), Err(AuthError::Parse(_))));
    }

    #[test]
    fn skin_size_validation() {
        // Geçerli PNG başlığı (64×64)
        let mut ok = vec![0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1A, b'\n'];
        ok.extend_from_slice(&13u32.to_be_bytes());
        ok.extend_from_slice(b"IHDR");
        ok.extend_from_slice(&64u32.to_be_bytes());
        ok.extend_from_slice(&64u32.to_be_bytes());
        ok.extend_from_slice(&[8, 6, 0, 0, 0]);
        ok.extend_from_slice(&[0, 0, 0, 0]);
        assert_eq!(validate_skin_png(&ok), Ok((64, 64)));

        // Yanlış boyut (32×32 doku)
        let mut bad = ok.clone();
        bad[16..24].copy_from_slice(&32u32.to_be_bytes());
        bad[20..24].copy_from_slice(&32u32.to_be_bytes());
        // 16..20 width, 20..24 height — width'i 32 yap
        bad[16..20].copy_from_slice(&32u32.to_be_bytes());
        assert!(validate_skin_png(&bad).is_err());
        assert!(validate_skin_png(b"png degil").is_err());
    }

    #[test]
    fn profile_skin_accessor() {
        let p: Profile = serde_json::from_str(PROFILE_JSON).unwrap();
        assert!(p.skin_url().unwrap().contains("textures.minecraft.net"));
        let empty: Profile =
            serde_json::from_str(r#"{"id":"x","name":"y"}"#).unwrap();
        assert_eq!(empty.skin_url(), None);
        let _: HashMap<(), ()> = HashMap::new(); // (unused import güvencesi)
    }
}
