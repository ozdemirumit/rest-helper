//! egui arayüzü.

use eframe::egui::{self, Color32, RichText};
use rest_helper::core::{self, *};
use serde::{Deserialize, Serialize};
use std::sync::mpsc::{Receiver, channel};

const STORAGE_KEY: &str = "rest-helper-state";
const HISTORY_LIMIT: usize = 100;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
enum ReqTab {
    #[default]
    Params,
    Headers,
    Body,
    Auth,
    AuthTest,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
enum RespTab {
    #[default]
    Body,
    Headers,
    Sent,
    Raw,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
enum SideTab {
    #[default]
    Saved,
    History,
    Variables,
}

#[derive(Clone, Serialize, Deserialize)]
struct HistoryEntry {
    spec: RequestSpec,
    status: Option<u16>,
    elapsed_ms: u128,
}

/// Kalıcı olarak saklanan durum.
#[derive(Serialize, Deserialize)]
#[serde(default)]
struct State {
    current: RequestSpec,
    saved: Vec<RequestSpec>,
    history: Vec<HistoryEntry>,
    vars: Vec<KeyValue>,
    settings: Settings,
    req_tab: ReqTab,
    resp_tab: RespTab,
    side_tab: SideTab,
    /// Kaydedilen isteklerde parolaları/token'ları da sakla.
    persist_secrets: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            current: RequestSpec {
                url: "{{base}}/public".into(),
                ..RequestSpec::default()
            },
            saved: example_requests(),
            history: Vec::new(),
            vars: vec![KeyValue::new("base", "http://127.0.0.1:8088")],
            settings: Settings::default(),
            req_tab: ReqTab::Params,
            resp_tab: RespTab::Body,
            side_tab: SideTab::Saved,
            persist_secrets: false,
        }
    }
}

/// İlk açılışta gelen, demo sunucuyla çalışan örnek istekler.
fn example_requests() -> Vec<RequestSpec> {
    let mut list = Vec::new();

    list.push(RequestSpec {
        name: "Herkese açık GET".into(),
        url: "{{base}}/public".into(),
        ..RequestSpec::default()
    });

    let mut basic = RequestSpec {
        name: "Basic auth".into(),
        url: "{{base}}/basic".into(),
        ..RequestSpec::default()
    };
    basic.auth.kind = AuthKind::Basic;
    basic.auth.username = "admin".into();
    basic.auth.password = "secret".into();
    list.push(basic);

    let mut login = RequestSpec {
        name: "Giriş + token ile /me".into(),
        url: "{{base}}/me".into(),
        ..RequestSpec::default()
    };
    login.auth.kind = AuthKind::LoginToken;
    login.auth.login.url = "{{base}}/login".into();
    login.auth.login.username = "admin".into();
    login.auth.login.password = "secret".into();
    list.push(login);

    let mut bearer = RequestSpec {
        name: "Bearer {{token}}".into(),
        url: "{{base}}/me".into(),
        ..RequestSpec::default()
    };
    bearer.auth.kind = AuthKind::Bearer;
    bearer.auth.token = "{{token}}".into();
    list.push(bearer);

    let mut key = RequestSpec {
        name: "API anahtarı".into(),
        url: "{{base}}/apikey".into(),
        ..RequestSpec::default()
    };
    key.auth.kind = AuthKind::ApiKey;
    key.auth.api_key_value = "demo-key-123".into();
    list.push(key);

    list.push(RequestSpec {
        name: "Echo POST (JSON)".into(),
        method: Method::Post,
        url: "{{base}}/echo".into(),
        body_kind: BodyKind::Json,
        body: "{\n  \"mesaj\": \"merhaba\",\n  \"sayi\": 42\n}".into(),
        ..RequestSpec::default()
    });

    list
}

fn strip_secrets(spec: &mut RequestSpec) {
    let a = &mut spec.auth;
    let is_var = |s: &str| s.trim().starts_with("{{");
    if !is_var(&a.password) {
        a.password.clear();
    }
    if !is_var(&a.token) {
        a.token.clear();
    }
    if !is_var(&a.login.password) {
        a.login.password.clear();
    }
}

#[allow(clippy::large_enum_variant)]
enum Job {
    Send(RequestSpec),
    Login,
    AuthTest,
}

#[allow(clippy::large_enum_variant)]
enum Outcome {
    Sent {
        spec: RequestSpec,
        result: Result<ResponseData, String>,
        new_token: Option<String>,
    },
    Login {
        result: Result<String, String>,
        response: Option<ResponseData>,
    },
    AuthTest(Vec<AuthCheck>),
}

pub struct RestHelperApp {
    state: State,
    pending: Option<(Job, Receiver<Outcome>)>,
    response: Option<Result<ResponseData, String>>,
    login_status: Option<Result<String, String>>,
    auth_checks: Vec<AuthCheck>,
    show_password: bool,
    show_settings: bool,
    show_help: bool,
    show_curl: bool,
    curl_text: String,
    curl_error: Option<String>,
    toast: Option<(String, f64)>,
    selected_saved: Option<usize>,
    filter: String,
    demo: Option<Result<String, String>>,
    focus_url: bool,
}

impl RestHelperApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let state: State = cc
            .storage
            .and_then(|s| eframe::get_value(s, STORAGE_KEY))
            .unwrap_or_default();
        apply_style(&cc.egui_ctx);
        Self {
            state,
            pending: None,
            response: None,
            login_status: None,
            auth_checks: Vec::new(),
            show_password: false,
            show_settings: false,
            show_help: false,
            show_curl: false,
            curl_text: String::new(),
            curl_error: None,
            toast: None,
            selected_saved: None,
            filter: String::new(),
            demo: None,
            focus_url: true,
        }
    }

    fn busy(&self) -> bool {
        self.pending.is_some()
    }

    fn new_request(&mut self) {
        self.state.current = RequestSpec::default();
        self.response = None;
        self.auth_checks.clear();
        self.login_status = None;
        self.selected_saved = None;
        self.focus_url = true;
    }

    fn load_spec(&mut self, spec: RequestSpec, saved_index: Option<usize>) {
        self.state.current = spec;
        self.selected_saved = saved_index;
        self.auth_checks.clear();
        self.login_status = None;
    }

    /// Geçerli isteğin kayıtlı halinden farklı olup olmadığı.
    fn is_dirty(&self) -> bool {
        match self.selected_saved.and_then(|i| self.state.saved.get(i)) {
            Some(s) => {
                // Giriş ile alınan token değişiklik sayılmaz.
                let mut cur = self.state.current.clone();
                cur.auth.token = s.auth.token.clone();
                *s != cur
            }
            None => true,
        }
    }

    fn save_current(&mut self, as_new: bool, now: f64) {
        let mut spec = self.state.current.clone();
        match self.selected_saved {
            Some(i) if !as_new && i < self.state.saved.len() => {
                self.state.saved[i] = spec;
                self.notify("Kaydedildi", now);
            }
            _ => {
                if as_new && self.state.saved.iter().any(|s| s.name == spec.name) {
                    spec.name = format!("{} (kopya)", spec.name);
                    self.state.current.name = spec.name.clone();
                }
                self.state.saved.push(spec);
                self.selected_saved = Some(self.state.saved.len() - 1);
                self.state.side_tab = SideTab::Saved;
                self.notify("Kayıtlı isteklere eklendi", now);
            }
        }
    }

    fn start_demo(&mut self, now: f64) {
        let result = rest_helper::demo::try_spawn(rest_helper::demo::DEFAULT_ADDR).map_err(|e| {
            if e.to_lowercase().contains("in use") || e.contains("10048") || e.contains("98") {
                "8088 portu kullanımda: demo sunucu zaten çalışıyor olabilir.".to_owned()
            } else {
                e
            }
        });
        if let Ok(base) = &result {
            core::set_var(&mut self.state.vars, "base", base);
            self.notify("Demo sunucu başladı: kullanıcı admin, parola secret", now);
        }
        self.demo = Some(result);
    }

    fn import_curl(&mut self, text: &str, now: f64) -> Result<(), String> {
        let spec = core::parse_curl(text)?;
        self.load_spec(spec, None);
        self.response = None;
        self.notify("cURL komutu içe aktarıldı", now);
        Ok(())
    }

    fn send_current(&mut self, ctx: &egui::Context) {
        let spec = self.state.current.clone();
        self.spawn(ctx, Job::Send(spec));
    }

    fn handle_shortcuts(&mut self, ui: &mut egui::Ui, now: f64) {
        use egui::{Key, Modifiers};
        let (send, save, new, url, help, curl) = ui.input_mut(|i| {
            (
                i.consume_key(Modifiers::COMMAND, Key::Enter),
                i.consume_key(Modifiers::COMMAND, Key::S),
                i.consume_key(Modifiers::COMMAND, Key::N),
                i.consume_key(Modifiers::COMMAND, Key::L),
                i.consume_key(Modifiers::NONE, Key::F1),
                i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::V),
            )
        });
        if send {
            self.send_current(ui.ctx());
        }
        if save {
            self.save_current(false, now);
        }
        if new {
            self.new_request();
        }
        if url {
            self.focus_url = true;
        }
        if help {
            self.show_help = !self.show_help;
        }
        if curl {
            self.show_curl = true;
        }
    }

    fn spawn(&mut self, ctx: &egui::Context, job: Job) {
        if self.busy() {
            return;
        }
        let (tx, rx) = channel();
        let spec = match &job {
            Job::Send(s) => s.clone(),
            _ => self.state.current.clone(),
        };
        let vars = self.state.vars.clone();
        let settings = self.state.settings.clone();
        let ctx = ctx.clone();
        let kind = match &job {
            Job::Send(_) => 0,
            Job::Login => 1,
            Job::AuthTest => 2,
        };
        std::thread::spawn(move || {
            let outcome = match kind {
                0 => {
                    let (result, new_token) = core::execute(&spec, &vars, &settings);
                    Outcome::Sent {
                        spec,
                        result,
                        new_token,
                    }
                }
                1 => {
                    let (result, response) = core::login(&spec.auth.login, &vars, &settings);
                    Outcome::Login { result, response }
                }
                _ => Outcome::AuthTest(core::run_auth_test(&spec, &vars, &settings)),
            };
            let _ = tx.send(outcome);
            ctx.request_repaint();
        });
        self.pending = Some((job, rx));
    }

    fn poll(&mut self, now: f64) {
        let Some((_, rx)) = &self.pending else { return };
        let Ok(outcome) = rx.try_recv() else { return };
        self.pending = None;
        match outcome {
            Outcome::Sent {
                spec,
                result,
                new_token,
            } => {
                if let Some(tok) = new_token {
                    self.store_token(&tok);
                    self.notify("Otomatik giriş yapıldı, token alındı", now);
                }
                let (status, elapsed_ms) = match &result {
                    Ok(r) => (Some(r.status), r.elapsed_ms),
                    Err(_) => (None, 0),
                };
                let mut spec = spec;
                if !self.state.persist_secrets {
                    strip_secrets(&mut spec);
                }
                self.state.history.insert(
                    0,
                    HistoryEntry {
                        spec,
                        status,
                        elapsed_ms,
                    },
                );
                self.state.history.truncate(HISTORY_LIMIT);
                self.response = Some(result);
            }
            Outcome::Login { result, response } => {
                if let Ok(tok) = &result {
                    self.store_token(tok);
                    self.notify("Token alındı ve {{token}} değişkenine yazıldı", now);
                }
                self.login_status = Some(result);
                if let Some(r) = response {
                    self.response = Some(Ok(r));
                }
            }
            Outcome::AuthTest(checks) => {
                let failed = checks.iter().filter(|c| !c.passed).count();
                self.notify(
                    &if failed == 0 {
                        "Tüm kimlik doğrulama kontrolleri geçti".to_owned()
                    } else {
                        format!("{failed} kontrol başarısız")
                    },
                    now,
                );
                self.auth_checks = checks;
            }
        }
    }

    fn store_token(&mut self, tok: &str) {
        // Token değişken olarak tutulmuyorsa doğrudan alana yaz.
        if !self.state.current.auth.token.trim().starts_with("{{") {
            self.state.current.auth.token = tok.to_owned();
        }
        core::set_var(&mut self.state.vars, "token", tok);
    }

    fn notify(&mut self, msg: &str, now: f64) {
        self.toast = Some((msg.to_owned(), now + 3.0));
    }

    // -----------------------------------------------------------------------
    // Paneller
    // -----------------------------------------------------------------------

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let now = ui.input(|i| i.time);
        ui.horizontal(|ui| {
            ui.heading(RichText::new("⚡ rest-helper").strong());
            ui.separator();
            if ui
                .button("➕ Yeni")
                .on_hover_text("Boş bir istek aç (Ctrl+N)")
                .clicked()
            {
                self.new_request();
            }
            if ui
                .button("📥 cURL yapıştır")
                .on_hover_text(
                    "Tarayıcıdan ya da dokümantasyondan kopyaladığınız bir curl komutunu isteğe çevirir (Ctrl+Shift+V).\nİpucu: curl komutunu doğrudan URL kutusuna da yapıştırabilirsiniz.",
                )
                .clicked()
            {
                self.show_curl = true;
            }
            match &self.demo {
                Some(Ok(base)) => {
                    ui.label(
                        RichText::new(format!("✔ Demo sunucu: {base}"))
                            .color(Color32::from_rgb(80, 170, 110)),
                    )
                    .on_hover_text("Kullanıcı: admin, parola: secret, API anahtarı: demo-key-123");
                }
                _ => {
                    if ui
                        .button("▶ Demo sunucuyu başlat")
                        .on_hover_text(
                            "Denemeler için uygulamanın içinde küçük bir test sunucusu açar (127.0.0.1:8088).\nKullanıcı: admin, parola: secret",
                        )
                        .clicked()
                    {
                        self.start_demo(now);
                    }
                }
            }
            ui.separator();
            ui.toggle_value(&mut self.show_settings, "⚙ Ayarlar");
            ui.toggle_value(&mut self.show_help, "❓ Yardım")
                .on_hover_text("F1");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                egui::widgets::global_theme_preference_buttons(ui);
                if let Some((msg, _)) = &self.toast {
                    ui.label(RichText::new(msg).color(Color32::from_rgb(80, 170, 110)));
                }
            });
        });
        if let Some(Err(e)) = &self.demo {
            ui.colored_label(Color32::from_rgb(230, 150, 60), e);
        }
        if self.show_settings {
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.label("Zaman aşımı (sn):");
                ui.add(egui::DragValue::new(&mut self.state.settings.timeout_secs).range(1..=600));
                ui.checkbox(
                    &mut self.state.settings.follow_redirects,
                    "Yönlendirmeleri izle",
                );
                ui.checkbox(
                    &mut self.state.settings.accept_invalid_certs,
                    "Geçersiz TLS sertifikalarını kabul et",
                )
                .on_hover_text(
                    "Kendinden imzalı sertifikalı test sunucuları için. Üretimde kapatın.",
                );
                ui.checkbox(
                    &mut self.state.persist_secrets,
                    "Parola/token'ları geçmişe kaydet",
                );
                ui.label("Yazı boyutu:");
                if ui.small_button("A−").on_hover_text("Ctrl + -").clicked() {
                    let z = ui.ctx().zoom_factor();
                    ui.ctx().set_zoom_factor((z - 0.1).max(0.6));
                }
                if ui.small_button("A+").on_hover_text("Ctrl + +").clicked() {
                    let z = ui.ctx().zoom_factor();
                    ui.ctx().set_zoom_factor((z + 0.1).min(2.5));
                }
            });
        }
    }

    fn side_panel(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.state.side_tab, SideTab::Saved, "📁 Kayıtlı");
            ui.selectable_value(&mut self.state.side_tab, SideTab::History, "🕘 Geçmiş");
            ui.selectable_value(
                &mut self.state.side_tab,
                SideTab::Variables,
                "🔤 Değişkenler",
            );
        });
        ui.separator();
        if self.state.side_tab != SideTab::Variables {
            ui.add(
                egui::TextEdit::singleline(&mut self.filter)
                    .hint_text("🔍 Ara (ad ya da URL)")
                    .desired_width(f32::INFINITY),
            );
            ui.add_space(4.0);
        }
        match self.state.side_tab {
            SideTab::Saved => self.saved_list(ui),
            SideTab::History => self.history_list(ui),
            SideTab::Variables => {
                ui.label(
                    RichText::new(
                        "Sık kullandığınız değerleri (sunucu adresi, token…) burada tanımlayın, \
                         URL, başlık, gövde ve kimlik alanlarında {{ad}} yazarak kullanın.\n\
                         Örn. base = https://api.ornek.com  →  {{base}}/kullanicilar",
                    )
                    .weak(),
                );
                ui.add_space(4.0);
                egui::ScrollArea::vertical().show(ui, |ui| {
                    kv_editor(ui, "vars", &mut self.state.vars, true);
                });
            }
        }
    }

    fn matches_filter(&self, s: &RequestSpec) -> bool {
        let f = self.filter.trim().to_lowercase();
        f.is_empty() || s.name.to_lowercase().contains(&f) || s.url.to_lowercase().contains(&f)
    }

    fn saved_list(&mut self, ui: &mut egui::Ui) {
        let now = ui.input(|i| i.time);
        ui.horizontal(|ui| {
            if ui
                .button("💾 Kaydet")
                .on_hover_text("Geçerli isteği kaydet; listeden açılmışsa onu günceller (Ctrl+S)")
                .clicked()
            {
                self.save_current(false, now);
            }
            if ui
                .button("Farklı kaydet")
                .on_hover_text("Geçerli isteği listeye yeni bir kayıt olarak ekle")
                .clicked()
            {
                self.save_current(true, now);
            }
        });
        ui.add_space(4.0);
        let mut load = None;
        let mut delete = None;
        let mut duplicate = None;
        let mut move_up = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            if self.state.saved.is_empty() {
                ui.label(
                    RichText::new("Henüz kayıtlı istek yok. Bir istek hazırlayıp Ctrl+S'ye basın.")
                        .weak(),
                );
                if ui.button("Örnek istekleri ekle").clicked() {
                    self.state.saved.extend(example_requests());
                }
            }
            for (i, s) in self.state.saved.iter().enumerate() {
                if !self.matches_filter(s) {
                    continue;
                }
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{:<6}", s.method.as_str()))
                            .monospace()
                            .color(method_color(s.method)),
                    );
                    let resp = ui.selectable_label(self.selected_saved == Some(i), &s.name);
                    if resp.clicked() {
                        load = Some(i);
                    }
                    resp.on_hover_text(&s.url).context_menu(|ui| {
                        if ui.button("Kopyasını oluştur").clicked() {
                            duplicate = Some(i);
                        }
                        if i > 0 && ui.button("Yukarı taşı").clicked() {
                            move_up = Some(i);
                        }
                        if ui.button("Sil").clicked() {
                            delete = Some(i);
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .small_button("🗑")
                            .on_hover_text("Sil (sağ tıkla: diğer seçenekler)")
                            .clicked()
                        {
                            delete = Some(i);
                        }
                    });
                });
            }
        });
        if let Some(i) = load {
            let spec = self.state.saved[i].clone();
            self.load_spec(spec, Some(i));
        }
        if let Some(i) = duplicate {
            let mut s = self.state.saved[i].clone();
            s.name = format!("{} (kopya)", s.name);
            self.state.saved.insert(i + 1, s);
            self.selected_saved = None;
        }
        if let Some(i) = move_up {
            self.state.saved.swap(i, i - 1);
            self.selected_saved = None;
        }
        if let Some(i) = delete {
            self.state.saved.remove(i);
            self.selected_saved = None;
        }
    }

    fn history_list(&mut self, ui: &mut egui::Ui) {
        if self.state.history.is_empty() {
            ui.label(RichText::new("Gönderdiğiniz istekler burada listelenir.").weak());
            return;
        }
        if ui.button("Geçmişi temizle").clicked() {
            self.state.history.clear();
        }
        let mut load = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            for (i, h) in self.state.history.iter().enumerate() {
                if !self.matches_filter(&h.spec) {
                    continue;
                }
                ui.horizontal(|ui| {
                    match h.status {
                        Some(code) => ui.label(
                            RichText::new(code.to_string())
                                .color(status_color(code))
                                .monospace(),
                        ),
                        None => ui.label(RichText::new("ERR").color(Color32::RED).monospace()),
                    };
                    let text = format!("{} {}", h.spec.method.as_str(), h.spec.url);
                    if ui
                        .selectable_label(false, RichText::new(shorten(&text, 48)).monospace())
                        .on_hover_text(format!(
                            "{text}\n{} ms\nTıklayınca isteği yeniden açar",
                            h.elapsed_ms
                        ))
                        .clicked()
                    {
                        load = Some(i);
                    }
                });
            }
        });
        if let Some(i) = load {
            let spec = self.state.history[i].spec.clone();
            self.load_spec(spec, None);
        }
    }

    fn request_line(&mut self, ui: &mut egui::Ui) {
        let now = ui.input(|i| i.time);
        ui.horizontal(|ui| {
            ui.label("Ad:");
            ui.add(egui::TextEdit::singleline(&mut self.state.current.name).desired_width(240.0));
            if self.selected_saved.is_some() && self.is_dirty() {
                ui.label(
                    RichText::new("✏ kaydedilmemiş değişiklik")
                        .color(Color32::from_rgb(230, 150, 60)),
                )
                .on_hover_text("Ctrl+S ile kaydedin");
            }
        });
        ui.add_space(4.0);
        let mut send = false;
        ui.horizontal(|ui| {
            let m = &mut self.state.current.method;
            egui::ComboBox::from_id_salt("method")
                .width(90.0)
                .selected_text(RichText::new(m.as_str()).strong().color(method_color(*m)))
                .show_ui(ui, |ui| {
                    for opt in Method::ALL {
                        ui.selectable_value(
                            m,
                            opt,
                            RichText::new(opt.as_str()).color(method_color(opt)),
                        );
                    }
                });
            let send_w = 100.0;
            let resp = ui.add(
                egui::TextEdit::singleline(&mut self.state.current.url)
                    .id_salt("url")
                    .hint_text("Adres yazın ya da curl komutu yapıştırın…")
                    .desired_width(ui.available_width() - send_w - 8.0)
                    .font(egui::TextStyle::Monospace),
            );
            if self.focus_url {
                resp.request_focus();
                self.focus_url = false;
            }
            let pasted = ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Paste(_))));
            if resp.changed() && pasted && core::looks_like_curl(&self.state.current.url) {
                let text = self.state.current.url.clone();
                if let Err(e) = self.import_curl(&text, now) {
                    self.notify(&format!("cURL okunamadı: {e}"), now);
                }
            }
            if resp.lost_focus() {
                if core::split_query_into_params(&mut self.state.current) {
                    self.notify("URL'deki ?parametreler Parametreler sekmesine taşındı", now);
                }
                if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    send = true;
                }
            }
            ui.add_enabled_ui(!self.busy(), |ui| {
                let btn =
                    egui::Button::new(RichText::new("Gönder ▶").strong().color(Color32::WHITE))
                        .fill(Color32::from_rgb(40, 110, 200))
                        .min_size(egui::vec2(send_w, 26.0));
                if ui
                    .add(btn)
                    .on_hover_text("Enter ya da Ctrl+Enter")
                    .clicked()
                {
                    send = true;
                }
            });
        });
        // Tanımsız değişken uyarısı
        let cur = &self.state.current;
        let mut all_text = cur.url.clone();
        for kv in cur
            .params
            .iter()
            .chain(&cur.headers)
            .filter(|k| k.is_active())
        {
            all_text.push_str(&kv.key);
            all_text.push_str(&kv.value);
        }
        if cur.body_kind != BodyKind::None {
            all_text.push_str(&cur.body);
        }
        let missing = core::missing_vars(&all_text, &self.state.vars);
        if !missing.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(
                    Color32::from_rgb(230, 150, 60),
                    format!(
                        "⚠ Tanımsız değişken: {}",
                        missing
                            .iter()
                            .map(|m| format!("{{{{{m}}}}}"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                );
                if ui.small_button("Değişkenlere ekle").clicked() {
                    for m in &missing {
                        self.state.vars.push(KeyValue::new(m, ""));
                    }
                    self.state.side_tab = SideTab::Variables;
                }
            });
        }
        if send {
            self.send_current(ui.ctx());
        }
    }

    fn request_tabs(&mut self, ui: &mut egui::Ui) {
        let cur = &self.state.current;
        let n_params = cur.params.iter().filter(|p| p.is_active()).count();
        let n_headers = cur.headers.iter().filter(|p| p.is_active()).count();
        let tab_label = |name: &str, n: usize| {
            if n > 0 {
                format!("{name} ({n})")
            } else {
                name.to_owned()
            }
        };
        let auth_name = auth_kind_short(cur.auth.kind);
        ui.horizontal_wrapped(|ui| {
            let t = &mut self.state.req_tab;
            ui.selectable_value(t, ReqTab::Params, tab_label("Parametreler", n_params));
            ui.selectable_value(t, ReqTab::Headers, tab_label("Başlıklar", n_headers));
            ui.selectable_value(t, ReqTab::Body, "Gövde");
            ui.selectable_value(t, ReqTab::Auth, format!("🔐 Kimlik ({auth_name})"));
            ui.selectable_value(t, ReqTab::AuthTest, "🛡 Kimlik testi");
        });
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("req_scroll")
            .auto_shrink([false, true])
            .show(ui, |ui| match self.state.req_tab {
                ReqTab::Params => {
                    ui.label(RichText::new("Sorgu parametreleri URL'nin sonuna eklenir.").weak());
                    kv_editor(ui, "params", &mut self.state.current.params, false);
                }
                ReqTab::Headers => {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Hızlı ekle:").weak());
                        for (k, v) in [
                            ("Accept", "application/json"),
                            ("Content-Type", "application/json"),
                            ("Cache-Control", "no-cache"),
                        ] {
                            if ui.small_button(k).clicked() {
                                self.state.current.headers.push(KeyValue::new(k, v));
                            }
                        }
                    });
                    kv_editor(ui, "headers", &mut self.state.current.headers, false);
                }
                ReqTab::Body => self.body_editor(ui),
                ReqTab::Auth => self.auth_editor(ui),
                ReqTab::AuthTest => self.auth_test_view(ui),
            });
    }

    fn body_editor(&mut self, ui: &mut egui::Ui) {
        let cur = &mut self.state.current;
        ui.horizontal(|ui| {
            ui.radio_value(&mut cur.body_kind, BodyKind::None, "Yok");
            ui.radio_value(&mut cur.body_kind, BodyKind::Json, "JSON");
            ui.radio_value(&mut cur.body_kind, BodyKind::Text, "Metin");
            ui.radio_value(&mut cur.body_kind, BodyKind::Form, "Form (urlencoded)");
        });
        match cur.body_kind {
            BodyKind::None => {
                ui.label(RichText::new("Bu istek gövde göndermez.").weak());
            }
            BodyKind::Form => kv_editor(ui, "form", &mut cur.form, false),
            BodyKind::Json | BodyKind::Text => {
                if cur.body_kind == BodyKind::Json {
                    ui.horizontal(|ui| {
                        if ui.small_button("Biçimlendir").clicked()
                            && let Ok(v) = serde_json::from_str::<serde_json::Value>(&cur.body)
                        {
                            cur.body = serde_json::to_string_pretty(&v).unwrap_or_default();
                        }
                        if ui.small_button("Sıkıştır").clicked()
                            && let Ok(v) = serde_json::from_str::<serde_json::Value>(&cur.body)
                        {
                            cur.body = v.to_string();
                        }
                        if !cur.body.trim().is_empty() {
                            // {{değişken}} içeren gövdeleri boş değişkenle doğrula.
                            let probe = core::substitute(&cur.body, &self.state.vars);
                            match serde_json::from_str::<serde_json::Value>(&probe) {
                                Ok(_) => ui.label(
                                    RichText::new("✔ geçerli JSON")
                                        .color(Color32::from_rgb(80, 170, 110)),
                                ),
                                Err(e) => ui.label(
                                    RichText::new(format!("✖ {e}"))
                                        .color(Color32::from_rgb(220, 120, 60)),
                                ),
                            };
                        }
                    });
                }
                ui.add(
                    egui::TextEdit::multiline(&mut cur.body)
                        .code_editor()
                        .desired_rows(10)
                        .desired_width(f32::INFINITY),
                );
            }
        }
    }

    fn auth_editor(&mut self, ui: &mut egui::Ui) {
        let show_pw = &mut self.show_password;
        let a = &mut self.state.current.auth;
        ui.horizontal(|ui| {
            ui.label("Tür:");
            egui::ComboBox::from_id_salt("auth_kind")
                .width(220.0)
                .selected_text(auth_kind_label(a.kind))
                .show_ui(ui, |ui| {
                    for k in [
                        AuthKind::None,
                        AuthKind::Basic,
                        AuthKind::Bearer,
                        AuthKind::ApiKey,
                        AuthKind::LoginToken,
                    ] {
                        ui.selectable_value(&mut a.kind, k, auth_kind_label(k))
                            .on_hover_text(auth_kind_help(k));
                    }
                });
        });
        ui.label(RichText::new(auth_kind_help(a.kind)).weak());
        ui.add_space(6.0);
        let mut do_login = false;
        egui::Grid::new("auth_grid")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| match a.kind {
                AuthKind::None => {
                    ui.label(RichText::new("Kimlik doğrulama eklenmez.").weak());
                    ui.end_row();
                }
                AuthKind::Basic => {
                    ui.label("Kullanıcı adı");
                    ui.text_edit_singleline(&mut a.username);
                    ui.end_row();
                    ui.label("Parola");
                    password_field(ui, &mut a.password, show_pw);
                    ui.end_row();
                }
                AuthKind::Bearer => {
                    ui.label("Token");
                    ui.add(
                        egui::TextEdit::singleline(&mut a.token)
                            .hint_text("eyJhbGciOi…  ya da  {{token}}")
                            .desired_width(420.0),
                    );
                    ui.end_row();
                    ui.label("Ön ek");
                    ui.add(egui::TextEdit::singleline(&mut a.token_prefix).desired_width(120.0))
                        .on_hover_text("Authorization: <ön ek> <token>. Boş bırakılırsa yalnızca token gönderilir.");
                    ui.end_row();
                }
                AuthKind::ApiKey => {
                    ui.label("Ad");
                    ui.text_edit_singleline(&mut a.api_key_name);
                    ui.end_row();
                    ui.label("Değer");
                    password_field(ui, &mut a.api_key_value, show_pw);
                    ui.end_row();
                    ui.label("Konum");
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut a.api_key_in_query, false, "Başlık");
                        ui.radio_value(&mut a.api_key_in_query, true, "Sorgu parametresi");
                    });
                    ui.end_row();
                }
                AuthKind::LoginToken => {
                    let l = &mut a.login;
                    ui.label("Giriş URL'si");
                    ui.horizontal(|ui| {
                        egui::ComboBox::from_id_salt("login_method")
                            .width(70.0)
                            .selected_text(l.method.as_str())
                            .show_ui(ui, |ui| {
                                for m in [Method::Post, Method::Put, Method::Get] {
                                    ui.selectable_value(&mut l.method, m, m.as_str());
                                }
                            });
                        ui.add(
                            egui::TextEdit::singleline(&mut l.url)
                                .hint_text("{{base}}/auth/login")
                                .desired_width(360.0),
                        );
                    });
                    ui.end_row();
                    ui.label("Gövde biçimi");
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut l.format, LoginFormat::Json, "JSON");
                        ui.radio_value(&mut l.format, LoginFormat::Form, "Form (OAuth2 password)");
                    });
                    ui.end_row();
                    ui.label("Kullanıcı adı");
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut l.username_field).desired_width(90.0))
                            .on_hover_text("Gövdedeki alan adı");
                        ui.label("=");
                        ui.text_edit_singleline(&mut l.username);
                    });
                    ui.end_row();
                    ui.label("Parola");
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut l.password_field).desired_width(90.0))
                            .on_hover_text("Gövdedeki alan adı");
                        ui.label("=");
                        password_field(ui, &mut l.password, show_pw);
                    });
                    ui.end_row();
                    ui.label("Token yolu");
                    ui.add(egui::TextEdit::singleline(&mut l.token_path).desired_width(200.0))
                        .on_hover_text(
                            "Yanıt JSON'unda token'ın yolu: access_token, data.token, result.0.jwt\nYanıt başlığından okumak için: header:X-Auth-Token",
                        );
                    ui.end_row();
                    ui.label("Ek alanlar");
                    ui.vertical(|ui| kv_editor(ui, "login_extra", &mut l.extra_fields, true));
                    ui.end_row();
                    ui.label("Alınan token");
                    ui.add(
                        egui::TextEdit::singleline(&mut a.token)
                            .hint_text("Boşsa Gönder'e basınca otomatik giriş yapılır")
                            .desired_width(420.0),
                    );
                    ui.end_row();
                    ui.label("");
                    ui.horizontal(|ui| {
                        do_login = ui.button("🔑 Giriş yap ve token al").clicked();
                        if ui.button("Token'ı temizle").clicked() {
                            a.token.clear();
                        }
                    });
                    ui.end_row();
                }
            });
        if do_login {
            let ctx = ui.ctx().clone();
            self.spawn(&ctx, Job::Login);
        }

        let a = &self.state.current.auth;
        if a.kind == AuthKind::LoginToken {
            match &self.login_status {
                Some(Ok(t)) => {
                    ui.colored_label(
                        Color32::from_rgb(80, 170, 110),
                        format!("✔ Giriş başarılı. Token: {}", shorten(t, 40)),
                    );
                }
                Some(Err(e)) => {
                    ui.colored_label(Color32::from_rgb(220, 90, 70), format!("✖ {e}"));
                }
                None => {}
            }
        }

        // Token/JWT çözümleyici
        if matches!(a.kind, AuthKind::Bearer | AuthKind::LoginToken) {
            let tok = core::substitute(&a.token, &self.state.vars);
            if let Some(decoded) = core::decode_jwt(&tok) {
                ui.add_space(6.0);
                egui::CollapsingHeader::new("JWT içeriği (imza doğrulanmaz)")
                    .default_open(false)
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(RichText::new(decoded).monospace()).selectable(true),
                        );
                    });
            }
        }

        ui.add_space(6.0);
        let preview = core::auth_for(&self.state.current, &self.state.vars);
        let text = match preview {
            AppliedAuth::None => "Gönderilecek: (kimlik bilgisi yok)".to_owned(),
            AppliedAuth::Header(k, v) => {
                format!("Gönderilecek başlık: {k}: {}", mask(&v, self.show_password))
            }
            AppliedAuth::Query(k, v) => format!(
                "Gönderilecek parametre: ?{k}={}",
                mask(&v, self.show_password)
            ),
        };
        ui.label(RichText::new(text).monospace().weak());
    }

    fn auth_test_view(&mut self, ui: &mut egui::Ui) {
        ui.label(
            "Seçili kimlik doğrulama türüne göre uç noktaya birkaç istek gönderir: \
             kimlik bilgisi olmadan, yanlış bilgiyle ve doğru bilgiyle. \
             Korunan bir uç noktanın ilk ikisini 401/403 ile reddetmesi, sonuncuyu kabul etmesi beklenir.",
        );
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_enabled_ui(!self.busy(), |ui| {
                if ui.button("▶ Kimlik testini çalıştır").clicked() {
                    let ctx = ui.ctx().clone();
                    self.spawn(&ctx, Job::AuthTest);
                }
            });
            ui.label(
                RichText::new(format!(
                    "Tür: {}",
                    auth_kind_label(self.state.current.auth.kind)
                ))
                .weak(),
            );
        });
        ui.add_space(6.0);
        if self.auth_checks.is_empty() {
            return;
        }
        egui::Grid::new("auth_checks")
            .striped(true)
            .num_columns(4)
            .spacing([14.0, 6.0])
            .show(ui, |ui| {
                ui.strong("");
                ui.strong("Senaryo");
                ui.strong("Beklenen");
                ui.strong("Sonuç");
                ui.end_row();
                for c in &self.auth_checks {
                    if c.passed {
                        ui.colored_label(Color32::from_rgb(80, 170, 110), "✔");
                    } else {
                        ui.colored_label(Color32::from_rgb(220, 90, 70), "✖");
                    }
                    ui.vertical(|ui| {
                        ui.label(&c.name);
                        let col = if c.passed {
                            ui.visuals().weak_text_color()
                        } else {
                            Color32::from_rgb(230, 150, 60)
                        };
                        ui.label(RichText::new(&c.note).small().color(col));
                    });
                    ui.label(match c.expect {
                        Expect::Success => "2xx",
                        Expect::Rejected => "401/403",
                    });
                    match c.status {
                        Some(s) => ui.label(
                            RichText::new(format!("{s}  ({} ms)", c.elapsed_ms))
                                .color(status_color(s))
                                .monospace(),
                        ),
                        None => ui.label(RichText::new("hata").color(Color32::RED)),
                    };
                    ui.end_row();
                }
            });
    }

    fn response_panel(&mut self, ui: &mut egui::Ui) {
        if self.busy() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(match self.pending.as_ref().map(|p| &p.0) {
                    Some(Job::Login) => "Giriş yapılıyor…",
                    Some(Job::AuthTest) => "Kimlik testleri çalışıyor…",
                    _ => "İstek gönderiliyor…",
                });
            });
            ui.separator();
        }
        match &self.response {
            None => {
                if !self.busy() {
                    self.welcome(ui);
                }
            }
            Some(Err(e)) => {
                ui.colored_label(
                    Color32::from_rgb(220, 90, 70),
                    RichText::new("✖ İstek başarısız").strong(),
                );
                ui.add_space(4.0);
                if let Some(hint) = core::error_hint(e) {
                    hint_box(ui, hint);
                    ui.add_space(6.0);
                }
                egui::CollapsingHeader::new("Teknik ayrıntı")
                    .default_open(core::error_hint(e).is_none())
                    .show(ui, |ui| {
                        ui.add(egui::Label::new(RichText::new(e).monospace()).selectable(true));
                    });
            }
            Some(Ok(r)) => {
                let r = r.clone();
                ui.horizontal(|ui| {
                    let c = status_color(r.status);
                    egui::Frame::new()
                        .fill(c.gamma_multiply(0.2))
                        .corner_radius(4.0)
                        .inner_margin(egui::Margin::symmetric(8, 3))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!("{} {}", r.status, r.reason))
                                    .color(c)
                                    .strong(),
                            );
                        });
                    ui.label(format!("⏱ {} ms", r.elapsed_ms));
                    ui.label(format!("📦 {}", human_size(r.size_bytes)));
                });
                ui.label(RichText::new(core::status_hint(r.status)).color(status_color(r.status)));
                if !r.final_url.is_empty() {
                    ui.label(RichText::new(&r.final_url).weak().monospace().small());
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let t = &mut self.state.resp_tab;
                    ui.selectable_value(t, RespTab::Body, "Gövde");
                    ui.selectable_value(
                        t,
                        RespTab::Headers,
                        format!("Başlıklar ({})", r.headers.len()),
                    );
                    ui.selectable_value(t, RespTab::Sent, "Gönderilen istek");
                    ui.selectable_value(t, RespTab::Raw, "Ham");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("📋 Kopyala").clicked() {
                            let text = match self.state.resp_tab {
                                RespTab::Body => r.pretty_body().unwrap_or_else(|| r.body.clone()),
                                RespTab::Headers => r
                                    .headers
                                    .iter()
                                    .map(|(k, v)| format!("{k}: {v}"))
                                    .collect::<Vec<_>>()
                                    .join("\n"),
                                RespTab::Sent => r.sent.clone(),
                                RespTab::Raw => r.body.clone(),
                            };
                            ui.ctx().copy_text(text);
                        }
                    });
                });
                ui.separator();
                egui::ScrollArea::both()
                    .id_salt("resp_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.state.resp_tab {
                        RespTab::Body => {
                            let mut text = r.pretty_body().unwrap_or_else(|| r.body.clone());
                            if text.is_empty() {
                                ui.label(RichText::new("(boş gövde)").weak());
                            } else {
                                ui.add(
                                    egui::TextEdit::multiline(&mut text)
                                        .code_editor()
                                        .desired_width(f32::INFINITY)
                                        .interactive(true),
                                );
                            }
                        }
                        RespTab::Headers => {
                            egui::Grid::new("resp_headers")
                                .striped(true)
                                .num_columns(2)
                                .show(ui, |ui| {
                                    for (k, v) in &r.headers {
                                        ui.label(RichText::new(k).strong().monospace());
                                        ui.add(
                                            egui::Label::new(RichText::new(v).monospace())
                                                .selectable(true),
                                        );
                                        ui.end_row();
                                    }
                                });
                        }
                        RespTab::Sent => {
                            let mut text = r.sent.clone();
                            ui.add(
                                egui::TextEdit::multiline(&mut text)
                                    .code_editor()
                                    .desired_width(f32::INFINITY),
                            );
                        }
                        RespTab::Raw => {
                            let mut text = r.body.clone();
                            ui.add(
                                egui::TextEdit::multiline(&mut text)
                                    .code_editor()
                                    .desired_width(f32::INFINITY),
                            );
                        }
                    });
            }
        }
    }

    fn welcome(&mut self, ui: &mut egui::Ui) {
        let now = ui.input(|i| i.time);
        ui.add_space(12.0);
        ui.label(RichText::new("Başlarken").size(18.0).strong());
        ui.add_space(6.0);
        let step = |ui: &mut egui::Ui, n: &str, text: &str| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(n)
                        .strong()
                        .color(Color32::from_rgb(90, 150, 220)),
                );
                ui.label(text);
            });
        };
        step(
            ui,
            "1.",
            "Üstteki kutuya adresi yazın (ör. https://api.ornek.com/kullanicilar) ya da tarayıcıdan kopyaladığınız curl komutunu yapıştırın.",
        );
        step(
            ui,
            "2.",
            "Gerekirse \"Kimlik\" sekmesinden kullanıcı adı/parola ya da token girin.",
        );
        step(
            ui,
            "3.",
            "Enter'a ya da Gönder'e basın. Yanıt burada görünür.",
        );
        step(
            ui,
            "4.",
            "Beğendiğiniz isteği Ctrl+S ile kaydedin; soldaki listeden tekrar açabilirsiniz.",
        );
        ui.add_space(10.0);
        ui.label(RichText::new("Hiç sunucunuz yoksa deneyin:").strong());
        ui.horizontal_wrapped(|ui| {
            if !matches!(self.demo, Some(Ok(_))) && ui.button("▶ Demo sunucuyu başlat").clicked()
            {
                self.start_demo(now);
            }
            if ui.button("Örnek istekleri ekle").clicked() {
                self.state.saved.extend(example_requests());
                self.state.side_tab = SideTab::Saved;
            }
        });
        ui.label(
            RichText::new(
                "Demo kullanıcı: admin  ·  parola: secret  ·  API anahtarı: demo-key-123",
            )
            .weak()
            .monospace(),
        );
        ui.add_space(10.0);
        shortcuts_grid(ui);
    }

    fn windows(&mut self, ctx: &egui::Context, now: f64) {
        let mut open = self.show_help;
        egui::Window::new("❓ Yardım")
            .open(&mut open)
            .default_width(460.0)
            .collapsible(false)
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 70.0))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.label(RichText::new("İstek göndermek").strong());
                    ui.label("Yöntemi (GET, POST…) seçin, adresi yazın, Enter'a basın. Adresteki ?a=1 gibi parametreler otomatik olarak Parametreler sekmesine taşınır.");
                    ui.add_space(6.0);
                    ui.label(RichText::new("Kimlik doğrulama").strong());
                    for k in [AuthKind::Basic, AuthKind::Bearer, AuthKind::ApiKey, AuthKind::LoginToken] {
                        ui.label(format!("• {}: {}", auth_kind_label(k), auth_kind_help(k)));
                    }
                    ui.label("\"Kimlik testi\" sekmesi, uç noktanın yanlış ya da eksik kimlik bilgisini reddedip reddetmediğini tek tuşla sınar.");
                    ui.add_space(6.0);
                    ui.label(RichText::new("Değişkenler").strong());
                    ui.label("Soldaki Değişkenler sekmesinde base = https://api.ornek.com tanımlayıp adreste {{base}}/yol yazabilirsiniz. Giriş ile alınan token otomatik olarak {{token}} değişkenine yazılır.");
                    ui.add_space(6.0);
                    ui.label(RichText::new("cURL").strong());
                    ui.label("Tarayıcının geliştirici araçlarında bir isteğe sağ tıklayıp \"Copy as cURL\" deyin, sonra adres kutusuna yapıştırın. Alt kısımdaki \"cURL olarak kopyala\" ise tersini yapar.");
                    ui.add_space(8.0);
                    shortcuts_grid(ui);
                });
            });
        self.show_help = open;

        let mut open = self.show_curl;
        let mut import = false;
        egui::Window::new("📥 cURL komutu yapıştır")
            .open(&mut open)
            .default_width(560.0)
            .collapsible(false)
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 70.0))
            .show(ctx, |ui| {
                ui.label("Bir curl komutu yapıştırın; yöntem, adres, başlıklar, gövde ve kimlik bilgileri otomatik doldurulur.");
                ui.add(
                    egui::TextEdit::multiline(&mut self.curl_text)
                        .code_editor()
                        .desired_rows(8)
                        .desired_width(f32::INFINITY)
                        .hint_text("curl -X POST 'https://api.ornek.com/login' -H 'Content-Type: application/json' -d '{\"username\":\"a\"}'"),
                );
                if let Some(e) = &self.curl_error {
                    ui.colored_label(Color32::from_rgb(220, 90, 70), e);
                }
                ui.horizontal(|ui| {
                    import = ui.button("İçe aktar").clicked();
                    if ui.button("Temizle").clicked() {
                        self.curl_text.clear();
                        self.curl_error = None;
                    }
                });
            });
        if import {
            let text = self.curl_text.clone();
            match self.import_curl(&text, now) {
                Ok(()) => {
                    open = false;
                    self.curl_text.clear();
                    self.curl_error = None;
                }
                Err(e) => self.curl_error = Some(e),
            }
        }
        self.show_curl = open;
    }

    fn footer(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if ui
                .small_button("cURL olarak kopyala")
                .on_hover_text("Geçerli isteği curl komutu olarak panoya kopyalar")
                .clicked()
            {
                let spec = &self.state.current;
                let req = core::prepare(
                    spec,
                    &self.state.vars,
                    &core::auth_for(spec, &self.state.vars),
                );
                ui.ctx().copy_text(req.to_curl());
                let now = ui.input(|i| i.time);
                self.notify("curl komutu kopyalandı", now);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(concat!("v", env!("CARGO_PKG_VERSION")))
                        .weak()
                        .small(),
                );
            });
        });
    }
}

impl eframe::App for RestHelperApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let now = ui.input(|i| i.time);
        self.poll(now);
        self.handle_shortcuts(ui, now);
        let ctx = ui.ctx().clone();
        self.windows(&ctx, now);
        if let Some((_, until)) = &self.toast {
            if now > *until {
                self.toast = None;
            } else {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(250));
            }
        }

        egui::Panel::top("top").show(ui, |ui| {
            ui.add_space(4.0);
            self.top_bar(ui);
            ui.add_space(4.0);
        });
        egui::Panel::bottom("footer").show(ui, |ui| self.footer(ui));
        egui::Panel::left("side")
            .resizable(true)
            .default_size(270.0)
            .min_size(180.0)
            .show(ui, |ui| {
                ui.add_space(4.0);
                self.side_panel(ui);
            });
        let half = (ui.available_width() * 0.5).max(320.0);
        egui::Panel::right("response")
            .resizable(true)
            .default_size(half)
            .min_size(280.0)
            .show(ui, |ui| {
                ui.add_space(6.0);
                ui.heading("Yanıt");
                ui.add_space(2.0);
                self.response_panel(ui);
            });
        egui::CentralPanel::default().show(ui, |ui| {
            self.request_line(ui);
            ui.add_space(6.0);
            self.request_tabs(ui);
        });
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if self.state.persist_secrets {
            eframe::set_value(storage, STORAGE_KEY, &self.state);
        } else {
            // Kayıtlı istekler kullanıcı tarafından bilerek kaydedildiği için olduğu gibi kalır;
            // geçerli istekteki alınmış token ise saklanmaz.
            let mut tmp = std::mem::take(&mut self.state);
            let token_backup = tmp.current.auth.token.clone();
            if tmp.current.auth.kind == AuthKind::LoginToken && !token_backup.starts_with("{{") {
                tmp.current.auth.token.clear();
            }
            if let Some(v) = tmp.vars.iter_mut().find(|v| v.key == "token") {
                v.value.clear();
            }
            eframe::set_value(storage, STORAGE_KEY, &tmp);
            tmp.current.auth.token = token_backup;
            self.state = tmp;
        }
    }
}

// ---------------------------------------------------------------------------
// Yardımcı bileşenler
// ---------------------------------------------------------------------------

fn kv_editor(ui: &mut egui::Ui, id: &str, rows: &mut Vec<KeyValue>, compact: bool) {
    let mut remove = None;
    let avail = ui.available_width();
    let (kw, vw) = if compact {
        let k = ((avail - 70.0) * 0.4).clamp(70.0, 140.0);
        (k, (avail - 70.0 - k).clamp(80.0, 220.0))
    } else {
        let k = ((avail - 80.0) * 0.38).clamp(100.0, 280.0);
        (k, (avail - 80.0 - k).clamp(120.0, 520.0))
    };
    ui.push_id(id, |ui| {
        for (i, row) in rows.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.checkbox(&mut row.enabled, "")
                    .on_hover_text("İşareti kaldırırsanız satır gönderilmez");
                ui.add_sized(
                    [kw, 22.0],
                    egui::TextEdit::singleline(&mut row.key).hint_text("anahtar"),
                );
                ui.add_sized(
                    [vw, 22.0],
                    egui::TextEdit::singleline(&mut row.value).hint_text("değer"),
                );
                if ui.small_button("✖").on_hover_text("Satırı sil").clicked() {
                    remove = Some(i);
                }
            });
        }
    });
    if let Some(i) = remove {
        rows.remove(i);
    }
    if ui.small_button("➕ Satır ekle").clicked() {
        rows.push(KeyValue::new("", ""));
    }
}

fn password_field(ui: &mut egui::Ui, value: &mut String, show: &mut bool) {
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(value)
                .password(!*show)
                .desired_width(200.0),
        );
        if ui
            .small_button(if *show { "🙈" } else { "👁" })
            .on_hover_text("Göster/gizle")
            .clicked()
        {
            *show = !*show;
        }
    });
}

fn mask(v: &str, show: bool) -> String {
    if show {
        return v.to_owned();
    }
    // "Basic xxx" / "Bearer xxx" → şemayı göster, değeri maskele.
    match v.split_once(' ') {
        Some((scheme, rest)) if !rest.is_empty() => format!("{scheme} {}", stars(rest)),
        _ => stars(v),
    }
}

fn stars(s: &str) -> String {
    let n = s.chars().count();
    if n <= 6 {
        "•".repeat(n)
    } else {
        let head: String = s.chars().take(4).collect();
        format!("{head}{}", "•".repeat((n - 4).min(16)))
    }
}

fn auth_kind_short(k: AuthKind) -> &'static str {
    match k {
        AuthKind::None => "yok",
        AuthKind::Basic => "Basic",
        AuthKind::Bearer => "Bearer",
        AuthKind::ApiKey => "API anahtarı",
        AuthKind::LoginToken => "giriş+token",
    }
}

fn auth_kind_help(k: AuthKind) -> &'static str {
    match k {
        AuthKind::None => "İsteğe kimlik bilgisi eklenmez.",
        AuthKind::Basic => {
            "Kullanıcı adı ve parola her istekte Authorization: Basic başlığıyla gönderilir."
        }
        AuthKind::Bearer => "Elinizdeki token Authorization: Bearer başlığıyla gönderilir.",
        AuthKind::ApiKey => {
            "API anahtarı bir başlıkta (ör. X-API-Key) ya da adres parametresinde gönderilir."
        }
        AuthKind::LoginToken => {
            "Önce giriş adresine kullanıcı adı/parola gönderilir, dönen token sonraki isteklerde Bearer olarak kullanılır."
        }
    }
}

fn hint_box(ui: &mut egui::Ui, text: &str) {
    egui::Frame::new()
        .fill(Color32::from_rgb(90, 150, 220).gamma_multiply(0.15))
        .corner_radius(6.0)
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("💡").size(16.0));
                ui.label(text);
            });
        });
}

fn shortcuts_grid(ui: &mut egui::Ui) {
    ui.label(RichText::new("Kısayollar").strong());
    egui::Grid::new(ui.next_auto_id())
        .num_columns(2)
        .spacing([16.0, 3.0])
        .show(ui, |ui| {
            for (k, d) in [
                ("Enter / Ctrl+Enter", "İsteği gönder"),
                ("Ctrl+S", "Kaydet"),
                ("Ctrl+N", "Yeni istek"),
                ("Ctrl+L", "Adres kutusuna git"),
                ("Ctrl+Shift+V", "cURL yapıştır"),
                ("Ctrl + / Ctrl -", "Yazıyı büyüt / küçült"),
                ("F1", "Yardım"),
            ] {
                ui.label(RichText::new(k).monospace());
                ui.label(d);
                ui.end_row();
            }
        });
}

fn apply_style(ctx: &egui::Context) {
    use egui::{FontId, TextStyle};
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Heading, FontId::proportional(20.0)),
            (TextStyle::Body, FontId::proportional(14.0)),
            (TextStyle::Button, FontId::proportional(14.0)),
            (TextStyle::Monospace, FontId::monospace(13.5)),
            (TextStyle::Small, FontId::proportional(11.0)),
        ]
        .into();
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(8.0, 4.0);
    });
}

fn auth_kind_label(k: AuthKind) -> &'static str {
    match k {
        AuthKind::None => "Yok",
        AuthKind::Basic => "Kullanıcı/Parola (Basic)",
        AuthKind::Bearer => "Bearer token",
        AuthKind::ApiKey => "API anahtarı",
        AuthKind::LoginToken => "Giriş + token",
    }
}

fn status_color(code: u16) -> Color32 {
    match code {
        200..=299 => Color32::from_rgb(80, 170, 110),
        300..=399 => Color32::from_rgb(90, 150, 220),
        400..=499 => Color32::from_rgb(230, 150, 60),
        _ => Color32::from_rgb(220, 80, 70),
    }
}

fn method_color(m: Method) -> Color32 {
    match m {
        Method::Get => Color32::from_rgb(80, 170, 110),
        Method::Post => Color32::from_rgb(230, 160, 60),
        Method::Put => Color32::from_rgb(90, 150, 220),
        Method::Patch => Color32::from_rgb(170, 120, 220),
        Method::Delete => Color32::from_rgb(220, 80, 70),
        _ => Color32::GRAY,
    }
}

fn human_size(n: usize) -> String {
    if n < 1024 {
        format!("{n} B")
    } else if n < 1024 * 1024 {
        format!("{:.1} KB", n as f64 / 1024.0)
    } else {
        format!("{:.1} MB", n as f64 / 1024.0 / 1024.0)
    }
}
