//! HTTP çekirdeği: istek modeli, değişken yerleştirme, istek gönderme,
//! giriş (login) ile token alma ve kimlik doğrulama testleri.
//!
//! Bu modül arayüzden bağımsızdır; böylece birim testleriyle doğrulanabilir.

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------
// Model
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Method {
    #[default]
    Get,
    Post,
    Put,
    Patch,
    Delete,
    Head,
    Options,
}

impl Method {
    pub const ALL: [Method; 7] = [
        Method::Get,
        Method::Post,
        Method::Put,
        Method::Patch,
        Method::Delete,
        Method::Head,
        Method::Options,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Method::Get => "GET",
            Method::Post => "POST",
            Method::Put => "PUT",
            Method::Patch => "PATCH",
            Method::Delete => "DELETE",
            Method::Head => "HEAD",
            Method::Options => "OPTIONS",
        }
    }

    fn to_reqwest(self) -> reqwest::Method {
        match self {
            Method::Get => reqwest::Method::GET,
            Method::Post => reqwest::Method::POST,
            Method::Put => reqwest::Method::PUT,
            Method::Patch => reqwest::Method::PATCH,
            Method::Delete => reqwest::Method::DELETE,
            Method::Head => reqwest::Method::HEAD,
            Method::Options => reqwest::Method::OPTIONS,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeyValue {
    pub enabled: bool,
    pub key: String,
    pub value: String,
}

impl KeyValue {
    pub fn new(key: &str, value: &str) -> Self {
        Self {
            enabled: true,
            key: key.to_owned(),
            value: value.to_owned(),
        }
    }

    pub fn is_active(&self) -> bool {
        self.enabled && !self.key.trim().is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum BodyKind {
    #[default]
    None,
    Json,
    Text,
    Form,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AuthKind {
    #[default]
    None,
    /// Kullanıcı adı + parola, `Authorization: Basic ...`
    Basic,
    /// Elle girilen token, `Authorization: Bearer ...`
    Bearer,
    /// Başlıkta ya da sorgu parametresinde API anahtarı
    ApiKey,
    /// Önce bir giriş uç noktasından token al, sonra Bearer olarak kullan
    LoginToken,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum LoginFormat {
    #[default]
    Json,
    Form,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LoginConfig {
    pub url: String,
    pub method: Method,
    pub format: LoginFormat,
    pub username_field: String,
    pub password_field: String,
    pub username: String,
    pub password: String,
    /// Ek alanlar (ör. `grant_type=password`, `client_id=...`)
    pub extra_fields: Vec<KeyValue>,
    /// Yanıt içinde token'ın yolu: `access_token`, `data.token`, `items.0.jwt`
    /// ya da başlık için `header:X-Auth-Token`.
    pub token_path: String,
}

impl Default for LoginConfig {
    fn default() -> Self {
        Self {
            url: String::new(),
            method: Method::Post,
            format: LoginFormat::Json,
            username_field: "username".into(),
            password_field: "password".into(),
            username: String::new(),
            password: String::new(),
            extra_fields: Vec::new(),
            token_path: "access_token".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AuthConfig {
    pub kind: AuthKind,
    pub username: String,
    pub password: String,
    pub token: String,
    /// Token'ın önüne eklenecek şema, genelde `Bearer`.
    pub token_prefix: String,
    pub api_key_name: String,
    pub api_key_value: String,
    pub api_key_in_query: bool,
    pub login: LoginConfig,
}

impl Default for AuthConfig {
    fn default() -> Self {
        Self {
            kind: AuthKind::None,
            username: String::new(),
            password: String::new(),
            token: String::new(),
            token_prefix: "Bearer".into(),
            api_key_name: "X-API-Key".into(),
            api_key_value: String::new(),
            api_key_in_query: false,
            login: LoginConfig::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RequestSpec {
    pub name: String,
    pub method: Method,
    pub url: String,
    pub params: Vec<KeyValue>,
    pub headers: Vec<KeyValue>,
    pub body_kind: BodyKind,
    pub body: String,
    pub form: Vec<KeyValue>,
    pub auth: AuthConfig,
}

impl Default for RequestSpec {
    fn default() -> Self {
        Self {
            name: "Yeni istek".into(),
            method: Method::Get,
            url: String::new(),
            params: Vec::new(),
            headers: Vec::new(),
            body_kind: BodyKind::None,
            body: String::new(),
            form: Vec::new(),
            auth: AuthConfig::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub timeout_secs: u64,
    pub accept_invalid_certs: bool,
    pub follow_redirects: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            timeout_secs: 30,
            accept_invalid_certs: false,
            follow_redirects: true,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ResponseData {
    pub status: u16,
    pub reason: String,
    pub elapsed_ms: u128,
    pub size_bytes: usize,
    pub headers: Vec<(String, String)>,
    pub body: String,
    pub final_url: String,
    /// Gönderilen isteğin özeti (yöntem, URL, başlıklar, gövde) — hata ayıklama için.
    pub sent: String,
}

impl ResponseData {
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// Gövde JSON ise girintili hali.
    pub fn pretty_body(&self) -> Option<String> {
        let v: serde_json::Value = serde_json::from_str(&self.body).ok()?;
        serde_json::to_string_pretty(&v).ok()
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

// ---------------------------------------------------------------------------
// Değişkenler
// ---------------------------------------------------------------------------

/// `{{ad}}` biçimindeki değişkenleri ortam değişkenleriyle değiştirir.
/// Bilinmeyen değişkenler olduğu gibi bırakılır.
pub fn substitute(text: &str, vars: &[KeyValue]) -> String {
    if !text.contains("{{") {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        match after.find("}}") {
            Some(end) => {
                let name = after[..end].trim();
                match vars.iter().find(|v| v.is_active() && v.key.trim() == name) {
                    Some(v) => out.push_str(&v.value),
                    None => {
                        out.push_str("{{");
                        out.push_str(&after[..end]);
                        out.push_str("}}");
                    }
                }
                rest = &after[end + 2..];
            }
            None => {
                out.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// Değişkeni ekler ya da günceller.
pub fn set_var(vars: &mut Vec<KeyValue>, key: &str, value: &str) {
    if let Some(v) = vars.iter_mut().find(|v| v.key.trim() == key) {
        v.value = value.to_owned();
        v.enabled = true;
    } else {
        vars.push(KeyValue::new(key, value));
    }
}

// ---------------------------------------------------------------------------
// Token çıkarma
// ---------------------------------------------------------------------------

/// JSON içinden noktalı yol ile değer çıkarır: `data.token`, `items.0.id`.
pub fn json_path<'a>(value: &'a serde_json::Value, path: &str) -> Option<&'a serde_json::Value> {
    let path = path.trim().trim_start_matches("$.").trim_start_matches('$');
    if path.is_empty() {
        return Some(value);
    }
    let mut cur = value;
    for part in path.split('.') {
        cur = match cur {
            serde_json::Value::Object(map) => map.get(part)?,
            serde_json::Value::Array(arr) => arr.get(part.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(cur)
}

/// Yanıttan token çıkarır. `header:Ad` biçimi yanıt başlığından okur.
pub fn extract_token(resp: &ResponseData, token_path: &str) -> Result<String, String> {
    let path = token_path.trim();
    if let Some(h) = path.strip_prefix("header:") {
        let h = h.trim();
        return resp
            .header(h)
            .map(|v| {
                // "Bearer xyz" gelirse yalnızca token kısmını al.
                v.strip_prefix("Bearer ").unwrap_or(v).trim().to_owned()
            })
            .filter(|v| !v.is_empty())
            .ok_or_else(|| format!("Yanıtta '{h}' başlığı bulunamadı"));
    }
    let json: serde_json::Value = serde_json::from_str(&resp.body)
        .map_err(|_| "Giriş yanıtı JSON değil; token yolu okunamadı".to_owned())?;
    match json_path(&json, path) {
        Some(serde_json::Value::String(s)) if !s.is_empty() => Ok(s.clone()),
        Some(serde_json::Value::Null) | None => {
            Err(format!("Yanıtta '{path}' yolunda token bulunamadı"))
        }
        Some(other) => Ok(other.to_string()),
    }
}

// ---------------------------------------------------------------------------
// İstek gönderme
// ---------------------------------------------------------------------------

fn build_client(settings: &Settings) -> Result<reqwest::blocking::Client, String> {
    let redirect = if settings.follow_redirects {
        reqwest::redirect::Policy::limited(10)
    } else {
        reqwest::redirect::Policy::none()
    };
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(settings.timeout_secs.max(1)))
        .danger_accept_invalid_certs(settings.accept_invalid_certs)
        .redirect(redirect)
        .user_agent(concat!("rest-helper/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| format!("HTTP istemcisi oluşturulamadı: {e}"))
}

/// Kimlik doğrulamanın isteğe nasıl ekleneceği.
#[derive(Clone, Debug, PartialEq)]
pub enum AppliedAuth {
    None,
    Header(String, String),
    Query(String, String),
}

/// Değişkenler yerleştirilmiş, gönderilmeye hazır istek.
#[derive(Clone, Debug)]
pub struct PreparedRequest {
    pub method: Method,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
}

fn basic_value(user: &str, pass: &str) -> String {
    let raw = format!("{user}:{pass}");
    format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(raw)
    )
}

fn token_value(prefix: &str, token: &str) -> String {
    let prefix = prefix.trim();
    if prefix.is_empty() {
        token.to_owned()
    } else {
        format!("{prefix} {token}")
    }
}

/// İstek yapılandırmasındaki kimlik doğrulamayı başlık/sorgu parametresine çevirir.
pub fn auth_for(spec: &RequestSpec, vars: &[KeyValue]) -> AppliedAuth {
    let a = &spec.auth;
    let s = |t: &str| substitute(t, vars);
    match a.kind {
        AuthKind::None => AppliedAuth::None,
        AuthKind::Basic => AppliedAuth::Header(
            "Authorization".into(),
            basic_value(&s(&a.username), &s(&a.password)),
        ),
        AuthKind::Bearer | AuthKind::LoginToken => {
            let token = s(&a.token);
            if token.trim().is_empty() {
                AppliedAuth::None
            } else {
                AppliedAuth::Header(
                    "Authorization".into(),
                    token_value(&s(&a.token_prefix), token.trim()),
                )
            }
        }
        AuthKind::ApiKey => {
            let name = s(&a.api_key_name);
            if name.trim().is_empty() {
                AppliedAuth::None
            } else if a.api_key_in_query {
                AppliedAuth::Query(name, s(&a.api_key_value))
            } else {
                AppliedAuth::Header(name, s(&a.api_key_value))
            }
        }
    }
}

fn append_query(url: &str, pairs: &[(String, String)]) -> String {
    if pairs.is_empty() {
        return url.to_owned();
    }
    let (base, fragment) = match url.split_once('#') {
        Some((b, f)) => (b, Some(f)),
        None => (url, None),
    };
    let mut out = base.to_owned();
    let mut sep = if base.contains('?') { '&' } else { '?' };
    if base.ends_with('?') || base.ends_with('&') {
        sep = '\0';
    }
    for (k, v) in pairs {
        if sep != '\0' {
            out.push(sep);
        }
        out.push_str(&urlencoding::encode(k));
        out.push('=');
        out.push_str(&urlencoding::encode(v));
        sep = '&';
    }
    if let Some(f) = fragment {
        out.push('#');
        out.push_str(f);
    }
    out
}

fn normalize_url(url: &str) -> String {
    let url = url.trim();
    if url.contains("://") {
        url.to_owned()
    } else {
        format!("http://{url}")
    }
}

/// İsteği değişkenleri yerleştirerek ve kimlik doğrulamayı uygulayarak hazırlar.
pub fn prepare(spec: &RequestSpec, vars: &[KeyValue], auth: &AppliedAuth) -> PreparedRequest {
    let s = |t: &str| substitute(t, vars);

    let mut query: Vec<(String, String)> = spec
        .params
        .iter()
        .filter(|p| p.is_active())
        .map(|p| (s(&p.key), s(&p.value)))
        .collect();
    if let AppliedAuth::Query(k, v) = auth {
        query.push((k.clone(), v.clone()));
    }
    let url = append_query(&normalize_url(&s(&spec.url)), &query);

    let mut headers: Vec<(String, String)> = spec
        .headers
        .iter()
        .filter(|h| h.is_active())
        .map(|h| (s(&h.key).trim().to_owned(), s(&h.value)))
        .collect();
    let has_header = |headers: &[(String, String)], name: &str| {
        headers.iter().any(|(k, _)| k.eq_ignore_ascii_case(name))
    };

    if let AppliedAuth::Header(k, v) = auth {
        // Kullanıcının elle yazdığı aynı adlı başlık kimlik doğrulama sekmesine göre önceliklidir.
        if !has_header(&headers, k) {
            headers.push((k.clone(), v.clone()));
        }
    }

    let body = match spec.body_kind {
        BodyKind::None => None,
        BodyKind::Json => {
            if !has_header(&headers, "Content-Type") {
                headers.push(("Content-Type".into(), "application/json".into()));
            }
            Some(s(&spec.body).into_bytes())
        }
        BodyKind::Text => {
            if !has_header(&headers, "Content-Type") {
                headers.push(("Content-Type".into(), "text/plain; charset=utf-8".into()));
            }
            Some(s(&spec.body).into_bytes())
        }
        BodyKind::Form => {
            if !has_header(&headers, "Content-Type") {
                headers.push((
                    "Content-Type".into(),
                    "application/x-www-form-urlencoded".into(),
                ));
            }
            let encoded = spec
                .form
                .iter()
                .filter(|f| f.is_active())
                .map(|f| {
                    format!(
                        "{}={}",
                        urlencoding::encode(&s(&f.key)),
                        urlencoding::encode(&s(&f.value))
                    )
                })
                .collect::<Vec<_>>()
                .join("&");
            Some(encoded.into_bytes())
        }
    };

    PreparedRequest {
        method: spec.method,
        url,
        headers,
        body,
    }
}

impl PreparedRequest {
    /// İnsan tarafından okunabilir özet (yanıt panelindeki "Gönderilen" sekmesi).
    pub fn summary(&self) -> String {
        let mut out = format!("{} {}\n", self.method.as_str(), self.url);
        for (k, v) in &self.headers {
            out.push_str(&format!("{k}: {v}\n"));
        }
        if let Some(b) = &self.body {
            out.push('\n');
            out.push_str(&String::from_utf8_lossy(b));
        }
        out
    }

    /// Terminalde çalıştırılabilecek curl komutu.
    pub fn to_curl(&self) -> String {
        fn q(s: &str) -> String {
            format!("'{}'", s.replace('\'', "'\\''"))
        }
        let mut out = format!("curl -X {} {}", self.method.as_str(), q(&self.url));
        for (k, v) in &self.headers {
            out.push_str(&format!(" \\\n  -H {}", q(&format!("{k}: {v}"))));
        }
        if let Some(b) = &self.body {
            out.push_str(&format!(
                " \\\n  --data-raw {}",
                q(&String::from_utf8_lossy(b))
            ));
        }
        out
    }
}

/// Hazırlanmış isteği gönderir.
pub fn send_prepared(req: &PreparedRequest, settings: &Settings) -> Result<ResponseData, String> {
    let client = build_client(settings)?;
    let mut builder = client.request(req.method.to_reqwest(), &req.url);
    for (k, v) in &req.headers {
        builder = builder.header(k.as_str(), v.as_str());
    }
    if let Some(b) = &req.body {
        builder = builder.body(b.clone());
    }
    let started = Instant::now();
    let resp = builder.send().map_err(describe_error)?;
    let status = resp.status();
    let final_url = resp.url().to_string();
    let headers = resp
        .headers()
        .iter()
        .map(|(k, v)| {
            (
                k.to_string(),
                String::from_utf8_lossy(v.as_bytes()).into_owned(),
            )
        })
        .collect();
    let bytes = resp.bytes().map_err(describe_error)?;
    let elapsed_ms = started.elapsed().as_millis();
    Ok(ResponseData {
        status: status.as_u16(),
        reason: status.canonical_reason().unwrap_or("").to_owned(),
        elapsed_ms,
        size_bytes: bytes.len(),
        headers,
        body: String::from_utf8_lossy(&bytes).into_owned(),
        final_url,
        sent: req.summary(),
    })
}

fn describe_error(e: reqwest::Error) -> String {
    let kind = if e.is_timeout() {
        "Zaman aşımı"
    } else if e.is_connect() {
        "Bağlantı kurulamadı"
    } else if e.is_builder() {
        "Geçersiz istek (URL'yi kontrol edin)"
    } else if e.is_redirect() {
        "Yönlendirme hatası"
    } else {
        "İstek hatası"
    };
    // Kök nedeni de göster (ör. sertifika hatası).
    let mut detail = e.to_string();
    let mut src = std::error::Error::source(&e);
    while let Some(s) = src {
        detail.push_str(&format!("\n  ↳ {s}"));
        src = s.source();
    }
    format!("{kind}: {detail}")
}

/// Giriş isteğini hazırlar (kullanıcı adı/parolanın gövdeye konduğu istek).
pub fn prepare_login(
    login: &LoginConfig,
    username: &str,
    password: &str,
    vars: &[KeyValue],
) -> PreparedRequest {
    let s = |t: &str| substitute(t, vars);
    let mut fields: Vec<(String, String)> = vec![
        (s(&login.username_field), s(username)),
        (s(&login.password_field), s(password)),
    ];
    fields.extend(
        login
            .extra_fields
            .iter()
            .filter(|f| f.is_active())
            .map(|f| (s(&f.key), s(&f.value))),
    );
    let (content_type, body) = match login.format {
        LoginFormat::Json => {
            let map: serde_json::Map<String, serde_json::Value> = fields
                .into_iter()
                .map(|(k, v)| (k, serde_json::Value::String(v)))
                .collect();
            (
                "application/json",
                serde_json::Value::Object(map).to_string(),
            )
        }
        LoginFormat::Form => (
            "application/x-www-form-urlencoded",
            fields
                .iter()
                .map(|(k, v)| format!("{}={}", urlencoding::encode(k), urlencoding::encode(v)))
                .collect::<Vec<_>>()
                .join("&"),
        ),
    };
    PreparedRequest {
        method: login.method,
        url: normalize_url(&s(&login.url)),
        headers: vec![
            ("Content-Type".into(), content_type.into()),
            ("Accept".into(), "application/json".into()),
        ],
        body: Some(body.into_bytes()),
    }
}

/// Giriş yapar ve token'ı döndürür. Token bulunamasa da yanıt döner.
pub fn login(
    login: &LoginConfig,
    vars: &[KeyValue],
    settings: &Settings,
) -> (Result<String, String>, Option<ResponseData>) {
    if login.url.trim().is_empty() {
        return (Err("Giriş URL'si boş".into()), None);
    }
    let req = prepare_login(login, &login.username, &login.password, vars);
    match send_prepared(&req, settings) {
        Err(e) => (Err(e), None),
        Ok(resp) => {
            if !resp.is_success() {
                let msg = format!("Giriş başarısız: HTTP {} {}", resp.status, resp.reason);
                return (Err(msg), Some(resp));
            }
            (extract_token(&resp, &login.token_path), Some(resp))
        }
    }
}

/// Bir isteği gönderir. `LoginToken` türünde token yoksa önce giriş yapılır;
/// yeni alınan token ikinci değer olarak döner.
pub fn execute(
    spec: &RequestSpec,
    vars: &[KeyValue],
    settings: &Settings,
) -> (Result<ResponseData, String>, Option<String>) {
    if spec.url.trim().is_empty() {
        return (Err("URL boş".into()), None);
    }
    let mut spec_owned;
    let mut spec = spec;
    let mut new_token = None;
    if spec.auth.kind == AuthKind::LoginToken
        && substitute(&spec.auth.token, vars).trim().is_empty()
    {
        match login(&spec.auth.login, vars, settings) {
            (Ok(tok), _) => {
                spec_owned = spec.clone();
                spec_owned.auth.token = tok.clone();
                spec = &spec_owned;
                new_token = Some(tok);
            }
            (Err(e), _) => return (Err(format!("Otomatik giriş: {e}")), None),
        }
    }
    let req = prepare(spec, vars, &auth_for(spec, vars));
    (send_prepared(&req, settings), new_token)
}

// ---------------------------------------------------------------------------
// Kimlik doğrulama testi
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Expect {
    /// 2xx beklenir
    Success,
    /// 401 ya da 403 beklenir
    Rejected,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AuthCheck {
    pub name: String,
    pub expect: Expect,
    pub status: Option<u16>,
    pub elapsed_ms: u128,
    pub passed: bool,
    pub note: String,
}

fn judge(name: &str, expect: Expect, result: Result<ResponseData, String>) -> AuthCheck {
    match result {
        Err(e) => AuthCheck {
            name: name.into(),
            expect,
            status: None,
            elapsed_ms: 0,
            passed: false,
            note: e,
        },
        Ok(r) => {
            let passed = match expect {
                Expect::Success => r.is_success(),
                Expect::Rejected => r.status == 401 || r.status == 403,
            };
            let note = match (expect, passed) {
                (_, true) => "Beklendiği gibi".to_owned(),
                (Expect::Success, false) => "Geçerli kimlik bilgisi kabul edilmedi".to_owned(),
                (Expect::Rejected, false) if r.is_success() => {
                    "DİKKAT: kimlik doğrulama olmadan/yanlışla erişim verildi".to_owned()
                }
                (Expect::Rejected, false) => "401/403 yerine farklı bir kod döndü".to_owned(),
            };
            AuthCheck {
                name: name.into(),
                expect,
                status: Some(r.status),
                elapsed_ms: r.elapsed_ms,
                passed,
                note,
            }
        }
    }
}

fn tamper(token: &str) -> String {
    // Son karakteri değiştirerek imzası bozulmuş bir token üret.
    let mut chars: Vec<char> = token.chars().collect();
    match chars.last_mut() {
        Some(c) => *c = if *c == 'x' { 'y' } else { 'x' },
        None => chars.push('x'),
    }
    chars.into_iter().collect()
}

/// Seçili kimlik doğrulama türü için senaryoları çalıştırır:
/// kimlik bilgisi yok, yanlış kimlik bilgisi, doğru kimlik bilgisi.
pub fn run_auth_test(spec: &RequestSpec, vars: &[KeyValue], settings: &Settings) -> Vec<AuthCheck> {
    let mut checks = Vec::new();
    let send = |auth: AppliedAuth| -> Result<ResponseData, String> {
        let req = prepare(spec, vars, &auth);
        send_prepared(&req, settings)
    };

    if spec.url.trim().is_empty() {
        checks.push(judge("URL", Expect::Success, Err("URL boş".into())));
        return checks;
    }

    checks.push(judge(
        "Kimlik bilgisi olmadan",
        Expect::Rejected,
        send(AppliedAuth::None),
    ));

    let s = |t: &str| substitute(t, vars);
    let a = &spec.auth;
    match a.kind {
        AuthKind::None => {
            checks.push(judge(
                "Kimlik doğrulama türü seçilmedi",
                Expect::Success,
                Err("Kimlik Doğrulama sekmesinden bir tür seçin".into()),
            ));
        }
        AuthKind::Basic => {
            let user = s(&a.username);
            checks.push(judge(
                "Yanlış parola",
                Expect::Rejected,
                send(AppliedAuth::Header(
                    "Authorization".into(),
                    basic_value(&user, &format!("{}-yanlis", s(&a.password))),
                )),
            ));
            checks.push(judge(
                "Var olmayan kullanıcı",
                Expect::Rejected,
                send(AppliedAuth::Header(
                    "Authorization".into(),
                    basic_value("rest-helper-olmayan-kullanici", "parola"),
                )),
            ));
            checks.push(judge(
                "Doğru kullanıcı adı/parola",
                Expect::Success,
                send(auth_for(spec, vars)),
            ));
        }
        AuthKind::Bearer | AuthKind::LoginToken => {
            let mut token = s(&a.token);
            if a.kind == AuthKind::LoginToken {
                let bad = prepare_login(
                    &a.login,
                    &a.login.username,
                    &format!("{}-yanlis", s(&a.login.password)),
                    vars,
                );
                let bad_result = send_prepared(&bad, settings).map(|mut r| {
                    // Başarılı yanıt ama token yoksa da reddedilmiş sayılır.
                    if r.is_success() && extract_token(&r, &a.login.token_path).is_err() {
                        r.status = 401;
                    }
                    r
                });
                checks.push(judge("Giriş: yanlış parola", Expect::Rejected, bad_result));

                match login(&a.login, vars, settings) {
                    (Ok(t), resp) => {
                        checks.push(AuthCheck {
                            name: "Giriş: doğru parola, token alındı".into(),
                            expect: Expect::Success,
                            status: resp.as_ref().map(|r| r.status),
                            elapsed_ms: resp.as_ref().map(|r| r.elapsed_ms).unwrap_or(0),
                            passed: true,
                            note: format!("Token: {}", shorten(&t, 24)),
                        });
                        token = t;
                    }
                    (Err(e), resp) => {
                        checks.push(AuthCheck {
                            name: "Giriş: doğru parola".into(),
                            expect: Expect::Success,
                            status: resp.as_ref().map(|r| r.status),
                            elapsed_ms: resp.as_ref().map(|r| r.elapsed_ms).unwrap_or(0),
                            passed: false,
                            note: e,
                        });
                    }
                }
            }
            let prefix = s(&a.token_prefix);
            checks.push(judge(
                "Bozuk token",
                Expect::Rejected,
                send(AppliedAuth::Header(
                    "Authorization".into(),
                    token_value(&prefix, &tamper(token.trim())),
                )),
            ));
            checks.push(judge(
                "Rastgele token",
                Expect::Rejected,
                send(AppliedAuth::Header(
                    "Authorization".into(),
                    token_value(&prefix, "rest-helper-gecersiz-token"),
                )),
            ));
            if token.trim().is_empty() {
                checks.push(judge(
                    "Geçerli token",
                    Expect::Success,
                    Err("Token boş".into()),
                ));
            } else {
                checks.push(judge(
                    "Geçerli token",
                    Expect::Success,
                    send(AppliedAuth::Header(
                        "Authorization".into(),
                        token_value(&prefix, token.trim()),
                    )),
                ));
            }
        }
        AuthKind::ApiKey => {
            let name = s(&a.api_key_name);
            let wrong = format!("{}-yanlis", s(&a.api_key_value));
            let wrong_auth = if a.api_key_in_query {
                AppliedAuth::Query(name, wrong)
            } else {
                AppliedAuth::Header(name, wrong)
            };
            checks.push(judge(
                "Yanlış API anahtarı",
                Expect::Rejected,
                send(wrong_auth),
            ));
            checks.push(judge(
                "Doğru API anahtarı",
                Expect::Success,
                send(auth_for(spec, vars)),
            ));
        }
    }
    checks
}

pub fn shorten(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_owned()
    } else {
        let head: String = s.chars().take(max).collect();
        format!("{head}…")
    }
}

/// JWT ise başlık ve yük kısmını çözer (imza doğrulanmaz).
pub fn decode_jwt(token: &str) -> Option<String> {
    let token = token.trim();
    let token = token.strip_prefix("Bearer ").unwrap_or(token);
    let mut parts = token.split('.');
    let (h, p, _sig) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let dec = |s: &str| -> Option<serde_json::Value> {
        let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(s.trim_end_matches('='))
            .ok()?;
        serde_json::from_slice(&bytes).ok()
    };
    let header = dec(h)?;
    let payload = dec(p)?;
    let mut out = String::from("Başlık:\n");
    out.push_str(&serde_json::to_string_pretty(&header).ok()?);
    out.push_str("\n\nYük (payload):\n");
    out.push_str(&serde_json::to_string_pretty(&payload).ok()?);
    if let Some(exp) = payload.get("exp").and_then(|v| v.as_i64()) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let diff = exp - now;
        if diff > 0 {
            out.push_str(&format!("\n\nSüre: {} dk sonra doluyor", diff / 60));
        } else {
            out.push_str(&format!("\n\nSüre: {} dk önce DOLMUŞ", -diff / 60));
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn substitutes_variables() {
        let vars = vec![
            KeyValue::new("host", "localhost:8080"),
            KeyValue::new("id", "7"),
        ];
        assert_eq!(
            substitute("http://{{host}}/users/{{ id }}?x={{nope}}", &vars),
            "http://localhost:8080/users/7?x={{nope}}"
        );
        assert_eq!(
            substitute("açık {{ kapanmamış", &vars),
            "açık {{ kapanmamış"
        );
    }

    #[test]
    fn json_path_works() {
        let v: serde_json::Value =
            serde_json::from_str(r#"{"data":{"items":[{"jwt":"abc"}]},"access_token":"t"}"#)
                .unwrap();
        assert_eq!(json_path(&v, "access_token").unwrap(), "t");
        assert_eq!(json_path(&v, "data.items.0.jwt").unwrap(), "abc");
        assert_eq!(json_path(&v, "$.data.items.0.jwt").unwrap(), "abc");
        assert!(json_path(&v, "data.missing").is_none());
    }

    #[test]
    fn query_is_appended() {
        let pairs = vec![
            ("q".to_owned(), "a b".to_owned()),
            ("ç".to_owned(), "1".to_owned()),
        ];
        assert_eq!(
            append_query("http://x/y", &pairs),
            "http://x/y?q=a%20b&%C3%A7=1"
        );
        assert_eq!(
            append_query("http://x/y?z=1#f", &pairs[..1]),
            "http://x/y?z=1&q=a%20b#f"
        );
    }

    #[test]
    fn basic_header_is_correct() {
        let mut spec = RequestSpec {
            url: "example.com".into(),
            ..RequestSpec::default()
        };
        spec.auth.kind = AuthKind::Basic;
        spec.auth.username = "admin".into();
        spec.auth.password = "secret".into();
        let req = prepare(&spec, &[], &auth_for(&spec, &[]));
        assert_eq!(req.url, "http://example.com");
        assert!(
            req.headers
                .contains(&("Authorization".into(), "Basic YWRtaW46c2VjcmV0".into()))
        );
    }

    #[test]
    fn jwt_is_decoded() {
        // {"alg":"HS256","typ":"JWT"} . {"sub":"1"} . sig
        let t = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxIn0.c2ln";
        let out = decode_jwt(t).unwrap();
        assert!(out.contains("HS256") && out.contains("\"sub\""));
        assert!(decode_jwt("not-a-jwt").is_none());
    }
}
