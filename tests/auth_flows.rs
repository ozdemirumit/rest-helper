//! Demo sunucuya karşı uçtan uca testler.

#[path = "../examples/demo_server.rs"]
mod demo;

use rest_helper::core::*;

fn server() -> String {
    demo::spawn("127.0.0.1:0")
}

fn spec(url: String) -> RequestSpec {
    RequestSpec {
        url,
        ..RequestSpec::default()
    }
}

#[test]
fn plain_get_and_echo_body() {
    let base = server();
    let mut s = spec("{{base}}/echo".to_owned());
    s.method = Method::Post;
    s.body_kind = BodyKind::Json;
    s.body = r#"{"x":"{{val}}"}"#.into();
    s.params.push(KeyValue::new("q", "a b"));
    let vars = vec![KeyValue::new("base", &base), KeyValue::new("val", "42")];
    let (r, _) = execute(&s, &vars, &Settings::default());
    let r = r.unwrap();
    assert_eq!(r.status, 200);
    let v: serde_json::Value = serde_json::from_str(&r.body).unwrap();
    assert_eq!(v["method"], "POST");
    assert_eq!(v["body"], r#"{"x":"42"}"#);
    assert_eq!(v["url"], "/echo?q=a%20b");
}

#[test]
fn basic_auth_test_passes() {
    let base = server();
    let mut s = spec(format!("{base}/basic"));
    s.auth.kind = AuthKind::Basic;
    s.auth.username = demo::USER.into();
    s.auth.password = demo::PASS.into();
    let checks = run_auth_test(&s, &[], &Settings::default());
    assert_eq!(checks.len(), 4);
    assert!(checks.iter().all(|c| c.passed), "{checks:#?}");
}

#[test]
fn login_token_flow() {
    let base = server();
    let mut s = spec(format!("{base}/me"));
    s.auth.kind = AuthKind::LoginToken;
    s.auth.login.url = format!("{base}/login");
    s.auth.login.username = demo::USER.into();
    s.auth.login.password = demo::PASS.into();

    // Token yokken execute önce giriş yapmalı.
    let (r, tok) = execute(&s, &[], &Settings::default());
    assert_eq!(r.unwrap().status, 200);
    assert_eq!(tok.as_deref(), Some(demo::TOKEN));

    // Form biçimiyle giriş de çalışmalı.
    s.auth.login.format = LoginFormat::Form;
    let (t, _) = login(&s.auth.login, &[], &Settings::default());
    assert_eq!(t.unwrap(), demo::TOKEN);

    let checks = run_auth_test(&s, &[], &Settings::default());
    assert!(checks.iter().all(|c| c.passed), "{checks:#?}");
    assert_eq!(checks.len(), 6);
}

#[test]
fn wrong_login_is_reported() {
    let base = server();
    let mut l = LoginConfig {
        url: format!("{base}/login"),
        ..LoginConfig::default()
    };
    l.username = "admin".into();
    l.password = "yanlis".into();
    let (t, resp) = login(&l, &[], &Settings::default());
    assert!(t.unwrap_err().contains("401"));
    assert_eq!(resp.unwrap().status, 401);
}

#[test]
fn api_key_header_and_query() {
    let base = server();
    let mut s = spec(format!("{base}/apikey"));
    s.auth.kind = AuthKind::ApiKey;
    s.auth.api_key_value = demo::API_KEY.into();
    assert!(
        run_auth_test(&s, &[], &Settings::default())
            .iter()
            .all(|c| c.passed)
    );
    s.auth.api_key_in_query = true;
    s.auth.api_key_name = "api_key".into();
    assert!(
        run_auth_test(&s, &[], &Settings::default())
            .iter()
            .all(|c| c.passed)
    );
}

#[test]
fn insecure_endpoint_is_flagged() {
    let base = server();
    let mut s = spec(format!("{base}/public"));
    s.auth.kind = AuthKind::Bearer;
    s.auth.token = "anything".into();
    let checks = run_auth_test(&s, &[], &Settings::default());
    // Kimlik doğrulamasız erişim 200 döndüğü için ilk kontrol başarısız olmalı.
    assert!(!checks[0].passed);
    assert!(checks[0].note.contains("DİKKAT"));
}

#[test]
fn connection_error_is_readable() {
    let s = spec("http://127.0.0.1:1/".into());
    let (r, _) = execute(&s, &[], &Settings::default());
    assert!(r.unwrap_err().starts_with("Bağlantı kurulamadı"));
}
